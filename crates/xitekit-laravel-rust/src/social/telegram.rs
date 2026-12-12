//! Telegram's OpenID Connect client (D215 items 3 and 7).
//!
//! laravel-rust's social drivers send the client secret in the token request's body; Telegram's
//! token endpoint takes HTTP Basic client authentication, so this module runs the whole code flow
//! itself: the authorization URL (state and PKCE S256 kept in the flow record, never in a
//! cookie), the code exchange with HTTP Basic, and the ID token checked against Telegram's JWKS
//! (RS256 or ES256 only) before its claims. Endpoints are fixed: no runtime discovery, and no
//! key URL from a token header (`jku`, `x5u`, `jwk`) is ever read.

use std::sync::LazyLock;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::cache;
use laravel::http::Request;
use laravel::http::client::{Client, reqwest};
use laravel::time::ToSpan;
use ring::signature;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use super::{Vouched, check_claims};
use crate::two_factor::{constant_time_eq, random_token};

/// The issuer (`iss`) of Telegram's ID tokens.
pub const ISSUER: &str = "https://oauth.telegram.org";
/// Telegram's authorization endpoint.
pub const AUTHORIZE_URL: &str = "https://oauth.telegram.org/auth";
/// Telegram's token endpoint (HTTP Basic client authentication).
pub const TOKEN_URL: &str = "https://oauth.telegram.org/token";
/// Telegram's signing keys.
pub const JWKS_URL: &str = "https://oauth.telegram.org/.well-known/jwks.json";
/// The only scopes asked for (D215 item 3: never `phone`).
pub const SCOPES: &str = "openid profile";

/// How long fetched keys are kept.
const JWKS_SECONDS: i64 = 60 * 60;
/// A token signed by a key not in the kept set refetches the keys at most once a minute.
const REFETCH_SECONDS: i64 = 60;
const JWKS_KEY: &str = "xksoc:jwks:telegram";
const REFETCH_KEY: &str = "xksoc:jwks:telegram:refetch";
/// After a failed fetch of the keys, no new fetch for this long: callbacks are refused at once
/// instead of each waiting for the endpoint.
const DOWN_SECONDS: i64 = 5;
const DOWN_KEY: &str = "xksoc:jwks:telegram:down";
/// Larger answers from the token or keys endpoint are refused (after reading: the client reads
/// whole bodies; the timeouts bound the time).
const BODY_LIMIT: usize = 64 * 1024;

static CLIENT: LazyLock<Client> = LazyLock::new(|| {
    Client::new()
        .timeout(10.seconds())
        .connect_timeout(5.seconds())
        .configure_transport(|transport| {
            transport
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
        })
});

/// The OAuth part of a Telegram flow, kept in the flow record.
#[derive(Serialize, Deserialize)]
pub(super) struct Login {
    state: String,
    verifier: String,
    callback_url: String,
}

/// Why a callback found no identity.
pub(super) enum Failure {
    /// The user cancelled at Telegram (`error=access_denied`).
    Denied,
    /// The state, the exchange or the keys failed, with a short detail for the log (never the
    /// code, the state or a token).
    Refused(String),
    /// The ID token's signature or claims failed.
    Claims(String),
}

/// A new login and Telegram's authorization URL for it.
///
/// # Errors
///
/// No random bytes.
pub(super) fn begin(
    client_id: &str,
    callback_url: String,
    parameters: &[(String, String)],
) -> laravel::Result<(Login, String)> {
    let login = Login {
        state: random_token()?,
        verifier: random_token()?,
        callback_url,
    };
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(login.verifier.as_bytes()));
    let mut url =
        url::Url::parse(AUTHORIZE_URL).map_err(|error| laravel::Error::msg(error.to_string()))?;
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", &login.callback_url)
        .append_pair("response_type", "code")
        .append_pair("scope", SCOPES)
        .append_pair("state", &login.state)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .extend_pairs(parameters);
    Ok((login, url.into()))
}

/// The identity of a callback: its `state` matched against the login, the code exchanged with
/// HTTP Basic, the ID token's signature and claims checked.
pub(super) async fn finish(
    request: &Request,
    login: Option<Login>,
    client_id: &str,
    client_secret: &str,
    now: i64,
) -> Result<Vouched, Failure> {
    let query: Vec<(String, String)> =
        url::form_urlencoded::parse(request.uri().query().unwrap_or_default().as_bytes())
            .into_owned()
            .collect();
    let mut repeated = false;
    let mut get = |name: &str| {
        let mut values = query.iter().filter(|(key, _)| key == name);
        let first = values.next().map(|(_, value)| value.as_str());
        repeated |= values.next().is_some();
        first
    };
    let (state, error, code) = (get("state"), get("error"), get("code"));
    if repeated {
        return Err(Failure::Refused("repeated parameter".to_owned()));
    }
    let Some(login) = login else {
        return Err(Failure::Refused("no login".to_owned()));
    };
    // The state first: an answer without this browser's state is no answer to its start,
    // a cancel included.
    if !state.is_some_and(|state| constant_time_eq(state.as_bytes(), login.state.as_bytes())) {
        return Err(Failure::Refused("state".to_owned()));
    }
    if let Some(error) = error {
        if error == "access_denied" {
            return Err(Failure::Denied);
        }
        let code: String = error
            .chars()
            .filter(|character| character.is_ascii_alphanumeric() || *character == '_')
            .take(40)
            .collect();
        return Err(Failure::Refused(format!("callback error {code}")));
    }
    let Some(code) = code.filter(|code| !code.is_empty()) else {
        return Err(Failure::Refused("no code".to_owned()));
    };
    let token = exchange(&login, code, client_id, client_secret).await?;
    let claims = verify(&token, client_id, now).await?;
    Ok(Vouched {
        id: claims
            .get("sub")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        nickname: claims
            .get("preferred_username")
            .and_then(Value::as_str)
            .map(str::to_owned),
        verified_email: None,
        hosted_domain: None,
    })
}

async fn exchange(
    login: &Login,
    code: &str,
    client_id: &str,
    client_secret: &str,
) -> Result<String, Failure> {
    let response = CLIENT
        .post(TOKEN_URL)
        .accept_json()
        .basic_auth(client_id, client_secret)
        .form([
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", login.callback_url.as_str()),
            ("client_id", client_id),
            ("code_verifier", login.verifier.as_str()),
        ])
        .send()
        .await
        .map_err(|_| Failure::Refused("token endpoint unreachable".to_owned()))?;
    if !response.successful() {
        return Err(Failure::Refused(format!(
            "token endpoint HTTP {}",
            response.status().as_u16()
        )));
    }
    if response.bytes().len() > BODY_LIMIT {
        return Err(Failure::Refused("token answer too large".to_owned()));
    }
    let body: Value = response
        .json()
        .map_err(|_| Failure::Refused("token answer not JSON".to_owned()))?;
    body.get("id_token")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| Failure::Refused("no id_token".to_owned()))
}

/// The claims of `token` after its signature (against the kept keys, refetched once for a new
/// key) and claims (D215 item 3) are checked.
async fn verify(token: &str, client_id: &str, now: i64) -> Result<Value, Failure> {
    let failed = |detail: &str| Failure::Refused(detail.to_owned());
    let kept = cache::get::<Value>(JWKS_KEY)
        .await
        .map_err(|_| failed("keys cache"))?;
    let (keys, fetched) = match kept {
        Some(keys) => (keys, false),
        None => (fetch_keys().await?, true),
    };
    let claims = match verify_with(token, &keys, client_id, now) {
        Err(Problem::UnknownKey)
            if !fetched
                && cache::add(REFETCH_KEY, &true, REFETCH_SECONDS.seconds())
                    .await
                    .map_err(|_| failed("keys cache"))? =>
        {
            let keys = match fetch_keys().await {
                Ok(keys) => keys,
                Err(failure) => {
                    // A failed refetch does not hold back the next one for a minute.
                    let _ = cache::forget(REFETCH_KEY).await;
                    return Err(failure);
                }
            };
            verify_with(token, &keys, client_id, now)
        }
        other => other,
    };
    claims.map_err(|problem| match problem {
        Problem::UnknownKey => Failure::Claims("unknown key".to_owned()),
        Problem::Invalid(detail) => Failure::Claims(detail),
    })
}

async fn fetch_keys() -> Result<Value, Failure> {
    if cache::get::<bool>(DOWN_KEY).await.ok().flatten().is_some() {
        return Err(Failure::Refused("keys endpoint down".to_owned()));
    }
    let keys = fetch_keys_now().await;
    if keys.is_err() {
        let _ = cache::put(DOWN_KEY, &true, DOWN_SECONDS.seconds()).await;
    }
    keys
}

async fn fetch_keys_now() -> Result<Value, Failure> {
    let failed = |detail: &str| Failure::Refused(detail.to_owned());
    let response = CLIENT
        .get(JWKS_URL)
        .accept_json()
        .send()
        .await
        .map_err(|_| failed("keys unreachable"))?;
    if !response.successful() || response.bytes().len() > BODY_LIMIT {
        return Err(failed("keys answer"));
    }
    let keys: Value = response.json().map_err(|_| failed("keys not JSON"))?;
    if !keys.get("keys").is_some_and(Value::is_array) {
        return Err(failed("keys not a set"));
    }
    cache::put(JWKS_KEY, &keys, JWKS_SECONDS.seconds())
        .await
        .map_err(|_| failed("keys cache"))?;
    Ok(keys)
}

/// Why a token failed [`verify_with`].
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Problem {
    /// No key of the set matches the token's `kid` and algorithm.
    UnknownKey,
    /// The token is malformed, its signature or a claim is wrong.
    Invalid(String),
}

/// The claims of a compact JWS `token` signed with RS256 or ES256 by a key of `keys` (a JWK
/// set), then checked as D215 item 3 asks. A header with `crit` is refused; `jku`, `x5u` and
/// `jwk` are ignored.
pub(super) fn verify_with(
    token: &str,
    keys: &Value,
    client_id: &str,
    now: i64,
) -> Result<Value, Problem> {
    let invalid = |detail: &str| Problem::Invalid(detail.to_owned());
    let mut parts = token.split('.');
    let (Some(header), Some(payload), Some(signature), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(invalid("token shape"));
    };
    let decode = |part: &str| URL_SAFE_NO_PAD.decode(part).ok();
    let header: Value = decode(header)
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .filter(Value::is_object)
        .ok_or_else(|| invalid("token header"))?;
    if header.get("crit").is_some() {
        return Err(invalid("crit"));
    }
    let algorithm = match header.get("alg").and_then(Value::as_str) {
        Some("RS256") => Algorithm::Rs256,
        Some("ES256") => Algorithm::Es256,
        _ => return Err(invalid("alg")),
    };
    let signature = decode(signature).ok_or_else(|| invalid("signature encoding"))?;
    let kid = header.get("kid").and_then(Value::as_str);
    let candidates: Vec<&Value> = keys
        .get("keys")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter(|key| algorithm.fits(key))
        .filter(|key| kid.is_none() || key.get("kid").and_then(Value::as_str) == kid)
        .collect();
    let key = match candidates.as_slice() {
        [key] => *key,
        [] => return Err(Problem::UnknownKey),
        _ if kid.is_some() => return Err(invalid("duplicate kid")),
        _ => return Err(Problem::UnknownKey),
    };
    let signed = &token[..header_and_payload_len(token)];
    if !algorithm.verify(key, signed.as_bytes(), &signature) {
        return Err(invalid("signature"));
    }
    let claims: Value = decode(payload)
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .filter(Value::is_object)
        .ok_or_else(|| invalid("token payload"))?;
    check_claims(&claims, &[ISSUER], client_id, now).map_err(Problem::Invalid)?;
    Ok(claims)
}

fn header_and_payload_len(token: &str) -> usize {
    token.rfind('.').unwrap_or(0)
}

#[derive(Clone, Copy)]
enum Algorithm {
    Rs256,
    Es256,
}

impl Algorithm {
    fn name(self) -> &'static str {
        match self {
            Self::Rs256 => "RS256",
            Self::Es256 => "ES256",
        }
    }

    /// A signing key of this algorithm's type, with no other `alg` or `use`.
    fn fits(self, key: &&Value) -> bool {
        let text = |name: &str| key.get(name).and_then(Value::as_str);
        let typed = match self {
            Self::Rs256 => text("kty") == Some("RSA"),
            Self::Es256 => text("kty") == Some("EC") && text("crv") == Some("P-256"),
        };
        let verifies = key.get("key_ops").is_none_or(|ops| {
            ops.as_array()
                .is_some_and(|ops| ops.iter().any(|op| op.as_str() == Some("verify")))
        });
        typed
            && verifies
            && text("alg").is_none_or(|alg| alg == self.name())
            && text("use").is_none_or(|usage| usage == "sig")
    }

    fn verify(self, key: &Value, message: &[u8], signature: &[u8]) -> bool {
        let part = |name: &str| {
            key.get(name)
                .and_then(Value::as_str)
                .and_then(|value| URL_SAFE_NO_PAD.decode(value).ok())
        };
        match self {
            Self::Rs256 => {
                let (Some(n), Some(e)) = (part("n"), part("e")) else {
                    return false;
                };
                signature::RsaPublicKeyComponents { n: &n, e: &e }
                    .verify(&signature::RSA_PKCS1_2048_8192_SHA256, message, signature)
                    .is_ok()
            }
            Self::Es256 => {
                let (Some(x), Some(y)) = (part("x"), part("y")) else {
                    return false;
                };
                if x.len() != 32 || y.len() != 32 {
                    return false;
                }
                let mut point = Vec::with_capacity(65);
                point.push(0x04);
                point.extend_from_slice(&x);
                point.extend_from_slice(&y);
                signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, point)
                    .verify(message, signature)
                    .is_ok()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use ring::rand::SystemRandom;
    use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair as _};
    use serde_json::json;

    use super::*;

    const NOW: i64 = 1_800_000_000;
    const BOT: &str = "123456789";

    fn pair() -> EcdsaKeyPair {
        let random = SystemRandom::new();
        let pkcs8 =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &random).unwrap();
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &random).unwrap()
    }

    fn jwk(pair: &EcdsaKeyPair, kid: &str) -> Value {
        let point = pair.public_key().as_ref();
        json!({
            "kty": "EC", "crv": "P-256", "kid": kid, "use": "sig", "alg": "ES256",
            "x": URL_SAFE_NO_PAD.encode(&point[1..33]),
            "y": URL_SAFE_NO_PAD.encode(&point[33..65]),
        })
    }

    fn sign(pair: &EcdsaKeyPair, header: &Value, claims: &Value) -> String {
        let signed = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.to_string()),
            URL_SAFE_NO_PAD.encode(claims.to_string())
        );
        let signature = pair.sign(&SystemRandom::new(), signed.as_bytes()).unwrap();
        format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature.as_ref()))
    }

    fn claims() -> Value {
        json!({
            "iss": ISSUER, "aud": BOT, "sub": "1234123412341234123",
            "iat": NOW - 5, "exp": NOW + 3600, "preferred_username": "dana",
            "phone_number": "380501234567",
        })
    }

    fn header(kid: &str) -> Value {
        json!({"alg": "ES256", "kid": kid, "typ": "JWT"})
    }

    #[test]
    fn a_signed_token_with_good_claims_passes() {
        let key = pair();
        let keys = json!({"keys": [jwk(&key, "k1")]});
        let token = sign(&key, &header("k1"), &claims());
        let verified = verify_with(&token, &keys, BOT, NOW).unwrap();
        assert_eq!(verified["sub"], "1234123412341234123");
        let no_kid = sign(&key, &json!({"alg": "ES256"}), &claims());
        assert!(
            verify_with(&no_kid, &keys, BOT, NOW).is_ok(),
            "one key, no kid"
        );
    }

    #[test]
    fn a_wrong_signature_or_key_fails() {
        let key = pair();
        let other = pair();
        let keys = json!({"keys": [jwk(&key, "k1")]});
        let forged = sign(&other, &header("k1"), &claims());
        assert_eq!(
            verify_with(&forged, &keys, BOT, NOW),
            Err(Problem::Invalid("signature".into()))
        );
        let unknown = sign(&key, &header("k2"), &claims());
        assert_eq!(
            verify_with(&unknown, &keys, BOT, NOW),
            Err(Problem::UnknownKey)
        );
        let two = json!({"keys": [jwk(&key, "k1"), jwk(&other, "k2")]});
        let no_kid = sign(&key, &json!({"alg": "ES256"}), &claims());
        assert_eq!(
            verify_with(&no_kid, &two, BOT, NOW),
            Err(Problem::UnknownKey),
            "no kid among two keys"
        );
        let token = sign(&key, &header("k1"), &claims());
        let (signed, _) = token.rsplit_once('.').unwrap();
        let mut tampered = claims();
        tampered["sub"] = json!("1");
        let swapped = format!(
            "{}.{}.{}",
            signed.split('.').next().unwrap(),
            URL_SAFE_NO_PAD.encode(tampered.to_string()),
            token.rsplit_once('.').unwrap().1
        );
        assert_eq!(
            verify_with(&swapped, &keys, BOT, NOW),
            Err(Problem::Invalid("signature".into()))
        );
    }

    #[test]
    fn only_rs256_and_es256_are_accepted() {
        let key = pair();
        let keys = json!({"keys": [jwk(&key, "k1")]});
        for alg in ["none", "HS256", "EdDSA", "ES256K", "RS512", "es256"] {
            let token = sign(&key, &json!({"alg": alg, "kid": "k1"}), &claims());
            assert_eq!(
                verify_with(&token, &keys, BOT, NOW),
                Err(Problem::Invalid("alg".into())),
                "{alg}"
            );
        }
        let unsigned = format!(
            "{}.{}.",
            URL_SAFE_NO_PAD.encode(json!({"alg": "none"}).to_string()),
            URL_SAFE_NO_PAD.encode(claims().to_string())
        );
        assert!(verify_with(&unsigned, &keys, BOT, NOW).is_err());
        let rs = sign(&key, &json!({"alg": "RS256", "kid": "k1"}), &claims());
        assert_eq!(
            verify_with(&rs, &keys, BOT, NOW),
            Err(Problem::UnknownKey),
            "an EC key never verifies RS256"
        );
        let crit = sign(
            &key,
            &json!({"alg": "ES256", "kid": "k1", "crit": ["b64"]}),
            &claims(),
        );
        assert_eq!(
            verify_with(&crit, &keys, BOT, NOW),
            Err(Problem::Invalid("crit".into()))
        );
        let mut enc = jwk(&key, "k1");
        enc["use"] = json!("enc");
        let token = sign(&key, &header("k1"), &claims());
        assert_eq!(
            verify_with(&token, &json!({"keys": [enc]}), BOT, NOW),
            Err(Problem::UnknownKey)
        );
    }

    #[test]
    fn claims_are_checked_after_the_signature() {
        let key = pair();
        let keys = json!({"keys": [jwk(&key, "k1")]});
        let check = |change: &dyn Fn(&mut Value)| {
            let mut claims = claims();
            change(&mut claims);
            verify_with(&sign(&key, &header("k1"), &claims), &keys, BOT, NOW)
        };
        assert_eq!(
            check(&|claims| claims["iss"] = json!("https://accounts.google.com")),
            Err(Problem::Invalid("iss".into()))
        );
        assert_eq!(
            check(&|claims| claims["aud"] = json!("987654321")),
            Err(Problem::Invalid("aud".into()))
        );
        assert_eq!(
            check(&|claims| claims["exp"] = json!(NOW - 3600)),
            Err(Problem::Invalid("exp".into()))
        );
        assert_eq!(
            check(&|claims| claims["sub"] = json!(42)),
            Err(Problem::Invalid("sub".into()))
        );
    }

    /// A token signed once with a throwaway RSA key (`openssl dgst -sha256 -sign`), and that
    /// key's public modulus: only public material is kept here.
    const RS256_TOKEN: &[&str] = &[
        "eyJhbGciOiJSUzI1NiIsImtpZCI6InIxIiwidHlwIjoiSldUIn0.eyJpc3MiOiJodHRwczovL29hdXRoLnRlbGVncm",
        "FtLm9yZyIsImF1ZCI6IjEyMzQ1Njc4OSIsInN1YiI6IjEyMzQxMjM0MTIzNDEyMzQxMjMiLCJpYXQiOjE3OTk5OTk5",
        "OTUsImV4cCI6MTgwMDAwMzYwMCwicHJlZmVycmVkX3VzZXJuYW1lIjoiZGFuYSJ9.Tg6PgGPpf1e8SmsMf8zY4CK8i",
        "QgtfCD8bgvQZnfPcHacazwSpLiMkpYSb_4FrpoYCS_e7DjgEzhaZw01xHfSTTHEjyc0wdny7vzhwG9RHe8lwAseLQN",
        "2HiMYkrgVUqpHtB7npqeYyoLWwtOaslk2HbhYcSDVUrnRpcQAA4fEMntcdyznYql09sTUe8oMFRRuwoXpESix9gCbk",
        "gmWxr6LR69Khway5FtSIPJnhBvFR7FfC-7ZVckZR3huxzyOxBPp7lSmrXRwvax9yB_hatTwDNNGCn3Ee-_1ltv-LS7",
        "rtpkuvp1Eb-XuFIaMc2FS9MdgI2ygvhnQ1ImpLnBsyXW0uA",
    ];
    const RS256_N: &[&str] = &[
        "rYN9yRkFF-8PoTqX7aouhLamjrPdjSOqbbHk-mLZkqiw2TFx73iMjwSGSvoRL-plCTXwXDOn_lsDXZ2nqv-4Zd78vR",
        "zpoqJGoAr2eXz8EKFzAh7jhXJtqCwGN1SdEB72oqGS4urFLkH8mn_8h6-Xf16XwyPgvAEtXZGXTofnPNGLjgte-aJh",
        "QbrDhpJYrUr2GZ4YwqI204GdKjf4AjzQeyooRzIywWgAEpb4izxENEFgTazGJW3iiAU6_0Z2t0-Q1ixY6q_iVW3p4U",
        "KHMJbbB5htaVQ5FT3XfeCdqrHeO0q7FxztY9I453V3QcKrWGaGCRu6bpeNC1OI6ADQlquRnQ",
    ];

    #[test]
    fn an_rs256_token_passes_and_a_changed_one_fails() {
        let token = RS256_TOKEN.concat();
        let keys =
            json!({"keys": [{"kty": "RSA", "kid": "r1", "e": "AQAB", "n": RS256_N.concat()}]});
        let claims = verify_with(&token, &keys, BOT, NOW).unwrap();
        assert_eq!(claims["preferred_username"], "dana");
        let mut flipped = token.clone().into_bytes();
        let last = flipped.len() - 2;
        flipped[last] = if flipped[last] == b'A' { b'B' } else { b'A' };
        assert_eq!(
            verify_with(&String::from_utf8(flipped).unwrap(), &keys, BOT, NOW),
            Err(Problem::Invalid("signature".into()))
        );
        let mut es_only = keys.clone();
        es_only["keys"][0]["alg"] = json!("ES256");
        assert_eq!(
            verify_with(&token, &es_only, BOT, NOW),
            Err(Problem::UnknownKey)
        );
    }

    #[test]
    fn duplicate_kids_key_ops_and_bad_points_fail() {
        let key = pair();
        let token = sign(&key, &header("k1"), &claims());
        let twice = json!({"keys": [jwk(&key, "k1"), jwk(&pair(), "k1")]});
        assert_eq!(
            verify_with(&token, &twice, BOT, NOW),
            Err(Problem::Invalid("duplicate kid".into()))
        );
        let mut encrypting = jwk(&key, "k1");
        encrypting["key_ops"] = json!(["encrypt"]);
        assert_eq!(
            verify_with(&token, &json!({"keys": [encrypting]}), BOT, NOW),
            Err(Problem::UnknownKey)
        );
        let mut verifying = jwk(&key, "k1");
        verifying["key_ops"] = json!(["verify"]);
        assert!(verify_with(&token, &json!({"keys": [verifying]}), BOT, NOW).is_ok());
        let mut short = jwk(&key, "k1");
        short["x"] = json!(URL_SAFE_NO_PAD.encode([1u8; 31]));
        assert_eq!(
            verify_with(&token, &json!({"keys": [short]}), BOT, NOW),
            Err(Problem::Invalid("signature".into()))
        );
        let not_object = format!(
            "{}.{}.AA",
            URL_SAFE_NO_PAD.encode("[1]"),
            URL_SAFE_NO_PAD.encode(claims().to_string())
        );
        assert_eq!(
            verify_with(&not_object, &json!({"keys": [jwk(&key, "k1")]}), BOT, NOW),
            Err(Problem::Invalid("token header".into()))
        );
    }

    #[test]
    fn malformed_tokens_fail() {
        let keys = json!({"keys": []});
        for token in ["", "a.b", "a.b.c.d", "!!.e30.AA", "e30.e30.AA"] {
            assert!(verify_with(token, &keys, BOT, NOW).is_err(), "{token}");
        }
    }

    #[test]
    fn the_authorization_url_asks_openid_profile_with_pkce() {
        let (login, url) = begin(
            BOT,
            "https://app.example.test/auth/telegram/callback".into(),
            &[],
        )
        .unwrap();
        let url = url::Url::parse(&url).unwrap();
        assert_eq!(
            url.origin().ascii_serialization(),
            "https://oauth.telegram.org"
        );
        assert_eq!(url.path(), "/auth");
        let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
        let get = |name: &str| {
            pairs
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
        };
        assert_eq!(get("scope").as_deref(), Some("openid profile"));
        assert_eq!(get("response_type").as_deref(), Some("code"));
        assert_eq!(get("code_challenge_method").as_deref(), Some("S256"));
        assert_eq!(get("state"), Some(login.state.clone()));
        assert_eq!(
            get("code_challenge"),
            Some(URL_SAFE_NO_PAD.encode(Sha256::digest(login.verifier.as_bytes())))
        );
        assert!(login.state.len() >= 32 && login.verifier.len() >= 43);
        assert!(!url.as_str().contains(&login.verifier));
    }
}

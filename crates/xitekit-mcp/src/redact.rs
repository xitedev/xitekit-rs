//! Arguments and answers as the audit log keeps them (D243 item 10): values under secret-like
//! keys replaced, token secrets replaced wherever they appear, file payloads reduced to their
//! size and hash.

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

/// What a redacted value becomes.
pub const REDACTED: &str = "[redacted]";

/// Words of a key (split at `_`, `-`, `.` and lower-to-upper case changes) that mark its value
/// as secret.
const SECRET_WORDS: [&str; 41] = [
    "pass",
    "passwd",
    "password",
    "passphrase",
    "pwd",
    "pin",
    "otp",
    "code",
    "recovery",
    "secret",
    "secrets",
    "token",
    "tokens",
    "key",
    "keys",
    "passwords",
    "apikey",
    "auth",
    "authorization",
    "bearer",
    "cookie",
    "session",
    "credential",
    "credentials",
    "csrf",
    "signature",
    "private",
    "dsn",
    "login",
    "username",
    "bootstrap",
    "proxy",
    "url",
    "passcode",
    "totp",
    "mfa",
    "sid",
    "cert",
    "pem",
    "jwt",
    "webhook",
];
/// Text that marks a key as secret wherever it appears in it (`newpassword`, `clientsecret`).
const SECRET_STEMS: [&str; 6] = [
    "password",
    "passwd",
    "secret",
    "token",
    "credential",
    "apikey",
];
/// Words that, as a whole key, name something about a secret rather than the secret: they keep
/// a number, a boolean or `null` (an id, a count), never a string.
const POINTER_SUFFIXES: [&str; 5] = ["id", "ids", "count", "tokens", "prefix"];
/// Count-like words that are a pointer only after a qualifier (`used_tokens`, not `tokens`).
const QUALIFIED_POINTERS: [&str; 1] = ["tokens"];
/// Text (case-insensitive) that marks a string as a secret wherever it appears.
pub const SECRET_MARKS: [&str; 2] = ["xkmcp_", "-----begin"];
/// Words (case-insensitive) that mark a string as carrying a credential where they start a word:
/// `bearer` followed by white space, `:` or `=`; `basic` so followed by at least 8 base64
/// characters; a legacy token prefix followed by at least 16 characters.
const CREDENTIAL_WORDS: [&str; 3] = ["bearer", "basic", "mcp-"];
/// A string this long that is all base64 is a file payload, not text.
const PAYLOAD_CHARS: usize = 256;
/// Any string this long is kept as its size and hash.
const LONG_CHARS: usize = 2048;

/// `value` with every value under a secret-like key, every key or string that carries a token
/// secret or a credential, and every payload replaced.
#[must_use]
pub fn redact(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| {
                    let key_out = if is_secret_text(key) {
                        REDACTED.to_owned()
                    } else {
                        key.clone()
                    };
                    (key_out, redact_field(key, value))
                })
                .collect::<Map<_, _>>(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(redact).collect()),
        Value::String(text) if is_secret_text(text) => Value::String(REDACTED.into()),
        Value::String(text) if is_payload(text) => json!({
            "bytes": text.len(),
            "sha256": crate::secret::hash(text),
        }),
        other => other.clone(),
    }
}

fn redact_field(key: &str, value: &Value) -> Value {
    if key == "idempotency_key" {
        return redact(value);
    }
    let words = words(key);
    if !is_secret_name(key, &words) {
        return redact(value);
    }
    let pointer = words.last().is_some_and(|last| {
        POINTER_SUFFIXES.contains(&last.as_str())
            && (words.len() > 1 || !QUALIFIED_POINTERS.contains(&last.as_str()))
    });
    if pointer && is_scalar_pointer(value) {
        return value.clone();
    }
    Value::String(REDACTED.into())
}

fn is_secret_name(name: &str, words: &[String]) -> bool {
    let compact: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_lowercase();
    words
        .iter()
        .any(|word| SECRET_WORDS.contains(&word.as_str()))
        || SECRET_STEMS.iter().any(|stem| compact.contains(stem))
}

/// A number, a boolean, `null`, or an array of those.
fn is_scalar_pointer(value: &Value) -> bool {
    match value {
        Value::Number(_) | Value::Bool(_) | Value::Null => true,
        Value::Array(items) => items.iter().all(is_scalar_pointer),
        _ => false,
    }
}

/// The lowercase words of a key, trailing digits dropped: `apiKey`, `api_key`, `API-KEY` and
/// `api:key2` all give `api`, `key`.
fn words(key: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut previous_lower = false;
    for c in key.chars() {
        if !c.is_alphanumeric() {
            words.push(std::mem::take(&mut word));
            previous_lower = false;
            continue;
        }
        if c.is_uppercase() && previous_lower {
            words.push(std::mem::take(&mut word));
        }
        previous_lower = c.is_lowercase() || c.is_ascii_digit();
        word.extend(c.to_lowercase());
    }
    words.push(word);
    words
        .into_iter()
        .map(|word| {
            word.trim_end_matches(|c: char| c.is_ascii_digit())
                .to_owned()
        })
        .filter(|word| !word.is_empty())
        .collect()
}

/// A token secret or a PEM block anywhere, a credential word, a URL with userinfo or a
/// secret-named query parameter, or a JWT.
fn is_secret_text(text: &str) -> bool {
    let lower = text.to_lowercase();
    SECRET_MARKS.iter().any(|mark| lower.contains(mark))
        || has_credential_word(&lower)
        || has_secret_url(text)
        || has_jwt(text)
}

fn has_credential_word(lower: &str) -> bool {
    CREDENTIAL_WORDS.iter().any(|word| {
        lower.match_indices(word).any(|(at, _)| {
            let starts_word = lower[..at]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric());
            let rest = &lower[at + word.len()..];
            let follows = if word.ends_with('-') {
                rest.chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                    .count()
                    >= 16
            } else {
                let separated =
                    rest.starts_with(|c: char| c.is_whitespace() || c == ':' || c == '=');
                // `basic` is a common word: only a credential when base64 of some length follows.
                let value = rest
                    .trim_start_matches(|c: char| c.is_whitespace() || c == ':' || c == '=')
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))
                    .count();
                separated && (*word != "basic" || value >= 8)
            };
            starts_word && follows
        })
    })
}

fn has_secret_url(text: &str) -> bool {
    text.split("://").skip(1).any(|rest| {
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\'')
            .unwrap_or(rest.len());
        let url = &rest[..end];
        let authority_end = url.find(['/', '?', '#']).unwrap_or(url.len());
        let userinfo = url[..authority_end].contains('@');
        let secret_query = url.split_once('?').is_some_and(|(_, query)| {
            query.split(['&', ';', '#']).any(|pair| {
                let name = pair.split('=').next().unwrap_or_default();
                is_secret_name(name, &words(name)) || name.eq_ignore_ascii_case("sig")
            })
        });
        userinfo || secret_query
    })
}

fn has_jwt(text: &str) -> bool {
    text.match_indices("eyJ").any(|(at, _)| {
        let tail: String = text[at..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
            .collect();
        let segments: Vec<&str> = tail.split('.').collect();
        segments.len() >= 3 && segments[..3].iter().all(|segment| segment.len() >= 2)
    })
}

fn is_payload(text: &str) -> bool {
    text.len() >= LONG_CHARS
        || text.len() >= PAYLOAD_CHARS
            && text.bytes().all(|byte| {
                byte.is_ascii_alphanumeric()
                    || matches!(byte, b'+' | b'/' | b'=' | b'-' | b'_' | b'\n' | b'\r')
            })
}

/// The SHA-256 of `value` in a canonical form (object keys sorted), as lowercase hex: what an
/// idempotency key and a confirm token bind.
#[must_use]
pub fn canonical_sha256(value: &Value) -> String {
    Sha256::digest(canonical(value).as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn canonical(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let fields: Vec<String> = keys
                .into_iter()
                .map(|key| format!("{}:{}", Value::String(key.clone()), canonical(&map[key])))
                .collect();
            format!("{{{}}}", fields.join(","))
        }
        Value::Array(items) => format!(
            "[{}]",
            items.iter().map(canonical).collect::<Vec<_>>().join(",")
        ),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_and_payloads_do_not_reach_the_log() {
        let args = json!({
            "id": 5,
            "password": "hunter2",
            "nested": { "Api_Key": "k", "note": "ok", "pasted": "use xkmcp_pat_AbCdEf here" },
            "items": [{ "session_cookie": "c" }],
            "content": "QUJD".repeat(100),
            "idempotency_key": "abcdefghijklmnop",
            "token_id": 7,
            "token_ids": [7, 8],
            "session_id": "s3cr3t-session",
            "secret_id": "s3cr3t",
            "tokens": ["ghp_abc"],
            "used_tokens": 1200,
            "key_prefix": "xkmcp_pat_Ab",
            "auth": "Bearer abc",
            "header": "BEARER abc",
            "basic": "Basic dXNlcjpwYXNz",
            "pwd": "x", "passphrase": "x", "pin": "1234", "otp": "123456",
            "recovery_code": "abcd-efgh", "csrf": "x", "signature": "x", "dsn": "x",
            "privateKey": "x",
            "database": "postgres://user:pa55@db.example.test/app",
            "jwt": "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2lnbmF0dXJl",
            "xkmcp_pat_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA": 1,
            "keywords": "brake pads",
            "website": "https://example.test/catalog",
            "newpassword": "x", "clientSecret": "x", "DBPassword": "x", "access_token2": "x",
            "password1": "x", "api:key": "x", "passcode": "x", "totp": "x", "sid": "x",
            "tokens_plain": [1],
            "cmd": "curl -H 'Authorization: Bearer sk-abc'",
            "tab": "Bearer\tabc",
            "note": "old token mcp-AbCdEfGhIjKlMnOpQr here",
            "repo": "https://ghp_xxx@github.com/acme/app",
            "hook": "https://hooks.example.test/x?token=abc&v=1",
            "header2": "token=eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2ln,",
            "pem": "-----BEGIN PRIVATE KEY-----\nMII...",
            "basic_plan": "basic plan for small teams",
            "page": "see the mcp-server docs",
        });
        let redacted = redact(&args);
        let r = |key: &str| redacted[key].clone();
        assert_eq!(r("id"), 5);
        assert_eq!(r("token_id"), 7);
        assert_eq!(r("token_ids"), json!([7, 8]));
        assert_eq!(r("used_tokens"), 1200);
        assert_eq!(r("idempotency_key"), "abcdefghijklmnop");
        assert_eq!(r("keywords"), "brake pads");
        assert_eq!(r("website"), "https://example.test/catalog");
        assert_eq!(r("basic_plan"), "basic plan for small teams");
        assert_eq!(r("page"), "see the mcp-server docs");
        assert_eq!(redacted["nested"]["note"], "ok");
        assert_eq!(redacted["content"]["bytes"], 400);
        for key in [
            "password",
            "session_id",
            "secret_id",
            "tokens",
            "key_prefix",
            "auth",
            "header",
            "basic",
            "pwd",
            "passphrase",
            "pin",
            "otp",
            "recovery_code",
            "csrf",
            "signature",
            "dsn",
            "newpassword",
            "clientSecret",
            "DBPassword",
            "access_token2",
            "password1",
            "api:key",
            "passcode",
            "totp",
            "sid",
            "cmd",
            "tab",
            "note",
            "repo",
            "hook",
            "header2",
            "pem",
            "tokens_plain",
            "privateKey",
            "database",
            "jwt",
        ] {
            assert_eq!(r(key), REDACTED, "{key}");
        }
        assert_eq!(redacted["nested"]["Api_Key"], REDACTED);
        assert_eq!(redacted["nested"]["pasted"], REDACTED);
        assert_eq!(redacted["items"][0]["session_cookie"], REDACTED);
        assert_eq!(redacted[REDACTED], 1, "a key that is a token secret");
        assert!(!redacted.to_string().contains("xkmcp_pat_A"));
    }

    #[test]
    fn canonical_digests_ignore_key_order() {
        assert_eq!(
            canonical_sha256(&json!({"a": 1, "b": [1, {"y": 2, "x": 1}]})),
            canonical_sha256(&json!({"b": [1, {"x": 1, "y": 2}], "a": 1}))
        );
        assert_ne!(
            canonical_sha256(&json!({"a": 1})),
            canonical_sha256(&json!({"a": "1"}))
        );
    }
}

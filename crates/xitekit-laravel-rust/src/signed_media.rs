//! Signed media URLs (D134): the one grant allowed in a URL, for media a session-checked
//! endpoint cannot serve. A URL lives at most 15 minutes, names the media in its path and
//! carries `expires` and `signature` in its query; the signature is HMAC-SHA-256 over the host,
//! the raw path and `expires` under a key derived from `APP_KEY`, the actor and the login
//! session's secret, so neither appears in the URL, and another media, an altered or extra
//! parameter, a request without the session cookie, a new login session (the secret
//! [`signed_in`](crate::signed_in) or `revoke_locked_states` renews) and another actor all fail
//! [`SignedMedia::verify`].

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac};
use laravel::http::header::{CACHE_CONTROL, HeaderName, HeaderValue};
use laravel::http::{IntoResponse, Request, Response};
use sha2::Sha256;

use crate::parent::{login_secret, sealing_key_for};

/// Keeps the signing key apart from every other key derived from `APP_KEY`.
const DOMAIN: &[u8] = b"xitekit signed media v1";

/// The longest lifetime of a signed media URL (D134 item 1).
pub const MAX_SIGNED_MEDIA_MINUTES: u32 = 15;

/// Signs and verifies media URLs for one lifetime (D134).
///
/// Issue a URL only in an answer to an actor who may see the media, and mark that answer with
/// [`SignedMedia::answer`] (`no-store`). The media route verifies first, then re-checks the
/// record's scope and the ability as the D130 endpoint does, and answers
/// [`signed_media_answer`] or, for every refusal, `Ok(media_not_found())`. Never log the
/// query of a media request (the access log, traces and error reports included).
///
/// ```no_run
/// use xitekit_laravel_rust::SignedMedia;
///
/// # fn issue(request: &laravel::http::Request) -> laravel::Result<()> {
/// let signer = SignedMedia::minutes(5);
/// let url = signer.url(request, "user:2", "/media/1")?; // "/media/1?expires=…&signature=…"
/// # let _ = url;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, Copy)]
pub struct SignedMedia {
    seconds: i64,
}

impl SignedMedia {
    /// URLs that live `minutes`, clamped to 1 to [`MAX_SIGNED_MEDIA_MINUTES`].
    #[must_use]
    pub fn minutes(minutes: u32) -> Self {
        let minutes = minutes.clamp(1, MAX_SIGNED_MEDIA_MINUTES);
        Self {
            seconds: i64::from(minutes) * 60,
        }
    }

    /// A signed URL for the local media `path` (no query, no fragment, exactly as the browser
    /// will send it: the router's decoding plays no part), bound to this request's host, the
    /// `actor` (a stable key of the signed-in actor) and the login session, refused from now
    /// plus the lifetime on. Issue and media requests must see the same host and port.
    ///
    /// # Errors
    ///
    /// When `path` is not a plain local path, the request has no session, or `APP_KEY` is
    /// missing.
    pub fn url(&self, request: &Request, actor: &str, path: &str) -> laravel::Result<String> {
        if !path.starts_with('/')
            || path.starts_with("//")
            || path.contains(['?', '#', '\\'])
            || !path.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
        {
            return Err(laravel::Error::msg(
                "SignedMedia::url: the media path is not a plain local path",
            ));
        }
        let secret = login_secret(request, true)?
            .ok_or_else(|| laravel::Error::msg("SignedMedia::url: no login session"))?;
        let expires = crate::two_factor::now_seconds() + self.seconds;
        let unsigned = format!("{path}?expires={expires}");
        let signature = signature(&host(request), &unsigned, actor, &secret)?;
        Ok(format!("{unsigned}&signature={signature}"))
    }

    /// Whether this request's target is a live URL this signer issued to `actor` in the
    /// request's login session, unaltered: exactly `expires` then `signature`, nothing else.
    #[must_use]
    pub fn verify(&self, request: &Request, actor: &str) -> bool {
        self.check(request, actor).unwrap_or(false)
    }

    fn check(&self, request: &Request, actor: &str) -> laravel::Result<bool> {
        let Some(query) = request.uri().query() else {
            return Ok(false);
        };
        let mut parts = query.split('&');
        let (Some(expires), Some(sent), None) = (
            parts.next().and_then(|part| part.strip_prefix("expires=")),
            parts
                .next()
                .and_then(|part| part.strip_prefix("signature=")),
            parts.next(),
        ) else {
            return Ok(false);
        };
        let canonical = !expires.is_empty()
            && expires.len() <= 12
            && expires.bytes().all(|byte| byte.is_ascii_digit())
            && !expires.starts_with('0');
        let Some(until) = canonical.then(|| expires.parse::<i64>().ok()).flatten() else {
            return Ok(false);
        };
        let Some(secret) = login_secret(request, false)? else {
            return Ok(false);
        };
        // The signature before the clock, so a live-looking refusal costs the same either way.
        let unsigned = format!("{}?expires={expires}", request.uri().path());
        let expected = signature(&host(request), &unsigned, actor, &secret)?;
        let signed = crate::two_factor::constant_time_eq(expected.as_bytes(), sent.as_bytes());
        let now = crate::two_factor::now_seconds();
        Ok(signed && now < until && until <= now + self.seconds)
    }

    /// An answer that carries signed URLs: exactly `Cache-Control: no-store` (D134 item 4).
    pub fn answer(response: impl IntoResponse) -> Response {
        let mut response = response.into_response();
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        response
    }
}

/// The `200` of a verified signed URL: [`media_answer`](crate::media_answer) plus
/// `Referrer-Policy: no-referrer`, so a file opened from it never sends the URL on (D134
/// item 3).
///
/// # Errors
///
/// As [`media_answer`](crate::media_answer).
pub fn signed_media_answer(bytes: Vec<u8>, mime: &str, name: &str) -> laravel::Result<Response> {
    let mut response = crate::media_answer(bytes, mime, name)?;
    response.headers_mut().insert(
        HeaderName::from_static("referrer-policy"),
        HeaderValue::from_static("no-referrer"),
    );
    Ok(response)
}

/// The host with its port, scheme-less, as the framework reads it (the `Host` header, the
/// URI's authority, or a trusted proxy's forwarded host).
fn host(request: &Request) -> Vec<u8> {
    let origin = request.origin();
    origin
        .split_once("://")
        .map_or(origin.as_str(), |(_, host)| host)
        .as_bytes()
        .to_vec()
}

/// HMAC-SHA-256 of the host and the unsigned target under a key of the actor and login session.
fn signature(host: &[u8], unsigned: &str, actor: &str, secret: &str) -> laravel::Result<String> {
    mac_text(&sealing_key_for(DOMAIN, actor, secret)?, host, unsigned)
}

fn mac_text(key: &[u8; 32], host: &[u8], unsigned: &str) -> laravel::Result<String> {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key)
        .map_err(|_| laravel::Error::msg("SignedMedia: unusable key"))?;
    for part in [host, unsigned.as_bytes()] {
        mac.update(&u32::try_from(part.len()).unwrap_or(u32::MAX).to_be_bytes());
        mac.update(part);
    }
    Ok(URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lifetime_is_clamped_to_fifteen_minutes() {
        assert_eq!(SignedMedia::minutes(60).seconds, 900);
        assert_eq!(SignedMedia::minutes(0).seconds, 60);
        assert_eq!(SignedMedia::minutes(5).seconds, 300);
    }

    #[test]
    fn host_and_target_are_framed_apart() {
        let key = [7; 32];
        let one = mac_text(&key, b"ab", "/c?expires=1").expect("a signature");
        let two = mac_text(&key, b"a", "b/c?expires=1").expect("a signature");
        assert_ne!(one, two);
        assert_eq!(one.len(), 43, "256 bits, unpadded base64url");
    }
}

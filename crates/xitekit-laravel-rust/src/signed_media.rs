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
use laravel::http::header::{CACHE_CONTROL, HeaderName, HeaderValue, LOCATION};
use laravel::http::{IntoResponse, Method, Request, Response, StatusCode};
use sha2::Sha256;

use crate::parent::{login_secret, sealing_key_for};

/// Keeps the signing key apart from every other key derived from `APP_KEY`.
const DOMAIN: &[u8] = b"xitekit signed media v1";

/// The longest lifetime of a signed media URL (D134 item 1).
pub const MAX_SIGNED_MEDIA_MINUTES: u32 = 15;

/// The longest lifetime of the temporary storage URL a signed media redirect points at (D143
/// item 3).
pub const MAX_MEDIA_REDIRECT_SECONDS: u32 = 60;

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

    /// A signer that skips the clamp: only for
    /// [`testing::unclamped_signed_media`](crate::testing::unclamped_signed_media).
    #[cfg(feature = "testing")]
    pub(crate) fn unclamped(minutes: u32) -> Self {
        Self {
            seconds: i64::from(minutes.max(1)) * 60,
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
        self.verified(request, actor).is_some()
    }

    /// This request's signed URL when it [verifies](Self::verify): the proof
    /// [`MediaRedirect::answer`] needs, which knows when the URL expires (D143 item 3).
    #[must_use]
    pub fn verified(&self, request: &Request, actor: &str) -> Option<VerifiedMedia> {
        self.check(request, actor).ok().flatten()
    }

    fn check(&self, request: &Request, actor: &str) -> laravel::Result<Option<VerifiedMedia>> {
        let Some(query) = request.uri().query() else {
            return Ok(None);
        };
        let mut parts = query.split('&');
        let (Some(expires), Some(sent), None) = (
            parts.next().and_then(|part| part.strip_prefix("expires=")),
            parts
                .next()
                .and_then(|part| part.strip_prefix("signature=")),
            parts.next(),
        ) else {
            return Ok(None);
        };
        let canonical = !expires.is_empty()
            && expires.len() <= 12
            && expires.bytes().all(|byte| byte.is_ascii_digit())
            && !expires.starts_with('0');
        let Some(until) = canonical.then(|| expires.parse::<i64>().ok()).flatten() else {
            return Ok(None);
        };
        let Some(secret) = login_secret(request, false)? else {
            return Ok(None);
        };
        // The signature before the clock, so a live-looking refusal costs the same either way.
        let unsigned = format!("{}?expires={expires}", request.uri().path());
        let expected = signature(&host(request), &unsigned, actor, &secret)?;
        let signed = crate::two_factor::constant_time_eq(expected.as_bytes(), sent.as_bytes());
        let now = crate::two_factor::now_seconds();
        let live = signed && now < until && until <= now + self.seconds;
        Ok(live.then_some(VerifiedMedia { until }))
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

/// A signed media URL that [verified](SignedMedia::verified) for this request: only
/// `SignedMedia` makes one. It carries the URL's expiry, which bounds a redirect's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifiedMedia {
    until: i64,
}

/// The response overrides a temporary storage URL must carry in its signed query (D143 item
/// 3), so the storage answers with them and nobody can strip them: the stored type,
/// `Cache-Control: no-store`, and for anything but the raster images of
/// [`INLINE_MEDIA_TYPES`](crate::INLINE_MEDIA_TYPES) `Content-Disposition: attachment` with the
/// name as [`content_disposition`](crate::content_disposition) writes it. On S3 these are the
/// `response-content-type`, `response-cache-control` and `response-content-disposition`
/// parameters of a presigned `GET`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TemporaryOverrides {
    /// `Content-Disposition`; `None` for a raster image, served inline.
    pub content_disposition: Option<String>,
    /// `Content-Type`: the stored type.
    pub content_type: String,
    /// `Cache-Control`: always `no-store`.
    pub cache_control: &'static str,
}

/// D143 redirect mode: after a signed URL [verifies](SignedMedia::verified) and the scope
/// and ability are re-checked as for a streamed answer, a `GET` answers `302` to a temporary
/// URL of the storage that the media library issues for that very file, instead of streaming
/// it. Streaming through the library ([`signed_media_answer`]) stays the default and suits a
/// private file best.
///
/// The temporary URL lives at most [`MAX_MEDIA_REDIRECT_SECONDS`] and never as long as what
/// is left of the signed URL (both clamped here); it is issued per request, never cached or
/// reused. Keep the storage on another site than the app (another registrable domain), with
/// private objects, no app cookies, no CORS reads and no cache unless it keys on the full URL
/// after verifying the signature; list its origin in the CSP's `img-src` and `media-src` only.
/// That the storage is on another registrable domain is the application's to ensure: the
/// check here only refuses the app's own host. Redirect mode still needs the stream path:
/// the signed URL's last second streams.
/// Never log the `Location` of these answers (drop it from access logs as the query of a
/// signed URL), and never put a storage URL in a payload: payloads carry the signed URL only
/// (D143 item 1). Every refusal stays `Ok(media_not_found())`, never a redirect.
///
/// ```no_run
/// use xitekit_laravel_rust::{MediaRedirect, SignedMedia};
///
/// # async fn show(request: &laravel::http::Request) -> laravel::Result<laravel::http::Response> {
/// let Some(signed) = SignedMedia::minutes(5).verified(request, "user:2") else {
///     return Ok(xitekit_laravel_rust::media_not_found());
/// };
/// // ... the record's scope and the ability re-checked; the media row read ...
/// let redirect = MediaRedirect::seconds(60)
///     .answer(request, &signed, "image/svg+xml", "logo.svg", async |expires, overrides| {
///         // The storage's presigned GET of this media's path until `expires` (Unix seconds),
///         // signing `overrides`.
///         # let _ = (expires, overrides);
///         Ok(String::from("https://files.example-storage.net/media/3/logo.svg?..."))
///     })
///     .await;
/// match redirect {
///     Ok(Some(answer)) => Ok(answer),
///     Ok(None) => xitekit_laravel_rust::signed_media_answer(Vec::new(), "image/svg+xml", "logo.svg"),
///     // After the access decision every failure is the same refusal (D130, D143 item 6).
///     Err(_) => Ok(xitekit_laravel_rust::media_not_found()),
/// }
/// # }
/// ```
#[derive(Debug, Clone, Copy)]
pub struct MediaRedirect {
    seconds: u32,
}

impl MediaRedirect {
    /// Temporary URLs that live `seconds`, clamped to 1 to [`MAX_MEDIA_REDIRECT_SECONDS`].
    #[must_use]
    pub fn seconds(seconds: u32) -> Self {
        Self {
            seconds: seconds.clamp(1, MAX_MEDIA_REDIRECT_SECONDS),
        }
    }

    /// The `302` for `request` (a signed media request that verified as `signed`, its record
    /// and ability re-checked) to the temporary URL `issue` returns for the stored file of type
    /// `mime` and base name `name`. `issue` gets the expiry (Unix seconds) and the
    /// [`TemporaryOverrides`] to sign. The expiry is the shorter of this lifetime from now and
    /// a second before the signed URL's own, so the temporary URL never outlives it nor
    /// repeats its `expires`. The answer has no body, `Cache-Control: no-store`,
    /// `Referrer-Policy: no-referrer` and no `Access-Control-Allow-Origin`.
    ///
    /// A `HEAD` gets the same `302` (D164: the same status and headers as the `GET`). `None`
    /// (stream the file instead) for any other method and when the signed URL has a second or
    /// less left.
    ///
    /// # Errors
    ///
    /// When `issue` fails (its error is replaced by a fixed message, as a storage error may
    /// name the object), a `mime` that is not a lowercase `type/subtype`, and a temporary URL
    /// that is not an absolute `https` URL without userinfo or fragment on another host than
    /// the request's, or that repeats a value of the request's query (the signed URL's grant),
    /// raw or percent-decoded. The error never names the URL. Answer every error with
    /// `Ok(media_not_found())`, as any failure after the access decision.
    pub async fn answer(
        &self,
        request: &Request,
        signed: &VerifiedMedia,
        mime: &str,
        name: &str,
        issue: impl AsyncFnOnce(i64, TemporaryOverrides) -> laravel::Result<String>,
    ) -> laravel::Result<Option<Response>> {
        let now = crate::two_factor::now_seconds();
        let expires = (now + i64::from(self.seconds)).min(signed.until - 1);
        let read = request.method() == Method::GET || request.method() == Method::HEAD;
        if !read || expires <= now {
            return Ok(None);
        }
        if !xitekit_core::is_upload_mime(mime) {
            return Err(laravel::Error::msg(
                "MediaRedirect: the stored type is not a lowercase type/subtype",
            ));
        }
        let overrides = TemporaryOverrides {
            content_disposition: (!crate::INLINE_MEDIA_TYPES.contains(&mime))
                .then(|| crate::content_disposition(name)),
            content_type: mime.to_owned(),
            cache_control: "no-store",
        };
        let url = issue(expires, overrides).await.map_err(|_| {
            laravel::Error::msg("MediaRedirect: the storage issued no temporary URL")
        })?;
        if let Some(problem) = location_problem(&url, &host(request), request.uri().query()) {
            return Err(laravel::Error::msg(format!(
                "MediaRedirect: the temporary URL {problem}"
            )));
        }
        let location = HeaderValue::from_str(&url)
            .map_err(|_| laravel::Error::msg("MediaRedirect: the temporary URL is no header"))?;
        let mut response = StatusCode::FOUND.into_response();
        let headers = response.headers_mut();
        headers.insert(LOCATION, location);
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        headers.insert(
            HeaderName::from_static("referrer-policy"),
            HeaderValue::from_static("no-referrer"),
        );
        Ok(Some(response))
    }
}

/// Why `url` is no temporary URL to redirect to from `host` (scheme-less, with its port) for a
/// request with `query`.
fn location_problem(url: &str, host: &[u8], query: Option<&str>) -> Option<&'static str> {
    let Some(rest) = url.strip_prefix("https://") else {
        return Some("is not an absolute https URL");
    };
    if !url.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) || url.contains(['#', '\\']) {
        return Some("has a fragment or a character outside printable ASCII");
    }
    let authority = rest.split(['/', '?']).next().unwrap_or_default();
    let target = hostname(authority.as_bytes());
    if target.is_empty() || authority.contains('@') {
        return Some("has no host or carries userinfo");
    }
    if target == hostname(host) {
        return Some("is on the app's own host");
    }
    let decoded = percent_decoded(url);
    let repeats = query
        .into_iter()
        .flat_map(|query| query.split('&'))
        .filter_map(|pair| pair.split_once('=').map(|(_, value)| value))
        .filter(|value| !value.is_empty())
        .any(|value| url.contains(value) || decoded.contains(&percent_decoded(value)));
    repeats.then_some("repeats a value of the request's query")
}

/// The host of an authority without its port and one trailing dot, lowercased (an IPv6
/// literal keeps its brackets).
fn hostname(authority: &[u8]) -> Vec<u8> {
    let host = match authority.iter().position(|&byte| byte == b']') {
        Some(end) if authority.first() == Some(&b'[') => &authority[..=end],
        _ => authority
            .iter()
            .position(|&byte| byte == b':')
            .map_or(authority, |colon| &authority[..colon]),
    };
    let host = host.strip_suffix(b".").unwrap_or(host);
    host.to_ascii_lowercase()
}

/// `text` with every `%XX` escape decoded, the bytes read as UTF-8 (lossy).
fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escape = (bytes[index] == b'%')
            .then(|| text.get(index + 1..index + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        if let Some(byte) = escape {
            out.push(byte);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The `200` of a verified signed URL: [`media_answer`](crate::media_answer) plus
/// `Referrer-Policy: no-referrer`, so a file opened from it never sends the URL on (D134
/// item 3).
///
/// # Errors
///
/// As [`media_answer`](crate::media_answer).
pub fn signed_media_answer(bytes: Vec<u8>, mime: &str, name: &str) -> laravel::Result<Response> {
    signed_media_range_answer(bytes, mime, name, None)
}

/// The answer of a verified signed URL to a request with `range`, the request's `Range`
/// header: [`media_range_answer`](crate::media_range_answer) plus `Referrer-Policy:
/// no-referrer` (D217). Call it only after [`SignedMedia::verified`] accepted the URL, so a
/// range never reaches the file before the signature, the session and the actor are checked,
/// and pass `range` only for a `GET` without `If-Range` (the function cannot see the method).
///
/// # Errors
///
/// As [`media_answer`](crate::media_answer).
pub fn signed_media_range_answer(
    bytes: Vec<u8>,
    mime: &str,
    name: &str,
    range: Option<&str>,
) -> laravel::Result<Response> {
    let mut response = crate::media_range_answer(bytes, mime, name, range)?;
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
        assert_eq!(SignedMedia::minutes(20).seconds, 900);
        assert_eq!(SignedMedia::minutes(0).seconds, 60);
        assert_eq!(SignedMedia::minutes(5).seconds, 300);
    }

    #[test]
    fn an_app_on_a_port_is_its_own_host() {
        assert_eq!(
            location_problem("https://app.test/m/1", b"app.test:8443", None),
            Some("is on the app's own host")
        );
        assert_eq!(hostname(b"[::1]:443"), b"[::1]".to_vec());
    }

    #[test]
    fn a_signed_range_keeps_the_referrer_policy() {
        let bytes = b"0123456789".to_vec();
        let part =
            signed_media_range_answer(bytes.clone(), "text/plain", "a.txt", Some("bytes=2-4"))
                .unwrap();
        assert_eq!(part.status(), 206);
        assert_eq!(part.headers()["content-range"], "bytes 2-4/10");
        assert_eq!(part.headers()["referrer-policy"], "no-referrer");
        let whole =
            signed_media_range_answer(bytes, "text/plain", "a.txt", Some("bytes=20-29")).unwrap();
        assert_eq!(whole.status(), 200);
        assert!(whole.headers().get("content-range").is_none());
        let tail = signed_media_range_answer(
            b"0123456789".to_vec(),
            "text/plain",
            "a.txt",
            Some("bytes=7-200"),
        )
        .unwrap();
        assert_eq!(tail.headers()["content-range"], "bytes 7-9/10");
        assert_eq!(tail.headers()["referrer-policy"], "no-referrer");
        assert_eq!(whole.headers()["referrer-policy"], "no-referrer");
    }

    #[test]
    fn a_redirect_lives_at_most_a_minute() {
        assert_eq!(MediaRedirect::seconds(600).seconds, 60);
        assert_eq!(MediaRedirect::seconds(0).seconds, 1);
    }

    #[test]
    fn a_temporary_url_must_be_foreign_https_without_the_grant() {
        let host = b"app.test";
        let query = Some("expires=1765000300&signature=abcDEF123");
        let fine = "https://storage.test/m/1/a.png?expires=1765000060&sig=zz";
        assert_eq!(location_problem(fine, host, query), None);
        for (url, problem) in [
            ("http://storage.test/m/1", "is not an absolute https URL"),
            ("/m/1", "is not an absolute https URL"),
            (
                "https://u:p@storage.test/m/1",
                "has no host or carries userinfo",
            ),
            (
                "https://storage.test/m/1#x",
                "has a fragment or a character outside printable ASCII",
            ),
            ("https://APP.test/m/1", "is on the app's own host"),
            ("https://app.test:443/m/1", "is on the app's own host"),
            ("https://app.test./m/1", "is on the app's own host"),
            ("https://:443/m/1", "has no host or carries userinfo"),
            (
                "https://storage.test/m/1?g=%61bcDEF123",
                "repeats a value of the request's query",
            ),
            (
                "https://storage.test/m/1?g=abcDEF123",
                "repeats a value of the request's query",
            ),
            (
                "https://storage.test/m/1?e=1765000300",
                "repeats a value of the request's query",
            ),
        ] {
            assert_eq!(location_problem(url, host, query), Some(problem), "{url}");
        }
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

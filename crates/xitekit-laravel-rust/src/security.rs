//! Secure defaults on the response side (XIT-154, D74): [`SecurityHeaders`], [`signed_in`],
//! [`signed_out`] and [`untrusted_file`]. [`crate::render`] encrypts every xitekit page in
//! the browser history.

use laravel::http::header::{HeaderName, HeaderValue};
use laravel::http::{Middleware, Next, Request, Response};
use laravel::inertia::HttpResponse;
use xitekit_core::LocalHref;

/// The default Content Security Policy; `{nonce}` is replaced by the request's nonce.
///
/// Scripts run only with the nonce (`'strict-dynamic'` lets them load their own chunks), so an
/// injected `<script>` or inline handler does not run. Styles allow `'unsafe-inline'`: Inertia's
/// progress bar and the component library inject `<style>` elements without a nonce, and a style
/// cannot run code. Images may come from any HTTPS origin (media on object storage or a CDN,
/// avatars); an image cannot run code either. No plugins, no `<base>`, no framing, forms post
/// only to this origin. Add sources with [`SecurityHeaders::allow`].
pub const DEFAULT_CSP: &str = "default-src 'self'; \
script-src 'self' 'nonce-{nonce}' 'strict-dynamic'; \
style-src 'self' 'unsafe-inline'; \
img-src 'self' data: blob: https:; \
font-src 'self' data:; \
connect-src 'self'; \
object-src 'none'; \
base-uri 'none'; \
form-action 'self'; \
frame-ancestors 'none'";

/// The default `Strict-Transport-Security`: two years, subdomains included, no preload.
/// `includeSubDomains` makes browsers use HTTPS for every subdomain of the app's host too; use
/// [`SecurityHeaders::hsts`] with `max-age=63072000` alone when a sibling subdomain still
/// serves plain HTTP.
pub const DEFAULT_HSTS: &str = "max-age=63072000; includeSubDomains";

/// The default `Permissions-Policy`: no camera, microphone, location, payment or USB.
pub const DEFAULT_PERMISSIONS_POLICY: &str =
    "camera=(), microphone=(), geolocation=(), payment=(), usb=()";

/// Length of the per-request CSP nonce: 32 letters and digits from the operating system's
/// random source, about 190 bits.
const NONCE_LENGTH: usize = 32;

/// Security headers on every response, secure by default (XIT-154).
///
/// Per request it draws a nonce, hands it to the views with `laravel::view::use_csp_nonce`
/// (so `vite(..)` tags and `{{ csp_nonce() }}` carry it) and sends:
///
/// | Header | Value |
/// | --- | --- |
/// | `Content-Security-Policy` | [`DEFAULT_CSP`] with the nonce |
/// | `Cache-Control` | `no-store, private`: pages with page props, tokens and masked data are never kept by the browser cache or a proxy |
/// | `X-Frame-Options` | `DENY` (with `frame-ancestors 'none'` in the CSP) |
/// | `X-Content-Type-Options` | `nosniff` |
/// | `Referrer-Policy` | `same-origin`: no address of the app, with its query, leaves for another origin (D74) |
/// | `Cross-Origin-Opener-Policy` | `same-origin` |
/// | `Permissions-Policy` | [`DEFAULT_PERMISSIONS_POLICY`] |
/// | `Strict-Transport-Security` | [`DEFAULT_HSTS`]; browsers ignore it over plain HTTP |
///
/// A header the handler already set is kept, so one response can loosen a rule (a file
/// download with its own `Cache-Control`, a page meant to be framed). Each rule can be changed
/// or switched off for the whole application with the builder methods. Two rules hold whatever
/// the handler set (D73, D74): the answer to a call that carries `X-Xitekit-Parent` (a child
/// form's call) is `no-store`, and an answer cached with `max-age` that is not `public` (a lazy
/// stat, D56) also gets `Vary: Cookie`, so a shared browser cache never serves one actor's
/// figures to the next.
///
/// Add it as a **global** middleware, so answers that never reach a route group (a `400` from
/// `RequireXitekitHeader`, a `404`) carry the headers too. The root view prints
/// `{{ vite(..) }}` (which carries the nonce), gives `{{ csp_nonce() }}` to any inline script
/// of its own, and has `<meta property="csp-nonce" nonce="{{ csp_nonce() }}">` in its head:
/// Vite's preload helper takes the nonce for the chunks it loads later from that tag.
///
/// ```no_run
/// # use laravel::prelude::*;
/// use xitekit_laravel_rust::SecurityHeaders;
///
/// Application::configure().with_middleware(|middleware, _| {
///     middleware.append(SecurityHeaders::new());
/// });
/// ```
///
/// With the Vite dev server (`npm run dev`), in development only, allow its WebSocket:
/// `SecurityHeaders::new().allow("connect-src", "ws://localhost:5173")`. Its scripts carry the
/// nonce already.
///
/// Every value is checked when it is set: an invalid header value panics at start-up, not on
/// a request.
#[derive(Debug, Clone)]
pub struct SecurityHeaders {
    csp: Option<String>,
    hsts: Option<String>,
    cache_control: Option<String>,
    frame_options: Option<String>,
    referrer_policy: Option<String>,
    permissions_policy: Option<String>,
}

impl Default for SecurityHeaders {
    fn default() -> Self {
        Self::new()
    }
}

impl SecurityHeaders {
    /// Every header with its default value.
    #[must_use]
    pub fn new() -> Self {
        Self {
            csp: Some(DEFAULT_CSP.into()),
            hsts: Some(DEFAULT_HSTS.into()),
            cache_control: Some("no-store, private".into()),
            frame_options: Some("DENY".into()),
            referrer_policy: Some("same-origin".into()),
            permissions_policy: Some(DEFAULT_PERMISSIONS_POLICY.into()),
        }
    }

    /// Another Content Security Policy; every `{nonce}` in it is replaced by the request's
    /// nonce.
    #[must_use]
    #[track_caller]
    pub fn csp(mut self, policy: impl Into<String>) -> Self {
        self.csp = Some(checked(policy.into()));
        self
    }

    /// No `Content-Security-Policy` (the views get no nonce either). Not recommended.
    #[must_use]
    pub fn without_csp(mut self) -> Self {
        self.csp = None;
        self
    }

    /// Another `Strict-Transport-Security` value.
    #[must_use]
    #[track_caller]
    pub fn hsts(mut self, value: impl Into<String>) -> Self {
        self.hsts = Some(checked(value.into()));
        self
    }

    /// No `Strict-Transport-Security`, for a deployment that also serves plain HTTP on purpose.
    #[must_use]
    pub fn without_hsts(mut self) -> Self {
        self.hsts = None;
        self
    }

    /// Another `Cache-Control` for responses that set none.
    #[must_use]
    #[track_caller]
    pub fn cache_control(mut self, value: impl Into<String>) -> Self {
        self.cache_control = Some(checked(value.into()));
        self
    }

    /// Another `X-Frame-Options` (`SAMEORIGIN`); change `frame-ancestors` in the CSP too.
    #[must_use]
    #[track_caller]
    pub fn frame_options(mut self, value: impl Into<String>) -> Self {
        self.frame_options = Some(checked(value.into()));
        self
    }

    /// Another `Referrer-Policy`: `no-referrer`, `same-origin`, `strict-origin` or
    /// `strict-origin-when-cross-origin` (D74: never weaker).
    ///
    /// # Panics
    ///
    /// On any other value, at start-up.
    #[must_use]
    #[track_caller]
    pub fn referrer_policy(mut self, value: impl Into<String>) -> Self {
        let value = value.into();
        assert!(
            matches!(
                value.as_str(),
                "no-referrer" | "same-origin" | "strict-origin" | "strict-origin-when-cross-origin"
            ),
            "SecurityHeaders: Referrer-Policy `{value}` is weaker than strict-origin-when-cross-origin"
        );
        self.referrer_policy = Some(value);
        self
    }

    /// Another `Permissions-Policy`.
    #[must_use]
    #[track_caller]
    pub fn permissions_policy(mut self, value: impl Into<String>) -> Self {
        self.permissions_policy = Some(checked(value.into()));
        self
    }

    /// Add `source` to the CSP directive `directive` (`img-src`, `connect-src`, ...), adding
    /// the directive when the policy has none.
    ///
    /// # Panics
    ///
    /// When there is no CSP ([`without_csp`](Self::without_csp)) or the result is not a valid
    /// header value.
    #[must_use]
    #[track_caller]
    pub fn allow(mut self, directive: &str, source: &str) -> Self {
        let policy = self.csp.take().expect("SecurityHeaders::allow needs a CSP");
        let mut found = false;
        let mut parts: Vec<String> = policy
            .split(';')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(|part| {
                if part.split_whitespace().next() == Some(directive) {
                    found = true;
                    format!("{part} {source}")
                } else {
                    part.to_owned()
                }
            })
            .collect();
        if !found {
            parts.push(format!("{directive} {source}"));
        }
        self.csp = Some(checked(parts.join("; ")));
        self
    }

    fn headers(&self, nonce: Option<&str>) -> Vec<(&'static str, String)> {
        let csp = self
            .csp
            .as_ref()
            .zip(nonce)
            .map(|(policy, nonce)| policy.replace("{nonce}", nonce));
        [
            ("content-security-policy", csp),
            ("cache-control", self.cache_control.clone()),
            ("x-frame-options", self.frame_options.clone()),
            ("x-content-type-options", Some("nosniff".into())),
            ("referrer-policy", self.referrer_policy.clone()),
            ("cross-origin-opener-policy", Some("same-origin".into())),
            ("permissions-policy", self.permissions_policy.clone()),
            ("strict-transport-security", self.hsts.clone()),
        ]
        .into_iter()
        .filter_map(|(name, value)| value.map(|value| (name, value)))
        .collect()
    }
}

/// `value`, after checking it is a valid header value (`{nonce}` stands for letters and digits).
#[track_caller]
fn checked(value: String) -> String {
    assert!(
        HeaderValue::from_str(&value.replace("{nonce}", "n")).is_ok(),
        "SecurityHeaders: `{value}` is not a valid header value"
    );
    value
}

impl Middleware for SecurityHeaders {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let nonce = self
            .csp
            .as_ref()
            .map(|_| laravel::str::random(NONCE_LENGTH));
        if let Some(nonce) = &nonce {
            laravel::view::use_csp_nonce(nonce);
        }
        let child_call = request.headers().contains_key(crate::PARENT_HEADER);
        let mut response = next.run(request).await;
        let headers = response.headers_mut();
        for (name, value) in self.headers(nonce.as_deref()) {
            let name = HeaderName::from_static(name);
            if headers.contains_key(&name) {
                continue;
            }
            let value = HeaderValue::from_str(&value).map_err(|_| {
                laravel::Error::msg(format!(
                    "SecurityHeaders: `{name}` is not a valid header value"
                ))
            })?;
            headers.insert(name, value);
        }
        if child_call {
            headers.insert(
                laravel::http::header::CACHE_CONTROL,
                HeaderValue::from_static("no-store, private"),
            );
        }
        // A browser cache may keep any answer with `max-age` that is not `no-store` or
        // `public`; tie it to the session cookie.
        let directives: Vec<String> = headers
            .get_all(laravel::http::header::CACHE_CONTROL)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(','))
            .map(|directive| directive.trim().to_ascii_lowercase())
            .collect();
        let has = |name: &str| {
            directives
                .iter()
                .any(|directive| directive.split('=').next() == Some(name))
        };
        let cached_privately = has("max-age") && !has("no-store") && !has("public");
        let varies_on_cookie = headers
            .get_all(laravel::http::header::VARY)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(','))
            .any(|name| {
                let name = name.trim();
                name == "*" || name.eq_ignore_ascii_case("cookie")
            });
        if cached_privately && !varies_on_cookie {
            headers.append(
                laravel::http::header::VARY,
                HeaderValue::from_static("Cookie"),
            );
        }
        Ok(response)
    }
}

/// The answer after signing out (D74): a full page load of `to`, a same-origin
/// [`LocalHref`] such as `/login`, that clears the browser history (Inertia `clearHistory`, so
/// the encrypted pages of the old session cannot be restored with back) and sends
/// `Clear-Site-Data: "cache"`, so the browser drops what it cached for the old actor. An
/// Inertia visit gets `409` with `X-Inertia-Location`, a plain request a redirect.
///
/// Call it after `auth.logout()`, which ends the session:
///
/// ```no_run
/// use laravel::auth::Auth;
/// # #[derive(Clone)] struct User;
/// # impl laravel::auth::Authenticatable for User {
/// #     type Id = i64;
/// #     fn auth_id(&self) -> i64 { 0 }
/// #     fn auth_password(&self) -> Option<&laravel::hash::PasswordHash> { None }
/// #     fn remember_token(&self) -> Option<&str> { None }
/// # }
/// pub async fn logout(auth: Auth<User>) -> laravel::Result<laravel::inertia::HttpResponse> {
///     auth.logout().await?;
///     xitekit_laravel_rust::signed_out("/login")
/// }
/// ```
///
/// # Errors
///
/// Fails with a `500` on a route without Inertia's middleware, and when `to` is not a
/// same-origin `localHref` (never an open redirect).
#[track_caller]
pub fn signed_out(to: impl Into<LocalHref>) -> laravel::Result<HttpResponse> {
    let mut response = full_load(to.into(), "signed_out")?;
    response.headers_mut().insert(
        HeaderName::from_static("clear-site-data"),
        HeaderValue::from_static("\"cache\""),
    );
    Ok(response)
}

/// The answer after signing in, or after an impersonation start or stop (D74): it ends the
/// tokens and handles of the previous login session
/// ([`revoke_locked_states`](crate::revoke_locked_states)), clears the browser history, so the
/// first page after the actor change starts a fresh history, and sends the browser to `to`
/// with a full page load, like [`signed_out`].
///
/// Call it right after `auth.login(..)`:
///
/// ```no_run
/// use laravel::prelude::*;
///
/// async fn store(request: Request) -> laravel::Result<laravel::inertia::HttpResponse> {
///     // check the credentials, then auth.login(&user) ...
///     xitekit_laravel_rust::signed_in(&request, "/admin")
/// }
/// ```
///
/// # Errors
///
/// As [`signed_out`], and a server error on a route without the session.
#[track_caller]
pub fn signed_in(request: &Request, to: impl Into<LocalHref>) -> laravel::Result<HttpResponse> {
    crate::revoke_locked_states(request)?;
    full_load(to.into(), "signed_in")
}

#[track_caller]
fn full_load(to: LocalHref, what: &str) -> laravel::Result<HttpResponse> {
    xitekit_core::check_local_href(&to).map_err(|error| {
        laravel::Error::msg(format!("{what}: the target is not a localHref: {error}"))
    })?;
    laravel::inertia::clear_history()?;
    laravel::inertia::location(to.as_str())
}

/// The `Content-Security-Policy` of a served upload (D74): the browser runs nothing in it,
/// even when it is HTML or SVG opened directly.
pub const UNTRUSTED_FILE_CSP: &str = "sandbox; default-src 'none'";

/// Mark the headers of a response that serves a file a user uploaded as untrusted (D74):
/// `X-Content-Type-Options: nosniff` and [`UNTRUSTED_FILE_CSP`], replacing the page policy.
/// Serve uploads from an endpoint that checks session and scope, show only raster images
/// inline, and send SVG and everything else as an attachment.
///
/// ```
/// let mut headers = laravel::http::header::HeaderMap::new();
/// xitekit_laravel_rust::untrusted_file(&mut headers);
/// assert_eq!(headers["content-security-policy"], "sandbox; default-src 'none'");
/// assert_eq!(headers["x-content-type-options"], "nosniff");
/// ```
pub fn untrusted_file(headers: &mut laravel::http::header::HeaderMap) {
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static(UNTRUSTED_FILE_CSP),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header<'a>(headers: &'a [(&'static str, String)], name: &str) -> Option<&'a str> {
        headers
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_str())
    }

    #[test]
    #[should_panic(expected = "weaker")]
    fn a_weak_referrer_policy_is_refused() {
        let _ = SecurityHeaders::new().referrer_policy("unsafe-url");
    }

    #[test]
    fn the_nonce_goes_into_the_policy() {
        let headers = SecurityHeaders::new().headers(Some("abc123"));
        let csp = header(&headers, "content-security-policy").unwrap();
        assert!(
            csp.contains("script-src 'self' 'nonce-abc123' 'strict-dynamic'"),
            "{csp}"
        );
        assert!(!csp.contains("{nonce}"), "{csp}");
        assert_eq!(header(&headers, "x-frame-options"), Some("DENY"));
    }

    #[test]
    fn without_csp_or_hsts_the_headers_are_left_out() {
        let headers = SecurityHeaders::new()
            .without_csp()
            .without_hsts()
            .headers(None);
        assert_eq!(header(&headers, "content-security-policy"), None);
        assert_eq!(header(&headers, "strict-transport-security"), None);
        assert_eq!(header(&headers, "cache-control"), Some("no-store, private"));
    }

    #[test]
    fn allow_adds_a_source_or_a_directive() {
        let headers = SecurityHeaders::new()
            .allow("connect-src", "ws://localhost:5173")
            .allow("media-src", "https://media.example.test")
            .headers(Some("n"));
        let csp = header(&headers, "content-security-policy").unwrap();
        assert!(
            csp.contains("connect-src 'self' ws://localhost:5173;"),
            "{csp}"
        );
        assert!(
            csp.ends_with("; media-src https://media.example.test"),
            "{csp}"
        );
        let custom = SecurityHeaders::new()
            .csp("default-src 'none'; script-src 'nonce-{nonce}'")
            .headers(Some("x9"));
        assert_eq!(
            header(&custom, "content-security-policy"),
            Some("default-src 'none'; script-src 'nonce-x9'")
        );
    }

    #[test]
    #[should_panic(expected = "is not a valid header value")]
    fn an_invalid_value_panics_when_set() {
        let _ = SecurityHeaders::new().permissions_policy("camera=()\nx-injected: 1");
    }

    #[test]
    fn signed_out_refuses_other_origins() {
        for target in [
            "//evil.example.test",
            "https://evil.example.test",
            "/\\evil.example.test",
            "javascript:alert(1)",
            "/a/../b",
        ] {
            let error = signed_out(target).unwrap_err();
            assert!(
                error.to_string().contains("not a localHref"),
                "{target}: {error}"
            );
        }
    }
}

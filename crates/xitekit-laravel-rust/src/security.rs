//! Secure defaults on the response side (XIT-154): [`SecurityHeaders`] and [`signed_out`].
//! [`crate::render`] encrypts every xitekit page in the browser history.

use laravel::http::header::{HeaderName, HeaderValue};
use laravel::http::{Middleware, Next, Redirect, Request, Response, StatusCode};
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
/// | `Referrer-Policy` | `strict-origin-when-cross-origin` |
/// | `Cross-Origin-Opener-Policy` | `same-origin` |
/// | `Permissions-Policy` | [`DEFAULT_PERMISSIONS_POLICY`] |
/// | `Strict-Transport-Security` | [`DEFAULT_HSTS`]; browsers ignore it over plain HTTP |
///
/// A header the handler already set is kept, so one response can loosen a rule (a file
/// download with its own `Cache-Control`, a page meant to be framed). Each rule can be changed
/// or switched off for the whole application with the builder methods.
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
            referrer_policy: Some("strict-origin-when-cross-origin".into()),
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

    /// Another `Referrer-Policy` (`same-origin`, `no-referrer`).
    #[must_use]
    #[track_caller]
    pub fn referrer_policy(mut self, value: impl Into<String>) -> Self {
        self.referrer_policy = Some(checked(value.into()));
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
        Ok(response)
    }
}

/// The answer after signing out: clears the browser history (Inertia `clearHistory`, so the
/// encrypted pages of the old session cannot be restored with back) and redirects with `303`
/// to `to`, a same-origin [`LocalHref`] such as `/login`.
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
/// pub async fn logout(auth: Auth<User>) -> laravel::Result<laravel::http::Redirect> {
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
pub fn signed_out(to: impl Into<LocalHref>) -> laravel::Result<Redirect> {
    let to = to.into();
    xitekit_core::check_local_href(&to).map_err(|error| {
        laravel::Error::msg(format!(
            "signed_out: the target is not a localHref: {error}"
        ))
    })?;
    laravel::inertia::clear_history()?;
    Ok(Redirect::to(to.as_str()).status(StatusCode::SEE_OTHER))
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
        let _ = SecurityHeaders::new().referrer_policy("no-referrer\nx-injected: 1");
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

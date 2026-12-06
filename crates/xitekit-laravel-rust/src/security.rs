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
/// cannot run code. No plugins, no `<base>`, no framing, forms post only to this origin.
pub const DEFAULT_CSP: &str = "default-src 'self'; \
script-src 'self' 'nonce-{nonce}' 'strict-dynamic'; \
style-src 'self' 'unsafe-inline'; \
img-src 'self' data: blob:; \
font-src 'self' data:; \
connect-src 'self'; \
object-src 'none'; \
base-uri 'none'; \
form-action 'self'; \
frame-ancestors 'none'";

/// The default `Strict-Transport-Security`: two years, subdomains included, no preload.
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
/// Add it to the `web` group; the root view must print `{{ vite(..) }}` (which carries the
/// nonce) and give `{{ csp_nonce() }}` to any inline script of its own:
///
/// ```no_run
/// # use laravel::prelude::*;
/// use xitekit_laravel_rust::SecurityHeaders;
///
/// Application::configure().with_middleware(|middleware, _| {
///     middleware.web(|web| {
///         web.append(SecurityHeaders::new());
///     });
/// });
/// ```
///
/// With the Vite dev server (`npm run dev`), allow its origin for scripts and its WebSocket:
/// `SecurityHeaders::new().csp("default-src 'self'; script-src 'nonce-{nonce}' 'strict-dynamic'; \
/// connect-src 'self' ws://localhost:5173; ...")` in development only.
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
    pub fn csp(mut self, policy: impl Into<String>) -> Self {
        self.csp = Some(policy.into());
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
    pub fn hsts(mut self, value: impl Into<String>) -> Self {
        self.hsts = Some(value.into());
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
    pub fn cache_control(mut self, value: impl Into<String>) -> Self {
        self.cache_control = Some(value.into());
        self
    }

    /// Another `X-Frame-Options` (`SAMEORIGIN`); change `frame-ancestors` in the CSP too.
    #[must_use]
    pub fn frame_options(mut self, value: impl Into<String>) -> Self {
        self.frame_options = Some(value.into());
        self
    }

    /// Another `Referrer-Policy` (`same-origin`, `no-referrer`).
    #[must_use]
    pub fn referrer_policy(mut self, value: impl Into<String>) -> Self {
        self.referrer_policy = Some(value.into());
        self
    }

    /// Another `Permissions-Policy`.
    #[must_use]
    pub fn permissions_policy(mut self, value: impl Into<String>) -> Self {
        self.permissions_policy = Some(value.into());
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

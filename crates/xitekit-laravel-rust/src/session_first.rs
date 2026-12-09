//! D169: the session before CSRF on plain-JSON calls that need a signed-in actor.

use laravel::http::middleware::PreventRequestForgery;
use laravel::http::{
    IntoResponse, Json, Method, Middleware, MiddlewareGroup, Next, Request, Response, StatusCode,
};

use crate::Client;

/// Replaces laravel-rust's `PreventRequestForgery` in the `web` group so a plain-JSON call
/// under the protocol prefix that needs a signed-in actor checks the session first (D169 item
/// 2): without a signed-in actor it answers `401 {"message": "Unauthenticated."}` (the body
/// laravel-rust's `Authenticate` gives a JSON client), whatever its CSRF token, and never
/// reaches a handler.
///
/// Everything else goes through the wrapped `PreventRequestForgery` unchanged: guest endpoints
/// (the `auth.*` preset submits under `{prefix}/auth/`, and every [`guest`](Self::guest)
/// prefix) have no session to check and keep CSRF (`419` with [`csrf_errors`](crate::csrf_errors),
/// login CSRF), as do Inertia visits, form posts and every path outside the prefix (the channel
/// authorization endpoint included). A call that passes the session check still needs its CSRF
/// token: verification is never dropped, only ordered after the session.
///
/// Every guest endpoint under the prefix outside `{prefix}/auth/` (a public contact form, say)
/// needs [`guest`](Self::guest), or a guest's plain-JSON call to it answers `401`. The preset
/// sign-out (`{prefix}/auth/logout`) counts as a guest endpoint: without a session it answers
/// CSRF's `419`. "Signed in" is laravel-rust's `request.authenticated()` on the default guard
/// (an app with several guards or its own session auth uses [`session_key`](Self::session_key)).
///
/// Install it first in the `web` group, right after `StartSession`:
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_laravel_rust::SessionBeforeCsrf;
///
/// Application::configure().with_middleware(|middleware, _| {
///     middleware.web(|web| {
///         SessionBeforeCsrf::under("/_xk/").install(web);
///         // ... the rest of the `web` group
///     });
/// });
/// ```
#[derive(Debug, Clone)]
pub struct SessionBeforeCsrf {
    prefix: String,
    guests: Vec<String>,
    forgery: PreventRequestForgery,
    session_key: Option<String>,
}

impl SessionBeforeCsrf {
    /// Order the session first for plain-JSON calls whose path is `prefix` or lies under it;
    /// `{prefix}/auth` and the paths under it are guest endpoints.
    ///
    /// # Panics
    ///
    /// When `prefix` is not an endpoint path ([`xitekit_core::is_endpoint`], with or without a
    /// trailing `/`); it is part of the configuration, so this is a programming error.
    #[track_caller]
    #[must_use]
    pub fn under(prefix: impl Into<String>) -> Self {
        let base = endpoint_base(prefix.into(), "under");
        let auth = format!("{base}/auth");
        Self {
            prefix: base,
            guests: vec![auth],
            forgery: PreventRequestForgery::default(),
            session_key: None,
        }
    }

    /// Another guest endpoint prefix (with the paths under it), which keeps CSRF first.
    ///
    /// # Panics
    ///
    /// As [`under`](Self::under).
    #[track_caller]
    #[must_use]
    pub fn guest(mut self, prefix: impl Into<String>) -> Self {
        self.guests.push(endpoint_base(prefix.into(), "guest"));
        self
    }

    /// The `PreventRequestForgery` to run, such as one with `except` paths; the default
    /// otherwise.
    #[must_use]
    pub fn forgery(mut self, forgery: PreventRequestForgery) -> Self {
        self.forgery = forgery;
        self
    }

    /// Read "signed in" as "the session holds `key`", for an application that keeps its
    /// signed-in actor in the session itself instead of laravel-rust's authentication;
    /// laravel-rust's `request.authenticated()` otherwise (session guard, remember cookie and
    /// request guards).
    #[must_use]
    pub fn session_key(mut self, key: impl Into<String>) -> Self {
        self.session_key = Some(key.into());
        self
    }

    async fn signed_in(&self, request: &Request) -> laravel::Result<bool> {
        match &self.session_key {
            Some(key) => Ok(request.session()?.has(key)),
            None => request.authenticated().await,
        }
    }

    /// Whether a call to `path` with `method` checks the session before CSRF (the client kind
    /// aside).
    #[must_use]
    pub fn orders(&self, method: &Method, path: &str) -> bool {
        !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
            && under(&self.prefix, path)
            && !self.guests.iter().any(|guest| under(guest, path))
    }

    /// Take the place of `PreventRequestForgery` in `web`, right after `StartSession`. The
    /// group's own `PreventRequestForgery` is removed, settings included: an app that
    /// configured one (`except`, `allow_same_site`, `origin_only`) passes it through
    /// [`forgery`](Self::forgery).
    ///
    /// # Panics
    ///
    /// When `web` does not end with `StartSession` once `PreventRequestForgery` is out: call it
    /// first in `middleware.web`, so the session exists and nothing runs between the two.
    #[track_caller]
    pub fn install(self, web: &mut MiddlewareGroup) {
        web.remove::<PreventRequestForgery>();
        assert!(
            web.names()
                .last()
                .is_some_and(|name| name.ends_with("::StartSession")),
            "SessionBeforeCsrf::install: call it first in `middleware.web`, right after StartSession (the group runs {:?})",
            web.names().collect::<Vec<_>>()
        );
        web.append(self);
    }
}

fn endpoint_base(prefix: String, what: &str) -> String {
    let base = prefix.strip_suffix('/').unwrap_or(&prefix);
    assert!(
        xitekit_core::is_endpoint(base),
        "SessionBeforeCsrf::{what}: `{}` is not an endpoint path",
        prefix.escape_debug()
    );
    base.to_owned()
}

fn under(base: &str, path: &str) -> bool {
    path.strip_prefix(base)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

impl Middleware for SessionBeforeCsrf {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        if Client::of(&request) == Client::Json
            && self.orders(request.method(), request.path())
            && !self.signed_in(&request).await?
        {
            let body = xitekit_core::ErrorBody::new("Unauthenticated.");
            return Ok((StatusCode::UNAUTHORIZED, Json(body)).into_response());
        }
        self.forgery.handle(request, next).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_in_calls_under_the_prefix_are_ordered() {
        let guard = SessionBeforeCsrf::under("/_xk/").guest("/_xk/public");
        assert!(guard.orders(&Method::POST, "/_xk/table/items/selection"));
        assert!(guard.orders(&Method::DELETE, "/_xk"));
        assert!(guard.orders(&Method::POST, "/_xk/authx"));
        for (method, path) in [
            (Method::GET, "/_xk/table/items"),
            (Method::OPTIONS, "/_xk/table/items"),
            (Method::POST, "/_xk/auth"),
            (Method::POST, "/_xk/auth/login"),
            (Method::POST, "/_xk/public/form"),
            (Method::POST, "/_xkx/table"),
            (Method::POST, "/broadcasting/auth"),
            (Method::POST, "/login"),
        ] {
            assert!(!guard.orders(&method, path), "{method} {path}");
        }
    }

    #[test]
    #[should_panic(expected = "not an endpoint path")]
    fn a_prefix_that_is_no_endpoint_panics() {
        let _ = SessionBeforeCsrf::under("_xk");
    }
}

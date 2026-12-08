//! The idle-session window (D78 item 7, RS-23): [`IdleTimeout`] signs a session out after a
//! period without activity, and [`Passive`] marks the routes that are not activity.
//!
//! laravel-rust 0.2 writes the session back after every request with its full lifetime (gap
//! 19, `docs/laravel-rust-gaps.md`), so a browser tab that refreshes a chart every minute would
//! keep its session alive for ever. The window is therefore kept here, as a last-activity mark
//! in the session that only active requests move.

use std::time::Duration;

use laravel::http::{
    IntoResponse, Json, Method, Middleware, Next, Redirect, Request, Response, StatusCode,
};
use laravel::session::Session;
use xitekit_core::LocalHref;

use crate::Client;
use crate::two_factor::{REMEMBER_COOKIE, REMEMBER_WEB_COOKIE};

/// The session key of the last-activity mark: Unix seconds of the last active request.
pub const IDLE_SESSION_KEY: &str = "_xk_idle";

/// The session key of the `web` guard's user id, which laravel-rust 0.2 keeps crate-private
/// (`laravel-rust-http-0.2.0/src/session/mod.rs:516`); `tests/idle.rs` fails if it changes.
const USER_ID_KEY: &str = "_auth.web.id";

/// The marker [`Passive`], [`crate::chart_answer`], [`crate::stat_answer`],
/// [`crate::list_answer`] and [`crate::progress_answer`] leave on a response.
#[derive(Debug, Clone, Copy)]
struct PassiveMark;

/// Signs a signed-in session out once it has been idle for the configured time (D78 item 7).
///
/// Every request of a signed-in session that is not passive is activity: once the route has
/// answered, the session gets a new last-activity mark ([`IDLE_SESSION_KEY`]). A request that
/// finds the mark older than the window, on any route, ends the session before the route runs:
///
/// - a plain-JSON call ([`Client::Json`]) gets `401` with `errorBody` `Unauthenticated.`, which
///   the renderer hands over to session expiry (a refreshed chart drops its data);
/// - a page visit, Inertia or not, is redirected to the login page (D161: `302`, `303` after
///   a write), with `Clear-Site-Data: "cache"`; an Inertia visit also clears the history on the
///   next page.
///
/// **Passive requests** never move the mark and may not start one. A request is passive when
///
/// - its path is one of the [`passive_paths`](Self::passive_paths) (or under one ending in
///   `/`), decided before the route runs, so every answer counts, a `403`, a `429` or a `500`
///   included. **List every refreshed widget URL and the notifications poll here**: D78 item 7
///   is about the request, not about a successful answer, and the renderer keeps retrying
///   failed refreshes;
/// - or its answer comes back marked by the [`Passive`] route middleware or by
///   [`crate::chart_answer`]. These are backstops: an answer that a middleware outside
///   `Passive` or an error of the handler produced carries no mark and is activity.
///
/// A passive request of a session that has no mark yet, or that signs a user in (a remember-me
/// cookie on a chart refresh, a session from before this middleware was added), gets the
/// sign-out answer above instead of the route's answer. The first active request sets the mark.
///
/// The sign-out ends only this session (`Session::invalidate`), like the two-factor guard, and
/// removes the remember-me cookies, so the next request does not sign the user straight back in.
/// [`keep_remember_me`](Self::keep_remember_me) keeps them for an application whose remembered
/// devices may outlive the window. Remember-me still bounds the guarantee: when no request comes
/// between the end of the window and the end of the framework's session lifetime
/// (`SESSION_LIFETIME`; laptop closed, tab hidden), the session expires on its own, the cookie
/// is never removed, and the next active request signs the user in again with a fresh window.
/// The remember token is not rotated either (that would sign the actor out everywhere). An
/// application that needs a hard idle limit does not offer remember-me. A window longer than
/// the session lifetime has no effect on a session nobody uses: the framework ends it first.
///
/// Add it to the `web` group **after** Inertia's middleware (it answers Inertia visits through
/// it) and before any middleware that reads the user:
///
/// ```no_run
/// # use laravel::prelude::*;
/// use std::time::Duration;
/// use xitekit_laravel_rust::IdleTimeout;
///
/// Application::configure().with_middleware(|middleware, _| {
///     middleware.web(|web| {
///         // web.append(inertia::middleware(HandleInertiaRequests));
///         web.append(
///             IdleTimeout::new(Duration::from_secs(30 * 60))
///                 .login_page("/login")
///                 .passive_paths(["/_xk/charts/", "/_xk/notifications"]),
///         );
///     });
/// });
/// ```
///
/// Inertia polling, prefetch and timer-driven partial reloads are activity unless their path is
/// passive: an application page that polls through Inertia keeps the session alive.
///
/// The mark is wall-clock time: a mark in the future (the clock stepped back) counts as expired.
/// A request runs to its end before its session is written, so a passive request that started
/// before an active one and ends after it can write the older mark back; the session then ends
/// at most that much earlier, never later.
#[derive(Debug, Clone)]
pub struct IdleTimeout {
    idle: Duration,
    login_page: LocalHref,
    keep_remember_me: bool,
    passive_paths: Vec<String>,
}

impl IdleTimeout {
    /// Sign sessions out after `idle` without an active request; the login page is `/login`.
    ///
    /// # Panics
    ///
    /// When `idle` is under one second: such a window would sign every session out.
    #[must_use]
    pub fn new(idle: Duration) -> Self {
        assert!(
            idle >= Duration::from_secs(1),
            "IdleTimeout: the idle window must be at least one second"
        );
        Self {
            idle,
            login_page: LocalHref::from("/login"),
            keep_remember_me: false,
            passive_paths: Vec::new(),
        }
    }

    /// The login page that Inertia visits and documents are sent to after a sign-out. It must
    /// answer an Inertia visit (the browser follows the redirect with the Inertia header): a
    /// route rendered through Inertia, not a bare HTML page.
    #[must_use]
    pub fn login_page(mut self, page: impl Into<LocalHref>) -> Self {
        self.login_page = page.into();
        self
    }

    /// Paths whose requests are passive, whatever they answer: a path ending in `/` covers
    /// everything under it, any other path only itself. Matched against the raw request path.
    ///
    /// # Panics
    ///
    /// When a path does not start with `/`.
    #[must_use]
    pub fn passive_paths<I, S>(mut self, paths: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for path in paths {
            let path = path.into();
            assert!(
                path.starts_with('/'),
                "IdleTimeout: passive path `{path}` must start with `/`"
            );
            self.passive_paths.push(path);
        }
        self
    }

    /// Keep the remember-me cookies on an idle sign-out: a remembered device is signed in again
    /// by its next active request.
    #[must_use]
    pub fn keep_remember_me(mut self) -> Self {
        self.keep_remember_me = true;
        self
    }

    fn is_passive_path(&self, path: &str) -> bool {
        self.passive_paths.iter().any(|passive| {
            if passive.ends_with('/') {
                path.starts_with(passive.as_str())
            } else {
                path == passive
            }
        })
    }

    fn expired(&self, session: &Session, now: i64) -> bool {
        let window = i64::try_from(self.idle.as_secs()).unwrap_or(i64::MAX);
        session
            .get::<i64>(IDLE_SESSION_KEY)
            .is_some_and(|last| last > now || now.saturating_sub(last) >= window)
    }

    fn sign_out(
        &self,
        session: &Session,
        client: Client,
        read_only: bool,
    ) -> laravel::Result<Response> {
        session.invalidate()?;
        let response = match client {
            Client::Json => {
                let mut response = (
                    StatusCode::UNAUTHORIZED,
                    Json(xitekit_core::ErrorBody::new("Unauthenticated.")),
                )
                    .into_response();
                response.headers_mut().insert(
                    laravel::http::header::CACHE_CONTROL,
                    laravel::http::HeaderValue::from_static("no-store, private"),
                );
                response
            }
            // D161: a page visit of an ended session is redirected (`302`, `303` after a
            // write) to the login page, which Inertia follows; the next page clears the
            // history, and the browser drops what it cached for the old session.
            Client::Inertia | Client::Document => {
                if client == Client::Inertia {
                    laravel::inertia::clear_history()?;
                }
                let status = if read_only {
                    StatusCode::FOUND
                } else {
                    StatusCode::SEE_OTHER
                };
                let mut response = Redirect::to(self.login_page.as_str())
                    .status(status)
                    .into_response();
                response.headers_mut().insert(
                    laravel::http::header::HeaderName::from_static("clear-site-data"),
                    laravel::http::HeaderValue::from_static("\"cache\""),
                );
                response
            }
        };
        Ok(if self.keep_remember_me {
            response
        } else {
            response
                .without_cookie(REMEMBER_WEB_COOKIE)
                .without_cookie(REMEMBER_COOKIE)
        })
    }
}

impl Middleware for IdleTimeout {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let session = request.session()?.clone();
        let client = Client::of(&request);
        let read_only = matches!(*request.method(), Method::GET | Method::HEAD);
        let now = laravel::now().timestamp().as_second();
        let was_signed_in = signed_in(&session);
        if was_signed_in && self.expired(&session, now) {
            return self.sign_out(&session, client, read_only);
        }
        let passive_path = self.is_passive_path(request.path());
        let response = next.run(request).await;
        if !signed_in(&session) {
            return Ok(response);
        }
        let passive = passive_path || response.extensions().get::<PassiveMark>().is_some();
        if !passive {
            session.put(IDLE_SESSION_KEY, now);
        } else if !was_signed_in || !session.has(IDLE_SESSION_KEY) || self.expired(&session, now) {
            return self.sign_out(&session, client, read_only);
        }
        Ok(response)
    }
}

fn signed_in(session: &Session) -> bool {
    session
        .get::<serde_json::Value>(USER_ID_KEY)
        .is_some_and(|id| !id.is_null())
}

/// Route middleware for requests that are not user activity (D78 item 7): its answers never
/// move the idle window of [`IdleTimeout`]. A backstop for routes a browser calls on a timer;
/// prefer [`IdleTimeout::passive_paths`], which also covers answers of middleware outside this
/// one and handler errors. Put it first among the route's middleware.
///
/// ```no_run
/// # use laravel::routing::Router;
/// # async fn notifications() -> &'static str { "" }
/// use xitekit_laravel_rust::Passive;
///
/// fn routes(route: &mut Router) {
///     route.get("/_xk/notifications", notifications).middleware(Passive);
/// }
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct Passive;

impl Middleware for Passive {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let mut response = next.run(request).await;
        mark_passive(&mut response);
        Ok(response)
    }
}

/// Mark `response` as the answer to a passive request ([`Passive`]).
pub(crate) fn mark_passive(response: &mut Response) {
    response.extensions_mut().insert(PassiveMark);
}

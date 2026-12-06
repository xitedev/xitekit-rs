//! The idle-session window (D78 item 7, RS-23): [`IdleTimeout`] signs a session out after a
//! period without activity, and [`Passive`] marks the routes that are not activity.
//!
//! laravel-rust 0.2 writes the session back after every request with its full lifetime (gap
//! 19, `docs/laravel-rust-gaps.md`), so a browser tab that refreshes a chart every minute would
//! keep its session alive for ever. The window is therefore kept here, as a last-activity mark
//! in the session that only active requests move.

use std::time::Duration;

use laravel::http::{
    IntoResponse, Json, Middleware, Next, Redirect, Request, Response, StatusCode,
};
use laravel::session::Session;
use xitekit_core::LocalHref;

use crate::Client;

/// The session key of the last-activity mark: Unix seconds of the last active request.
pub const IDLE_SESSION_KEY: &str = "_xk_idle";

/// The session key of the `web` guard's user id, which laravel-rust 0.2 keeps crate-private
/// (`laravel-rust-http-0.2.0/src/session/mod.rs:516`); `tests/idle.rs` fails if it changes.
const USER_ID_KEY: &str = "_auth.web.id";
/// laravel-rust's remember-me cookie of the `web` guard.
const REMEMBER_WEB_COOKIE: &str = "remember_web";
/// The two-factor companion of the remember-me cookie ([`crate::two_factor`]).
const TWO_FACTOR_REMEMBER_COOKIE: &str = "xk_2fa_remember";

/// The marker [`Passive`] leaves on a request and on its response.
#[derive(Debug, Clone, Copy)]
struct PassiveMark;

/// Signs a signed-in session out once it has been idle for the configured time (D78 item 7).
///
/// Every request of a signed-in session that is not [passive](Passive) is activity: once the
/// route has answered, the session gets a new last-activity mark ([`IDLE_SESSION_KEY`]). A
/// request that finds the mark older than the window, on any route, ends the session before the
/// route runs:
///
/// - a plain-JSON call ([`Client::Json`]) gets `401` with `errorBody` `Unauthenticated.`, which
///   the renderer hands over to session expiry (a refreshed chart drops its data);
/// - an Inertia visit gets the full page load of the login page that [`crate::signed_out`]
///   answers (history cleared, `Clear-Site-Data: "cache"`);
/// - a document request is redirected to the login page.
///
/// Passive requests (chart answers, routes behind [`Passive`]) never move the mark, so an
/// unattended tab does not keep its session alive. A passive request of a session that has no
/// mark yet (a remember-me cookie that signed the user in again on a chart refresh, a session
/// from before this middleware was added) is not allowed to start a window either: the route's
/// answer is replaced by the sign-out answer above. The first active request sets the mark.
///
/// The sign-out ends only this session (`Session::invalidate`), like the two-factor guard, and
/// removes the remember-me cookies, so the next request does not sign the user straight back
/// in: the idle limit is a hard limit. [`keep_remember_me`](Self::keep_remember_me) keeps them
/// for an application whose remembered devices may outlive the window; a passive request still
/// never starts a window.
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
///         web.append(IdleTimeout::new(Duration::from_secs(30 * 60)).login_page("/login"));
///     });
/// });
/// ```
///
/// A request runs to its end before its session is written, so a passive request that started
/// before an active one and ends after it can write the older mark back with a server-side
/// session driver; the session then ends at most that much earlier, never later.
#[derive(Debug, Clone)]
pub struct IdleTimeout {
    idle: Duration,
    login_page: LocalHref,
    keep_remember_me: bool,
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
        }
    }

    /// The login page that Inertia visits and documents are sent to after a sign-out.
    #[must_use]
    pub fn login_page(mut self, page: impl Into<LocalHref>) -> Self {
        self.login_page = page.into();
        self
    }

    /// Keep the remember-me cookies on an idle sign-out: a remembered device is signed in again
    /// by its next active request.
    #[must_use]
    pub fn keep_remember_me(mut self) -> Self {
        self.keep_remember_me = true;
        self
    }

    fn expired(&self, session: &Session, now: i64) -> bool {
        let window = i64::try_from(self.idle.as_secs()).unwrap_or(i64::MAX);
        session
            .get::<i64>(IDLE_SESSION_KEY)
            .is_some_and(|last| now.saturating_sub(last) >= window)
    }

    fn sign_out(&self, session: &Session, client: Client) -> laravel::Result<Response> {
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
            Client::Inertia => crate::signed_out(self.login_page.clone())?.into_response(),
            Client::Document => Redirect::to(self.login_page.as_str()).into_response(),
        };
        Ok(if self.keep_remember_me {
            response
        } else {
            response
                .without_cookie(REMEMBER_WEB_COOKIE)
                .without_cookie(TWO_FACTOR_REMEMBER_COOKIE)
        })
    }
}

impl Middleware for IdleTimeout {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let session = request.session()?.clone();
        let client = Client::of(&request);
        let now = laravel::now().timestamp().as_second();
        if signed_in(&session) && self.expired(&session, now) {
            return self.sign_out(&session, client);
        }
        let passive = request.extension::<PassiveMark>().is_some();
        let response = next.run(request).await;
        let passive = passive || response.extensions().get::<PassiveMark>().is_some();
        if !signed_in(&session) {
            return Ok(response);
        }
        if !passive {
            session.put(IDLE_SESSION_KEY, now);
        } else if !session.has(IDLE_SESSION_KEY) {
            return self.sign_out(&session, client);
        }
        Ok(response)
    }
}

fn signed_in(session: &Session) -> bool {
    session
        .get::<serde_json::Value>(USER_ID_KEY)
        .is_some_and(|id| !id.is_null())
}

/// Route middleware for requests that are not user activity (D78 item 7): a request behind it
/// never moves the idle window of [`IdleTimeout`]. Put it on routes a browser calls on a timer,
/// such as the notifications poll (D75) and lazy widgets that refresh; [`crate::chart_answer`]
/// marks its answers already.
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
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        request.extensions_mut().insert(PassiveMark);
        let mut response = next.run(request).await;
        mark_passive(&mut response);
        Ok(response)
    }
}

/// Mark `response` as the answer to a passive request ([`Passive`]).
pub(crate) fn mark_passive(response: &mut Response) {
    response.extensions_mut().insert(PassiveMark);
}

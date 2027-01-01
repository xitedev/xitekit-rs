//! The idle-session window (D78 item 7, RS-23): [`IdleTimeout`] signs a session out after a
//! period without activity, and [`Passive`] marks the routes that are not activity.
//!
//! laravel-rust 0.7 writes the session back after every request with its full lifetime (gap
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

/// The session key of the `web` guard's user id in laravel-rust 0.7
/// (`laravel-rust-http-0.7.0/src/session/mod.rs:520`); `tests/idle.rs` fails if it changes.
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
/// The mark is wall-clock time: a mark further in the future than the
/// [`clock_tolerance`](Self::clock_tolerance) (the clock stepped back, or another replica's clock
/// runs ahead) counts as expired; a mark within it counts as "now" (XIT-551).
/// A request runs to its end before its session is written, so a passive request that started
/// before an active one and ends after it can write the older mark back; the session then ends
/// at most that much earlier, never later.
#[derive(Debug, Clone)]
pub struct IdleTimeout {
    idle: Duration,
    login_page: LocalHref,
    keep_remember_me: bool,
    passive_paths: Vec<String>,
    protocol_prefix: String,
    channel_auth_path: Option<String>,
    warn: Option<Duration>,
    clock_tolerance: Duration,
}

/// The largest [`IdleTimeout::clock_tolerance`]: a mark further ahead always ends the session.
pub const MAX_CLOCK_TOLERANCE: Duration = Duration::from_secs(5 * 60);

/// How far a last-activity mark may lie in the future before it counts as expired (XIT-551):
/// a clock that steps back a little, or another replica whose clock runs a little ahead,
/// must not sign a session out.
pub const DEFAULT_CLOCK_TOLERANCE: Duration = Duration::from_secs(60);

/// What [`IdleTimeout`] leaves in the request's extensions for the session endpoint
/// ([`session_status`], [`session_keep_alive`]): the window and the last-activity mark the
/// request found.
#[derive(Debug, Clone, Copy)]
struct IdleState {
    idle: i64,
    tolerance: i64,
    mark: Option<i64>,
    now: i64,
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
            protocol_prefix: "/_xk".to_owned(),
            channel_auth_path: Some("/broadcasting/auth".to_owned()),
            warn: None,
            clock_tolerance: DEFAULT_CLOCK_TOLERANCE,
        }
    }

    /// The protocol prefix (default `/_xk`): `GET {prefix}/notifications` and
    /// `GET {prefix}/session` are always passive (D244 item 5), whatever
    /// [`passive_paths`](Self::passive_paths) lists. Their `POST`s are activity.
    ///
    /// # Panics
    ///
    /// When `prefix` does not start with `/` or ends with `/`.
    #[must_use]
    pub fn protocol_prefix(mut self, prefix: impl Into<String>) -> Self {
        let prefix = prefix.into();
        assert!(
            prefix.starts_with('/') && !prefix.ends_with('/'),
            "IdleTimeout: protocol prefix `{prefix}` must start with `/` and not end with `/`"
        );
        self.protocol_prefix = prefix;
        self
    }

    /// How long before the end the renderer warns (D244 `warnSeconds`, 30 to 600 seconds);
    /// without it the renderer's default of 120 seconds.
    #[must_use]
    pub fn warn_before(mut self, lead: Duration) -> Self {
        self.warn = Some(lead);
        self
    }

    /// How far in the future a last-activity mark may lie and still count as "now" (default
    /// [`DEFAULT_CLOCK_TOLERANCE`], one minute; XIT-551). A mark further ahead still ends the
    /// session (fail closed).
    ///
    /// # Panics
    ///
    /// When `tolerance` is above [`MAX_CLOCK_TOLERANCE`] (five minutes) or not below the window.
    #[must_use]
    pub fn clock_tolerance(mut self, tolerance: Duration) -> Self {
        assert!(
            tolerance <= MAX_CLOCK_TOLERANCE && tolerance < self.idle,
            "IdleTimeout: the clock tolerance must be at most five minutes and below the window"
        );
        self.clock_tolerance = tolerance;
        self
    }

    /// The channel authorization endpoint (default `/broadcasting/auth`): a reconnecting
    /// websocket asks it without the user, so it never extends a session (D244 item 5).
    /// `None` when the application has no such endpoint under that path.
    ///
    /// # Panics
    ///
    /// When the path does not start with `/`.
    #[must_use]
    pub fn channel_auth_path(mut self, path: Option<&str>) -> Self {
        if let Some(path) = path {
            assert!(
                path.starts_with('/'),
                "IdleTimeout: channel authorization path `{path}` must start with `/`"
            );
        }
        self.channel_auth_path = path.map(str::to_owned);
        self
    }

    /// `xk.session` for the shared props of a signed-in `app` page (D244): this window and the
    /// warning lead. `None` when the window is outside what the contract admits (15 minutes to
    /// 24 hours) or the lead outside 30 to 600 seconds: such a window gets no warning.
    #[must_use]
    pub fn session_settings(&self) -> Option<xitekit_core::SessionSettings> {
        if !xitekit_core::SESSION_IDLE_SECONDS.contains(&self.idle.as_secs()) {
            return None;
        }
        let settings = xitekit_core::SessionSettings::new(self.idle);
        match self.warn {
            None => Some(settings),
            Some(lead) if xitekit_core::SESSION_WARN_SECONDS.contains(&lead.as_secs()) => {
                Some(settings.warn(lead))
            }
            Some(_) => None,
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

    /// The keep-alive `POST {prefix}/session` is always activity, whatever `passive_paths` or
    /// a `Passive` mark say: it must move the window it reports.
    fn is_keep_alive(&self, method: &Method, path: &str) -> bool {
        *method == Method::POST && self.protocol_rest(path) == Some(SESSION_PATH)
    }

    fn protocol_rest<'p>(&self, path: &'p str) -> Option<&'p str> {
        normalized(path).strip_prefix(self.protocol_prefix.as_str())
    }

    pub(crate) fn is_passive_request(&self, method: &Method, path: &str) -> bool {
        let protocol = matches!(*method, Method::GET | Method::HEAD)
            && self
                .protocol_rest(path)
                .is_some_and(|rest| rest == "/notifications" || rest == SESSION_PATH);
        let channel = self
            .channel_auth_path
            .as_deref()
            .is_some_and(|channel| normalized(path) == normalized(channel));
        protocol || channel || self.is_passive_path(path)
    }

    fn is_passive_path(&self, path: &str) -> bool {
        self.passive_paths.iter().any(|passive| {
            if passive.ends_with('/') {
                path.starts_with(passive.as_str())
            } else {
                normalized(path) == normalized(passive)
            }
        })
    }

    fn state(&self, session: &Session, now: i64) -> IdleState {
        IdleState {
            idle: i64::try_from(self.idle.as_secs()).unwrap_or(i64::MAX),
            tolerance: i64::try_from(self.clock_tolerance.as_secs()).unwrap_or(i64::MAX),
            mark: session.get::<i64>(IDLE_SESSION_KEY),
            now,
        }
    }

    fn expired(&self, session: &Session, now: i64) -> bool {
        let state = self.state(session, now);
        state
            .mark
            .is_some_and(|last| remaining(last, now, state).is_none_or(|left| left <= 0))
    }

    pub(crate) fn login_path(&self) -> String {
        self.login_page.as_str().to_owned()
    }

    /// The window.
    pub(crate) fn window(&self) -> Duration {
        self.idle
    }

    /// The answer of an ended sign-in (D254): as the idle end, and never with a remember-me
    /// cookie left.
    pub(crate) fn end(
        &self,
        session: &Session,
        client: Client,
        read_only: bool,
    ) -> laravel::Result<Response> {
        Ok(self
            .sign_out(session, client, read_only)?
            .without_cookie(REMEMBER_WEB_COOKIE)
            .without_cookie(REMEMBER_COOKIE))
    }

    /// The session is over, and nothing but the session (D255 item 6).
    fn idle_end(
        &self,
        session: &Session,
        client: Client,
        read_only: bool,
    ) -> laravel::Result<Response> {
        let mut response = self.sign_out(session, client, read_only)?;
        crate::sign_ins::only_session_over(&mut response);
        Ok(response)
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
            return self.idle_end(&session, client, read_only);
        }
        let keep_alive = self.is_keep_alive(request.method(), request.path());
        let passive_path = !keep_alive && self.is_passive_request(request.method(), request.path());
        let mut request = request;
        request.extensions_mut().insert(self.state(&session, now));
        let response = next.run(request).await;
        if !signed_in(&session) {
            return Ok(response);
        }
        let passive =
            !keep_alive && (passive_path || response.extensions().get::<PassiveMark>().is_some());
        if !passive {
            session.put(IDLE_SESSION_KEY, now);
        } else if !was_signed_in || !session.has(IDLE_SESSION_KEY) || self.expired(&session, now) {
            return self.idle_end(&session, client, read_only);
        }
        Ok(response)
    }
}

/// The protocol path of the session endpoint under the prefix (D244).
const SESSION_PATH: &str = "/session";

/// `path` without one trailing `/` (the router ignores it, so matching must too).
fn normalized(path: &str) -> &str {
    if path.len() > 1 {
        path.strip_suffix('/').unwrap_or(path)
    } else {
        path
    }
}

/// Seconds left of a window of `state.idle` after the mark `last`; `None` when the mark lies
/// further in the future than the clock tolerance (the session counts as ended).
fn remaining(last: i64, now: i64, state: IdleState) -> Option<i64> {
    if last > now.saturating_add(state.tolerance) {
        return None;
    }
    let elapsed = now.saturating_sub(last).max(0);
    Some(state.idle.saturating_sub(elapsed))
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

/// `GET {prefix}/session` (D244 item 2): the seconds left of the caller's own idle window, with
/// `Cache-Control: no-store`. Passive: [`IdleTimeout`] never moves the window for it. Route it
/// in the `web` group behind [`IdleTimeout`]; an ended session never reaches it (the middleware
/// answers `401`), a guest gets `401`, and without [`IdleTimeout`] in front it answers `404`.
///
/// ```no_run
/// # use laravel::routing::Router;
/// fn routes(route: &mut Router) {
///     route.get("/_xk/session", xitekit_laravel_rust::session_status);
///     route.post("/_xk/session", xitekit_laravel_rust::session_keep_alive);
/// }
/// ```
///
/// # Errors
///
/// Session failures.
pub async fn session_status(request: Request) -> laravel::Result<Response> {
    session_answer(&request, false)
}

/// `POST {prefix}/session` (D244 item 3): the keep-alive the user asks for with "stay signed
/// in". It is activity, so [`IdleTimeout`] moves the window once it answers; the answer is the
/// full window. CSRF and the `401` of an ended session come first ([`crate::SessionBeforeCsrf`]).
///
/// # Errors
///
/// Session failures.
pub async fn session_keep_alive(request: Request) -> laravel::Result<Response> {
    session_answer(&request, true)
}

fn session_answer(request: &Request, extend: bool) -> laravel::Result<Response> {
    if request.header(crate::XITEKIT_HEADER).map(str::trim) != Some("1") {
        return Err(laravel::abort_with(400, "Bad Request"));
    }
    let Some(state) = request.extension::<IdleState>().copied() else {
        return Ok(crate::cache_control(
            StatusCode::NOT_FOUND.into_response(),
            "no-store",
        ));
    };
    let session = request.session()?;
    let left = if !signed_in(session) {
        None
    } else if extend {
        Some(state.idle)
    } else {
        state
            .mark
            .and_then(|last| remaining(last, state.now, state))
            .filter(|left| *left > 0)
    };
    let response = match left {
        Some(left) => (
            StatusCode::OK,
            Json(xitekit_core::SessionStatus::new(
                u64::try_from(left).unwrap_or(0),
            )),
        )
            .into_response(),
        None => (
            StatusCode::UNAUTHORIZED,
            Json(xitekit_core::ErrorBody::new("Unauthenticated.")),
        )
            .into_response(),
    };
    let mut response = crate::cache_control(response, "no-store");
    if !extend {
        // A backstop for a path `IdleTimeout` did not recognise (another prefix): the status
        // call never extends the session (D244 item 2).
        mark_passive(&mut response);
    }
    Ok(response)
}

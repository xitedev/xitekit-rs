//! Password confirmation before a protected call (D253): [`RequirePassword`] in front of the
//! routes that issue secrets or raise privileges, and [`confirm_password`] behind
//! `POST /_xk/auth/confirm-password` ([`xitekit_core::auth::CONFIRM_PASSWORD`]).
//!
//! laravel-rust's own `RequirePassword` answers a write's Inertia visit with `302` to a page
//! remembered from `Referer`, and a JSON call with a bare `423` that the renderer cannot tell
//! from any other `423`; D253 needs `303`, a target the server chose, and the
//! `X-Xitekit-Confirm: password` header. Use this one on xitekit routes instead.
//!
//! The confirmation is kept in the session with the actor it was made for, and ends with the
//! login session: [`revoke_locked_states`](crate::revoke_locked_states) (called by
//! [`signed_in`](crate::signed_in) and [`password_changed`](crate::password_changed), and by
//! the application on every impersonation start or stop) forgets it, so does a sign-out, and
//! a confirmation made for another actor never counts.

use std::time::Duration;

use laravel::auth::{Auth, Authenticatable};
use laravel::hash::Password;
use laravel::http::{
    IntoResponse, Json, Method, Middleware, Next, Redirect, Request, Response, StatusCode, header,
};
use laravel::session::Session;
use serde::{Deserialize, Serialize};
use xitekit_core::LocalHref;

use crate::Client;

/// The header that marks a `423` as "confirm your password" (D253 item 1). A renderer opens
/// its dialog only for a `423` that carries it with the value `password`.
pub const CONFIRM_HEADER: &str = "x-xitekit-confirm";

/// The body of the `423` (`common.schema.json#/$defs/errorBody`).
pub const CONFIRM_REQUIRED_MESSAGE: &str = "Password confirmation required.";

/// The message under `password` for every refused confirmation (`auth.confirm.failed`).
pub const CONFIRM_FAILED_MESSAGE: &str = "This password is incorrect.";

/// Failed passwords one sign-in may type an hour (D254 item 6), behind
/// [`SignIns`](crate::sign_ins::SignIns).
pub const PASSWORDS_PER_HOUR: i64 = 20;

/// Failed passwords over all sign-ins of an actor an hour (D254 item 6): three times what one
/// sign-in may use, so that one stolen session cannot reach it.
pub const ACTOR_PASSWORDS_PER_HOUR: i64 = 60;

/// The session key of the confirmation: the actor it was made for and when (Unix seconds).
pub const CONFIRMED_SESSION_KEY: &str = "_xk_password_confirmed";

/// The session key of the page an Inertia visit goes back to once confirmed (D253 item 6).
const INTENDED_SESSION_KEY: &str = "_xk_password_intended";

/// The default window of a confirmation: three hours, laravel-rust's own default. Pass a
/// shorter one for secrets (D253 item 4).
pub const DEFAULT_CONFIRM_WINDOW: Duration = Duration::from_secs(3 * 60 * 60);

// The actor key of the confirmation is `serde_json` text of the user's id, as
// `two_factor::actor_key` gives it, so every password prompt counts on one key.

/// laravel-rust 0.7's session key of the signed-in user's id (one session guard, `web`;
/// `laravel-rust-http-0.7.0/src/session/mod.rs`); `tests/confirm.rs` fails if it changes.
const USER_ID_KEY: &str = "_auth.web.id";

/// Failed passwords an actor may type a minute, over every password prompt (D253 item 5).
pub const PASSWORDS_PER_MINUTE: i64 = 5;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Intended {
    actor: String,
    href: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Confirmed {
    actor: String,
    login: String,
    at: i64,
}

/// Route middleware: lets a request through when the signed-in actor confirmed the password
/// in this login session within the window (D253), and otherwise
///
/// - answers a plain-JSON call ([`Client::Json`]) `423` with `X-Xitekit-Confirm: password`,
///   `Cache-Control: no-store` and `{"message": "Password confirmation required."}`, before the
///   route runs, whatever its `Accept`; the renderer asks for the password and sends the call
///   again;
/// - answers an Inertia visit or a document request `303 See Other` to the confirmation
///   [`page`](Self::page) (an `auth.confirm` form, [`xitekit_core::auth::confirm_password`]),
///   remembering where to go back: the visited URL of a `GET` outside `/_xk/`; for a write the
///   D40 `return` of its body when its path is the [`back_to`](Self::back_to) page (as
///   [`xitekit_core::landing`]), else that page, else [`home`](Self::home). Never `Referer`.
///
/// An impersonated session gets `403` (D253 item 2: never confirmed, never redirected); the
/// check is required, so an application that impersonates cannot forget it (pass `|_| false`
/// when it never does). A request without a signed-in actor gets `401`: put the middleware
/// behind the application's authentication middleware, which also loads a remember-me user.
///
/// The confirmation ends when [`revoke_locked_states`](crate::revoke_locked_states) runs (every
/// sign-in through [`signed_in`](crate::signed_in), sign-out and password change): a sign-in path
/// that skips it keeps the confirmation of the same actor in the same session. A `multipart`
/// write goes back to its `back_to` page without its `return` (laravel-rust 0.7 does not expose
/// a multipart field to middleware).
///
/// ```no_run
/// # use laravel::routing::Router;
/// # async fn store() -> &'static str { "" }
/// use std::time::Duration;
/// use xitekit_laravel_rust::confirm::RequirePassword;
///
/// fn routes(route: &mut Router) {
///     route.post("/_xk/form/api-keys", store).middleware(
///         RequirePassword::within(Duration::from_secs(15 * 60), |_| false)
///             .page("/confirm-password")
///             .back_to("/api-keys"),
///     );
/// }
/// ```
#[derive(Debug, Clone)]
pub struct RequirePassword {
    within: Duration,
    page: LocalHref,
    back_to: Option<LocalHref>,
    home: LocalHref,
    impersonated: fn(&Request) -> bool,
}

impl RequirePassword {
    /// A confirmation counts for `within` after it was made; `impersonated` tells an
    /// impersonated session. The page is `/confirm-password` and home `/`.
    ///
    /// # Panics
    ///
    /// When `within` is under one second.
    #[must_use]
    pub fn within(within: Duration, impersonated: fn(&Request) -> bool) -> Self {
        assert!(
            within >= Duration::from_secs(1),
            "RequirePassword: the window must be at least one second"
        );
        Self {
            within,
            page: LocalHref::from("/confirm-password"),
            back_to: None,
            home: LocalHref::from("/"),
            impersonated,
        }
    }

    /// The `auth.confirm` page that Inertia visits and documents are sent to.
    #[must_use]
    pub fn page(mut self, page: impl Into<LocalHref>) -> Self {
        self.page = page.into();
        self
    }

    /// The page the protected writes belong to (the form's or table's page): a write goes back
    /// there once confirmed, with its D40 `return` when that names the same path.
    #[must_use]
    pub fn back_to(mut self, page: impl Into<LocalHref>) -> Self {
        self.back_to = Some(page.into());
        self
    }

    /// Where a visit goes back to when nothing better is known.
    #[must_use]
    pub fn home(mut self, home: impl Into<LocalHref>) -> Self {
        self.home = home.into();
        self
    }

    fn confirmed(
        &self,
        request: &Request,
        session: &Session,
        actor: &str,
    ) -> laravel::Result<bool> {
        let Some(confirmed) = session.get::<Confirmed>(CONFIRMED_SESSION_KEY) else {
            return Ok(false);
        };
        let login = crate::parent::login_secret(request, false)?;
        if confirmed.actor != actor || login.as_deref() != Some(confirmed.login.as_str()) {
            // Another actor or another login session: never revived by a way back.
            session.forget(CONFIRMED_SESSION_KEY);
            return Ok(false);
        }
        let age = laravel::now().timestamp().as_second() - confirmed.at;
        let window = i64::try_from(self.within.as_secs()).unwrap_or(i64::MAX);
        Ok((0..window).contains(&age))
    }

    async fn target(&self, request: &mut Request) -> LocalHref {
        if matches!(*request.method(), Method::GET | Method::HEAD) {
            let protocol = request.path() == "/_xk" || request.path().starts_with("/_xk/");
            let uri = request.uri();
            let path = uri
                .path_and_query()
                .map_or_else(|| uri.path().to_owned(), |path| path.as_str().to_owned());
            return LocalHref::parse(path)
                .ok()
                .filter(|_| !protocol)
                .unwrap_or_else(|| self.home.clone());
        }
        let Some(page) = &self.back_to else {
            return self.home.clone();
        };
        let body = match request.load_input().await {
            Ok(()) => request
                .content()
                .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(bytes).ok()),
            Err(_) => None,
        };
        let return_to = body
            .as_ref()
            .and_then(|body| body.get("return"))
            .and_then(serde_json::Value::as_str);
        xitekit_core::landing(page, return_to)
    }
}

fn actor_of(session: &Session) -> Option<String> {
    session
        .get::<serde_json::Value>(USER_ID_KEY)
        .filter(|actor| !actor.is_null())
        .map(|actor| actor.to_string())
}

fn json_refusal(status: StatusCode, message: &str) -> Response {
    let mut response = (status, Json(xitekit_core::ErrorBody::new(message))).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response
}

/// The `423` of D253 item 1.
pub fn confirm_required() -> Response {
    let mut response = json_refusal(StatusCode::LOCKED, &crate::tr(CONFIRM_REQUIRED_MESSAGE));
    response.headers_mut().insert(
        header::HeaderName::from_static(CONFIRM_HEADER),
        header::HeaderValue::from_static("password"),
    );
    response
}

impl Middleware for RequirePassword {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        let session = request.session()?.clone();
        let client = Client::of(&request);
        let Some(actor) = actor_of(&session) else {
            return Err(laravel::abort_with(401, "Unauthenticated."));
        };
        if (self.impersonated)(&request) {
            return Err(crate::forbidden());
        }
        if self.confirmed(&request, &session, &actor)? {
            return Ok(next.run(request).await);
        }
        if client == Client::Json {
            return Ok(confirm_required());
        }
        let target = self.target(&mut request).await;
        session.put(
            INTENDED_SESSION_KEY,
            Intended {
                actor,
                href: target.as_str().to_owned(),
            },
        );
        Ok(Redirect::to(self.page.as_str())
            .status(StatusCode::SEE_OTHER)
            .into_response())
    }
}

fn throttle_keys(actor: &str) -> (String, String) {
    let key = format!("xitekit-password:{actor}");
    let until = format!("{key}:until");
    (key, until)
}

/// Reserve one password check for `actor` (D253 item 5) before checking it, so parallel
/// requests get at most [`PASSWORDS_PER_MINUTE`] checks a minute. `actor` is
/// [`actor_key`](crate::two_factor::actor_key) of the user. Every password prompt of the actor
/// shares this counter: the confirmation endpoint, the `current_password` of the two-factor,
/// social and MCP settings, and the application's own `profile.password` should call it too.
/// Behind [`SignIns`](crate::sign_ins::SignIns) those prompts count per sign-in instead: use
/// [`PasswordAttempts`], or the actor has a second budget here.
/// `Err(seconds)` when over the limit; call [`password_attempt_passed`] after a right password.
///
/// # Errors
///
/// Cache failures.
pub async fn reserve_password_attempt(actor: &str) -> laravel::Result<Result<(), u64>> {
    reserve_one(&throttle_keys(actor).0, PASSWORDS_PER_MINUTE, 60).await
}

async fn reserve_one(key: &str, limit: i64, window: i64) -> laravel::Result<Result<(), u64>> {
    use laravel::prelude::*;
    let until_key = format!("{key}:until");
    let count = laravel::cache::increment_or_add(key, 1, window.seconds()).await?;
    let now = laravel::now().timestamp().as_second();
    laravel::cache::add(&until_key, now + window, window.seconds()).await?;
    if count > limit {
        let until = laravel::cache::get::<i64>(&until_key)
            .await?
            .unwrap_or(now + window);
        return Ok(Err(u64::try_from((until - now).max(1)).unwrap_or(1)));
    }
    Ok(Ok(()))
}

/// Clear the actor's failed-password counter after a right password.
///
/// # Errors
///
/// Cache failures.
pub async fn password_attempt_passed(actor: &str) -> laravel::Result<()> {
    let (key, until_key) = throttle_keys(actor);
    laravel::cache::forget(&key).await?;
    laravel::cache::forget(&until_key).await?;
    Ok(())
}

/// The failed-password counter of one prompt (D253 item 5, D254 item 6), for the application's
/// own prompts (`profile.password`): reserve before the check, tell it about a right password.
///
/// Behind [`SignIns`](crate::sign_ins::SignIns) a sign-in has [`PASSWORDS_PER_MINUTE`] and
/// [`PASSWORDS_PER_HOUR`] of its own, so a stolen session cannot use up the owner's tries, and
/// all of an actor's sign-ins together [`ACTOR_PASSWORDS_PER_HOUR`]. Without the registry it is
/// [`reserve_password_attempt`]. The counter of a sign-in outlives a new session id and is kept
/// under a keyed digest, never under the session id or a hash of it.
///
/// Not for a password reset or a sign-in: they have their own limits, and a reset must work
/// when this counter is used up.
///
/// ```no_run
/// # use laravel::auth::{Auth, Authenticatable};
/// # use laravel::hash::Password;
/// # use laravel::http::Request;
/// use xitekit_laravel_rust::confirm::PasswordAttempts;
///
/// async fn current_password_is_right<U: Authenticatable>(
///     request: &Request,
///     auth: &Auth<U>,
///     user: &U,
///     password: &Password,
/// ) -> laravel::Result<Result<bool, u64>> {
///     let attempts = PasswordAttempts::of(request, user)?;
///     if let Err(seconds) = attempts.reserve().await? {
///         return Ok(Err(seconds)); // xitekit_laravel_rust::too_many_attempts(seconds)
///     }
///     let right = auth.check_password(password).await?;
///     if right {
///         attempts.passed().await?;
///     }
///     Ok(Ok(right))
/// }
/// ```
pub struct PasswordAttempts {
    actor: String,
    /// The actor with their kind of account, and the sign-in; `None` without the registry.
    sign_in: Option<(String, String)>,
}

impl std::fmt::Debug for PasswordAttempts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PasswordAttempts").finish_non_exhaustive()
    }
}

impl PasswordAttempts {
    /// The counter of `user` in the sign-in of `request`.
    ///
    /// # Errors
    ///
    /// A route without the session; no `APP_KEY`.
    pub fn of<U: Authenticatable>(request: &Request, user: &U) -> laravel::Result<Self> {
        let actor = crate::two_factor::actor_key(user)?;
        let registered = request.extension::<crate::sign_ins::Registered>();
        let sign_in = if let Some(crate::sign_ins::Registered(user_type)) = registered {
            // The first request of a remember-me sign-in has no handle yet: all of an actor's
            // share one counter, or each would bring its own tries.
            let handle = crate::sign_ins::handle_of(request.session()?);
            let key = crate::two_factor::app_key()?;
            let of = |handle: &str| {
                let parts = [
                    b"password-attempts".as_slice(),
                    user_type.as_bytes(),
                    actor.as_bytes(),
                    handle.as_bytes(),
                ];
                crate::two_factor::keyed_hex(&key, &parts)
            };
            Some((of("*"), of(handle.as_deref().unwrap_or(""))))
        } else {
            None
        };
        Ok(Self { actor, sign_in })
    }

    /// Reserve one check before checking, so parallel requests get no more than the limit;
    /// `Err(seconds)` when there is none left.
    ///
    /// # Errors
    ///
    /// Cache failures.
    pub async fn reserve(&self) -> laravel::Result<Result<(), u64>> {
        let Some((every, sign_in)) = &self.sign_in else {
            return reserve_password_attempt(&self.actor).await;
        };
        // The sign-in's own limits first: what they refuse does not count for the actor.
        for (key, limit, window) in [
            (
                format!("xitekit-password:{sign_in}"),
                PASSWORDS_PER_MINUTE,
                60,
            ),
            (
                format!("xitekit-password-hour:{sign_in}"),
                PASSWORDS_PER_HOUR,
                3600,
            ),
            (
                format!("xitekit-password-actor:{every}"),
                ACTOR_PASSWORDS_PER_HOUR,
                3600,
            ),
        ] {
            if let Err(seconds) = reserve_one(&key, limit, window).await? {
                return Ok(Err(seconds));
            }
        }
        Ok(Ok(()))
    }

    /// The reserved check found the right password: the sign-in starts afresh, and the actor
    /// gets this one check back.
    ///
    /// # Errors
    ///
    /// Cache failures.
    pub async fn passed(&self) -> laravel::Result<()> {
        let Some((every, sign_in)) = &self.sign_in else {
            return password_attempt_passed(&self.actor).await;
        };
        for key in [
            format!("xitekit-password:{sign_in}"),
            format!("xitekit-password-hour:{sign_in}"),
        ] {
            laravel::cache::forget(&key).await?;
            laravel::cache::forget(&format!("{key}:until")).await?;
        }
        laravel::cache::decrement(&format!("xitekit-password-actor:{every}"), 1).await?;
        Ok(())
    }
}

/// `POST /_xk/auth/confirm-password` (D253 item 3) for the signed-in actor of `auth`: checks
/// `password` under the actor's shared failed-password counter ([`reserve_password_attempt`]),
/// remembers the confirmation for this actor and login session, and answers
///
/// - a plain-JSON call `204` with `Cache-Control: no-store`;
/// - an Inertia submit `303 See Other` to the page [`RequirePassword`] remembered, else
///   `home`. Put the route behind [`PageForm`](crate::PageForm) for the `auth.confirm` page,
///   so a refused submit goes back there with its message under `password`.
///
/// `impersonated` is the application's check: such a session gets `403`.
///
/// # Errors
///
/// `422` with `auth.confirm.failed` under `password` for a wrong or empty password and for an
/// actor without one; over the limit `429` with `Retry-After` for a JSON client and, for an
/// Inertia submit, the throttle message under `password`; `401` without a signed-in actor;
/// `403` when impersonated; provider and cache failures.
pub async fn confirm_password<U: Authenticatable>(
    request: &Request,
    auth: &Auth<U>,
    password: &Password,
    impersonated: bool,
    home: impl Into<LocalHref>,
) -> laravel::Result<Response> {
    let Some(user) = auth.user().await? else {
        return Err(laravel::abort_with(401, "Unauthenticated."));
    };
    if impersonated {
        return Err(crate::forbidden());
    }
    let client = Client::of(request);
    let actor = crate::two_factor::actor_key(&user)?;
    let attempts = PasswordAttempts::of(request, &user)?;
    if let Err(seconds) = attempts.reserve().await? {
        if client == Client::Json {
            return Ok(crate::too_many_attempts(seconds));
        }
        return Err(crate::invalid(&xitekit_core::validation_error(
            "password".to_owned(),
            crate::throttle_message(seconds),
        )));
    }
    let empty = password.as_str().is_empty();
    if empty || !auth.check_password(password).await? {
        return Err(crate::invalid(&xitekit_core::validation_error(
            "password".to_owned(),
            crate::tr(CONFIRM_FAILED_MESSAGE),
        )));
    }
    attempts.passed().await?;
    let login = crate::parent::login_secret(request, true)?.unwrap_or_default();
    let session = request.session()?;
    session.put(
        CONFIRMED_SESSION_KEY,
        Confirmed {
            actor: actor.clone(),
            login,
            at: laravel::now().timestamp().as_second(),
        },
    );
    let target = session
        .pull::<Intended>(INTENDED_SESSION_KEY)
        .filter(|intended| intended.actor == actor)
        .and_then(|intended| LocalHref::parse(intended.href).ok());
    if client == Client::Json {
        let mut response = StatusCode::NO_CONTENT.into_response();
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-store"),
        );
        return Ok(response);
    }
    let target = target.unwrap_or_else(|| home.into());
    Ok(Redirect::to(target.as_str())
        .status(StatusCode::SEE_OTHER)
        .into_response())
}

/// Forget the confirmation (D253 item 4); [`revoke_locked_states`](crate::revoke_locked_states)
/// calls it on every actor change.
pub(crate) fn end_login(session: &Session) {
    session.forget(CONFIRMED_SESSION_KEY);
    session.forget(INTENDED_SESSION_KEY);
}

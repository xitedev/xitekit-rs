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
use laravel::rate_limit::{self, Limit};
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

/// The session key of the confirmation: the actor it was made for and when (Unix seconds).
pub const CONFIRMED_SESSION_KEY: &str = "_xk_password_confirmed";

/// The session key of the page an Inertia visit goes back to once confirmed (D253 item 6).
const INTENDED_SESSION_KEY: &str = "_xk_password_intended";

/// The default window of a confirmation: three hours, laravel-rust's own default. Pass a
/// shorter one for secrets (D253 item 4).
pub const DEFAULT_CONFIRM_WINDOW: Duration = Duration::from_secs(3 * 60 * 60);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Confirmed {
    actor: serde_json::Value,
    at: i64,
}

/// Route middleware: lets a request through when the signed-in actor confirmed the password
/// within the window (D253), and otherwise
///
/// - answers a plain-JSON call ([`Client::Json`]) `423` with `X-Xitekit-Confirm: password`,
///   `Cache-Control: no-store` and `{"message": "Password confirmation required."}`, before the
///   route runs, whatever its `Accept`; the renderer asks for the password and sends the call
///   again;
/// - answers an Inertia visit or a document request `303 See Other` to the confirmation
///   [`page`](Self::page) (an `auth.confirm` form, [`xitekit_core::auth::confirm_password`]),
///   remembering where to go back: the visited URL of a `GET`, for a write the D40 `return`
///   query parameter when it is a local href, else the [`home`](Self::home). Never `Referer`.
///
/// A request without a signed-in actor gets `401`; put it behind the application's
/// authentication middleware. With [`impersonated`](Self::impersonated) an impersonated
/// session gets `403` (D253 item 2): never confirmed, never redirected.
///
/// ```no_run
/// # use laravel::prelude::*;
/// use std::time::Duration;
/// use xitekit_laravel_rust::confirm::RequirePassword;
///
/// # fn routes(route: &mut Router, store: laravel::http::Handler) {
/// route
///     .post("/_xk/form/api-keys", store)
///     .middleware(RequirePassword::within(Duration::from_secs(15 * 60)).page("/confirm-password"));
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct RequirePassword {
    within: Duration,
    page: LocalHref,
    home: LocalHref,
    guard: String,
    impersonated: Option<fn(&Request) -> bool>,
}

impl Default for RequirePassword {
    fn default() -> Self {
        Self::within(DEFAULT_CONFIRM_WINDOW)
    }
}

impl RequirePassword {
    /// A confirmation counts for `within` after it was made; the page is `/confirm-password`,
    /// home is `/`, the guard `web`.
    ///
    /// # Panics
    ///
    /// When `within` is under one second.
    #[must_use]
    pub fn within(within: Duration) -> Self {
        assert!(
            within >= Duration::from_secs(1),
            "RequirePassword: the window must be at least one second"
        );
        Self {
            within,
            page: LocalHref::from("/confirm-password"),
            home: LocalHref::from("/"),
            guard: "web".to_owned(),
            impersonated: None,
        }
    }

    /// The `auth.confirm` page that Inertia visits and documents are sent to.
    #[must_use]
    pub fn page(mut self, page: impl Into<LocalHref>) -> Self {
        self.page = page.into();
        self
    }

    /// Where an Inertia write goes back to once confirmed when it sent no `return`.
    #[must_use]
    pub fn home(mut self, home: impl Into<LocalHref>) -> Self {
        self.home = home.into();
        self
    }

    /// The session guard whose user is the actor (default `web`).
    #[must_use]
    pub fn guard(mut self, guard: impl Into<String>) -> Self {
        self.guard = guard.into();
        self
    }

    /// Tells an impersonated session, which gets `403` (D253 item 2).
    #[must_use]
    pub fn impersonated(mut self, check: fn(&Request) -> bool) -> Self {
        self.impersonated = Some(check);
        self
    }

    fn confirmed(&self, session: &Session, actor: &serde_json::Value) -> bool {
        let Some(confirmed) = session.get::<Confirmed>(CONFIRMED_SESSION_KEY) else {
            return false;
        };
        let age = laravel::now().timestamp().as_second() - confirmed.at;
        let window = i64::try_from(self.within.as_secs()).unwrap_or(i64::MAX);
        &confirmed.actor == actor && (0..window).contains(&age)
    }

    fn target(&self, request: &Request) -> LocalHref {
        if *request.method() == Method::GET {
            let uri = request.uri();
            let path = uri
                .path_and_query()
                .map_or_else(|| uri.path().to_owned(), |path| path.as_str().to_owned());
            if let Ok(href) = LocalHref::parse(path) {
                return href;
            }
        }
        query_return(request).unwrap_or_else(|| self.home.clone())
    }
}

/// The D40 `return` query parameter of `request`, when it is a local href.
fn query_return(request: &Request) -> Option<LocalHref> {
    let query = request.uri().query()?;
    url::form_urlencoded::parse(query.as_bytes())
        .find(|(key, _)| key == "return")
        .and_then(|(_, value)| LocalHref::parse(value.into_owned()).ok())
}

fn actor_of(session: &Session, guard: &str) -> Option<serde_json::Value> {
    session
        .get::<serde_json::Value>(&format!("_auth.{guard}.id"))
        .filter(|actor| !actor.is_null())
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
    let mut response = json_refusal(StatusCode::LOCKED, CONFIRM_REQUIRED_MESSAGE);
    response.headers_mut().insert(
        header::HeaderName::from_static(CONFIRM_HEADER),
        header::HeaderValue::from_static("password"),
    );
    response
}

impl Middleware for RequirePassword {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let session = request.session()?.clone();
        let client = Client::of(&request);
        let Some(actor) = actor_of(&session, &self.guard) else {
            return Ok(json_refusal(StatusCode::UNAUTHORIZED, "Unauthenticated."));
        };
        if self.impersonated.is_some_and(|check| check(&request)) {
            return Ok(json_refusal(
                StatusCode::FORBIDDEN,
                xitekit_core::forbidden().message.as_str(),
            ));
        }
        if self.confirmed(&session, &actor) {
            return Ok(next.run(request).await);
        }
        if client == Client::Json {
            return Ok(confirm_required());
        }
        session.put(INTENDED_SESSION_KEY, self.target(&request).as_str());
        Ok(Redirect::to(self.page.as_str())
            .status(StatusCode::SEE_OTHER)
            .into_response())
    }
}

/// The failed-password counter of `actor` (D253 item 5). Use the same key wherever the actor
/// types the current password (`profile.password`, `current_password` re-authentication), so
/// a stolen session gets one guessing budget.
#[must_use]
pub fn password_throttle_key(actor: &impl std::fmt::Display) -> String {
    format!("xitekit-password:{actor}")
}

/// The suggested limit of failed passwords: 5 a minute (D253 item 5).
#[must_use]
pub fn default_password_limit() -> Limit {
    Limit::per_minute(5)
}

/// `POST /_xk/auth/confirm-password` (D253 item 3) for the signed-in actor of `auth`: checks
/// `password` under the actor's failed-password counter (`limit`, see
/// [`password_throttle_key`]), remembers the confirmation for this actor and login session, and
/// answers
///
/// - a plain-JSON call `204` with `Cache-Control: no-store`;
/// - an Inertia submit (put the route behind [`PageForm`](crate::PageForm) with
///   `on_throttle("password")`) `303 See Other` to the page [`RequirePassword`] remembered, else
///   `home`.
///
/// Answer an impersonated session `403` before calling it.
///
/// ```no_run
/// use laravel::auth::Auth;
/// use laravel::hash::Password;
/// use laravel::prelude::*;
/// use xitekit_laravel_rust::confirm;
/// # #[derive(Debug, Clone)] struct User;
/// # fn _f() {}
/// # async fn handler<U: laravel::auth::Authenticatable>(request: Request, auth: Auth<U>, password: Password) -> laravel::Result<Response> {
/// confirm::confirm_password(&request, &auth, &password, confirm::default_password_limit(), "/").await
/// # }
/// ```
///
/// # Errors
///
/// `422` with `auth.confirm.failed` under `password` for a wrong password (and for an actor
/// without one); `TooManyAttempts` over the limit (`429`, or the `303` of
/// [`PageForm`](crate::PageForm)); `401` without a signed-in actor.
pub async fn confirm_password<U: Authenticatable>(
    request: &Request,
    auth: &Auth<U>,
    password: &Password,
    limit: Limit,
    home: impl Into<LocalHref>,
) -> laravel::Result<Response> {
    let Some(id) = auth.id().await? else {
        return Ok(json_refusal(StatusCode::UNAUTHORIZED, "Unauthenticated."));
    };
    let actor =
        serde_json::to_value(&id).map_err(|error| laravel::Error::msg(error.to_string()))?;
    let key = password_throttle_key(&actor);
    rate_limit::check(&key, limit).await??;
    if auth.confirm_password(password).await.is_err() {
        rate_limit::hit(&key, limit).await?;
        return Err(crate::invalid(&xitekit_core::validation_error(
            "password".to_owned(),
            crate::tr(CONFIRM_FAILED_MESSAGE),
        )));
    }
    rate_limit::clear(&key).await?;
    let session = request.session()?;
    session.put(
        CONFIRMED_SESSION_KEY,
        Confirmed {
            actor,
            at: laravel::now().timestamp().as_second(),
        },
    );
    if Client::of(request) == Client::Json {
        let mut response = StatusCode::NO_CONTENT.into_response();
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-store"),
        );
        return Ok(response);
    }
    let target = session
        .pull::<String>(INTENDED_SESSION_KEY)
        .and_then(|href| LocalHref::parse(href).ok())
        .unwrap_or_else(|| home.into());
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

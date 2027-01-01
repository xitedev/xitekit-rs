//! The registry of active sign-ins and the `profile.sessions` page (D254): [`SignIns`].
//!
//! laravel-rust 0.7 keeps a session per browser but, in Redis, no list of them by user and no
//! way to end one. The registry adds both beside the session: a random handle in the session
//! and one entry under it in a [`SignInStore`]. Each request of a signed-in session looks its
//! entry up before the handler runs; no entry means that the sign-in was ended.
//!
//! Wiring: see [`SignIns`]; the guide is `docs/guide/auth.md`, "Active sign-ins".

mod agent;
#[cfg(feature = "sign-ins-redis")]
mod redis;
mod store;

use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use laravel::auth::{Auth, Authenticatable};
use laravel::http::{IntoResponse, Json, Method, Next, Request, Response, StatusCode};
use laravel::session::Session;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use xitekit_core::auth::{
    self as core_auth, McpReauth, SessionsResponse, SessionsState, SignIn, SignInClient,
};
use xitekit_core::{Form, LocalHref};

pub use agent::classify_user_agent;
#[cfg(feature = "sign-ins-redis")]
pub use redis::RedisSignIns;
pub use store::{MemorySignIns, SignInStore, StoreFuture};

use crate::Client;
use crate::idle::{IDLE_SESSION_KEY, IdleTimeout};
use crate::two_factor::{
    REMEMBER_WEB_COOKIE, TwoFactor, TwoFactorStore, constant_time_eq, keyed_hex, no_store,
    read_values,
};

/// The session key of the registry's handle. A secret: it is in the session and the store only.
pub(crate) const HANDLE_KEY: &str = "_xk_sign_in";
/// The session key of the `web` guard's user id in laravel-rust 0.7
/// (`laravel-rust-http-0.7.0/src/session/mod.rs`); `tests/sign_ins.rs` fails if it changes.
const USER_ID_KEY: &str = "_auth.web.id";
/// How recent a sign-in re-authenticates an actor without password and second factor.
const SIGNIN_SECONDS: i64 = 5 * 60;
/// How often an entry is written at most while nothing else changes.
const WRITE_SECONDS: i64 = 60;
/// How much longer than its session an entry lives.
const ENTRY_MARGIN: Duration = Duration::from_secs(5 * 60);
/// How much longer than its session the marker of an ended sign-in lives.
const CLOSED_MARGIN: Duration = Duration::from_secs(60 * 60);
/// The message under `reauth` for a sign-in that is not recent
/// (`auth.profile.sessions.signin_again`).
pub const SIGNIN_AGAIN_MESSAGE: &str = "Sign in again to confirm it's you, then try again.";

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
type EndedHook<U> = Box<dyn Fn(U, SignInsEnded) -> BoxFuture<laravel::Result<()>> + Send + Sync>;
type PlaceHook = Box<dyn Fn(IpAddr) -> Option<String> + Send + Sync>;
type RotateHook<U> = Box<dyn Fn(U, String) -> BoxFuture<laravel::Result<U>> + Send + Sync>;

/// Left in the request's extensions: this request runs under the registry, whose kind of account
/// is the text.
#[derive(Debug, Clone)]
pub(crate) struct Registered(pub(crate) String);

/// The key of digests that must outlive a new `APP_KEY`. It is not a secret: the digests are
/// in an entry, which the application's key encrypts, or name an actor, or are the handle of a
/// session from before the registry, as unguessable as its session id.
const DIGEST_KEY: &[u8] = b"xitekit.sign-ins";

/// What was ended, for [`SignIns::on_ended`]: nothing that identifies a session.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SignInsEnded {
    /// Every sign-in but the one that asked, the ones in no list included.
    pub others: bool,
    /// The ended sign-ins that were in the list.
    pub sign_ins: Vec<EndedSignIn>,
}

/// One ended sign-in of [`SignInsEnded`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct EndedSignIn {
    /// Its browser.
    pub client: SignInClient,
    /// Its last address.
    pub address: Option<IpAddr>,
}

/// Whether the application offers remember-me, and how its tokens are replaced.
///
/// An ended browser with a valid remember-me cookie would sign itself in again, so ending a
/// sign-in replaces the user's remember token: the cookies of the other devices stop working
/// (their sessions go on), and the browser that asked gets a new one if it had one.
pub struct RememberMe<U> {
    rotate: Option<RotateHook<U>>,
}

impl<U: Authenticatable> RememberMe<U> {
    /// The application has no remember-me: no sign-in form offers it and no code calls
    /// `remember(true)`. With remember-me in use this statement is a security hole: an ended
    /// browser comes back.
    #[must_use]
    pub fn never() -> Self {
        Self { rotate: None }
    }

    /// Store a new remember token: `rotate` gets the user and the token, stores it as
    /// `UserProvider::update_remember_token` does, and returns the user read again.
    #[must_use]
    pub fn rotated_by<F, Fut>(rotate: F) -> Self
    where
        F: Fn(U, String) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<U>> + Send + 'static,
    {
        Self {
            rotate: Some(Box::new(move |user, token| Box::pin(rotate(user, token)))),
        }
    }
}

impl<U> std::fmt::Debug for RememberMe<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RememberMe")
            .field("rotates", &self.rotate.is_some())
            .finish()
    }
}

/// The application's second factor, as the `profile.sessions` calls need it: a
/// [`TwoFactor`], or [`NoSecondFactor`].
pub trait SecondFactor<U: Authenticatable>: sealed::Sealed + Send + Sync {
    #[doc(hidden)]
    fn enrolled(&self, user: &U) -> impl Future<Output = laravel::Result<bool>> + Send;
    #[doc(hidden)]
    fn check_code(
        &self,
        request: &Request,
        user: &U,
        values: &Map<String, Value>,
    ) -> impl Future<Output = laravel::Result<Result<(), Response>>> + Send;
    #[doc(hidden)]
    fn end_others(
        &self,
        request: &Request,
        user: &U,
    ) -> impl Future<Output = laravel::Result<FinishResponse>> + Send;
    /// One sign-in of `user` ends: no remembered device skips the second factor any more, and
    /// this browser's remember-me follows from `user` to `fresh`, who has the new token.
    #[doc(hidden)]
    fn end_one(
        &self,
        request: &Request,
        user: &U,
        fresh: &U,
    ) -> impl Future<Output = laravel::Result<FinishResponse>> + Send;
}

#[doc(hidden)]
pub type FinishResponse = Box<dyn FnOnce(Response) -> Response + Send>;

mod sealed {
    pub trait Sealed {}
    impl<U: laravel::auth::Authenticatable, S: crate::two_factor::TwoFactorStore<U>> Sealed
        for crate::two_factor::TwoFactor<U, S>
    {
    }
    impl Sealed for super::NoSecondFactor {}
}

/// An application without two-factor sign-in.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoSecondFactor;

impl<U: Authenticatable> SecondFactor<U> for NoSecondFactor {
    async fn enrolled(&self, _: &U) -> laravel::Result<bool> {
        Ok(false)
    }

    async fn check_code(
        &self,
        _: &Request,
        _: &U,
        _: &Map<String, Value>,
    ) -> laravel::Result<Result<(), Response>> {
        Ok(Err(error_body(StatusCode::FORBIDDEN, "Forbidden")))
    }

    async fn end_others(&self, _: &Request, _: &U) -> laravel::Result<FinishResponse> {
        Ok(Box::new(|response| response))
    }

    async fn end_one(&self, _: &Request, _: &U, _: &U) -> laravel::Result<FinishResponse> {
        Ok(Box::new(|response| response))
    }
}

impl<U: Authenticatable, S: TwoFactorStore<U>> SecondFactor<U> for TwoFactor<U, S> {
    async fn enrolled(&self, user: &U) -> laravel::Result<bool> {
        Ok(self.store().enrollment(user).await?.is_some())
    }

    async fn check_code(
        &self,
        request: &Request,
        user: &U,
        values: &Map<String, Value>,
    ) -> laravel::Result<Result<(), Response>> {
        Ok(
            match self.check_settings_code(request, user, values).await? {
                Some(checked) => checked,
                // Two-factor went off since the page was loaded.
                None => Err(error_body(StatusCode::FORBIDDEN, "Forbidden")),
            },
        )
    }

    async fn end_others(&self, request: &Request, user: &U) -> laravel::Result<FinishResponse> {
        Ok(Box::new(self.new_generation(request, user).await?))
    }

    async fn end_one(
        &self,
        request: &Request,
        user: &U,
        fresh: &U,
    ) -> laravel::Result<FinishResponse> {
        Ok(Box::new(self.one_ended(request, user, fresh).await?))
    }
}

/// One sign-in in the store, encrypted there. Names instead of the user agent, a keyed digest
/// instead of the password hash.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    owner: String,
    /// The name on the page.
    id: String,
    signed_in_at: Option<i64>,
    /// The actor proved who they are when it began (not a remember-me cookie).
    proved: bool,
    last_active_at: i64,
    written_at: i64,
    address: Option<IpAddr>,
    client: SignInClient,
    /// `None` while the registry has not seen the actor itself: a session from before it.
    password: Option<String>,
}

impl Entry {
    fn ended(&self) -> EndedSignIn {
        EndedSignIn {
            client: self.client.clone(),
            address: self.address,
        }
    }
}

/// The request as the registry needs it after the handler took it.
#[derive(Clone)]
struct Seen {
    address: Option<IpAddr>,
    client: SignInClient,
    precognitive: bool,
    /// Nobody came in by a remember-me cookie in this request.
    proved: bool,
    now: i64,
}

/// A sign-in found before the handler ran.
struct Held {
    handle: String,
    entry: Entry,
    user_id: Value,
    impersonated: bool,
}

enum Found {
    /// Nobody is signed in, or only since this request (a remember-me cookie).
    Guest,
    Held(Box<Held>),
    Ended,
}

/// The registry of active sign-ins of the signed-in users `U` (D254): a list of the actor's own
/// sign-ins on a `profile.sessions` page, "end this one" and "sign out everywhere else".
///
/// ```no_run
/// # mod app {
/// # use laravel::hash::PasswordHash;
/// # #[derive(Clone)] pub struct User { pub id: i64 }
/// # impl laravel::auth::Authenticatable for User {
/// #     type Id = i64;
/// #     fn auth_id(&self) -> i64 { self.id }
/// #     fn auth_password(&self) -> Option<&PasswordHash> { None }
/// #     fn remember_token(&self) -> Option<&str> { None }
/// # }
/// # }
/// # use app::User;
/// # fn store() -> xitekit_laravel_rust::sign_ins::MemorySignIns { Default::default() }
/// use std::time::Duration;
/// use laravel::auth::Auth;
/// use laravel::container::Inject;
/// use laravel::prelude::*;
/// use laravel::http::{Next, Request, Response};
/// use xitekit_laravel_rust::IdleTimeout;
/// use xitekit_laravel_rust::sign_ins::{RememberMe, SignIns};
///
/// fn idle() -> IdleTimeout {
///     IdleTimeout::new(Duration::from_secs(30 * 60)).login_page("/login")
/// }
///
/// // One instance for the application (`app.instance(sign_ins())`).
/// fn sign_ins() -> SignIns<User> {
///     // `store()`: `RedisSignIns` (feature `sign-ins-redis`) beside Redis sessions.
///     SignIns::new(store(), RememberMe::never(), |_session| None).idle(idle())
/// }
///
/// #[laravel::http::middleware]
/// async fn registry(
///     auth: Auth<User>,
///     sign_ins: Inject<SignIns<User>>,
///     request: Request,
///     next: Next,
/// ) -> laravel::Result<Response> {
///     sign_ins.handle(&auth, request, next).await
/// }
///
/// Application::configure().with_middleware(|middleware, _| {
///     middleware.web(|web| {
///         // web.append(inertia::middleware(HandleInertiaRequests));
///         web.append(registry);
///         web.append(idle());
///         // web.append(two_factor::guard);
///     });
/// });
/// ```
///
/// **Order.** Inside `StartSession` and Inertia's middleware (it answers Inertia visits through
/// it), outside [`IdleTimeout`], the two-factor guard and every other middleware that ends
/// sessions, so that it sees them end.
///
/// **What ends a sign-in** besides the two actions, and takes it from the list: a sign-out, the
/// idle end, a changed password (this browser stays, the others go), two-factor turned on and a
/// provider linked or unlinked (tell [`TwoFactor::sign_ins`](TwoFactor::sign_ins)). An ended
/// sign-in gets the answer of [`IdleTimeout`] at its next request and loses its remember-me
/// cookies. A request already running ends normally and cannot bring it back.
///
/// **Closed when in doubt.** No entry, an unreadable one or one of another user ends the
/// session; a store that does not answer fails the request before the handler runs.
///
/// Sessions from before the registry are taken in at their next request; nobody is signed out.
///
/// The `cookie` session driver keeps the session in the browser, where an ended one lives on:
/// with it every request of a signed-in session fails.
pub struct SignIns<U>(Arc<Inner<U>>);

struct Inner<U> {
    store: Box<dyn SignInStore>,
    remember: RememberMe<U>,
    impersonator: fn(&Session) -> Option<Value>,
    answer: IdleTimeout,
    idle: bool,
    max_age: Option<Duration>,
    access_href: Option<LocalHref>,
    user_type: String,
    private_addresses: bool,
    on_ended: Option<EndedHook<U>>,
    place: Option<PlaceHook>,
}

impl<U> Clone for SignIns<U> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<U> std::fmt::Debug for SignIns<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignIns").finish_non_exhaustive()
    }
}

impl<U: Authenticatable> SignIns<U> {
    /// A registry in `store`.
    ///
    /// `impersonator` names who really holds an impersonating session: the id of the
    /// impersonator, as it serializes, which the application keeps in the session while it
    /// impersonates; `|_| None` when it never does. Such a session stays the impersonator's
    /// sign-in, in their list and ended by them, and it does not reach the page or the calls.
    /// An application that impersonates and answers `None` here shows the impersonator's
    /// browser to the impersonated user and lets the impersonator's ended session go back.
    #[must_use]
    pub fn new(
        store: impl SignInStore,
        remember: RememberMe<U>,
        impersonator: fn(&Session) -> Option<Value>,
    ) -> Self {
        Self(Arc::new(Inner {
            store: Box::new(store),
            remember,
            impersonator,
            answer: IdleTimeout::new(Duration::from_secs(24 * 60 * 60)),
            idle: false,
            max_age: None,
            access_href: None,
            user_type: "user".to_owned(),
            private_addresses: false,
            on_ended: None,
            place: None,
        }))
    }

    /// Changes the configuration; before the registry is shared.
    fn with(mut self, change: impl FnOnce(&mut Inner<U>)) -> Self {
        let inner = Arc::get_mut(&mut self.0)
            .expect("SignIns: configure the registry before it is cloned or shared");
        change(inner);
        self
    }

    /// The application's idle window, the same as its [`IdleTimeout`] middleware. The list then
    /// counts activity as it does (background polls do not) and leaves out sign-ins past the
    /// window, and an ended sign-in goes to its login page. What the list leaves out is ended.
    /// Without it every request is activity and the login page is `/login`.
    ///
    /// # Panics
    ///
    /// This and every other setting: when the registry was cloned already.
    #[must_use]
    pub fn idle(self, idle: IdleTimeout) -> Self {
        self.with(|inner| {
            inner.answer = idle;
            inner.idle = true;
        })
    }

    /// The longest a sign-in lasts in this application. The list leaves older ones out and ends
    /// them; that no request of theirs passes before somebody looks is up to the application's own
    /// middleware. Applications that share a store need the same limit and idle window.
    #[must_use]
    pub fn max_age(self, max_age: Duration) -> Self {
        self.with(|inner| inner.max_age = Some(max_age))
    }

    /// The page where the actor manages access tokens and connected agents, which ending a
    /// sign-in does not touch.
    #[must_use]
    pub fn access_href(self, href: impl Into<LocalHref>) -> Self {
        let href = href.into();
        self.with(|inner| inner.access_href = Some(href))
    }

    /// The kind of account `U` is (default `user`). Two kinds of account whose ids may be equal
    /// need two names when they share one store.
    #[must_use]
    pub fn user_type(self, user_type: impl Into<String>) -> Self {
        let user_type = user_type.into();
        self.with(|inner| inner.user_type = user_type)
    }

    /// Keep and show private addresses too (`10.0.0.0/8`, `fd00::/8` and the like), for an
    /// application whose users are in the same network. By default they are left out: behind a
    /// proxy that is not trusted the address is the proxy's.
    #[must_use]
    pub fn private_addresses(self) -> Self {
        self.with(|inner| inner.private_addresses = true)
    }

    /// Called after sign-ins of a user were ended by one of the two actions, by a new password
    /// or by [`TwoFactor`]: for the application's audit, and to close the user's open websocket
    /// connections, which the registry does not reach. A failure is logged; the sign-ins stay
    /// ended.
    #[must_use]
    pub fn on_ended<F, Fut>(self, hook: F) -> Self
    where
        F: Fn(U, SignInsEnded) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        self.with(|inner| {
            inner.on_ended = Some(Box::new(move |user, ended| Box::pin(hook(user, ended))));
        })
    }

    /// Where an address is, as the application words it, such as `Kyiv, Ukraine`. Called for
    /// each row of the list; ask a local database, not another service.
    #[must_use]
    pub fn place<F>(self, place: F) -> Self
    where
        F: Fn(IpAddr) -> Option<String> + Send + Sync + 'static,
    {
        self.with(|inner| inner.place = Some(Box::new(place)))
    }

    // ---------------------------------------------------------------------------------------
    // The middleware
    // ---------------------------------------------------------------------------------------

    /// The middleware body (see the example on [`SignIns`]): refuses a request of an ended
    /// sign-in before the handler runs, and keeps the entry after it.
    ///
    /// # Errors
    ///
    /// Store, session and provider failures, and the `cookie` session driver.
    pub async fn handle(
        &self,
        auth: &Auth<U>,
        mut request: Request,
        next: Next,
    ) -> laravel::Result<Response> {
        let session = request.session()?.clone();
        let client = Client::of(&request);
        let read_only = matches!(*request.method(), Method::GET | Method::HEAD);
        let seen = self.seen(&request);
        let held = match self.find(&request, &session, &seen).await? {
            Found::Ended => return self.0.answer.end(&session, client, read_only),
            Found::Guest => {
                session.forget(HANDLE_KEY);
                None
            }
            Found::Held(held) => {
                // Before the handler: a parallel request may change the password while it runs,
                // and the guard would then judge this session by the old one.
                auth.user().await?;
                Some(*held)
            }
        };
        // A remember-me cookie proves nothing, also when the handler signs the same user in.
        let proved = held.is_some()
            || request.cookie(REMEMBER_WEB_COOKIE).is_none()
            || !auth.via_remember().await?;
        let seen = Seen { proved, ..seen };
        request
            .extensions_mut()
            .insert(Registered(self.0.user_type.clone()));
        let response = next.run(request).await;
        if self.keep(auth, &session, held, &seen).await? {
            Ok(response)
        } else {
            self.0.answer.end(&session, client, read_only)
        }
    }

    fn seen(&self, request: &Request) -> Seen {
        let address = request.ip().to_canonical();
        Seen {
            address: (self.0.private_addresses && !address.is_unspecified() || is_public(address))
                .then_some(address),
            client: classify_user_agent(request.header("user-agent").unwrap_or("")),
            precognitive: request.is_precognitive(),
            proved: true,
            now: now(),
        }
    }

    /// The actor whose sign-in a session of `user_id` is: the impersonator, or the user.
    fn owner(&self, session: &Session, user_id: &Value) -> laravel::Result<(String, bool)> {
        let impersonator = (self.0.impersonator)(session);
        let actor = impersonator.as_ref().unwrap_or(user_id);
        Ok((self.owner_of(actor)?, impersonator.is_some()))
    }

    fn owner_of(&self, actor: &Value) -> laravel::Result<String> {
        Ok(keyed_hex(
            DIGEST_KEY,
            &[
                b"sign-in-owner",
                self.0.user_type.as_bytes(),
                actor.to_string().as_bytes(),
            ],
        ))
    }

    /// The sign-in of this session, before the handler.
    async fn find(
        &self,
        request: &Request,
        session: &Session,
        seen: &Seen,
    ) -> laravel::Result<Found> {
        let Some(user_id) = user_id(session) else {
            return Ok(Found::Guest);
        };
        kept_by_the_server()?;
        let (owner, impersonated) = self.owner(session, &user_id)?;
        if let Some(handle) = session.get::<String>(HANDLE_KEY) {
            return Ok(match self.entry(&handle).await? {
                Some(entry) if entry.owner == owner => Found::Held(Box::new(Held {
                    handle,
                    entry,
                    user_id,
                    impersonated,
                })),
                _ => Found::Ended,
            });
        }
        let id = session.id();
        if request.cookie(&laravel::config().session.cookie) != Some(id.clone()) {
            // The session got its user in this request, from a remember-me cookie that the
            // CSRF check asked for: a new sign-in.
            return Ok(Found::Guest);
        }
        // A session from before the registry, or one that an older version saved again without
        // its handle. Its handle follows from the session id, so parallel first requests make
        // one entry.
        if impersonated {
            // Whose password it depends on is unknown here: the impersonator signs in again.
            return Ok(Found::Ended);
        }
        let handle = keyed_hex(DIGEST_KEY, &[b"sign-in-handle", id.as_bytes()]);
        let known = self.entry(&handle).await?;
        let entry = match known {
            Some(entry) if entry.owner == owner => entry,
            Some(_) => return Ok(Found::Ended),
            None => {
                if self.0.store.closed(&handle).await?
                    || self.0.store.unlisted_closed(&owner).await?
                {
                    return Ok(Found::Ended);
                }
                let last_active = session
                    .get::<i64>(IDLE_SESSION_KEY)
                    .filter(|_| self.0.idle)
                    .unwrap_or(seen.now);
                let entry = Entry {
                    owner: owner.clone(),
                    id: random_id()?,
                    signed_in_at: None,
                    proved: false,
                    last_active_at: last_active,
                    written_at: seen.now,
                    address: seen.address,
                    client: seen.client.clone(),
                    password: None,
                };
                let written = self
                    .0
                    .store
                    .create(&owner, &handle, seal(&entry)?, entry_ttl())
                    .await?;
                // Looked up again: it may have been ended between the first look and the write.
                if self.0.store.closed(&handle).await?
                    || (written && self.0.store.unlisted_closed(&owner).await?)
                {
                    self.0.store.remove(&owner, &handle).await?;
                    return Ok(Found::Ended);
                }
                if written {
                    entry
                } else {
                    match self.entry(&handle).await? {
                        Some(entry) if entry.owner == owner => entry,
                        _ => return Ok(Found::Ended),
                    }
                }
            }
        };
        session.put(HANDLE_KEY, &handle);
        Ok(Found::Held(Box::new(Held {
            handle,
            entry,
            user_id,
            impersonated,
        })))
    }

    /// Bring the registry in line with the session after the handler; `false` when the session
    /// must end now.
    async fn keep(
        &self,
        auth: &Auth<U>,
        session: &Session,
        held: Option<Held>,
        seen: &Seen,
    ) -> laravel::Result<bool> {
        // The user the guard accepts, not the id in the session: a stale password fingerprint
        // ends the session here.
        let user = match user_id(session) {
            Some(_) => auth.user().await?,
            None => None,
        };
        let (Some(user), Some(now_id)) = (user, user_id(session)) else {
            if let Some(held) = held {
                self.close(&held.entry.owner, &held.handle).await?;
            }
            session.forget(HANDLE_KEY);
            return Ok(true);
        };
        kept_by_the_server()?;
        let (owner, impersonated) = self.owner(session, &now_id)?;
        let mut handle = session.get::<String>(HANDLE_KEY);
        if let Some(held) = &held
            && handle.is_none()
            && held.entry.owner == owner
            && (impersonated || held.impersonated)
        {
            // The application emptied the session to begin or to end an impersonation: still the
            // same sign-in, with its proof and its password tries (D254 item 4).
            session.put(HANDLE_KEY, &held.handle);
            handle = Some(held.handle.clone());
        }
        match held {
            Some(held)
                if held.entry.owner == owner && handle.as_deref() == Some(held.handle.as_str()) =>
            {
                self.refresh(&user, session, held, &now_id, impersonated, seen)
                    .await
            }
            held => {
                if let Some(held) = held {
                    self.close(&held.entry.owner, &held.handle).await?;
                    if handle.as_deref() == Some(held.handle.as_str()) {
                        session.forget(HANDLE_KEY);
                    }
                }
                if impersonated {
                    // An impersonation begins in the sign-in of its impersonator. This one would be
                    // a sign-in in nobody's list.
                    tracing::error!(
                        "SignIns: an impersonation must begin in a session its impersonator is \
                         signed in with, and the `impersonator` function must return that user's \
                         `auth_id` as it serializes; the session ends"
                    );
                    return Ok(false);
                }
                // A precognitive request is not saved: its session does not exist.
                if !seen.precognitive && session.get::<String>(HANDLE_KEY).is_none() {
                    self.register(auth, session, &user, owner, impersonated, seen)
                        .await?;
                }
                Ok(true)
            }
        }
    }

    /// A new sign-in: its handle and entry.
    async fn register(
        &self,
        auth: &Auth<U>,
        session: &Session,
        user: &U,
        owner: String,
        impersonated: bool,
        seen: &Seen,
    ) -> laravel::Result<(String, Entry)> {
        let handle = random_id()?;
        let password = (!impersonated).then(|| password_digest(user)).transpose()?;
        let entry = Entry {
            owner: owner.clone(),
            id: random_id()?,
            signed_in_at: Some(seen.now),
            proved: !impersonated && seen.proved && !auth.via_remember().await?,
            last_active_at: seen.now,
            written_at: seen.now,
            address: seen.address,
            client: seen.client.clone(),
            password: password.clone(),
        };
        // First in the session: should the store fail now, the session has a handle without an
        // entry and is over, never one the list does not show.
        session.put(HANDLE_KEY, &handle);
        if !self
            .0
            .store
            .create(&owner, &handle, seal(&entry)?, entry_ttl())
            .await?
        {
            return Err(laravel::Error::msg("SignIns: a handle was not free"));
        }
        // Sign-ins that an earlier password opened are over (the guard refuses them); an
        // impersonating one has no guard that would.
        if let Some(password) = &password {
            self.living(&owner, &handle, user, password, seen.now)
                .await?;
        }
        Ok((handle, entry))
    }

    /// The same sign-in after another request; `false` when it must end.
    async fn refresh(
        &self,
        user: &U,
        session: &Session,
        held: Held,
        now_id: &Value,
        impersonated: bool,
        seen: &Seen,
    ) -> laravel::Result<bool> {
        let Held {
            handle,
            entry: before,
            user_id: before_id,
            impersonated: was_impersonated,
        } = held;
        let digest = if impersonated {
            None
        } else {
            Some(password_digest(user)?)
        };
        let changed = digest
            .as_ref()
            .is_some_and(|digest| before.password.as_ref().is_some_and(|p| p != digest));
        if changed && (was_impersonated || before_id != *now_id) {
            // Back from an impersonation, and the impersonator has another password by now:
            // this sign-in ended with the old one.
            self.close(&before.owner, &handle).await?;
            return Ok(false);
        }
        let last_active = if self.0.idle {
            session
                .get::<i64>(IDLE_SESSION_KEY)
                .unwrap_or(before.last_active_at)
        } else {
            seen.now
        };
        let learned = digest.is_some() && before.password != digest;
        let due = seen.now.saturating_sub(before.written_at) >= WRITE_SECONDS
            || last_active.saturating_sub(before.last_active_at) >= WRITE_SECONDS;
        if learned || due {
            // Read again: a parallel request may have written since, and only what this request
            // knows better may change. Gone means ended meanwhile, and it stays ended.
            if let Some(mut entry) = self.entry(&handle).await?
                && entry.owner == before.owner
            {
                entry.last_active_at = entry.last_active_at.max(last_active);
                entry.written_at = seen.now;
                entry.address = seen.address;
                entry.client = seen.client.clone();
                if learned {
                    entry.password = digest;
                }
                self.0
                    .store
                    .update(&entry.owner, &handle, seal(&entry)?, entry_ttl())
                    .await?;
            }
        }
        if changed {
            // A new password: this browser stays, every other sign-in is over.
            let ended = self.end_all_but(&before.owner, &handle).await?;
            if !ended.is_empty() {
                self.report(user, true, ended).await;
            }
        }
        Ok(true)
    }

    async fn entry(&self, handle: &str) -> laravel::Result<Option<Entry>> {
        Ok(self
            .0
            .store
            .entry(handle)
            .await?
            .and_then(|sealed| open(&sealed)))
    }

    /// The readable entries of `owner`.
    async fn entries(&self, owner: &str) -> laravel::Result<Vec<(String, Entry)>> {
        let mut entries = Vec::new();
        for handle in self.0.store.handles(owner).await? {
            if let Some(entry) = self.entry(&handle).await?
                && entry.owner == owner
            {
                entries.push((handle, entry));
            }
        }
        Ok(entries)
    }

    /// The entries of `owner` but the one under `keep`. Those that are over without having said
    /// so are closed now, so that none is alive and hidden: an old password (told to
    /// [`on_ended`](Self::on_ended)), the idle window, the age limit.
    async fn living(
        &self,
        owner: &str,
        keep: &str,
        user: &U,
        password: &str,
        now: i64,
    ) -> laravel::Result<Vec<(String, Entry)>> {
        let mut living = Vec::new();
        let mut ended = Vec::new();
        for (handle, entry) in self.entries(owner).await? {
            if handle == keep {
                continue;
            }
            if entry.password.as_ref().is_some_and(|p| p != password) {
                self.close(owner, &handle).await?;
                ended.push(entry.ended());
            } else if self.over(&entry, now) {
                self.close(owner, &handle).await?;
            } else {
                living.push((handle, entry));
            }
        }
        if !ended.is_empty() {
            self.report(user, false, ended).await;
        }
        Ok(living)
    }

    /// End the sign-in under `handle`: the marker first, so a request that is running cannot
    /// make the entry again after it is deleted.
    async fn close(&self, owner: &str, handle: &str) -> laravel::Result<()> {
        self.0.store.close(handle, closed_ttl()).await?;
        self.0.store.remove(owner, handle).await
    }

    async fn end_all_but(&self, owner: &str, keep: &str) -> laravel::Result<Vec<EndedSignIn>> {
        let mut ended = Vec::new();
        for handle in self.0.store.handles(owner).await? {
            if handle == keep {
                continue;
            }
            let entry = self.entry(&handle).await?;
            self.close(owner, &handle).await?;
            ended.extend(entry.as_ref().map(Entry::ended));
        }
        Ok(ended)
    }

    async fn report(&self, user: &U, others: bool, sign_ins: Vec<EndedSignIn>) {
        if let Some(hook) = &self.0.on_ended
            && let Err(error) = hook(user.clone(), SignInsEnded { others, sign_ins }).await
        {
            tracing::error!(%error, "the hook of ended sign-ins failed");
        }
    }

    /// For [`TwoFactor`]: every sign-in of `user` but this session's is over.
    pub(crate) async fn others_ended(&self, request: &Request, user: &U) -> laravel::Result<()> {
        let session = request.session()?;
        let Some(user_id) = user_id(session) else {
            return Ok(());
        };
        let (owner, _) = self.owner(session, &user_id)?;
        if owner != self.owner_of(&serde_json::to_value(user.auth_id())?)? {
            return Ok(());
        }
        let handle = session.get::<String>(HANDLE_KEY).unwrap_or_default();
        self.0.store.close_unlisted(&owner, closed_ttl()).await?;
        let ended = self.end_all_but(&owner, &handle).await?;
        if !ended.is_empty() {
            self.report(user, true, ended).await;
        }
        Ok(())
    }

    // ---------------------------------------------------------------------------------------
    // The page and its calls
    // ---------------------------------------------------------------------------------------

    pub(crate) fn impersonated(&self, request: &Request) -> laravel::Result<bool> {
        Ok((self.0.impersonator)(request.session()?).is_some())
    }

    /// The handle and the entry of this request's own sign-in, made now when the request itself
    /// signed the user in (a remember-me cookie).
    async fn current(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
    ) -> laravel::Result<(String, Entry)> {
        if request.extension::<Registered>().is_none() {
            return Err(laravel::Error::msg(
                "SignIns: this route is not behind the registry's middleware",
            ));
        }
        let session = request.session()?;
        let owner = self.owner_of(&serde_json::to_value(user.auth_id())?)?;
        if let Some(handle) = session.get::<String>(HANDLE_KEY) {
            return match self.entry(&handle).await? {
                Some(entry) if entry.owner == owner => Ok((handle, entry)),
                _ => Err(laravel::abort_with(401, "Unauthenticated.")),
            };
        }
        self.register(auth, session, user, owner, false, &self.seen(request))
            .await
    }

    /// The `profile.sessions` state of the signed-in actor (D254 item 2): their own sign-ins,
    /// this one first. Sign-ins that are over without having said so (an old password, the idle
    /// window, [`max_age`](Self::max_age)) are left out and closed.
    ///
    /// # Errors
    ///
    /// Store failures; a route outside the registry's middleware.
    pub async fn state(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
        second_factor: &impl SecondFactor<U>,
    ) -> laravel::Result<SessionsState> {
        let (handle, current) = self.current(request, auth, user).await?;
        let mut others: Vec<Entry> = self
            .living(
                &current.owner,
                &handle,
                user,
                &password_digest(user)?,
                now(),
            )
            .await?
            .into_iter()
            .map(|(_, entry)| entry)
            .collect();
        others.sort_by(|a, b| {
            b.last_active_at
                .cmp(&a.last_active_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        let mut state = SessionsState::new(
            reauth_kind(second_factor, user).await?,
            self.wire(&current)?,
            others
                .iter()
                .map(|entry| self.wire(entry))
                .collect::<laravel::Result<_>>()?,
        );
        state.access_href.clone_from(&self.0.access_href);
        Ok(state)
    }

    /// Whether the idle window or the application's age limit ended `entry` already.
    fn over(&self, entry: &Entry, now: i64) -> bool {
        let past = |at: i64, limit: Duration, margin: i64| {
            let limit = i64::try_from(limit.as_secs()).unwrap_or(i64::MAX / 2);
            now.saturating_sub(at) > limit.saturating_add(margin)
        };
        // The entry's last activity may be a minute behind the session's.
        (self.0.idle && past(entry.last_active_at, self.0.answer.window(), WRITE_SECONDS))
            || self.0.max_age.is_some_and(|limit| {
                entry
                    .signed_in_at
                    .is_some_and(|signed_in| past(signed_in, limit, 0))
            })
    }

    fn wire(&self, entry: &Entry) -> laravel::Result<SignIn> {
        let mut item = SignIn::new(
            &entry.id,
            entry.client.clone(),
            instant(entry.last_active_at)?,
        );
        if let Some(at) = entry.signed_in_at {
            item = item.signed_in_at(instant(at)?);
        }
        if let Some(address) = entry.address {
            item = item.address(address);
            if let Some(place) = self
                .0
                .place
                .as_ref()
                .and_then(|place| place(address))
                .filter(|place| core_auth::is_place(place))
            {
                item = item.place(place);
            }
        }
        Ok(item)
    }

    /// The `profile.sessions` form of the signed-in actor; `None` while the session is
    /// impersonated: answer `403` then (D254 item 3).
    ///
    /// # Errors
    ///
    /// As [`state`](Self::state).
    pub async fn form(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
        second_factor: &impl SecondFactor<U>,
    ) -> laravel::Result<Option<Form>> {
        if self.impersonated(request)? {
            return Ok(None);
        }
        Ok(Some(core_auth::profile_sessions(
            self.state(request, auth, user, second_factor).await?,
        )))
    }

    /// `POST {endpoint}/{path}` of `profile.sessions` (D254 item 3), `path` being `{id}/end` or
    /// `end-others`: a plain-JSON call (`X-Xitekit: 1`, else `400`) of a signed-in actor
    /// (`401`), `403` while impersonated. Both actions re-authenticate first; only then an id
    /// that is unknown, another actor's or ended already answers the same bare `404` and the
    /// current one `403`. Every answer is `no-store`; the body is never logged.
    ///
    /// # Errors
    ///
    /// Store, cache, provider and session failures.
    pub async fn action(
        &self,
        request: &mut Request,
        auth: &Auth<U>,
        second_factor: &impl SecondFactor<U>,
        path: &str,
    ) -> laravel::Result<Response> {
        if request.header("x-inertia").is_some()
            || request.header(crate::XITEKIT_HEADER).map(str::trim) != Some("1")
        {
            return Ok(error_body(StatusCode::BAD_REQUEST, "Bad Request"));
        }
        let Some(user) = auth.user().await? else {
            return Ok(error_body(StatusCode::UNAUTHORIZED, "Unauthenticated."));
        };
        if self.impersonated(request)? {
            return Ok(forbidden());
        }
        let segments: Vec<&str> = path.trim_matches('/').split('/').collect();
        let id = match segments.as_slice() {
            ["end-others"] => None,
            [id, "end"] => Some((*id).to_owned()),
            _ => return Ok(not_found()),
        };
        let values = read_values(request).await?;
        let (handle, current) = self.current(request, auth, &user).await?;
        if let Err(refusal) = self
            .reauthenticate(request, auth, &user, second_factor, &values, &current)
            .await?
        {
            return Ok(no_store(refusal));
        }
        match id {
            Some(id) => {
                self.end(request, auth, &user, second_factor, &current, &handle, &id)
                    .await
            }
            None => {
                self.end_others(request, auth, &user, second_factor, &current, &handle)
                    .await
            }
        }
    }

    async fn reauthenticate(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
        second_factor: &impl SecondFactor<U>,
        values: &Map<String, Value>,
        current: &Entry,
    ) -> laravel::Result<Result<(), Response>> {
        match reauth_kind(second_factor, user).await? {
            McpReauth::Code => second_factor.check_code(request, user, values).await,
            McpReauth::Password => {
                crate::two_factor::check_password_field(request, auth, user, values).await
            }
            _ => {
                let recent = current.proved
                    && current
                        .signed_in_at
                        .is_some_and(|at| (0..=SIGNIN_SECONDS).contains(&(now() - at)));
                Ok(if recent {
                    Ok(())
                } else {
                    Err(crate::invalid(&xitekit_core::validation_error(
                        "reauth",
                        crate::tr(SIGNIN_AGAIN_MESSAGE),
                    ))
                    .into_response())
                })
            }
        }
    }

    #[expect(clippy::too_many_arguments, reason = "the parts of one call")]
    async fn end(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
        second_factor: &impl SecondFactor<U>,
        current: &Entry,
        current_handle: &str,
        id: &str,
    ) -> laravel::Result<Response> {
        if current.id == id {
            return Ok(forbidden());
        }
        // Looked up among the actor's own sign-ins, never alone.
        let Some((handle, entry)) = self
            .living(
                &current.owner,
                current_handle,
                user,
                &password_digest(user)?,
                now(),
            )
            .await?
            .into_iter()
            .find(|(_, entry)| entry.id == id)
        else {
            return Ok(not_found());
        };
        let fresh = self.rotate_remember(request, auth, user).await?;
        let finish = second_factor.end_one(request, user, &fresh).await?;
        self.close(&current.owner, &handle).await?;
        self.report(user, false, vec![entry.ended()]).await;
        Ok(finish(ended()))
    }

    async fn end_others(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
        second_factor: &impl SecondFactor<U>,
        current: &Entry,
        handle: &str,
    ) -> laravel::Result<Response> {
        // A session from before the registry that has not come back yet is in no list.
        self.0
            .store
            .close_unlisted(&current.owner, closed_ttl())
            .await?;
        let fresh = self.rotate_remember(request, auth, user).await?;
        let finish = second_factor.end_others(request, &fresh).await?;
        let sign_ins = self.end_all_but(&current.owner, handle).await?;
        self.report(user, true, sign_ins).await;
        Ok(finish(ended()))
    }

    /// Every remember-me cookie of `user` stops working; this browser gets a new one if its own
    /// was valid. Returns the user with the token that holds now.
    async fn rotate_remember(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
    ) -> laravel::Result<U> {
        let Some(rotate) = &self.0.remember.rotate else {
            return Ok(user.clone());
        };
        let Some(old) = user.remember_token().filter(|token| !token.is_empty()) else {
            return Ok(user.clone());
        };
        // laravel-rust's two-factor keeps a generation before a `:`, which the sessions'
        // fingerprints depend on: it stays.
        let token = match old.split_once(':') {
            Some((generation, _)) => format!("{generation}:{}", laravel::str::random(39)),
            None => laravel::str::random(60),
        };
        let mine = request
            .cookie(REMEMBER_WEB_COOKIE)
            .and_then(|cookie| serde_json::from_str::<Value>(&cookie).ok())
            .and_then(|cookie| {
                let token = cookie.get("token")?.as_str()?;
                Some(
                    constant_time_eq(token.as_bytes(), old.as_bytes())
                        && cookie.get("id") == serde_json::to_value(user.auth_id()).ok().as_ref(),
                )
            })
            .unwrap_or(false);
        let fresh = rotate(user.clone(), token).await?;
        if mine {
            auth.login(&fresh).remember(true).await?;
        }
        Ok(fresh)
    }
}

async fn reauth_kind<U: Authenticatable>(
    second_factor: &impl SecondFactor<U>,
    user: &U,
) -> laravel::Result<McpReauth> {
    Ok(if second_factor.enrolled(user).await? {
        McpReauth::Code
    } else if user.auth_password().is_some() {
        McpReauth::Password
    } else {
        McpReauth::Signin
    })
}

/// A session in the browser's cookie cannot be ended. Requests without a signed-in session pass,
/// so the development MCP server, which acts as a user without one, works with that driver.
fn kept_by_the_server() -> laravel::Result<()> {
    if laravel::config().session.driver == laravel::config::session::Driver::Cookie {
        return Err(laravel::Error::msg(
            "SignIns: the `cookie` session driver keeps the session in the browser, where an \
             ended sign-in lives on; set SESSION_DRIVER to `redis`",
        ));
    }
    Ok(())
}

fn user_id(session: &Session) -> Option<Value> {
    session.get::<Value>(USER_ID_KEY).filter(|id| !id.is_null())
}

fn now() -> i64 {
    laravel::now().timestamp().as_second()
}

fn instant(at: i64) -> laravel::Result<String> {
    let at = laravel::time::Timestamp::from_second(at)
        .map_err(|error| laravel::Error::msg(format!("SignIns: {error}")))?;
    Ok(at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string())
}

/// 128 random bits or more, short enough for the wire.
fn random_id() -> laravel::Result<String> {
    use base64::Engine;
    let mut bytes = [0u8; 18];
    getrandom::fill(&mut bytes)
        .map_err(|error| laravel::Error::msg(format!("SignIns: no random bytes: {error}")))?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

fn lifetime() -> Duration {
    *laravel::config().session.lifetime
}

fn entry_ttl() -> Duration {
    lifetime().saturating_add(ENTRY_MARGIN)
}

fn closed_ttl() -> Duration {
    lifetime().saturating_add(CLOSED_MARGIN)
}

fn password_digest<U: Authenticatable>(user: &U) -> laravel::Result<String> {
    let hash = user.auth_password().map_or("", |hash| hash.as_str());
    Ok(keyed_hex(
        DIGEST_KEY,
        &[b"sign-in-password", hash.as_bytes()],
    ))
}

fn seal(entry: &Entry) -> laravel::Result<String> {
    laravel::crypt::encrypt_string(&serde_json::to_string(entry)?)
}

/// `None` for what cannot be read: the sign-in is over then.
fn open(sealed: &str) -> Option<Entry> {
    let entry = laravel::crypt::decrypt_string(sealed)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok());
    if entry.is_none() {
        tracing::warn!("an entry of the sign-in registry cannot be read; its session ends");
    }
    entry
}

/// Whether `address` may be a client's on the internet rather than a proxy's or unknown.
fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || a == 0
                || (a == 100 && (64..128).contains(&b)))
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            !(v6.is_loopback()
                || v6.is_unspecified()
                || first & 0xfe00 == 0xfc00
                || first & 0xffc0 == 0xfe80)
        }
    }
}

fn error_body(status: StatusCode, message: &str) -> Response {
    no_store((status, Json(xitekit_core::ErrorBody::new(message))).into_response())
}

fn forbidden() -> Response {
    error_body(
        StatusCode::FORBIDDEN,
        xitekit_core::forbidden().message.as_str(),
    )
}

fn not_found() -> Response {
    error_body(StatusCode::NOT_FOUND, &crate::tr("Not Found"))
}

fn ended() -> Response {
    no_store(Json(SessionsResponse::Ended {}).into_response())
}

/// The handle of this session's sign-in, for a counter that belongs to it.
pub(crate) fn handle_of(session: &Session) -> Option<String> {
    session.get::<String>(HANDLE_KEY)
}

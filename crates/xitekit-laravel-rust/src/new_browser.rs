//! Confirmation of a new browser (D256): an actor without two-factor who signs in from a browser
//! they have not confirmed types a one-time code sent to their verified address.
//!
//! Off unless the application builds a [`NewBrowser`] and signs in through it: with two-factor
//! through [`TwoFactor::new_browser`](crate::two_factor::TwoFactor::new_browser), without it
//! through [`NewBrowser::sign_in`]. Turn it on only with working mail.
//!
//! # Wiring
//!
//! ```text
//! POST /login                      flows.sign_in(..) or step.sign_in(..), after the password
//! GET  /login/browser              step.page(&req)            -> auth.browser, or the login page
//! POST /_xk/auth/browser           flows.confirm_browser(&mut req, &auth), or step.submit(..)
//! POST /_xk/auth/browser/resend    step.resend(&req)
//! after a reset by mail or phone   step.reset_completed(&user)
//! console                          step.issue_pass(&user)
//! ```
//!
//! Put the three routes behind [`NoStore`](crate::NoStore) and `RedirectIfAuthenticated`, and the
//! code endpoint behind [`PageForm`](crate::PageForm) on the page. Never log the request bodies.
//! Attempts and counters live in the application's cache, as those of the two-factor challenge
//! do: a store every server shares.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use laravel::auth::{Auth, Authenticatable};
use laravel::cache;
use laravel::http::{IntoResponse, Json, Redirect, Request, Response, StatusCode};
use laravel::session::Session;
use laravel::time::ToSpan;
use laravel::validation::InvalidInput;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use xitekit_core::auth::SignInClient;
use xitekit_core::{Form, LocalHref, auth};

use crate::Client;
use crate::sign_ins::{SignIns, classify_user_agent};
use crate::two_factor::{
    CHALLENGE_EXPIRED, TwoFactorLimits, app_key, clear_failures, constant_time_eq, flag, keyed_hex,
    lift_lock, lock_out, locked_for, no_store, now_seconds, random_characters, random_token,
    read_values, reserve_attempt, text,
};

/// `auth.browser.invalid`: the one answer to a wrong, used, expired and replaced code (D256).
pub const BROWSER_CODE_INVALID: &str = "This code is invalid or has expired. Ask for a new one.";

/// How long a code works.
pub const CODE_SECONDS: i64 = 10 * 60;
/// How long the operator's pass works.
pub const PASS_SECONDS: i64 = 15 * 60;
/// Mails of one actor in an hour.
pub const MAILS_PER_HOUR: usize = 10;
/// Mails of one attempt: the first and three more.
pub const MAILS_PER_ATTEMPT: i64 = 4;
/// Seconds between two mails to one actor.
pub const MAIL_INTERVAL_SECONDS: i64 = 60;
/// The longest a browser may be trusted.
pub const TRUST_MAX: Duration = Duration::from_secs(90 * 24 * 60 * 60);

const HOUR_SECONDS: i64 = 60 * 60;
const CODE_DIGITS: usize = 8;
const PASS_CHARACTERS: usize = 13;

// Not one under the other: a dot in a key is a path.
const SESSION_ATTEMPT: &str = "_xk_new_browser.attempt";
const SESSION_DEAD: &str = "_xk_new_browser.dead";

/// The application's side.
pub trait NewBrowserAccounts<U: Authenticatable>: Send + Sync + 'static {
    /// The user with `id`, or `None` when it is gone or may not sign in (blocked).
    fn user(&self, id: &U::Id) -> impl Future<Output = laravel::Result<Option<U>>> + Send;

    /// Whether `user` has two-factor turned on; `false` in an application without it. Such an
    /// actor gets the two-factor challenge and never this step.
    fn enrolled(&self, user: &U) -> impl Future<Output = laravel::Result<bool>> + Send;

    /// The address of `user` that was verified, as it is stored now. `None` without one: the
    /// actor then signs in as before, or not at all
    /// ([`refuse_unverified`](NewBrowser::refuse_unverified)).
    fn verified_address(
        &self,
        user: &U,
    ) -> impl Future<Output = laravel::Result<Option<String>>> + Send;

    /// Send `mail` in the application's words: that somebody got past the first step from this
    /// browser at this time, the code, and that whoever did not ask for it should change the
    /// password. No link, and no code in the subject. It runs after the answer; a failure is
    /// logged without its text.
    fn send(&self, mail: BrowserCode<U>) -> impl Future<Output = laravel::Result<()>> + Send;

    /// The locale of the mail for this request.
    fn locale(&self, request: &Request) -> String {
        let _ = request;
        "en".to_owned()
    }

    /// Audit. Default: nothing.
    fn on_event(
        &self,
        user: &U,
        event: NewBrowserEvent,
    ) -> impl Future<Output = laravel::Result<()>> + Send {
        let _ = (user, event);
        async { Ok(()) }
    }
}

/// A code to send. `Debug` hides the code and the address.
#[non_exhaustive]
pub struct BrowserCode<U> {
    /// The actor.
    pub user: U,
    /// The verified address, read now.
    pub address: String,
    /// The code, 8 digits. Never log it.
    pub code: String,
    /// The browser that asks, from a fixed list of names (D254).
    pub client: SignInClient,
    /// When, in Unix seconds.
    pub at: i64,
    /// [`NewBrowserAccounts::locale`].
    pub locale: String,
}

impl<U> std::fmt::Debug for BrowserCode<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrowserCode")
            .field("client", &self.client)
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

/// Something the application may audit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NewBrowserEvent {
    /// The first factor was right, from a browser that is not confirmed: the step is open.
    Asked,
    /// A mailed code confirmed the browser.
    Confirmed,
    /// Nobody was asked, because the actor has no verified address.
    NotAsked,
    /// The step is open for an actor without a verified address, whom the application refuses.
    Refused,
    /// Wrong codes locked the actor's codes.
    LockedOut,
    /// A mail could not be sent.
    MailFailed,
    /// An operator made a pass.
    PassIssued,
    /// The operator's pass was used.
    PassUsed,
}

/// The pass code an operator gives to one actor ([`NewBrowser::issue_pass`]).
pub struct BrowserPass(String);

impl BrowserPass {
    /// The code, to print once on the console.
    #[must_use]
    pub fn code(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for BrowserPass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BrowserPass(redacted)")
    }
}

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = laravel::Result<T>> + Send + 'a>>;

/// [`NewBrowserAccounts`] without its type, so that [`TwoFactor`](crate::two_factor::TwoFactor)
/// needs no parameter for it.
trait Accounts<U>: Send + Sync {
    fn user(&self, id: Value) -> BoxFuture<'_, Option<U>>;
    fn enrolled<'a>(&'a self, user: &'a U) -> BoxFuture<'a, bool>;
    fn address<'a>(&'a self, user: &'a U) -> BoxFuture<'a, Option<String>>;
    fn send(&self, mail: BrowserCode<U>) -> BoxFuture<'_, ()>;
    fn locale(&self, request: &Request) -> String;
    fn on_event<'a>(&'a self, user: &'a U, event: NewBrowserEvent) -> BoxFuture<'a, ()>;
}

impl<U: Authenticatable, A: NewBrowserAccounts<U>> Accounts<U> for A {
    fn user(&self, id: Value) -> BoxFuture<'_, Option<U>> {
        Box::pin(async move {
            match serde_json::from_value::<U::Id>(id) {
                Ok(id) => NewBrowserAccounts::user(self, &id).await,
                Err(_) => Ok(None),
            }
        })
    }

    fn enrolled<'a>(&'a self, user: &'a U) -> BoxFuture<'a, bool> {
        Box::pin(NewBrowserAccounts::enrolled(self, user))
    }

    fn address<'a>(&'a self, user: &'a U) -> BoxFuture<'a, Option<String>> {
        Box::pin(NewBrowserAccounts::verified_address(self, user))
    }

    fn send(&self, mail: BrowserCode<U>) -> BoxFuture<'_, ()> {
        Box::pin(NewBrowserAccounts::send(self, mail))
    }

    fn locale(&self, request: &Request) -> String {
        NewBrowserAccounts::locale(self, request)
    }

    fn on_event<'a>(&'a self, user: &'a U, event: NewBrowserEvent) -> BoxFuture<'a, ()> {
        Box::pin(NewBrowserAccounts::on_event(self, user, event))
    }
}

/// The step. Cheap to clone; build one and keep it.
pub struct NewBrowser<U> {
    accounts: Arc<dyn Accounts<U>>,
    sign_ins: SignIns<U>,
    login_page: LocalHref,
    page: LocalHref,
    trust: Option<Duration>,
    refuse_unverified: bool,
}

impl<U> Clone for NewBrowser<U> {
    fn clone(&self) -> Self {
        Self {
            accounts: Arc::clone(&self.accounts),
            sign_ins: self.sign_ins.clone(),
            login_page: self.login_page.clone(),
            page: self.page.clone(),
            trust: self.trust,
            refuse_unverified: self.refuse_unverified,
        }
    }
}

impl<U> std::fmt::Debug for NewBrowser<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewBrowser")
            .field("page", &self.page)
            .field("trust", &self.trust)
            .field("refuse_unverified", &self.refuse_unverified)
            .finish_non_exhaustive()
    }
}

/// A sign-in that waits for its code, in the cache under a random id the session holds.
#[derive(Serialize, Deserialize)]
struct Attempt {
    owner: String,
    user: Value,
    /// The password the first factor was right against.
    password: String,
    remember: bool,
    target: String,
    until: i64,
    /// [`end_steps`] of the actor at the time.
    generation: Option<String>,
}

/// A mailed code in the cache.
#[derive(Serialize, Deserialize)]
struct Code {
    hash: String,
    until: i64,
}

/// The step is passed: the sign-in may be completed.
pub(crate) struct Passed<U> {
    pub(crate) user: U,
    pub(crate) remember: bool,
    pub(crate) target: LocalHref,
    trust: bool,
}

pub(crate) enum Checked<U> {
    Passed(Box<Passed<U>>),
    Answer(Response),
}

impl<U: Authenticatable> NewBrowser<U> {
    /// The step over `accounts`, with the application's registry of sign-ins, which keeps the
    /// trusted browsers and knows the remembered ones; the login page and the page of the code
    /// (`/login/browser`).
    ///
    /// # Panics
    ///
    /// When a page is not a same-origin `localHref`: it is configuration.
    #[must_use]
    #[track_caller]
    pub fn new(
        accounts: impl NewBrowserAccounts<U>,
        sign_ins: SignIns<U>,
        login_page: &str,
        page: &str,
    ) -> Self {
        let href = |page: &str| {
            LocalHref::parse(page).unwrap_or_else(|error| panic!("NewBrowser::new: {error}"))
        };
        Self {
            accounts: Arc::new(accounts),
            sign_ins,
            login_page: href(login_page),
            page: href(page),
            trust: Some(Duration::from_secs(30 * 24 * 60 * 60)),
            refuse_unverified: false,
        }
    }

    /// How long a browser is trusted with "Trust this device" (default 30 days, at most
    /// [`TRUST_MAX`]).
    ///
    /// # Panics
    ///
    /// For no time, or more than [`TRUST_MAX`].
    #[must_use]
    #[track_caller]
    pub fn trust_for(mut self, lifetime: Duration) -> Self {
        assert!(
            lifetime.as_secs() > 0 && lifetime <= TRUST_MAX,
            "NewBrowser::trust_for takes up to 90 days"
        );
        self.trust = Some(lifetime);
        self
    }

    /// Do not offer "Trust this device".
    #[must_use]
    pub fn without_trust(mut self) -> Self {
        self.trust = None;
        self
    }

    /// An actor without a verified address does not sign in from a new browser: they see the same
    /// page and get no mail, and only the operator's pass opens it. Without this call they sign
    /// in as before and the application is told ([`NewBrowserEvent::NotAsked`]).
    #[must_use]
    pub fn refuse_unverified(mut self) -> Self {
        self.refuse_unverified = true;
        self
    }

    /// Sign `user` in after the password or the provider said yes, in an application without
    /// [`TwoFactor`](crate::two_factor::TwoFactor): at once from a known browser, otherwise the
    /// answer leads to the page of the code. An application with two-factor calls
    /// [`TwoFactor::sign_in`](crate::two_factor::TwoFactor::sign_in) instead.
    ///
    /// # Errors
    ///
    /// Store, cache and session failures; an actor who has two-factor.
    pub async fn sign_in(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
        remember: bool,
        fallback: &str,
    ) -> laravel::Result<Response> {
        let target = crate::intended_page(request, fallback);
        match self.ask(request, user, remember, &target, fallback).await? {
            Some(response) => Ok(response),
            None => self.complete(request, auth, user, remember, &target).await,
        }
    }

    /// [`sign_in`](Self::sign_in) after a one-time code to the actor's phone was the first factor:
    /// nothing more is asked (D256 item 1).
    ///
    /// # Errors
    ///
    /// As [`sign_in`](Self::sign_in).
    pub async fn sign_in_after_code(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
        remember: bool,
        fallback: &str,
    ) -> laravel::Result<Response> {
        if self.accounts.enrolled(user).await? {
            return Err(laravel::Error::msg(
                "NewBrowser: an actor with two-factor signs in through TwoFactor::sign_in_after_code",
            ));
        }
        self.discard(request.session()?).await?;
        self.sign_ins.presents_trust(request, user).await?;
        let target = crate::intended_page(request, fallback);
        self.complete(request, auth, user, remember, &target).await
    }

    async fn complete(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
        remember: bool,
        target: &LocalHref,
    ) -> laravel::Result<Response> {
        self.sign_ins.log_in(request, auth, user, remember).await?;
        Ok(no_store(
            crate::signed_in(request, target.clone())?.into_response(),
        ))
    }

    /// Open the step for `user`, whose first factor was right, or `None` when they may sign in.
    pub(crate) async fn ask(
        &self,
        request: &Request,
        user: &U,
        remember: bool,
        target: &LocalHref,
        fallback: &str,
    ) -> laravel::Result<Option<Response>> {
        if self.accounts.enrolled(user).await? {
            return Err(laravel::Error::msg(
                "NewBrowser: an actor with two-factor signs in through TwoFactor::sign_in",
            ));
        }
        let session = request.session()?;
        let before = self.attempt(request).await?;
        if self.sign_ins.knows(request, user).await? {
            self.discard(session).await?;
            return Ok(None);
        }
        let address = self.accounts.address(user).await?;
        if address.is_none() && !self.refuse_unverified {
            self.discard(session).await?;
            self.notify(user, NewBrowserEvent::NotAsked).await;
            return Ok(None);
        }
        let owner = self.sign_ins.owner_key(user)?;
        let before = before.filter(|(_, attempt, _)| attempt.owner == owner);
        let mut target = target.as_str().to_owned();
        let (id, until, new) = match before {
            Some((id, attempt, _)) => {
                // The first try took the wanted page out of the session.
                if target == fallback {
                    target = attempt.target;
                }
                (id, attempt.until, false)
            }
            None => {
                self.discard(session).await?;
                let lifetime = TwoFactorLimits::default().lifetime_seconds;
                (random_token()?, now_seconds() + lifetime, true)
            }
        };
        session.regenerate()?;
        crate::two_factor::forget_challenge(session);
        let attempt = Attempt {
            user: serde_json::to_value(user.auth_id())?,
            password: password(user)?,
            remember,
            target,
            until,
            generation: cache::get(&generation_key(&owner)).await?,
            owner,
        };
        cache::put(&attempt_key(&id), &attempt, left(until)).await?;
        session.forget(SESSION_DEAD);
        session.put(SESSION_ATTEMPT, &id);
        if new {
            let event = if address.is_some() {
                NewBrowserEvent::Asked
            } else {
                NewBrowserEvent::Refused
            };
            self.notify(user, event).await;
        }
        if let Some(address) = address
            && !cache::has(&code_key(&id)).await?
        {
            self.mail(request, &id, &attempt, user, address).await?;
        }
        let answer = no_store(
            Redirect::to(self.page.as_str())
                .status(StatusCode::SEE_OTHER)
                .into_response(),
        );
        Ok(Some(self.sign_ins.drop_stale_trust(request, user, answer)?))
    }

    /// The live attempt of this session and its actor; one that is over is forgotten.
    async fn attempt(&self, request: &Request) -> laravel::Result<Option<(String, Attempt, U)>> {
        let session = request.session()?;
        let Some(id) = session.get::<String>(SESSION_ATTEMPT) else {
            return Ok(None);
        };
        if let Some(attempt) = cache::get::<Attempt>(&attempt_key(&id)).await?
            && attempt.until > now_seconds()
            && !cache::has(&done_key(&id)).await?
            && is_current(&attempt).await?
            && let Some(user) = self.accounts.user(attempt.user.clone()).await?
            && constant_time_eq(password(&user)?.as_bytes(), attempt.password.as_bytes())
            && !self.accounts.enrolled(&user).await?
        {
            return Ok(Some((id, attempt, user)));
        }
        self.discard(session).await?;
        session.put(SESSION_DEAD, true);
        Ok(None)
    }

    /// End the attempt of this session, if it has one.
    pub(crate) async fn discard(&self, session: &Session) -> laravel::Result<()> {
        if let Some(id) = session.pull::<String>(SESSION_ATTEMPT) {
            cache::forget(&attempt_key(&id)).await?;
            cache::forget(&code_key(&id)).await?;
        }
        session.forget(SESSION_DEAD);
        Ok(())
    }

    /// The actor has two-factor: the challenge takes the place of this step, and what mailed codes
    /// earned is over.
    pub(crate) async fn give_way(&self, request: &Request, user: &U) -> laravel::Result<()> {
        self.discard(request.session()?).await?;
        end_steps(&self.sign_ins.owner_key(user)?).await?;
        self.sign_ins.forget_mailed_trust(user).await
    }

    /// Make a code and send it, unless a limit holds it back: then the code before stays.
    async fn mail(
        &self,
        request: &Request,
        id: &str,
        attempt: &Attempt,
        user: &U,
        address: String,
    ) -> laravel::Result<()> {
        let actor = actor(&attempt.owner);
        if locked_for(&actor).await?.is_some() {
            return Ok(());
        }
        let interval = interval_key(&actor);
        if !cache::add(&interval, 1, MAIL_INTERVAL_SECONDS.seconds()).await? {
            return Ok(());
        }
        // Only the request that took the interval is here, so these two do not race.
        let now = now_seconds();
        let mut sent: Vec<i64> = cache::get(&mails_key(&actor)).await?.unwrap_or_default();
        sent.retain(|at| now - at < HOUR_SECONDS);
        let of_attempt = cache::get::<i64>(&attempt_mails_key(id))
            .await?
            .unwrap_or(0);
        if sent.len() >= MAILS_PER_HOUR || of_attempt >= MAILS_PER_ATTEMPT {
            cache::forget(&interval).await?;
            return Ok(());
        }
        sent.push(now);
        cache::put(&mails_key(&actor), &sent, HOUR_SECONDS.seconds()).await?;
        cache::put(&attempt_mails_key(id), of_attempt + 1, left(attempt.until)).await?;
        let code = new_code()?;
        let hash = code_hash(&attempt.owner, id, &code)?;
        let key = code_key(id);
        let delivered = delivered_key(id);
        let made = Code {
            hash,
            until: now + CODE_SECONDS,
        };
        cache::put(&key, &made, CODE_SECONDS.seconds()).await?;
        let mail = BrowserCode {
            user: user.clone(),
            address,
            code,
            client: classify_user_agent(request.header("user-agent").unwrap_or("")),
            at: now,
            locale: self.accounts.locale(request),
        };
        let step = self.clone();
        laravel::task::background(async move {
            let user = mail.user.clone();
            // The error may name the address or quote the mail.
            if step.accounts.send(mail).await.is_ok() {
                // Unless a newer one went out while this mail was on its way.
                let last = cache::get::<Code>(&delivered).await?;
                if last.is_none_or(|last| last.until <= made.until) {
                    cache::put(&delivered, &made, left(made.until)).await?;
                }
                let current = cache::get::<Code>(&key).await?;
                if current.is_some_and(|code| code.until < made.until) {
                    cache::put(&key, &made, left(made.until)).await?;
                }
                return Ok(());
            }
            tracing::error!("the mail with the code of a new browser was not sent");
            // Only a mail that went out replaces the code of an earlier one.
            let current = cache::get::<Code>(&key).await?;
            if current.is_some_and(|code| code.hash == made.hash) {
                match cache::get::<Code>(&delivered).await? {
                    Some(before) => cache::put(&key, &before, left(before.until)).await?,
                    None => {
                        cache::forget(&key).await?;
                    }
                }
            }
            step.notify(&user, NewBrowserEvent::MailFailed).await;
            Ok(())
        })
    }

    /// The `auth.browser` form of this session's attempt, or the answer that leads back to the
    /// login page. It names nothing of the account, the address included.
    ///
    /// # Errors
    ///
    /// Application, cache and session failures.
    pub async fn page(&self, request: &Request) -> laravel::Result<Result<Form, Response>> {
        let Some((_, attempt, _)) = self.attempt(request).await? else {
            return Ok(Err(self.to_login(request)?));
        };
        let mut form = auth::new_browser();
        if self.trust.is_some() {
            form = form
                .remember_device()
                .value(auth::REMEMBER_DEVICE, attempt.remember);
        }
        Ok(Ok(form))
    }

    fn to_login(&self, request: &Request) -> laravel::Result<Response> {
        let dead = request
            .session()?
            .pull::<bool>(SESSION_DEAD)
            .unwrap_or(false);
        let redirect = Redirect::to(self.login_page.as_str()).status(StatusCode::SEE_OTHER);
        Ok(no_store(if dead {
            redirect
                .with_errors(
                    InvalidInput::new()
                        .for_form("default")
                        .with("email", crate::tr(CHALLENGE_EXPIRED)),
                )
                .into_response()
        } else {
            redirect.into_response()
        }))
    }

    /// `POST /_xk/auth/browser/resend`, a plain-JSON call (`400` otherwise): `{status: "sent"}`
    /// whether or not a mail went out, `409` without a live attempt.
    ///
    /// # Errors
    ///
    /// Application, cache and session failures.
    pub async fn resend(&self, request: &Request) -> laravel::Result<Response> {
        let refuse = |status: StatusCode, message: &str| {
            no_store((status, Json(xitekit_core::ErrorBody::new(message))).into_response())
        };
        if request.header("x-inertia").is_some()
            || request.header(crate::XITEKIT_HEADER).map(str::trim) != Some("1")
        {
            return Ok(refuse(StatusCode::BAD_REQUEST, "Bad Request"));
        }
        let Some((id, attempt, user)) = self.attempt(request).await? else {
            return Ok(refuse(StatusCode::CONFLICT, &crate::tr(CHALLENGE_EXPIRED)));
        };
        if let Some(address) = self.accounts.address(&user).await? {
            self.mail(request, &id, &attempt, &user, address).await?;
        }
        Ok(no_store(
            Json(auth::BrowserResponse::Sent {}).into_response(),
        ))
    }

    /// `POST /_xk/auth/browser` in an application without
    /// [`TwoFactor`](crate::two_factor::TwoFactor) (with it, call
    /// [`TwoFactor::confirm_browser`](crate::two_factor::TwoFactor::confirm_browser)): check the
    /// code and sign in.
    ///
    /// - No live attempt: the login page, or `422` under `code` to a JSON client.
    /// - Locked: the throttle message under `code`, or `429` with `Retry-After`.
    /// - Anything wrong: `422` [`BROWSER_CODE_INVALID`]; the fifth one ends the attempt.
    ///
    /// # Errors
    ///
    /// The `422` answers above, and application, store, cache and session failures.
    pub async fn submit(&self, request: &mut Request, auth: &Auth<U>) -> laravel::Result<Response> {
        match self.check(request).await? {
            Checked::Answer(response) => Ok(response),
            Checked::Passed(passed) => {
                let response = self
                    .complete(request, auth, &passed.user, passed.remember, &passed.target)
                    .await?;
                self.trusted(request, &passed, response).await
            }
        }
    }

    /// The answer of a completed sign-in, with the token of a browser the actor trusts.
    pub(crate) async fn trusted(
        &self,
        request: &Request,
        passed: &Passed<U>,
        response: Response,
    ) -> laravel::Result<Response> {
        match self.trust.filter(|_| passed.trust) {
            Some(lifetime) => {
                self.sign_ins
                    .trust(request, &passed.user, lifetime, response)
                    .await
            }
            None => Ok(response),
        }
    }

    pub(crate) async fn check(&self, request: &mut Request) -> laravel::Result<Checked<U>> {
        match self.check_entry(request).await {
            Err(error)
                if error.status() == StatusCode::UNPROCESSABLE_ENTITY
                    && Client::of(request) != Client::Inertia =>
            {
                Ok(Checked::Answer(no_store(error.into_response())))
            }
            answer => answer,
        }
    }

    async fn check_entry(&self, request: &mut Request) -> laravel::Result<Checked<U>> {
        let values = read_values(request).await?;
        let Some((id, attempt, user)) = self.attempt(request).await? else {
            return self.expired(request).map(Checked::Answer);
        };
        let limits = TwoFactorLimits::default();
        let actor = actor(&attempt.owner);
        let entry: String = text(&values, "code")
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .map(|c| c.to_ascii_lowercase())
            .collect();
        let is_code = entry.len() == CODE_DIGITS && entry.bytes().all(|b| b.is_ascii_digit());
        // A locked actor's code is neither compared nor counted; the operator's pass is, since
        // whoever has the password can lock them again at once.
        if is_code && let Some(seconds) = locked_for(&actor).await? {
            return locked(request, seconds);
        }
        let tries = cache::increment_or_add(&tries_key(&id), 1, left(attempt.until)).await?;
        if tries > limits.max_attempts {
            self.discard(request.session()?).await?;
            return self.expired(request).map(Checked::Answer);
        }
        let right = if is_code {
            if let Some(seconds) = reserve_attempt(&limits, &actor).await? {
                return locked(request, seconds);
            }
            let hash = code_hash(&attempt.owner, &id, &entry)?;
            let known: Option<Code> = cache::get(&code_key(&id)).await?;
            known
                .filter(|known| known.until > now_seconds())
                .is_some_and(|known| constant_time_eq(known.hash.as_bytes(), hash.as_bytes()))
        } else {
            self.is_pass(&attempt, &entry).await?
        };
        // One sign-in of an attempt, and of a pass, also when two requests are right at once.
        let accepted = right
            && cache::add(&done_key(&id), 1, left(attempt.until)).await?
            && (is_code || take_pass(&attempt.owner, &entry).await?);
        if !accepted {
            // A right code that came twice at once is no wrong one.
            if is_code
                && !right
                && !cache::has(&done_key(&id)).await?
                && lock_out(&limits, &actor).await?
            {
                self.notify(&user, NewBrowserEvent::LockedOut).await;
            }
            if tries >= limits.max_attempts {
                self.discard(request.session()?).await?;
                request.session()?.put(SESSION_DEAD, true);
            }
            return Err(invalid(&crate::tr(BROWSER_CODE_INVALID)));
        }
        self.discard(request.session()?).await?;
        let event = if is_code {
            clear_failures(&actor).await?;
            NewBrowserEvent::Confirmed
        } else {
            tracing::warn!("an operator's pass opened a sign-in from a new browser");
            NewBrowserEvent::PassUsed
        };
        self.notify(&user, event).await;
        Ok(Checked::Passed(Box::new(Passed {
            user,
            remember: is_code && attempt.remember,
            target: LocalHref::parse(&attempt.target).unwrap_or_else(|_| self.login_page.clone()),
            trust: is_code && flag(&values, auth::REMEMBER_DEVICE),
        })))
    }

    fn expired(&self, request: &Request) -> laravel::Result<Response> {
        if Client::of(request) == Client::Inertia {
            request.session()?.put(SESSION_DEAD, true);
            return self.to_login(request);
        }
        request.session()?.forget(SESSION_DEAD);
        Err(invalid(&crate::tr(CHALLENGE_EXPIRED)))
    }

    /// Whether `entry` is the live pass of the attempt's actor. Without one it is compared all
    /// the same, so the time says nothing.
    async fn is_pass(&self, attempt: &Attempt, entry: &str) -> laravel::Result<bool> {
        let pass = cache::get::<Pass>(&pass_key(&attempt.owner)).await?;
        let hash = pass_hash(&attempt.owner, entry)?;
        let (known, same_password) = match &pass {
            Some(pass) => (pass.hash.as_str(), pass.password == attempt.password),
            None => (DUMMY_HASH, false),
        };
        Ok(constant_time_eq(known.as_bytes(), hash.as_bytes()) && same_password)
    }

    /// A pass code for one actor who cannot get a code: 15 minutes, for one sign-in, typed into
    /// the same field. It lifts the actor's lock. Call it from a console command only, print
    /// [`BrowserPass::code`] once, and hand it over on a channel that proves who asks: it still
    /// needs the password, and it earns no trusted or remembered browser. A new pass replaces the
    /// one before.
    ///
    /// # Errors
    ///
    /// For an actor with two-factor (reset that instead), and application and cache failures.
    pub async fn issue_pass(&self, user: &U) -> laravel::Result<BrowserPass> {
        if self.accounts.enrolled(user).await? {
            return Err(laravel::Error::msg(
                "NewBrowser: a pass is not for an actor with two-factor",
            ));
        }
        let owner = self.sign_ins.owner_key(user)?;
        let characters = random_characters(PASS_CHARACTERS)?;
        let pass = Pass {
            hash: pass_hash(&owner, &characters)?,
            password: password(user)?,
        };
        cache::put(&pass_key(&owner), &pass, PASS_SECONDS.seconds()).await?;
        lift_lock(&actor(&owner)).await?;
        tracing::warn!("an operator made a pass for a sign-in from a new browser");
        self.notify(user, NewBrowserEvent::PassIssued).await;
        Ok(BrowserPass(format!(
            "{}-{}-{}",
            &characters[..5],
            &characters[5..10],
            &characters[10..]
        )))
    }

    /// The actor completed a password reset through their own mailbox or phone: the lock and the
    /// limits on mails are lifted. Never call it for a reset that was only asked for, or for a
    /// password somebody else set.
    ///
    /// # Errors
    ///
    /// Cache failures.
    pub async fn reset_completed(&self, user: &U) -> laravel::Result<()> {
        let actor = actor(&self.sign_ins.owner_key(user)?);
        lift_lock(&actor).await?;
        cache::forget(&interval_key(&actor)).await?;
        cache::forget(&mails_key(&actor)).await?;
        Ok(())
    }

    /// The registry of sign-ins the step was built over.
    pub(crate) fn registry(&self) -> &SignIns<U> {
        &self.sign_ins
    }

    /// Whether `path` is the page of the code.
    pub(crate) fn is_page(&self, path: &str) -> bool {
        path == self.page.as_str()
    }

    async fn notify(&self, user: &U, event: NewBrowserEvent) {
        if let Err(error) = self.accounts.on_event(user, event).await {
            tracing::warn!(?event, %error, "an event hook of the new-browser step failed");
        }
    }
}

/// Whether the guest session waits for a code of this step.
pub(crate) async fn pending(session: &Session) -> laravel::Result<bool> {
    match session.get::<String>(SESSION_ATTEMPT) {
        Some(id) => cache::has(&attempt_key(&id)).await,
        None => Ok(false),
    }
}

/// A block, two-factor turned on, or a provider linked or unlinked: every open attempt of `owner`
/// and the operator's pass are over, also when the block is lifted before they would end.
pub(crate) async fn end_steps(owner: &str) -> laravel::Result<()> {
    // Longer than an attempt: those from before it are over when it is gone.
    let lifetime = 2 * TwoFactorLimits::default().lifetime_seconds;
    cache::put(&generation_key(owner), random_token()?, lifetime.seconds()).await?;
    forget_pass(owner).await
}

async fn is_current(attempt: &Attempt) -> laravel::Result<bool> {
    let now = cache::get::<String>(&generation_key(&attempt.owner)).await?;
    Ok(now.is_none() || now == attempt.generation)
}

async fn forget_pass(owner: &str) -> laravel::Result<()> {
    cache::forget(&pass_key(owner)).await?;
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct Pass {
    hash: String,
    password: String,
}

const DUMMY_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// Use up the pass, once.
async fn take_pass(owner: &str, entry: &str) -> laravel::Result<bool> {
    let hash = pass_hash(owner, entry)?;
    let first = cache::add(
        &format!("xk_browser:pass-used:{hash}"),
        1,
        PASS_SECONDS.seconds(),
    )
    .await?;
    forget_pass(owner).await?;
    Ok(first)
}

fn locked<U>(request: &Request, seconds: u64) -> laravel::Result<Checked<U>> {
    if Client::of(request) == Client::Inertia {
        return Err(invalid(&crate::throttle_message(seconds)));
    }
    Ok(Checked::Answer(no_store(crate::too_many_attempts(seconds))))
}

fn invalid(message: &str) -> laravel::Error {
    crate::invalid(&xitekit_core::validation_error("code", message))
}

/// What is left until `until`, at least a second.
fn left(until: i64) -> laravel::time::Span {
    (until - now_seconds()).max(1).seconds()
}

/// The actor in the counters of D76, apart from their own.
fn actor(owner: &str) -> String {
    format!("browser:{owner}")
}

fn password<U: Authenticatable>(user: &U) -> laravel::Result<String> {
    let hash = user.auth_password().map_or("", |hash| hash.as_str());
    Ok(keyed_hex(
        &app_key()?,
        &[b"xitekit.browser.password", hash.as_bytes()],
    ))
}

fn code_hash(owner: &str, id: &str, code: &str) -> laravel::Result<String> {
    Ok(keyed_hex(
        &app_key()?,
        &[
            b"xitekit.browser.code",
            owner.as_bytes(),
            id.as_bytes(),
            code.as_bytes(),
        ],
    ))
}

fn pass_hash(owner: &str, pass: &str) -> laravel::Result<String> {
    Ok(keyed_hex(
        &app_key()?,
        &[b"xitekit.browser.pass", owner.as_bytes(), pass.as_bytes()],
    ))
}

/// Eight digits, uniform.
fn new_code() -> laravel::Result<String> {
    const RANGE: u32 = 100_000_000;
    loop {
        let mut bytes = [0u8; 4];
        getrandom::fill(&mut bytes).map_err(|_| laravel::Error::msg("no random bytes"))?;
        let number = u32::from_be_bytes(bytes);
        // The largest multiple of the range: what is over it would favour small codes.
        if number < u32::MAX / RANGE * RANGE {
            return Ok(format!("{:08}", number % RANGE));
        }
    }
}

fn attempt_key(id: &str) -> String {
    format!("xk_browser:attempt:{id}")
}

/// The code of the last mail that went out.
fn delivered_key(id: &str) -> String {
    format!("xk_browser:attempt:{id}:delivered")
}

fn code_key(id: &str) -> String {
    format!("xk_browser:attempt:{id}:code")
}

fn tries_key(id: &str) -> String {
    format!("xk_browser:attempt:{id}:tries")
}

fn attempt_mails_key(id: &str) -> String {
    format!("xk_browser:attempt:{id}:mails")
}

fn done_key(id: &str) -> String {
    format!("xk_browser:attempt:{id}:done")
}

fn generation_key(owner: &str) -> String {
    format!("xk_browser:generation:{owner}")
}

fn pass_key(owner: &str) -> String {
    format!("xk_browser:pass:{owner}")
}

fn interval_key(actor: &str) -> String {
    format!("xk_browser:interval:{actor}")
}

fn mails_key(actor: &str) -> String {
    format!("xk_browser:mails:{actor}")
}

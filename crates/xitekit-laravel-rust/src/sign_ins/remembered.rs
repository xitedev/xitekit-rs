//! A remembered browser (D255): one token per browser that signs it in again after its session
//! ended, in the registry of sign-ins and ended there.
//!
//! The cookie is `{name}.{secret}`. The store keeps one record per name ([`Browser`]), with a
//! hash of the secret. A return swaps the record: the next secret follows from the old one, so
//! requests that arrive together get the same, and only the record decides which is the newest.

use std::future::Future;
use std::net::IpAddr;
use std::time::Duration;

use laravel::auth::{Auth, Authenticatable};
use laravel::cookie::{Cookie, SameSite};
use laravel::http::header::SET_COOKIE;
use laravel::http::{IntoResponse, Method, Next, Redirect, Request, Response, StatusCode};
use laravel::session::Session;
use laravel::time::ToSpan;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use xitekit_core::LocalHref;
use xitekit_core::auth::SignInClient;

use super::{
    BoxFuture, DIGEST_KEY, EndedSignIn, Entry, HANDLE_KEY, Held, Seen, SignIns, closed_ttl,
    entry_ttl, keyed_hex, now, open, password_digest, random_id, seal, user_id,
};
use crate::Client;
use crate::two_factor::{
    REMEMBER_WEB_COOKIE, SESSION_GENERATION, SESSION_VERSION, app_key, constant_time_eq,
};

/// The longest a browser may be remembered (D255 item 2).
pub const REMEMBERED_MAX: Duration = Duration::from_secs(90 * 24 * 60 * 60);
/// How long the secret a return replaced is still accepted (D255 item 4).
const GRACE_SECONDS: i64 = 60;
/// Remembered browsers of one actor; the oldest ends first.
const MAX_BROWSERS: usize = 20;
/// How often a return tries again after another request replaced the record first.
const SWAP_TRIES: usize = 5;

/// What a completed sign-in wants: the tick of its form. Set and read within one request.
// Not under `HANDLE_KEY`: a dot in a key is a path.
const TICK_KEY: &str = "_xk_browser.remember";
/// The counter of password prompts goes on over the returns of one token.
pub(super) const TRIES_KEY: &str = "_xk_browser.tries";
/// The session came back by a token, and the two-factor guard has not compared its state yet.
pub(crate) const UNJUDGED_KEY: &str = "_xk_browser.unjudged";
/// The record could not be told that this session's answer went out.
pub(super) const UNCONFIRMED_KEY: &str = "_xk_browser.unconfirmed";
/// This session's sign-in belongs to a remembered browser.
const REMEMBERED_KEY: &str = "_xk_browser.remembered";

type FindUser<U> = Box<dyn Fn(Value) -> BoxFuture<laravel::Result<Option<U>>> + Send + Sync>;
type ReusedHook<U> = Box<dyn Fn(U, EndedSignIn) -> BoxFuture<laravel::Result<()>> + Send + Sync>;

/// Left in a response's extensions: the session is over, the remembered browser is not.
#[derive(Debug, Clone, Copy)]
struct OnlySessionOver;

/// Says that the middleware that gives `response` ended the session and nothing else: a browser
/// remembered by [`SignIns`] stays remembered (D255 item 6). [`IdleTimeout`](crate::IdleTimeout)
/// says so. Call it in the application's own middleware that limits the age of a session; every
/// other end of a session ends the remembered browser too.
pub fn only_session_over(response: &mut Response) {
    response.extensions_mut().insert(OnlySessionOver);
}

/// Remembered browsers for [`SignIns::remembered`]: how long, and whom a token may sign in.
///
/// ```no_run
/// # mod app {
/// # use laravel::hash::PasswordHash;
/// # #[derive(Clone)] pub struct User { pub id: i64, pub blocked: bool }
/// # impl laravel::auth::Authenticatable for User {
/// #     type Id = i64;
/// #     fn auth_id(&self) -> i64 { self.id }
/// #     fn auth_password(&self) -> Option<&PasswordHash> { None }
/// #     fn remember_token(&self) -> Option<&str> { None }
/// # }
/// # }
/// # use app::User;
/// # async fn user(_: i64) -> laravel::Result<Option<User>> { Ok(None) }
/// use std::time::Duration;
/// use xitekit_laravel_rust::sign_ins::{Remembered, SignIns};
///
/// fn with_remembered(sign_ins: SignIns<User>) -> SignIns<User> {
///     sign_ins.remembered(
///         // Nobody for a blocked account: this is the only check before it is signed in.
///         Remembered::new(Duration::from_secs(30 * 24 * 60 * 60), |id| async move {
///             Ok(user(id).await?.filter(|user| !user.blocked))
///         })
///         .except(["/reset-password/", "/invitations/", "/auth/callback/"])
///         .sign_out_path("/logout"),
///     )
/// }
/// ```
pub struct Remembered<U> {
    lifetime: Duration,
    find: FindUser<U>,
    except: Vec<String>,
    guest_pages: Vec<String>,
    home: LocalHref,
    keep: Vec<String>,
    sign_out: Option<String>,
    idle_forgets: bool,
    on_reused: Option<ReusedHook<U>>,
}

impl<U> std::fmt::Debug for Remembered<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Remembered")
            .field("lifetime", &self.lifetime)
            .finish_non_exhaustive()
    }
}

impl<U: Authenticatable> Remembered<U> {
    /// Browsers stay remembered for `lifetime` from the sign-in that proved who the actor is
    /// (30 days suggested); a return does not move that end. An application that wants a fresh
    /// sign-in every week gives a week.
    ///
    /// `find` reads the user of a returning browser again and returns `None` for one who is
    /// gone, blocked or may not sign in for another reason.
    ///
    /// # Panics
    ///
    /// When `lifetime` is under a minute or above [`REMEMBERED_MAX`]: it is configuration.
    #[must_use]
    #[track_caller]
    pub fn new<F, Fut>(lifetime: Duration, find: F) -> Self
    where
        F: Fn(U::Id) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Option<U>>> + Send + 'static,
    {
        assert!(
            (Duration::from_secs(60)..=REMEMBERED_MAX).contains(&lifetime),
            "Remembered::new: a browser is remembered for a minute to 90 days"
        );
        Self {
            lifetime,
            // An id that does not read as this kind of user's is nobody's.
            find: Box::new(move |id| match serde_json::from_value::<U::Id>(id) {
                Ok(id) => Box::pin(find(id)),
                Err(_) => Box::pin(std::future::ready(Ok(None))),
            }),
            except: Vec::new(),
            guest_pages: Vec::new(),
            home: LocalHref::from("/"),
            keep: vec!["url.intended".to_owned(), "locale".to_owned()],
            sign_out: None,
            idle_forgets: false,
            on_reused: None,
        }
    }

    /// Pages that an emailed link or a provider leads to (password reset, email verification,
    /// invitation, callback): nobody is signed in there by a token. A path ending in `/` covers
    /// everything under it, any other path only itself.
    #[must_use]
    pub fn except<I, P>(mut self, paths: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: Into<String>,
    {
        self.except.extend(paths.into_iter().map(Into::into));
        self
    }

    /// Pages for guests only, besides the login page: a returning browser goes on from there to
    /// the page the guest wanted, or [`home`](Self::home).
    #[must_use]
    pub fn guest_pages<I, P>(mut self, paths: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: Into<String>,
    {
        self.guest_pages.extend(paths.into_iter().map(Into::into));
        self
    }

    /// Where a browser that returns on a guest page goes when it wanted no other (default `/`).
    #[must_use]
    pub fn home(mut self, page: impl Into<LocalHref>) -> Self {
        self.home = page.into();
        self
    }

    /// Another session key that a returning browser's session keeps from before, besides the
    /// wanted page and `locale`. Nothing else survives: a stranger may have filled it.
    #[must_use]
    pub fn keep_in_session(mut self, key: impl Into<String>) -> Self {
        self.keep.push(key.into());
        self
    }

    /// The application's sign-out, a `POST`, for [`SignIns::forget_on_sign_out`].
    #[must_use]
    pub fn sign_out_path(mut self, path: impl Into<String>) -> Self {
        self.sign_out = Some(path.into());
        self
    }

    /// An idle end ends the remembered browser too, also when its session is already gone: a hard
    /// idle limit. It needs [`SignIns::idle`]. Without it an idle browser comes back at its next page.
    #[must_use]
    pub fn idle_forgets(mut self) -> Self {
        self.idle_forgets = true;
        self
    }

    /// Called after a secret was used that another request had replaced more than a minute
    /// before: somebody may hold a copy of the cookie. The browser is forgotten and its sign-in
    /// ended already. A failure is logged.
    #[must_use]
    pub fn on_reused<F, Fut>(mut self, hook: F) -> Self
    where
        F: Fn(U, EndedSignIn) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        self.on_reused = Some(Box::new(move |user, ended| Box::pin(hook(user, ended))));
        self
    }
}

/// A remembered browser in the store, encrypted there.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Browser {
    pub(super) owner: String,
    /// The user's id as it serializes.
    user: Value,
    /// The name on the page, the same over all returns.
    pub(super) id: String,
    secret: String,
    previous: Option<String>,
    swapped_at: i64,
    pub(super) until: i64,
    password: String,
    signed_in_at: i64,
    pub(super) last_active_at: i64,
    address: Option<IpAddr>,
    client: SignInClient,
    /// What `TwoFactor` bound the session to.
    version: Option<String>,
    generation: Option<String>,
    /// Its one live sign-in.
    handle: String,
    /// Sign-ins before it that a return has still to close: it does so once its own stands.
    #[serde(default)]
    replaces: Vec<String>,
    /// No answer with the secret has gone out yet, so the one before is still the browser's.
    #[serde(default)]
    unconfirmed: bool,
    tries: String,
}

impl Browser {
    fn handles(&self) -> impl Iterator<Item = &String> {
        self.replaces.iter().chain([&self.handle])
    }

    fn ended(&self) -> EndedSignIn {
        EndedSignIn {
            client: self.client.clone(),
            address: self.address,
        }
    }

    /// The browser as an item of the list, without a live sign-in.
    pub(super) fn entry(&self, name: &str) -> Entry {
        Entry {
            owner: self.owner.clone(),
            id: self.id.clone(),
            signed_in_at: Some(self.signed_in_at),
            opened_at: self.last_active_at,
            proved: false,
            last_active_at: self.last_active_at,
            written_at: self.last_active_at,
            address: self.address,
            client: self.client.clone(),
            password: Some(self.password.clone()),
            browser: Some(name.to_owned()),
            bound: None,
            until: Some(self.until),
        }
    }
}

pub(super) fn ttl(until: i64, now: i64) -> Duration {
    Duration::from_secs(u64::try_from(until.saturating_sub(now)).unwrap_or(0).max(1))
}

/// The cookie of a request.
#[derive(Clone)]
pub(super) struct Presented {
    name: String,
    secret: String,
}

impl Presented {
    fn parse(value: &str) -> Option<Self> {
        let (name, secret) = value.split_once('.')?;
        let plain = |text: &str, length: usize| {
            text.len() == length
                && text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        };
        (plain(name, 24) && plain(secret, 43)).then(|| Self {
            name: name.to_owned(),
            secret: secret.to_owned(),
        })
    }
}

/// What happens to the cookie with this answer.
#[derive(Default)]
pub(super) enum Change {
    #[default]
    Keep,
    Remove,
    Set {
        value: String,
        until: i64,
    },
}

/// How a request with a token goes on.
pub(super) enum Return {
    /// Not now: the guest stays one, the cookie too.
    No,
    /// The token is over.
    Over,
    Back(Box<Held>, Change),
}

enum Secret {
    Current,
    /// Replaced less than a minute ago by a request that ran beside this one.
    JustReplaced,
    /// Replaced by a return that failed: the answer with the next one never reached the browser.
    Unconfirmed,
    Reused,
}

fn secret_hash(secret: &str) -> String {
    // The secret is 256 random bits, so a plain keyed digest keeps it.
    keyed_hex(DIGEST_KEY, &[b"browser-secret", secret.as_bytes()])
}

/// The secret after `secret`: the same for every request that presents `secret`, and unknown to
/// whoever holds only the cookie or only the store.
fn next_secret(secret: &str) -> laravel::Result<String> {
    use base64::Engine;
    use hmac::{Hmac, KeyInit, Mac};
    let mut mac = <Hmac<sha2::Sha256> as KeyInit>::new_from_slice(&app_key()?)
        .map_err(|error| laravel::Error::msg(error.to_string()))?;
    mac.update(b"xitekit.browser.next\0");
    mac.update(secret.as_bytes());
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes()))
}

fn new_secret() -> laravel::Result<String> {
    use base64::Engine;
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|error| laravel::Error::msg(format!("SignIns: no random bytes: {error}")))?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

fn covers(paths: &[String], path: &str) -> bool {
    let plain = |path: &str| path.strip_suffix('/').unwrap_or(path).to_owned();
    paths.iter().any(|listed| {
        if listed.len() > 1 && listed.ends_with('/') {
            path.starts_with(listed.as_str()) || path == plain(listed)
        } else {
            plain(path) == plain(listed)
        }
    })
}

/// A page visit that the browser will show (D255 item 3): a document navigation or a full
/// Inertia visit, nothing the browser or the page loads on its own.
fn is_page_visit(request: &Request) -> bool {
    if *request.method() != Method::GET || request.prefetch() || request.is_precognitive() {
        return false;
    }
    let prerender = ["purpose", "sec-purpose", "x-purpose"]
        .into_iter()
        .any(|name| {
            request.header(name).is_some_and(|value| {
                let value = value.to_ascii_lowercase();
                value.contains("prefetch") || value.contains("prerender")
            })
        });
    let is = |name: &str, wanted: &str| request.header(name).is_none_or(|value| value == wanted);
    !prerender
        && match Client::of(request) {
            Client::Json => false,
            Client::Inertia => {
                is("sec-fetch-site", "same-origin")
                    && [
                        "x-inertia-partial-component",
                        "x-inertia-partial-data",
                        "x-inertia-partial-except",
                    ]
                    .into_iter()
                    .all(|name| request.header(name).is_none())
            }
            Client::Document => {
                is("sec-fetch-mode", "navigate")
                    && is("sec-fetch-dest", "document")
                    && !request.wants_json()
                    && !request.ajax()
            }
        }
}

/// Whether the browser says that its own page sent the request; `true` when it says nothing.
fn same_origin(request: &Request) -> bool {
    request
        .header("sec-fetch-site")
        .is_none_or(|site| site == "same-origin")
        && request
            .header("origin")
            .is_none_or(|origin| origin == request.origin())
}

impl<U: Authenticatable> SignIns<U> {
    /// Offer "remember me" as a remembered browser (D255) instead of the framework's remember-me,
    /// which is then never accepted. Off without this call.
    ///
    /// A sign-in with the tick is remembered by [`TwoFactor::sign_in`](crate::two_factor::TwoFactor::sign_in)
    /// when it knows the registry, and by [`remember`](Self::remember) otherwise. Wire
    /// [`forget_on_sign_out`](Self::forget_on_sign_out) too, and call
    /// [`end_every_sign_in`](Self::end_every_sign_in) when an account is blocked.
    ///
    /// # Panics
    ///
    /// Without [`RememberMe::never`](super::RememberMe::never): the two do not go together.
    #[must_use]
    pub fn remembered(self, remembered: Remembered<U>) -> Self {
        assert!(
            self.0.remember.rotate.is_none(),
            "SignIns::remembered replaces the framework's remember-me: build the registry with \
             `RememberMe::never()`"
        );
        self.with(|inner| inner.remembered = Some(remembered))
    }

    /// Whether [`remembered`](Self::remembered) is on.
    pub(crate) fn remembers(&self) -> bool {
        self.0.remembered.is_some()
    }

    /// Remember the browser of this sign-in, or not: the tick of the sign-in form. Call it with
    /// every completed sign-in, after `auth.login(..)` and every further step, in the same
    /// request. ([`TwoFactor::sign_in`](crate::two_factor::TwoFactor::sign_in) does it.)
    ///
    /// # Errors
    ///
    /// A route without the session.
    pub fn remember(&self, request: &Request, remember: bool) -> laravel::Result<()> {
        if self.remembers() {
            request.session()?.put(TICK_KEY, remember);
        }
        Ok(())
    }

    /// `xk.session` (D244) for the shared props: [`IdleTimeout::session_settings`] of this
    /// registry's window, and `None` in a remembered browser, which comes back after the idle
    /// end.
    ///
    /// # Errors
    ///
    /// A route without the session.
    ///
    /// [`IdleTimeout::session_settings`]: crate::IdleTimeout::session_settings
    pub fn session_settings(
        &self,
        request: &Request,
    ) -> laravel::Result<Option<xitekit_core::SessionSettings>> {
        let returns = self
            .0
            .remembered
            .as_ref()
            .is_some_and(|remembered| !remembered.idle_forgets)
            && request.session()?.has(REMEMBERED_KEY);
        Ok(if returns || !self.0.idle {
            None
        } else {
            self.0.answer.session_settings()
        })
    }

    /// End every sign-in of `user` and forget every remembered browser, on every device: when
    /// the account is blocked, its password is reset or its two-factor is reset by an
    /// administrator. From then on no request that is running signs the user in by a token.
    ///
    /// # Errors
    ///
    /// Store failures.
    pub async fn end_every_sign_in(&self, user: &U) -> laravel::Result<()> {
        let owner = self.owner_of(&serde_json::to_value(user.auth_id())?)?;
        self.0.store.close_unlisted(&owner, closed_ttl()).await?;
        crate::new_browser::end_steps(&owner).await?;
        let ended = self.end_all_but(&owner, "", None, None).await?;
        if !ended.is_empty() {
            self.report(user, true, ended).await;
        }
        Ok(())
    }

    /// Forget every remembered browser of `user`; the sign-ins of this request's browser go on,
    /// those that other browsers opened by a token end.
    pub(crate) async fn forget_browsers(&self, request: &Request, user: &U) -> laravel::Result<()> {
        let owner = self.owner_key(user)?;
        self.forget_trusted(&owner, None).await?;
        if self.remembers() {
            let session = request.session()?;
            let handle = session.get::<String>(HANDLE_KEY);
            session.forget(REMEMBERED_KEY);
            let ended = self.forget_all(&owner, None, handle.as_deref()).await?;
            if !ended.is_empty() {
                self.report(user, true, ended).await;
            }
        }
        Ok(())
    }

    /// The body of a middleware that makes a sign-out forget the browser also when its session
    /// is over or its CSRF token stale (D255 item 6). Put it **first** in the `web` group, before
    /// the session and the CSRF check:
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
    /// use laravel::container::Inject;
    /// use laravel::http::{Next, Request, Response};
    /// use laravel::prelude::*;
    /// use xitekit_laravel_rust::sign_ins::SignIns;
    ///
    /// #[laravel::http::middleware]
    /// async fn sign_out(
    ///     sign_ins: Inject<SignIns<User>>,
    ///     request: Request,
    ///     next: Next,
    /// ) -> laravel::Result<Response> {
    ///     sign_ins.forget_on_sign_out(request, next).await
    /// }
    ///
    /// Application::configure().with_middleware(|middleware, _| {
    ///     middleware.web(|web| {
    ///         // the rest of the group, then:
    ///         web.prepend(sign_out);
    ///     });
    /// });
    /// ```
    ///
    /// It also takes the framework's remember-me cookie out of every answer, should a handler ask
    /// for one.
    ///
    /// The answer of the sign-out stays what it is. A request from another origin is passed on
    /// untouched.
    ///
    /// # Errors
    ///
    /// None of its own: when the store does not answer, the cookie is removed all the same and
    /// the failure logged.
    pub async fn forget_on_sign_out(
        &self,
        request: Request,
        next: Next,
    ) -> laravel::Result<Response> {
        let sign_out = self
            .0
            .remembered
            .as_ref()
            .and_then(|remembered| remembered.sign_out.clone())
            .is_some_and(|path| covers(&[path], request.path()));
        let sent = request.cookie(&self.cookie_name());
        let Some(sent) =
            sent.filter(|_| sign_out && *request.method() == Method::POST && same_origin(&request))
        else {
            return Ok(self.without_framework_cookie(next.run(request).await));
        };
        // Before `EncryptCookies` the value is as the browser sent it.
        let presented = Presented::parse(&sent).or_else(|| {
            let text = laravel::crypt::decrypt_string(&sent).ok()?;
            Presented::parse(
                text.rsplit_once('|')
                    .map_or(text.as_str(), |(_, value)| value),
            )
        });
        // The browser first, so no return that is running survives; its sign-in after the
        // handler, which answers as it does to a live session.
        let live = match &presented {
            Some(presented) => self.sign_out_browser(presented, None).await,
            None => Ok(None),
        };
        let response = self.without_framework_cookie(next.run(request).await);
        let ended = match live {
            Ok(Some(browser)) => self.close_all(&browser, None).await,
            Ok(None) => Ok(()),
            Err(error) => Err(error),
        };
        if let Err(error) = ended {
            tracing::error!(%error, "a sign-out could not end its remembered browser");
        }
        Ok(self.with_change(response, Change::Remove))
    }

    // ---------------------------------------------------------------------------------------
    // The cookie
    // ---------------------------------------------------------------------------------------

    /// The framework's remember-me is never issued beside D255, whoever asked for it. Its cookie
    /// is queued outside the registry's middleware, so it is taken away here.
    fn without_framework_cookie(&self, mut response: Response) -> Response {
        if self.remembers() {
            let issued = format!("{REMEMBER_WEB_COOKIE}=");
            let cookies: Vec<_> = response
                .headers()
                .get_all(SET_COOKIE)
                .iter()
                .filter(|cookie| {
                    !cookie.to_str().is_ok_and(|cookie| {
                        cookie
                            .strip_prefix(&issued)
                            .is_some_and(|value| !value.is_empty() && !value.starts_with(';'))
                    })
                })
                .cloned()
                .collect();
            response.headers_mut().remove(SET_COOKIE);
            for cookie in cookies {
                response.headers_mut().append(SET_COOKIE, cookie);
            }
        }
        response
    }

    /// The cookie's name: one per kind of account, so that two on one host do not meet.
    fn cookie_name(&self) -> String {
        let kind = keyed_hex(
            DIGEST_KEY,
            &[b"browser-cookie", self.0.user_type.as_bytes()],
        );
        format!("__Host-xk_browser_{}", &kind[..12])
    }

    /// The token of `request`, and whether there is a cookie at all.
    pub(super) fn presented(&self, request: &Request) -> (Option<Presented>, bool) {
        if !self.remembers() {
            return (None, false);
        }
        let sent = request.cookie(&self.cookie_name());
        (sent.as_deref().and_then(Presented::parse), sent.is_some())
    }

    pub(super) fn with_change(&self, response: Response, change: Change) -> Response {
        let cookie = |value: String| {
            Cookie::new(self.cookie_name(), value)
                .path("/")
                .secure(true)
                .http_only(true)
                .same_site(SameSite::Lax)
        };
        match change {
            Change::Keep => response,
            Change::Remove => response.without_cookie(cookie(String::new())),
            Change::Set { value, until } => response
                .with_cookie(cookie(value).max_age(until.saturating_sub(now()).max(1).seconds())),
        }
    }

    /// A `__Host-` cookie needs HTTPS; only a browser on this computer takes it without.
    pub(super) fn needs_https(&self) -> laravel::Result<()> {
        let Some(remembered) = &self.0.remembered else {
            return Ok(());
        };
        if remembered.idle_forgets && !self.0.idle {
            return Err(laravel::Error::msg(
                "SignIns: Remembered::idle_forgets needs SignIns::idle",
            ));
        }
        let url = &laravel::config().app.url;
        let local = ["localhost", "127.0.0.1", "[::1]"].iter().any(|host| {
            url.strip_prefix("http://")
                .and_then(|rest| rest.strip_prefix(host))
                .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/']))
        });
        if url.starts_with("https://") || local {
            Ok(())
        } else {
            Err(laravel::Error::msg(
                "SignIns::remembered: a browser keeps the cookie only over HTTPS; APP_URL is not \
                 an https:// address",
            ))
        }
    }

    // ---------------------------------------------------------------------------------------
    // The return
    // ---------------------------------------------------------------------------------------

    /// Sign the browser of a guest in by its token, when this request may.
    pub(super) async fn come_back(
        &self,
        request: &Request,
        auth: &Auth<U>,
        session: &Session,
        presented: Option<&Presented>,
        sent: bool,
        seen: &Seen,
    ) -> laravel::Result<Return> {
        let Some(remembered) = &self.0.remembered else {
            return Ok(Return::No);
        };
        if !sent
            || !is_page_visit(request)
            || self
                .0
                .answer
                .is_passive_request(request.method(), request.path())
            || covers(&remembered.except, request.path())
            || crate::two_factor::step_pending(session).await?
        {
            return Ok(Return::No);
        }
        let Some(presented) = presented else {
            return Ok(Return::Over);
        };
        super::kept_by_the_server()?;
        let Some((user, browser)) = self.swap(remembered, presented, seen).await? else {
            return Ok(Return::Over);
        };
        self.open(remembered, auth, session, presented, seen, user, browser)
            .await
    }

    /// Open the sign-in of a browser whose token was accepted.
    #[expect(clippy::too_many_arguments, reason = "one caller")]
    async fn open(
        &self,
        remembered: &Remembered<U>,
        auth: &Auth<U>,
        session: &Session,
        presented: &Presented,
        seen: &Seen,
        user: U,
        browser: Browser,
    ) -> laravel::Result<Return> {
        let handle = browser.handle.clone();
        let entry = Entry {
            opened_at: seen.now,
            last_active_at: seen.now,
            written_at: seen.now,
            address: seen.address,
            client: seen.client.clone(),
            bound: Some(bound(
                browser.version.as_deref(),
                browser.generation.as_deref(),
            )),
            ..browser.entry(&presented.name)
        };
        self.0
            .store
            .create(&browser.owner, &handle, seal(&entry)?, entry_ttl())
            .await?;
        // Looked up after the write: whoever ends the browser marks it first and collects its
        // sign-in then, so one of the two sees the other. A block or a new password that did not
        // come through the registry shows in the user.
        let still = (remembered.find)(browser.user.clone()).await?;
        if self.0.store.closed(&presented.name).await?
            || !still
                .as_ref()
                .map(password_digest)
                .transpose()?
                .is_some_and(|digest| digest == browser.password)
        {
            self.forget(&browser.owner, &presented.name, None).await?;
            self.close(&browser.owner, &handle).await?;
            return Ok(Return::Over);
        }
        if self.0.store.closed(&handle).await? {
            // Only this sign-in is over: a later return of the same browser replaced it.
            self.close(&browser.owner, &handle).await?;
            return Ok(Return::No);
        }
        // At most one live sign-in: the one this token opened before is over, but only now that
        // the new one stands.
        for before in &browser.replaces {
            self.close(&browser.owner, before).await?;
        }
        let kept: Vec<(String, Value)> = remembered
            .keep
            .iter()
            .filter_map(|key| Some((key.clone(), session.get::<Value>(key)?)))
            .collect();
        session.invalidate()?;
        auth.login(&user).await?;
        for (key, value) in kept {
            session.put(&key, value);
        }
        session.put(HANDLE_KEY, &handle);
        session.put(TRIES_KEY, &browser.tries);
        session.put(REMEMBERED_KEY, true);
        session.put(UNJUDGED_KEY, true);
        if let Some(version) = &browser.version {
            session.put(SESSION_VERSION, version);
        }
        if let Some(generation) = &browser.generation {
            session.put(SESSION_GENERATION, generation);
        }
        // Without Inertia there is no history to clear.
        let _ = laravel::inertia::clear_history();
        let now_id = user_id(session)
            .ok_or_else(|| laravel::Error::msg("SignIns: the guard signed nobody in"))?;
        Ok(Return::Back(
            Box::new(Held {
                handle,
                entry,
                user_id: now_id,
                impersonated: false,
            }),
            Change::Set {
                value: format!("{}.{}", presented.name, next_secret(&presented.secret)?),
                until: browser.until,
            },
        ))
    }

    /// The answer with the next secret goes out: from now on the one before is over after the
    /// minute. Until then a return that failed, or a parallel one, leaves the browser the secret
    /// it has.
    pub(super) async fn confirm(&self, session: &Session, name: &str, handle: &str) {
        let confirmed = async {
            for _ in 0..SWAP_TRIES {
                let Some((sealed, browser)) = self.browser(name).await? else {
                    return Ok(());
                };
                if browser.handle != handle || !browser.unconfirmed && browser.replaces.is_empty() {
                    return Ok(());
                }
                let ttl = ttl(browser.until, now());
                let next = seal(&Browser {
                    unconfirmed: false,
                    replaces: Vec::new(),
                    ..browser
                })?;
                if self.0.store.swap_browser(name, &sealed, next, ttl).await? {
                    return Ok(());
                }
            }
            Err(laravel::Error::msg("the record kept changing"))
        };
        // The browser is signed in all the same; its next request confirms it in `follow`.
        if let Err(error) = confirmed.await {
            session.put(UNCONFIRMED_KEY, true);
            tracing::error!(%error, "a return of a remembered browser was not confirmed");
        }
    }

    /// Check the token and replace its secret; the user and the record that holds now.
    async fn swap(
        &self,
        remembered: &Remembered<U>,
        presented: &Presented,
        seen: &Seen,
    ) -> laravel::Result<Option<(U, Browser)>> {
        let name = &presented.name;
        for _ in 0..SWAP_TRIES {
            let Some((sealed, browser)) = self.browser(name).await? else {
                return Ok(None);
            };
            // Another kind of account in the same store: no token of this one.
            if !self.is_ours(&browser)? {
                return Ok(None);
            }
            let secret = self.judge(&browser, presented, seen.now);
            if matches!(secret, Secret::Reused) {
                self.reused(&browser, name, None).await?;
                return Ok(None);
            }
            let user = self.user_of(remembered, &browser).await?;
            let Some(user) = user.filter(|_| !self.is_over(&browser, seen.now)) else {
                self.forget(&browser.owner, name, None).await?;
                return Ok(None);
            };
            if matches!(secret, Secret::JustReplaced) {
                return Ok(Some((user, browser)));
            }
            let (secret, previous) = if matches!(secret, Secret::Unconfirmed) {
                (browser.secret.clone(), browser.previous.clone())
            } else {
                let next = secret_hash(&next_secret(&presented.secret)?);
                (next, Some(browser.secret.clone()))
            };
            let next = Browser {
                secret,
                previous,
                swapped_at: seen.now,
                replaces: browser.handles().cloned().collect(),
                handle: random_id()?,
                unconfirmed: true,
                last_active_at: seen.now,
                address: seen.address,
                client: seen.client.clone(),
                ..browser
            };
            if self
                .0
                .store
                .swap_browser(name, &sealed, seal(&next)?, ttl(next.until, seen.now))
                .await?
            {
                return Ok(Some((user, next)));
            }
        }
        Err(laravel::Error::msg(
            "SignIns: a remembered browser's record kept changing",
        ))
    }

    fn is_ours(&self, browser: &Browser) -> laravel::Result<bool> {
        Ok(browser.owner == self.owner_of(&browser.user)?)
    }

    /// The hard end, and the idle end where it is one (D255 item 6).
    fn is_over(&self, browser: &Browser, now: i64) -> bool {
        let forgets = self
            .0
            .remembered
            .as_ref()
            .is_some_and(|remembered| remembered.idle_forgets);
        browser.until <= now || (forgets && self.is_idle(browser.last_active_at, now))
    }

    fn judge(&self, browser: &Browser, presented: &Presented, now: i64) -> Secret {
        let hash = secret_hash(&presented.secret);
        let is = |known: &str| constant_time_eq(known.as_bytes(), hash.as_bytes());
        if is(&browser.secret) {
            Secret::Current
        } else if !browser.previous.as_deref().is_some_and(is) {
            Secret::Reused
        } else if now.saturating_sub(browser.swapped_at) <= GRACE_SECONDS {
            Secret::JustReplaced
        } else if browser.unconfirmed {
            Secret::Unconfirmed
        } else {
            Secret::Reused
        }
    }

    /// The user of `browser`, if the record's password is still theirs.
    async fn user_of(
        &self,
        remembered: &Remembered<U>,
        browser: &Browser,
    ) -> laravel::Result<Option<U>> {
        let Some(user) = (remembered.find)(browser.user.clone()).await? else {
            return Ok(None);
        };
        Ok((password_digest(&user)? == browser.password).then_some(user))
    }

    async fn reused(
        &self,
        browser: &Browser,
        name: &str,
        keep: Option<&str>,
    ) -> laravel::Result<()> {
        self.forget(&browser.owner, name, keep).await?;
        tracing::warn!(
            "a replaced secret of a remembered browser was used; the browser is forgotten"
        );
        if let Some(remembered) = &self.0.remembered
            && let Some(hook) = &remembered.on_reused
        {
            let told = async {
                match (remembered.find)(browser.user.clone()).await? {
                    Some(user) => hook(user, browser.ended()).await,
                    None => Ok(()),
                }
            };
            if let Err(error) = told.await {
                tracing::error!(%error, "the hook of a reused remembered browser failed");
            }
        }
        Ok(())
    }

    /// The answer of a browser that returned on a page for guests: on to the page it wanted.
    pub(super) fn onward(&self, request: &Request) -> Option<Response> {
        let remembered = self.0.remembered.as_ref()?;
        let path = request.path();
        let login = self.0.answer.login_path();
        (covers(&[login], path) || covers(&remembered.guest_pages, path)).then(|| {
            let to = crate::intended_page(request, remembered.home.as_str());
            Redirect::to(to.as_str())
                .status(StatusCode::FOUND)
                .into_response()
        })
    }

    // ---------------------------------------------------------------------------------------
    // Keeping and ending
    // ---------------------------------------------------------------------------------------

    /// The record under `name` and its sealed text. One that cannot be read counts as none.
    pub(super) async fn browser(&self, name: &str) -> laravel::Result<Option<(String, Browser)>> {
        let Some(sealed) = self.0.store.browser(name).await? else {
            return Ok(None);
        };
        Ok(open::<Browser>(&sealed).map(|browser| (sealed, browser)))
    }

    /// Forget the browser `name`: the marker first, so a return that is running undoes itself,
    /// then its sign-in (unless it is `keep`), then the record. What ended; `None` with `keep`.
    pub(super) async fn forget(
        &self,
        owner: &str,
        name: &str,
        keep: Option<&str>,
    ) -> laravel::Result<Option<EndedSignIn>> {
        self.0.store.close(name, closed_ttl()).await?;
        let browser = self.browser(name).await?.map(|(_, browser)| browser);
        if let Some(browser) = &browser
            && browser.owner == owner
        {
            self.close_all(browser, keep).await?;
        }
        self.0.store.remove_browser(owner, name).await?;
        Ok(browser
            .filter(|browser| {
                !browser
                    .handles()
                    .any(|handle| keep == Some(handle.as_str()))
            })
            .map(|browser| browser.ended()))
    }

    /// Close the sign-ins of `browser` but `keep`.
    async fn close_all(&self, browser: &Browser, keep: Option<&str>) -> laravel::Result<()> {
        for handle in browser.handles() {
            if keep != Some(handle.as_str()) {
                self.close(&browser.owner, handle).await?;
            }
        }
        Ok(())
    }

    /// Forget the browsers of `owner` but `except`. `keep` is a sign-in that goes on.
    pub(super) async fn forget_all(
        &self,
        owner: &str,
        except: Option<&str>,
        keep: Option<&str>,
    ) -> laravel::Result<Vec<EndedSignIn>> {
        let mut ended = Vec::new();
        if self.remembers() {
            for name in self.0.store.browsers(owner).await? {
                if except != Some(name.as_str()) {
                    ended.extend(self.forget(owner, &name, keep).await?);
                }
            }
        }
        Ok(ended)
    }

    /// The browser of this token is forgotten, by a sign-out or another sign-in in it; the
    /// sign-in `keep` goes on.
    pub(super) async fn end_presented(
        &self,
        presented: &Presented,
        keep: Option<&str>,
    ) -> laravel::Result<()> {
        if let Some(browser) = self.sign_out_browser(presented, keep).await? {
            self.close_all(&browser, keep).await?;
        }
        Ok(())
    }

    /// Forget the browser of this token and return its record: its sign-in is still to be
    /// closed. `None` when there is nothing left to close.
    async fn sign_out_browser(
        &self,
        presented: &Presented,
        keep: Option<&str>,
    ) -> laravel::Result<Option<Browser>> {
        let Some((_, known)) = self.browser(&presented.name).await? else {
            return Ok(None);
        };
        if !self.is_ours(&known)? {
            return Ok(None);
        }
        if matches!(self.judge(&known, presented, now()), Secret::Reused) {
            self.reused(&known, &presented.name, keep).await?;
            return Ok(None);
        }
        self.0.store.close(&presented.name, closed_ttl()).await?;
        // Again after the marker: a return may have replaced the sign-in since.
        let latest = self.browser(&presented.name).await?;
        self.0
            .store
            .remove_browser(&known.owner, &presented.name)
            .await?;
        Ok(Some(latest.map_or(known, |(_, browser)| browser)))
    }

    /// Whether the browser of `request` is a live remembered browser of `owner` (D256 item 2). Its
    /// secret is not replaced; one that was replaced before is reuse, as at a return.
    pub(super) async fn knows_remembered(
        &self,
        request: &Request,
        user: &U,
        owner: &str,
    ) -> laravel::Result<bool> {
        let Some(presented) = self.presented(request).0 else {
            return Ok(false);
        };
        let Some((_, browser)) = self.browser(&presented.name).await? else {
            return Ok(false);
        };
        if browser.owner != owner {
            return Ok(false);
        }
        if matches!(self.judge(&browser, &presented, now()), Secret::Reused) {
            self.reused(&browser, &presented.name, None).await?;
            return Ok(false);
        }
        Ok(!self.is_over(&browser, now()) && browser.password == password_digest(user)?)
    }

    /// The tick of a sign-in that this request completed.
    pub(super) fn ticked(&self, session: &Session) -> Option<bool> {
        session.pull::<bool>(TICK_KEY)
    }

    /// A completed sign-in of the browser: the token it had ends, and with the tick it gets a
    /// new one.
    pub(super) async fn start_browser(
        &self,
        session: &Session,
        user: &U,
        handle: &str,
        presented: Option<&Presented>,
        remember: bool,
        seen: &Seen,
    ) -> laravel::Result<Change> {
        session.forget(REMEMBERED_KEY);
        session.forget(TRIES_KEY);
        if session.pull::<bool>(UNJUDGED_KEY).is_some() {
            // What the browser came back with says nothing about this sign-in. `TwoFactor` takes
            // the mark away itself where it signs in and binds the session.
            session.forget(SESSION_VERSION);
            session.forget(SESSION_GENERATION);
        }
        let Some(remembered) = self.0.remembered.as_ref() else {
            return Ok(Change::Keep);
        };
        if let Some(presented) = presented {
            self.end_presented(presented, Some(handle)).await?;
        }
        let Some(mut entry) = self.entry(handle).await? else {
            return Ok(Change::Remove);
        };
        let was_browser = entry.until.take().is_some() || entry.browser.is_some();
        if let Some(before) = entry.browser.take() {
            self.forget(&entry.owner, &before, Some(handle)).await?;
        }
        if !remember && was_browser {
            // No longer a sign-in of the browser, nor one that ends with its token.
            self.0
                .store
                .update(&entry.owner, handle, seal(&entry)?, entry_ttl())
                .await?;
        }
        if !remember {
            return Ok(Change::Remove);
        }
        self.make_room(&entry.owner).await?;
        let (name, secret) = (random_id()?, new_secret()?);
        let browser = Browser {
            owner: entry.owner.clone(),
            user: serde_json::to_value(user.auth_id())?,
            id: entry.id.clone(),
            secret: secret_hash(&secret),
            previous: None,
            swapped_at: seen.now,
            until: seen
                .now
                .saturating_add(i64::try_from(remembered.lifetime.as_secs()).unwrap_or(0)),
            password: password_digest(user)?,
            signed_in_at: seen.now,
            last_active_at: seen.now,
            address: seen.address,
            client: seen.client.clone(),
            version: session.get(SESSION_VERSION),
            generation: session.get(SESSION_GENERATION),
            handle: handle.to_owned(),
            replaces: Vec::new(),
            unconfirmed: false,
            tries: handle.to_owned(),
        };
        entry.browser = Some(name.clone());
        entry.bound = Some(bound(
            browser.version.as_deref(),
            browser.generation.as_deref(),
        ));
        self.0
            .store
            .create_browser(
                &entry.owner,
                &name,
                seal(&browser)?,
                ttl(browser.until, seen.now),
            )
            .await?;
        if !self
            .0
            .store
            .update(&entry.owner, handle, seal(&entry)?, entry_ttl())
            .await?
            || self.0.store.closed(&name).await?
        {
            // Ended meanwhile.
            self.forget(&entry.owner, &name, None).await?;
            return Ok(Change::Remove);
        }
        session.put(REMEMBERED_KEY, true);
        session.put(TRIES_KEY, &browser.tries);
        Ok(Change::Set {
            value: format!("{name}.{secret}"),
            until: browser.until,
        })
    }

    async fn make_room(&self, owner: &str) -> laravel::Result<()> {
        let mut browsers = Vec::new();
        for name in self.0.store.browsers(owner).await? {
            let since = self
                .browser(&name)
                .await?
                .map_or(0, |(_, browser)| browser.signed_in_at);
            browsers.push((since, name));
        }
        browsers.sort();
        let over = (browsers.len() + 1).saturating_sub(MAX_BROWSERS);
        for (_, name) in browsers.into_iter().take(over) {
            self.forget(owner, &name, None).await?;
        }
        Ok(())
    }

    /// Whether the session is bound to another two-factor state than its browser's record.
    pub(super) fn is_rebound(&self, session: &Session, entry: &Entry) -> bool {
        entry.browser.is_some() && entry.bound != Some(bound_of(session))
    }

    /// Bring the record in line with its live sign-in: where it is, and what a return must find
    /// unchanged. Only a sign-in the record names may write. With `impersonated` the session's
    /// two-factor state is another user's.
    pub(super) async fn follow(
        &self,
        session: &Session,
        user: &U,
        handle: &str,
        entry: &mut Entry,
        impersonated: bool,
    ) -> laravel::Result<()> {
        let Some(name) = entry.browser.clone().filter(|_| self.remembers()) else {
            session.forget(UNCONFIRMED_KEY);
            return Ok(());
        };
        for _ in 0..SWAP_TRIES {
            let known = self.browser(&name).await?;
            let Some((sealed, mut browser)) = known.filter(|(_, browser)| {
                browser.owner == entry.owner && browser.handles().any(|known| known == handle)
            }) else {
                // Forgotten while the sign-in goes on.
                session.forget(UNCONFIRMED_KEY);
                session.forget(REMEMBERED_KEY);
                entry.browser = None;
                return Ok(());
            };
            let version = session.get::<String>(SESSION_VERSION);
            if !impersonated && browser.version.is_some() && browser.version != version {
                // The actor's two-factor changed elsewhere: the session goes on by the guard's
                // rules, no browser comes back by what it passed before.
                let ended = self
                    .forget_bound_to_another(&entry.owner, version.as_deref(), handle)
                    .await?;
                if !ended.is_empty() {
                    self.report(user, true, ended).await;
                }
                session.forget(REMEMBERED_KEY);
                entry.browser = None;
                return Ok(());
            }
            browser.last_active_at = browser.last_active_at.max(entry.last_active_at);
            browser.address = entry.address;
            browser.client = entry.client.clone();
            if let Some(password) = &entry.password {
                browser.password.clone_from(password);
            }
            if !impersonated {
                browser.version = version;
                browser.generation = session.get(SESSION_GENERATION);
                entry.bound = Some(bound_of(session));
            }
            if browser.handle == handle {
                browser.unconfirmed = false;
                browser.replaces.clear();
            }
            if self
                .0
                .store
                .swap_browser(&name, &sealed, seal(&browser)?, ttl(browser.until, now()))
                .await?
            {
                session.forget(UNCONFIRMED_KEY);
                return Ok(());
            }
        }
        Err(laravel::Error::msg(
            "SignIns: a remembered browser's record kept changing",
        ))
    }

    /// Forget the browsers of `owner` that passed another two-factor state than `version`; one
    /// that was remembered since stays. The sign-in `keep` goes on.
    async fn forget_bound_to_another(
        &self,
        owner: &str,
        version: Option<&str>,
        keep: &str,
    ) -> laravel::Result<Vec<EndedSignIn>> {
        let mut ended = Vec::new();
        for name in self.0.store.browsers(owner).await? {
            if let Some((_, browser)) = self.browser(&name).await?
                && browser.version.is_some()
                && browser.version.as_deref() != version
            {
                ended.extend(self.forget(owner, &name, Some(keep)).await?);
            }
        }
        Ok(ended)
    }

    /// Give the session back what its remembered browser needs, after an impersonation began or
    /// ended in it. At the end also the two-factor state, which the guard bound to the other user.
    pub(super) async fn restore(
        &self,
        session: &Session,
        entry: &Entry,
        impersonated: bool,
    ) -> laravel::Result<()> {
        let Some(name) = entry.browser.as_ref().filter(|_| self.remembers()) else {
            return Ok(());
        };
        if let Some((_, browser)) = self.browser(name).await? {
            session.put(REMEMBERED_KEY, true);
            session.put(TRIES_KEY, &browser.tries);
            if !impersonated {
                if let Some(version) = &browser.version {
                    session.put(SESSION_VERSION, version);
                }
                if let Some(generation) = &browser.generation {
                    session.put(SESSION_GENERATION, generation);
                }
            }
        }
        Ok(())
    }

    /// The remembered browsers of `owner` for the list; those that are over are forgotten.
    pub(super) async fn living_browsers(
        &self,
        owner: &str,
        password: &str,
        now: i64,
    ) -> laravel::Result<Vec<(String, Browser)>> {
        let mut living = Vec::new();
        if !self.remembers() {
            return Ok(living);
        }
        for name in self.0.store.browsers(owner).await? {
            match self.browser(&name).await? {
                Some((_, browser))
                    if browser.owner == owner
                        && !self.is_over(&browser, now)
                        && browser.password == password =>
                {
                    living.push((name, browser));
                }
                Some(_) => {
                    self.forget(owner, &name, None).await?;
                }
                None => {}
            }
        }
        Ok(living)
    }

    /// After the handler: whether the session ended alone.
    pub(super) fn stays_remembered(&self, response: &Response) -> bool {
        self.0
            .remembered
            .as_ref()
            .is_some_and(|remembered| !remembered.idle_forgets)
            && response.extensions().get::<OnlySessionOver>().is_some()
    }
}

fn bound_of(session: &Session) -> String {
    bound(
        session.get::<String>(SESSION_VERSION).as_deref(),
        session.get::<String>(SESSION_GENERATION).as_deref(),
    )
}

fn bound(version: Option<&str>, generation: Option<&str>) -> String {
    keyed_hex(
        DIGEST_KEY,
        &[
            b"browser-bound",
            version.unwrap_or("").as_bytes(),
            generation.unwrap_or("").as_bytes(),
        ],
    )
}

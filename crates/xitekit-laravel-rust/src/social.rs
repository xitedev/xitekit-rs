//! Sign-in through an external identity provider (D215) on laravel-rust's `auth::social`.
//!
//! The framework module does the OAuth part (`state`, PKCE S256, the code exchange, the
//! provider's profile). This module adds what D215 asks on top of it:
//!
//! - a **flow record** per start, in the cache under an opaque id the session holds, single use,
//!   at most [`FLOW_SECONDS`]; only the record sets the mode (`sign_in` or `link`), and the
//!   callback requires it, under `social::fake()` too;
//! - **one answer for every refusal** (a `303` to the login page with
//!   [`PROVIDER_FAILED`] under `email`, or to the settings page with a [`LINK_FAILED`] toast);
//!   a provider's error text goes to the log only, as a fixed reason code and a short detail;
//! - **claim checks** of the identity token (`iss`, `aud`/`azp`, `exp`, `iat`, `sub`) for
//!   Google;
//! - **no bypass**: a found actor goes through [`TwoFactor::sign_in`], the second step after a
//!   password (D76 items 2 and 5, amended by D215 item 4);
//! - the **`profile.social`** settings: link (after re-authentication, through a link intent
//!   bound to the login session) and unlink (the actor's other sessions end).
//!
//! The application stores the links ([`SocialAccounts`]), chooses the providers
//! ([`SocialProviderConfig`]) and audits ([`SocialAccounts::on_event`]).
//!
//! # Wiring
//!
//! ```text
//! GET  /auth/{provider}/redirect        social.start(&request, &auth, &provider)
//! GET  /auth/{provider}/callback        social.callback(&request, &auth, &two_factor, &provider)
//! GET  /profile/social                  social.settings_form(&two_factor, &user)
//! POST /_xk/profile/social/{action}     social.action(&mut request, &auth, &two_factor, &action)
//! GET  /login                           auth::login().providers(social.providers())
//! ```
//!
//! The callback route must be the one in `{PROVIDER}_REDIRECT_URI` (absolute), the session
//! cookie `SameSite=Lax` (a `Strict` cookie never reaches the cross-site callback), and the
//! cache a shared store (`database` or `redis`).

use std::future::Future;
use std::marker::PhantomData;

use laravel::auth::social::{self, Provider};
use laravel::auth::{Auth, Authenticatable};
use laravel::cache;
use laravel::http::{IntoResponse, Json, Redirect, Request, Response, StatusCode};
use laravel::time::ToSpan;
use laravel::validation::InvalidInput;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use xitekit_core::auth::{
    self as core_auth, AuthProvider, SocialAction, SocialProvider, SocialResponse, SocialState,
};
use xitekit_core::{Form, LocalHref, Toast, ToastType};

use crate::two_factor::{
    NextStep, TwoFactor, TwoFactorStore, actor_key, app_key, keyed_hex, now_seconds, random_token,
};

/// How long a flow record and a link intent live (D215 items 2 and 6: at most 10 minutes).
pub const FLOW_SECONDS: i64 = 10 * 60;
/// Skew allowed on `exp` and `iat` of an identity token (D215 item 3).
pub const CLAIM_SKEW_SECONDS: i64 = 5 * 60;
/// Starts and callbacks per address per minute (D215 item 5, RECOMMENDED 10).
pub const PER_ADDRESS_PER_MINUTE: i64 = 10;
/// Failed callbacks per provider and address per minute.
pub const FAILED_PER_MINUTE: i64 = 5;

/// The one message of every refused sign-in through a provider (`auth.login.provider_failed`),
/// under `email` on the login page. `{provider}` is the provider's label.
pub const PROVIDER_FAILED: &str = "Couldn't sign in with {provider}. Sign in with your password, then connect {provider} in your profile.";
/// A refused link (`auth.profile.social.failed`).
pub const LINK_FAILED: &str = "Couldn't connect {provider}. Try again.";
/// An identity linked to another actor (`auth.profile.social.taken`).
pub const LINK_TAKEN: &str = "This {provider} account is connected to another user.";
/// A second identity of one provider (`auth.profile.social.already`).
pub const LINK_ALREADY: &str = "Disconnect {provider} first.";
/// A stored link (`auth.profile.social.linked`).
pub const LINKED: &str = "{account} on {provider} is connected.";
/// The message under `provider` of a link or unlink naming no offered provider.
pub const PROVIDER_UNKNOWN: &str = "The provider is invalid.";

mod telegram;

pub use telegram::{
    AUTHORIZE_URL as TELEGRAM_AUTHORIZE_URL, ISSUER as TELEGRAM_ISSUER,
    JWKS_URL as TELEGRAM_JWKS_URL, SCOPES as TELEGRAM_SCOPES, TOKEN_URL as TELEGRAM_TOKEN_URL,
};

/// Parameters the flow sets itself or that would change how the answer comes back:
/// [`SocialProviderConfig::parameter`] refuses them (any case).
const RESERVED_PARAMETERS: [&str; 14] = [
    "client_id",
    "client_secret",
    "redirect_uri",
    "response_type",
    "response_mode",
    "scope",
    "state",
    "nonce",
    "code",
    "code_challenge",
    "code_challenge_method",
    "code_verifier",
    "request",
    "request_uri",
];

const SESSION_FLOW: &str = "_xk_social.flow";
/// Whether a guest session is on its way back from a provider.
pub(crate) async fn flow_pending(session: &laravel::session::Session) -> laravel::Result<bool> {
    match session.get::<String>(SESSION_FLOW) {
        Some(id) => Ok(cache::has(&flow_key(&id)).await?),
        None => Ok(false),
    }
}

const SESSION_INTENT: &str = "_xk_social.intent";
const GOOGLE_ISSUERS: &[&str] = &["https://accounts.google.com", "accounts.google.com"];
const DETAIL_LIMIT: usize = 200;

/// An identity a provider vouched for, reduced to what the application may keep: the provider's
/// token and raw claims are dropped before the application sees it (D215 item 8). `Debug`
/// redacts the subject.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SocialIdentity {
    /// The provider id (`google`).
    pub provider: String,
    /// The provider's subject (`sub`): the only key the actor is found by. Never send it to a
    /// client, a URL, a flash or a log.
    pub subject: String,
    /// Display text for the settings page (a masked email or a name), never the subject.
    pub display: String,
    /// The email the provider marked as verified, if any. Never a key: v1 links nothing by
    /// email.
    pub verified_email: Option<String>,
    /// Google's hosted domain (`hd`), for an application that requires one.
    pub hosted_domain: Option<String>,
}

impl std::fmt::Debug for SocialIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SocialIdentity")
            .field("provider", &self.provider)
            .field("subject", &"<redacted>")
            .field("display", &self.display)
            .finish_non_exhaustive()
    }
}

/// A link of the actor, for the settings page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedIdentity {
    /// The provider id.
    pub provider: String,
    /// The display text stored at link time ([`SocialIdentity::display`]).
    pub account: String,
    /// When it was linked, an RFC 3339 instant.
    pub linked_at: Option<String>,
}

/// What [`SocialAccounts::link`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkOutcome {
    /// Stored.
    Linked,
    /// The identity is linked to another actor (a unique-key race included: never a `500`).
    Taken,
    /// The actor already has an identity of this provider.
    AlreadyLinked,
}

/// What [`SocialAccounts::unlink`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnlinkOutcome {
    /// Deleted.
    Unlinked,
    /// It is the actor's last way to sign in: kept.
    LastWay,
    /// The actor has no identity of this provider.
    NotLinked,
}

/// Why a callback was refused: the log and [`SocialEvent::SignInRefused`] carry it, the user
/// never sees it (D215 item 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RefusalReason {
    /// No flow record, another provider's, an expired or a reused one.
    NoFlow,
    /// The provider refused or failed, or its answer could not be trusted.
    Provider,
    /// The identity token failed a claim check.
    Claims,
    /// No actor has this identity.
    Unknown,
    /// The actor may not sign in (blocked, gone).
    Inactive,
    /// The provider needs the actor's two-factor, and the actor has none.
    TwoFactorRequired,
    /// An actor was signed in when a `sign_in` callback came back.
    SignedIn,
    /// The actor or the login session changed since the link was asked for.
    SessionChanged,
    /// Too many callbacks from this address.
    Throttled,
}

impl RefusalReason {
    /// The fixed code of the log line.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::NoFlow => "no_flow",
            Self::Provider => "provider",
            Self::Claims => "claims",
            Self::Unknown => "unknown_identity",
            Self::Inactive => "inactive",
            Self::TwoFactorRequired => "two_factor_required",
            Self::SignedIn => "signed_in",
            Self::SessionChanged => "session_changed",
            Self::Throttled => "throttled",
        }
    }
}

/// Something the application audits or notifies about (D215 item 7). The hook runs after the
/// state changed; its failure is logged, never undoes the flow.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SocialEvent {
    /// A callback found the actor and opened the two-factor challenge.
    ChallengeOpened {
        /// The provider id.
        provider: String,
    },
    /// A callback found the actor and opened the step that confirms a new browser with a mailed
    /// code ([`NewBrowser`](crate::new_browser::NewBrowser), D256).
    NewBrowserOpened {
        /// The provider id.
        provider: String,
    },
    /// A callback signed the actor in (no two-factor, or a remembered device). After a
    /// challenge or a new-browser step, the application audits the sign-in where that passes.
    SignedIn {
        /// The provider id.
        provider: String,
    },
    /// A callback was refused (the actor is known only for a refusal after it was found).
    SignInRefused {
        /// The provider id.
        provider: String,
        /// Why.
        reason: RefusalReason,
    },
    /// An identity was linked: notify the actor, naming `account`.
    Linked {
        /// The provider id.
        provider: String,
        /// The display text of the linked identity.
        account: String,
    },
    /// An identity was unlinked.
    Unlinked {
        /// The provider id.
        provider: String,
    },
    /// Every link of the actor was removed (a password reset, an administrator's reset of
    /// two-factor): notify the actor.
    LinksRemoved,
}

/// The application's links of external identities (D215 item 7). Keep `(provider, subject)`
/// and `(actor, provider)` unique in the database.
pub trait SocialAccounts<U: Authenticatable>: Send + Sync + 'static {
    /// The actor linked to `(provider, subject)`. Never look an actor up by email.
    fn find(
        &self,
        provider: &str,
        subject: &str,
    ) -> impl Future<Output = laravel::Result<Option<U>>> + Send;

    /// The actor's links.
    fn identities(
        &self,
        user: &U,
    ) -> impl Future<Output = laravel::Result<Vec<LinkedIdentity>>> + Send;

    /// Store a link: [`LinkOutcome::Taken`] when the identity belongs to another actor (a
    /// unique-key violation included), [`LinkOutcome::AlreadyLinked`] when the actor has one of
    /// this provider.
    fn link(
        &self,
        user: &U,
        identity: &SocialIdentity,
    ) -> impl Future<Output = laravel::Result<LinkOutcome>> + Send;

    /// Delete the actor's link of `provider` in one transaction that locks the actor's row and
    /// checks first that another way to sign in is left (a password or another link), so two
    /// concurrent unlinks never leave none.
    fn unlink(
        &self,
        user: &U,
        provider: &str,
    ) -> impl Future<Output = laravel::Result<UnlinkOutcome>> + Send;

    /// Whether unlinking `provider` leaves the actor a way to sign in (the settings page offers
    /// `unlink` only then; [`unlink`](Self::unlink) checks again under the lock). By default:
    /// the actor has a password or another link.
    fn may_unlink(
        &self,
        user: &U,
        provider: &str,
    ) -> impl Future<Output = laravel::Result<bool>> + Send {
        async move {
            if user.auth_password().is_some() {
                return Ok(true);
            }
            let others = self
                .identities(user)
                .await?
                .into_iter()
                .filter(|identity| identity.provider != provider)
                .count();
            Ok(others > 0)
        }
    }

    /// Whether the actor may sign in now (not blocked, not deleted): re-checked before the
    /// second step and before a link is stored. No default: a forgotten check would sign
    /// blocked actors in.
    fn active(&self, user: &U) -> impl Future<Output = laravel::Result<bool>> + Send;

    /// Whether this identity may sign `user` in or be linked, beyond `(provider, subject)`:
    /// the place for a required Google Workspace domain ([`SocialIdentity::hosted_domain`]).
    /// Default: yes.
    fn allows(
        &self,
        user: &U,
        identity: &SocialIdentity,
    ) -> impl Future<Output = laravel::Result<bool>> + Send {
        let _ = (user, identity);
        async { Ok(true) }
    }

    /// Delete every link of the actor (D215 item 7: on a password reset and an administrator's
    /// reset of two-factor; call [`SocialAuth::forget_links`], which notifies).
    fn unlink_all(&self, user: &U) -> impl Future<Output = laravel::Result<()>> + Send;

    /// Audit or notify `event` (of `user` when known).
    fn on_event(
        &self,
        user: Option<&U>,
        event: SocialEvent,
    ) -> impl Future<Output = laravel::Result<()>> + Send {
        let _ = (user, event);
        async { Ok(()) }
    }
}

/// A provider the application offers.
#[derive(Debug, Clone)]
pub struct SocialProviderConfig {
    id: String,
    label: String,
    icon: Option<String>,
    start: LocalHref,
    requires_two_factor: bool,
    parameters: Vec<(String, String)>,
    kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A laravel-rust driver, no claim checks of ours.
    Framework,
    /// Google through laravel-rust's driver, with the D215 item 3 claim checks.
    Google,
    /// Telegram through this crate's own client ([`telegram`]).
    Telegram,
}

/// Why a callback got no identity from the provider.
enum Unvouched {
    /// The user cancelled at the provider.
    Denied,
    /// The provider or the exchange failed.
    Provider(String),
    /// The identity token's signature or claims failed.
    Claims(String),
}

/// What a provider vouched for, before it becomes a [`SocialIdentity`].
struct Vouched {
    id: String,
    nickname: Option<String>,
    verified_email: Option<String>,
    hosted_domain: Option<String>,
}

impl SocialProviderConfig {
    /// Google (OpenID Connect through laravel-rust's built-in driver): `prompt=select_account`,
    /// so every start shows the account choice, and the D215 item 3 claim checks. `start` is the
    /// application's start endpoint, such as `/auth/google/redirect`. Configured by
    /// `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` and an absolute `GOOGLE_REDIRECT_URI`.
    ///
    /// # Panics
    ///
    /// When `start` is not a start endpoint (a `localHref` without a query or fragment, outside
    /// `/_xk/`).
    #[must_use]
    pub fn google(start: &str) -> Self {
        let mut config = Self::new("google", "Google", start);
        config.parameters = vec![("prompt".to_owned(), "select_account".to_owned())];
        config.kind = Kind::Google;
        config
    }

    /// Telegram (OpenID Connect at `oauth.telegram.org`, through this crate's own client: its
    /// token endpoint takes HTTP Basic client authentication). Scopes `openid profile` only, the
    /// ID token checked against Telegram's keys (RS256 or ES256) and the D215 item 3 claims, and
    /// two-factor required for sign-in and linking (D215 item 7). `start` is the application's
    /// start endpoint, such as `/auth/telegram/redirect`. Configured by `TELEGRAM_CLIENT_ID`
    /// (the bot's id from BotFather), `TELEGRAM_CLIENT_SECRET` and an absolute
    /// `TELEGRAM_REDIRECT_URI` registered as an allowed URL in BotFather. No
    /// `app.social().extend(..)` is needed.
    ///
    /// # Panics
    ///
    /// When `start` is not a start endpoint.
    #[must_use]
    pub fn telegram(start: &str) -> Self {
        let mut config = Self::new("telegram", "Telegram", start);
        config.kind = Kind::Telegram;
        config.requires_two_factor = true;
        config
    }

    /// Another provider registered with laravel-rust (`app.social().extend(..)`). Offer it only
    /// if it shows its account choice or consent screen on every authorization (D215 item 2):
    /// add the parameter that forces it with [`parameter`](Self::parameter).
    ///
    /// # Panics
    ///
    /// When `id` is not a provider id or `start` not a start endpoint.
    #[must_use]
    pub fn new(id: &str, label: &str, start: &str) -> Self {
        assert!(core_auth::is_provider_id(id), "`{id}` is not a provider id");
        assert!(
            core_auth::is_start_href(start),
            "`{start}` is not a start endpoint (D215)"
        );
        Self {
            id: id.to_owned(),
            label: label.to_owned(),
            icon: None,
            start: LocalHref::new(start),
            requires_two_factor: false,
            parameters: Vec::new(),
            kind: Kind::Framework,
        }
    }

    /// The button's icon from the built-in set (for ids without a built-in mark).
    #[must_use]
    pub fn icon(mut self, icon: &str) -> Self {
        self.icon = Some(icon.to_owned());
        self
    }

    /// Sign in and link only actors with confirmed two-factor (D215 item 7; Telegram's
    /// default).
    #[must_use]
    pub fn requires_two_factor(mut self) -> Self {
        self.requires_two_factor = true;
        self
    }

    /// An authorization parameter, such as `prompt`.
    ///
    /// # Panics
    ///
    /// For a parameter the flow sets itself or one that changes how the answer comes back
    /// (`client_id`, `client_secret`, `redirect_uri`, `response_type`, `response_mode`, `scope`,
    /// `state`, `nonce`, `code`, `code_challenge`, `code_challenge_method`, `code_verifier`,
    /// `request`, `request_uri`), in any case.
    #[must_use]
    pub fn parameter(mut self, name: &str, value: &str) -> Self {
        assert!(
            !RESERVED_PARAMETERS.contains(&name.to_ascii_lowercase().as_str()),
            "the flow sets the `{name}` parameter itself"
        );
        self.parameters.push((name.to_owned(), value.to_owned()));
        self
    }

    /// The provider id.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    fn configured(&self) -> bool {
        let config = laravel::config();
        let Some(client) = config.social.client(&self.id) else {
            return false;
        };
        if self.kind != Kind::Telegram {
            return true;
        }
        // This crate builds Telegram's `redirect_uri` itself: never from the request's host.
        let plain_http_allowed = matches!(config.app.env.as_str(), "local" | "testing");
        !client.client_id.trim().is_empty()
            && !client.client_secret.trim().is_empty()
            && client.redirect.as_deref().is_some_and(|redirect| {
                redirect.starts_with("https://")
                    || (plain_http_allowed && redirect.starts_with("http://"))
            })
    }

    fn client_id(&self) -> Option<String> {
        laravel::config()
            .social
            .client(&self.id)
            .map(|client| client.client_id.clone())
    }

    /// The absolute callback URL registered with the provider (`{PROVIDER}_REDIRECT_URI`):
    /// [`configured`](Self::configured) refuses a Telegram provider without one.
    fn callback_url(&self) -> Option<String> {
        laravel::config().social.client(&self.id)?.redirect.clone()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    SignIn,
    Link,
}

#[derive(Serialize, Deserialize)]
struct FlowRecord {
    mode: Mode,
    provider: String,
    actor: Option<String>,
    login_session: Option<String>,
    issued_at: i64,
    /// The OAuth state and PKCE verifier of a provider this crate talks to itself (Telegram).
    #[serde(default)]
    oauth: Option<telegram::Login>,
}

#[derive(Serialize, Deserialize)]
struct LinkIntent {
    actor: String,
    login_session: String,
    provider: String,
    issued_at: i64,
}

/// Sign-in through external providers and the `profile.social` settings (D215).
pub struct SocialAuth<U, A> {
    accounts: A,
    providers: Vec<SocialProviderConfig>,
    login_page: LocalHref,
    settings_page: LocalHref,
    home: String,
    toast_key: String,
    _user: PhantomData<fn() -> U>,
}

impl<U, A> std::fmt::Debug for SocialAuth<U, A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SocialAuth")
            .field("providers", &self.providers)
            .field("login_page", &self.login_page)
            .field("settings_page", &self.settings_page)
            .finish_non_exhaustive()
    }
}

impl<U, A> SocialAuth<U, A>
where
    U: Authenticatable,
    U::Id: Serialize + for<'de> Deserialize<'de>,
    A: SocialAccounts<U>,
{
    /// The flows over `accounts`: refused sign-ins go back to `login_page`, link answers to
    /// `settings_page` (the page of the `profile.social` form), a signed-in actor without a link
    /// intent goes to `home`, and a sign-in without an intended page lands on `home` too.
    ///
    /// # Panics
    ///
    /// When a page is not a `localHref`.
    #[must_use]
    pub fn new(accounts: A, login_page: &str, settings_page: &str, home: &str) -> Self {
        for page in [login_page, settings_page, home] {
            assert!(
                xitekit_core::check_local_href(page).is_ok(),
                "`{page}` is not a localHref"
            );
        }
        Self {
            accounts,
            providers: Vec::new(),
            login_page: LocalHref::new(login_page),
            settings_page: LocalHref::new(settings_page),
            home: home.to_owned(),
            toast_key: "xk.toast".to_owned(),
            _user: PhantomData,
        }
    }

    /// Offer `provider` (in this order on the buttons and the settings page).
    ///
    /// # Panics
    ///
    /// On a second provider with the same id, or more than eight.
    #[must_use]
    pub fn provider(mut self, provider: SocialProviderConfig) -> Self {
        assert!(
            self.providers.iter().all(|known| known.id != provider.id),
            "provider `{}` offered twice",
            provider.id
        );
        assert!(
            self.providers.len() < core_auth::MAX_PROVIDERS,
            "at most {} providers",
            core_auth::MAX_PROVIDERS
        );
        self.providers.push(provider);
        self
    }

    /// The session flash key the application's shared props read a [`Toast`] from (default
    /// `xk.toast`).
    #[must_use]
    pub fn toast_key(mut self, key: &str) -> Self {
        key.clone_into(&mut self.toast_key);
        self
    }

    /// The application's store.
    pub fn accounts(&self) -> &A {
        &self.accounts
    }

    /// Remove every link of `user` and notify (D215 item 7): call it on a password reset and on
    /// an administrator's reset of two-factor, so an identity linked from a stolen session
    /// does not outlive the recovery. A password change keeps the links.
    ///
    /// # Errors
    ///
    /// Store failures.
    pub async fn forget_links(&self, user: &U) -> laravel::Result<()> {
        if self.accounts.identities(user).await?.is_empty() {
            return Ok(());
        }
        self.accounts.unlink_all(user).await?;
        self.notify(Some(user), SocialEvent::LinksRemoved).await;
        Ok(())
    }

    fn offered(&self, id: &str) -> Option<&SocialProviderConfig> {
        self.providers
            .iter()
            .find(|provider| provider.id == id && provider.configured())
    }

    /// The buttons of the login page (`auth.login` `providers`): the offered providers whose
    /// client is configured, or `None` when there is none (the key is then left out).
    #[must_use]
    pub fn providers(&self) -> Option<Vec<AuthProvider>> {
        let buttons: Vec<AuthProvider> = self
            .providers
            .iter()
            .filter(|provider| provider.configured())
            .map(|provider| {
                let button = AuthProvider::new(
                    provider.id.clone(),
                    xitekit_core::lang::text(
                        "Continue with :provider",
                        &[("provider", &provider.label)],
                    ),
                    provider.start.clone(),
                );
                match &provider.icon {
                    Some(icon) => button.icon(icon.clone()),
                    None => button,
                }
            })
            .collect();
        (!buttons.is_empty()).then_some(buttons)
    }

    // -----------------------------------------------------------------------------------------
    // Start
    // -----------------------------------------------------------------------------------------

    /// `GET` start endpoint of `provider`: `404` when it is not offered or not configured,
    /// `429` over [`PER_ADDRESS_PER_MINUTE`]; with a live link intent of this login session a
    /// `link` flow, otherwise a `sign_in` flow for a guest (a signed-in actor goes `home`). Every
    /// query parameter is ignored. An Inertia visit gets `409` with `X-Inertia-Location`.
    ///
    /// # Errors
    ///
    /// Cache and session failures.
    pub async fn start(
        &self,
        request: &Request,
        auth: &Auth<U>,
        provider: &str,
    ) -> laravel::Result<Response> {
        let Some(config) = self.offered(provider) else {
            return Ok(not_found());
        };
        if let Some(seconds) = over_limit(
            &format!("xksoc:start:{}", address(request)),
            PER_ADDRESS_PER_MINUTE,
        )
        .await?
        {
            return Ok(callback_headers(crate::too_many_attempts(seconds)));
        }
        let telegram_client = if config.kind == Kind::Telegram {
            let (Some(client_id), Some(callback_url)) = (config.client_id(), config.callback_url())
            else {
                return Ok(not_found());
            };
            Some((client_id, callback_url))
        } else {
            None
        };
        let session = request.session()?;
        let intent = match session.pull::<String>(SESSION_INTENT) {
            Some(id) => take::<LinkIntent>(&intent_key(&id)).await?,
            None => None,
        };
        let user = auth.user().await?;
        let record = match (intent, &user) {
            (Some(intent), Some(user))
                if intent.provider == config.id
                    && intent.actor == actor_key(user)?
                    && same_session(&intent.login_session, &session.id())?
                    && fresh(intent.issued_at) =>
            {
                FlowRecord {
                    mode: Mode::Link,
                    provider: config.id.clone(),
                    actor: Some(intent.actor),
                    login_session: Some(intent.login_session),
                    issued_at: now_seconds(),
                    oauth: None,
                }
            }
            (_, Some(_)) => return Ok(callback_headers(see_other(&self.home))),
            (_, None) => FlowRecord {
                mode: Mode::SignIn,
                provider: config.id.clone(),
                actor: None,
                login_session: None,
                issued_at: now_seconds(),
                oauth: None,
            },
        };
        let mut record = record;
        let telegram_url = match telegram_client {
            Some((client_id, callback_url)) => {
                let (login, url) = telegram::begin(&client_id, callback_url, &config.parameters)?;
                record.oauth = Some(login);
                Some(url)
            }
            None => None,
        };
        if let Some(old) = session.pull::<String>(SESSION_FLOW) {
            cache::forget(&flow_key(&old)).await?;
        }
        let id = random_token()?;
        cache::put(&flow_key(&id), &record, FLOW_SECONDS.seconds()).await?;
        session.put(SESSION_FLOW, &id);
        if let Some(url) = telegram_url {
            return Ok(callback_headers(leave_for(request, url)));
        }
        let redirect = social::provider(Provider::new(config.id.clone()))
            .with(config.parameters.clone())
            .redirect();
        Ok(callback_headers(match redirect {
            Ok(redirect) => redirect.into_response(),
            Err(error) => {
                log_refusal(&config.id, RefusalReason::Provider, &error.to_string());
                not_found()
            }
        }))
    }

    // -----------------------------------------------------------------------------------------
    // Callback
    // -----------------------------------------------------------------------------------------

    /// `GET` callback of `provider` (D215 items 2 to 5): always a `303` with `no-store` and
    /// `no-referrer`; `404` only for a provider not offered or not configured.
    ///
    /// # Errors
    ///
    /// Store, cache and session failures.
    pub async fn callback<S>(
        &self,
        request: &Request,
        auth: &Auth<U>,
        two_factor: &TwoFactor<U, S>,
        provider: &str,
    ) -> laravel::Result<Response>
    where
        S: TwoFactorStore<U>,
    {
        let Some(config) = self.offered(provider) else {
            return Ok(not_found());
        };
        let answer = self
            .answer_callback(request, auth, two_factor, config)
            .await?;
        Ok(callback_headers(answer))
    }

    async fn answer_callback<S>(
        &self,
        request: &Request,
        auth: &Auth<U>,
        two_factor: &TwoFactor<U, S>,
        config: &SocialProviderConfig,
    ) -> laravel::Result<Response>
    where
        S: TwoFactorStore<U>,
    {
        let session = request.session()?;
        // Consumed on every outcome, a cancel included.
        let record = match session.pull::<String>(SESSION_FLOW) {
            Some(id) => take::<FlowRecord>(&flow_key(&id)).await?,
            None => None,
        };
        let signed_in = auth.user().await?;
        let address = address(request);
        let mode = record.as_ref().map_or(Mode::SignIn, |record| record.mode);
        // Every callback counts, a refused one included, before any other work.
        let throttled = over_limit(&format!("xksoc:callback:{address}"), PER_ADDRESS_PER_MINUTE)
            .await?
            .is_some()
            || cache::get::<i64>(&failed_key(&config.id, &address))
                .await?
                .unwrap_or(0)
                >= FAILED_PER_MINUTE;
        if throttled {
            if record.is_none() && signed_in.is_some() {
                return Ok(see_other(&self.home));
            }
            return self
                .refuse(&address, mode, None, config, RefusalReason::Throttled, "")
                .await;
        }
        let Some(mut record) = record.filter(|record| fresh(record.issued_at)) else {
            if signed_in.is_some() {
                return Ok(see_other(&self.home));
            }
            return self
                .refuse(
                    &address,
                    Mode::SignIn,
                    None,
                    config,
                    RefusalReason::NoFlow,
                    "",
                )
                .await;
        };
        if record.provider != config.id {
            return self
                .refuse(
                    &address,
                    mode,
                    None,
                    config,
                    RefusalReason::NoFlow,
                    "another provider",
                )
                .await;
        }
        // A sign-in refused before the code is exchanged.
        if mode == Mode::SignIn && signed_in.is_some() {
            return self
                .refuse(&address, mode, None, config, RefusalReason::SignedIn, "")
                .await;
        }
        let vouched = match self.vouched(request, config, &mut record).await {
            Ok(vouched) => vouched,
            Err(Unvouched::Denied) => {
                let page = match mode {
                    Mode::SignIn => &self.login_page,
                    Mode::Link => &self.settings_page,
                };
                return Ok(see_other(page.as_str()));
            }
            Err(Unvouched::Provider(detail)) => {
                return self
                    .refuse(
                        &address,
                        mode,
                        None,
                        config,
                        RefusalReason::Provider,
                        &detail,
                    )
                    .await;
            }
            Err(Unvouched::Claims(detail)) => {
                return self
                    .refuse(&address, mode, None, config, RefusalReason::Claims, &detail)
                    .await;
            }
        };
        let identity = match self.identity(config, vouched) {
            Ok(identity) => identity,
            Err(detail) => {
                return self
                    .refuse(&address, mode, None, config, RefusalReason::Claims, &detail)
                    .await;
            }
        };
        match mode {
            Mode::SignIn => {
                self.sign_in(
                    request, auth, two_factor, config, &identity, signed_in, &address,
                )
                .await
            }
            Mode::Link => {
                self.finish_link(
                    request, two_factor, config, &record, &identity, signed_in, &address,
                )
                .await
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn sign_in<S>(
        &self,
        request: &Request,
        auth: &Auth<U>,
        two_factor: &TwoFactor<U, S>,
        config: &SocialProviderConfig,
        identity: &SocialIdentity,
        signed_in: Option<U>,
        address: &str,
    ) -> laravel::Result<Response>
    where
        S: TwoFactorStore<U>,
    {
        if signed_in.is_some() {
            return self
                .refuse(
                    address,
                    Mode::SignIn,
                    None,
                    config,
                    RefusalReason::SignedIn,
                    "",
                )
                .await;
        }
        let Some(user) = self
            .accounts
            .find(&identity.provider, &identity.subject)
            .await?
        else {
            return self
                .refuse(
                    address,
                    Mode::SignIn,
                    None,
                    config,
                    RefusalReason::Unknown,
                    "",
                )
                .await;
        };
        if !self.accounts.active(&user).await? || !self.accounts.allows(&user, identity).await? {
            return self
                .refuse(
                    address,
                    Mode::SignIn,
                    Some(&user),
                    config,
                    RefusalReason::Inactive,
                    "",
                )
                .await;
        }
        if config.requires_two_factor && two_factor.store().enrollment(&user).await?.is_none() {
            return self
                .refuse(
                    address,
                    Mode::SignIn,
                    Some(&user),
                    config,
                    RefusalReason::TwoFactorRequired,
                    "",
                )
                .await;
        }
        let response = two_factor
            .sign_in(request, auth, &user, false, &self.home)
            .await?;
        let step = response
            .headers()
            .get("location")
            .and_then(|location| location.to_str().ok())
            .and_then(|location| two_factor.step_of(location));
        let provider = config.id.clone();
        let event = match step {
            Some(NextStep::Challenge) => SocialEvent::ChallengeOpened { provider },
            Some(NextStep::NewBrowser) => SocialEvent::NewBrowserOpened { provider },
            None => SocialEvent::SignedIn { provider },
        };
        self.notify(Some(&user), event).await;
        Ok(response)
    }

    #[allow(clippy::too_many_arguments)]
    async fn finish_link<S>(
        &self,
        request: &Request,
        two_factor: &TwoFactor<U, S>,
        config: &SocialProviderConfig,
        record: &FlowRecord,
        identity: &SocialIdentity,
        signed_in: Option<U>,
        address: &str,
    ) -> laravel::Result<Response>
    where
        S: TwoFactorStore<U>,
    {
        let session = request.session()?;
        let Some(user) = signed_in else {
            return self
                .refuse(
                    address,
                    Mode::Link,
                    None,
                    config,
                    RefusalReason::SessionChanged,
                    "",
                )
                .await;
        };
        let same_actor = record.actor.as_deref() == Some(actor_key(&user)?.as_str());
        let same_session = match record.login_session.as_deref() {
            Some(mark) => same_session(mark, &session.id())?,
            None => false,
        };
        if !same_actor || !same_session {
            return self
                .refuse(
                    address,
                    Mode::Link,
                    Some(&user),
                    config,
                    RefusalReason::SessionChanged,
                    "",
                )
                .await;
        }
        if config.requires_two_factor && two_factor.store().enrollment(&user).await?.is_none() {
            return self
                .refuse(
                    address,
                    Mode::Link,
                    Some(&user),
                    config,
                    RefusalReason::TwoFactorRequired,
                    "",
                )
                .await;
        }
        if !self.accounts.active(&user).await? || !self.accounts.allows(&user, identity).await? {
            return self
                .refuse(
                    address,
                    Mode::Link,
                    Some(&user),
                    config,
                    RefusalReason::Inactive,
                    "",
                )
                .await;
        }
        let (toast_type, message) = match self.accounts.link(&user, identity).await? {
            LinkOutcome::Taken => (ToastType::Error, named(LINK_TAKEN, &config.label)),
            LinkOutcome::AlreadyLinked => (ToastType::Error, named(LINK_ALREADY, &config.label)),
            LinkOutcome::Linked => {
                let keep = two_factor.end_other_sessions(request, &user).await?;
                self.notify(
                    Some(&user),
                    SocialEvent::Linked {
                        provider: config.id.clone(),
                        account: identity.display.clone(),
                    },
                )
                .await;
                let message = xitekit_core::lang::text(
                    &LINKED
                        .replace("{provider}", ":provider")
                        .replace("{account}", ":account"),
                    &[("provider", &config.label), ("account", &identity.display)],
                );
                return Ok(keep(self.with_toast(
                    &self.settings_page,
                    ToastType::Success,
                    &message,
                )?));
            }
        };
        self.with_toast(&self.settings_page, toast_type, &message)
    }

    /// What the provider vouched for. The token and the raw claims are dropped here.
    async fn vouched(
        &self,
        request: &Request,
        config: &SocialProviderConfig,
        record: &mut FlowRecord,
    ) -> Result<Vouched, Unvouched> {
        if config.kind == Kind::Telegram {
            let laravel_config = laravel::config();
            let Some(client) = laravel_config.social.client(&config.id) else {
                return Err(Unvouched::Provider("not configured".to_owned()));
            };
            return telegram::finish(
                request,
                record.oauth.take(),
                &client.client_id,
                &client.client_secret,
                now_seconds(),
            )
            .await
            .map_err(|failure| match failure {
                telegram::Failure::Denied => Unvouched::Denied,
                telegram::Failure::Refused(detail) => Unvouched::Provider(detail),
                telegram::Failure::Claims(detail) => Unvouched::Claims(detail),
            });
        }
        let user = match social::user(Provider::new(config.id.clone())).await {
            Ok(user) => user,
            Err(social::Error::Denied) => return Err(Unvouched::Denied),
            Err(error) => return Err(Unvouched::Provider(error.to_string())),
        };
        if config.kind == Kind::Google {
            let client_id = config.client_id().unwrap_or_default();
            check_claims(&user.raw, GOOGLE_ISSUERS, &client_id, now_seconds())
                .map_err(Unvouched::Claims)?;
        }
        Ok(Vouched {
            verified_email: user.verified_email().map(str::to_owned),
            hosted_domain: user
                .raw
                .get("hd")
                .and_then(Value::as_str)
                .map(str::to_owned),
            id: user.id,
            nickname: user.nickname,
        })
    }

    /// The identity of what a provider vouched for.
    fn identity(
        &self,
        config: &SocialProviderConfig,
        vouched: Vouched,
    ) -> Result<SocialIdentity, String> {
        let subject = vouched.id.trim().to_owned();
        if subject.is_empty() {
            return Err("no subject".to_owned());
        }
        let verified_email = vouched.verified_email;
        let display = verified_email
            .as_deref()
            .map(mask_email)
            .or_else(|| vouched.nickname.as_deref().map(|nick| format!("@{nick}")))
            .filter(|display| core_auth::is_display_account(display))
            .unwrap_or_else(|| config.label.clone());
        let hosted_domain = vouched.hosted_domain;
        Ok(SocialIdentity {
            provider: config.id.clone(),
            subject,
            display,
            verified_email,
            hosted_domain,
        })
    }

    async fn count_failure(
        &self,
        config: &SocialProviderConfig,
        address: &str,
    ) -> laravel::Result<()> {
        cache::increment_or_add(&failed_key(&config.id, address), 1, 60.seconds()).await?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn refuse(
        &self,
        address: &str,
        mode: Mode,
        user: Option<&U>,
        config: &SocialProviderConfig,
        reason: RefusalReason,
        detail: &str,
    ) -> laravel::Result<Response> {
        if reason != RefusalReason::Throttled {
            self.count_failure(config, address).await?;
        }
        match mode {
            Mode::SignIn => self.refuse_sign_in(user, config, reason, detail).await,
            Mode::Link => {
                log_refusal(&config.id, reason, detail);
                self.with_toast(
                    &self.settings_page,
                    ToastType::Error,
                    &named(LINK_FAILED, &config.label),
                )
            }
        }
    }

    async fn refuse_sign_in(
        &self,
        user: Option<&U>,
        config: &SocialProviderConfig,
        reason: RefusalReason,
        detail: &str,
    ) -> laravel::Result<Response> {
        log_refusal(&config.id, reason, detail);
        self.notify(
            user,
            SocialEvent::SignInRefused {
                provider: config.id.clone(),
                reason,
            },
        )
        .await;
        Ok(Redirect::to(self.login_page.as_str())
            .status(StatusCode::SEE_OTHER)
            .with_errors(
                InvalidInput::new()
                    .for_form("default")
                    .with("email", named(PROVIDER_FAILED, &config.label)),
            )
            .into_response())
    }

    fn with_toast(
        &self,
        page: &LocalHref,
        toast_type: ToastType,
        message: &str,
    ) -> laravel::Result<Response> {
        let toast = Toast::new(
            format!("xk-social-{}", &random_token()?[..16]),
            toast_type,
            message,
        );
        Ok(Redirect::to(page.as_str())
            .status(StatusCode::SEE_OTHER)
            .with(self.toast_key.clone(), toast)
            .into_response())
    }

    async fn notify(&self, user: Option<&U>, event: SocialEvent) {
        if let Err(error) = self.accounts.on_event(user, event).await {
            tracing::warn!(%error, "a social sign-in event hook failed");
        }
    }

    // -----------------------------------------------------------------------------------------
    // Settings
    // -----------------------------------------------------------------------------------------

    /// The `social` state of `user`: every offered, configured provider, linked or not, with the
    /// actions the policy allows now (no `unlink` of the last way to sign in, no `link` of a
    /// provider that needs two-factor for an actor without it).
    ///
    /// # Errors
    ///
    /// Store failures.
    pub async fn state<S>(
        &self,
        two_factor: &TwoFactor<U, S>,
        user: &U,
    ) -> laravel::Result<SocialState>
    where
        S: TwoFactorStore<U>,
    {
        let identities = self.accounts.identities(user).await?;
        let enrolled = two_factor.store().enrollment(user).await?.is_some();
        let mut providers = Vec::new();
        for config in self
            .providers
            .iter()
            .filter(|provider| provider.configured())
        {
            let linked = identities
                .iter()
                .find(|identity| identity.provider == config.id);
            providers.push(match linked {
                Some(linked) => {
                    let may_unlink = self.accounts.may_unlink(user, &config.id).await?;
                    let mut entry =
                        SocialProvider::linked(config.id.clone(), config.label.clone(), may_unlink);
                    if core_auth::is_display_account(&linked.account) {
                        entry = entry.account(linked.account.clone());
                    }
                    match &linked.linked_at {
                        Some(at) => entry.linked_at(at.clone()),
                        None => entry,
                    }
                }
                None => SocialProvider::unlinked(
                    config.id.clone(),
                    config.label.clone(),
                    enrolled || !config.requires_two_factor,
                ),
            });
        }
        Ok(SocialState::new(providers))
    }

    /// The `profile.social` form of `user`: re-authentication with the current password, or
    /// with a `code` for an actor without a password who has two-factor. `None` when no provider
    /// is configured (no settings page then).
    ///
    /// # Errors
    ///
    /// Store failures.
    pub async fn settings_form<S>(
        &self,
        two_factor: &TwoFactor<U, S>,
        user: &U,
    ) -> laravel::Result<Option<Form>>
    where
        S: TwoFactorStore<U>,
    {
        let state = self.state(two_factor, user).await?;
        if state.providers.is_empty() {
            return Ok(None);
        }
        let with_code =
            user.auth_password().is_none() && two_factor.store().enrollment(user).await?.is_some();
        Ok(Some(if with_code {
            core_auth::profile_social_with_code(state)
        } else {
            core_auth::profile_social(state)
        }))
    }

    /// `POST {endpoint}/{action}` of `profile.social` (`link` or `unlink`, D215 item 6): a
    /// plain-JSON call (`X-Xitekit: 1`; `400` with `X-Inertia`) of a signed-in actor (`401`)
    /// with `{values, provider}`; `422` under `provider` for a provider not offered, `403` for
    /// an action the state does not offer, re-authentication as the two-factor settings
    /// (D76 item 3). Every answer is `no-store`.
    ///
    /// # Errors
    ///
    /// Store, cache and session failures.
    pub async fn action<S>(
        &self,
        request: &mut Request,
        auth: &Auth<U>,
        two_factor: &TwoFactor<U, S>,
        action: &str,
    ) -> laravel::Result<Response>
    where
        S: TwoFactorStore<U>,
    {
        let answer = self
            .answer_action(request, auth, two_factor, action)
            .await?;
        Ok(crate::two_factor::no_store(answer))
    }

    async fn answer_action<S>(
        &self,
        request: &mut Request,
        auth: &Auth<U>,
        two_factor: &TwoFactor<U, S>,
        action: &str,
    ) -> laravel::Result<Response>
    where
        S: TwoFactorStore<U>,
    {
        if request.header("x-inertia").is_some()
            || request.header(crate::XITEKIT_HEADER).map(str::trim) != Some("1")
        {
            return Ok(error_body(StatusCode::BAD_REQUEST, "Bad Request"));
        }
        let wanted = match action {
            "link" => SocialAction::Link,
            "unlink" => SocialAction::Unlink,
            _ => return Ok(error_body(StatusCode::NOT_FOUND, "Not Found")),
        };
        let Some(user) = auth.user().await? else {
            return Ok(error_body(StatusCode::UNAUTHORIZED, "Unauthenticated."));
        };
        let (values, provider) = read_body(request).await?;
        let Some(config) = provider.as_deref().and_then(|id| self.offered(id)) else {
            return Ok(crate::invalid(&xitekit_core::validation_error(
                "provider",
                crate::tr(PROVIDER_UNKNOWN),
            ))
            .into_response());
        };
        let state = self.state(two_factor, &user).await?;
        if !state
            .provider(&config.id)
            .is_some_and(|entry| entry.offers(wanted))
        {
            return Ok(error_body(
                StatusCode::FORBIDDEN,
                xitekit_core::forbidden().message.as_str(),
            ));
        }
        if let Err(refusal) = two_factor
            .reauthenticate(request, auth, &user, &values)
            .await?
        {
            return Ok(refusal);
        }
        match wanted {
            SocialAction::Link => {
                let session = request.session()?;
                if let Some(old) = session.pull::<String>(SESSION_INTENT) {
                    cache::forget(&intent_key(&old)).await?;
                }
                let id = random_token()?;
                let intent = LinkIntent {
                    actor: actor_key(&user)?,
                    login_session: session_mark(&session.id())?,
                    provider: config.id.clone(),
                    issued_at: now_seconds(),
                };
                cache::put(&intent_key(&id), &intent, FLOW_SECONDS.seconds()).await?;
                session.put(SESSION_INTENT, &id);
                Ok(json_answer(&SocialResponse::Redirect(config.start.clone())))
            }
            _ => match self.accounts.unlink(&user, &config.id).await? {
                UnlinkOutcome::Unlinked => {
                    let keep = two_factor.end_other_sessions(request, &user).await?;
                    self.notify(
                        Some(&user),
                        SocialEvent::Unlinked {
                            provider: config.id.clone(),
                        },
                    )
                    .await;
                    Ok(keep(json_answer(&SocialResponse::Unlinked)))
                }
                UnlinkOutcome::LastWay | UnlinkOutcome::NotLinked => Ok(error_body(
                    StatusCode::FORBIDDEN,
                    xitekit_core::forbidden().message.as_str(),
                )),
            },
        }
    }
}

/// Check the claims of an identity token (D215 item 3): the exact `iss`, `aud` (a string equal
/// to `client_id`, or an array containing it with `azp` equal to it), `exp` in the future and
/// `iat` not in the future (with [`CLAIM_SKEW_SECONDS`]), and a non-empty string `sub`.
///
/// # Errors
///
/// The failed check, for the log.
pub fn check_claims(
    claims: &Value,
    issuers: &[&str],
    client_id: &str,
    now: i64,
) -> Result<(), String> {
    let text = |name: &str| claims.get(name).and_then(Value::as_str);
    if !text("iss").is_some_and(|iss| issuers.contains(&iss)) {
        return Err("iss".to_owned());
    }
    if client_id.is_empty() {
        return Err("no client id".to_owned());
    }
    match claims.get("aud") {
        Some(Value::String(aud)) if aud == client_id => {}
        Some(Value::Array(aud))
            if aud.iter().any(|one| one.as_str() == Some(client_id))
                && text("azp") == Some(client_id) => {}
        _ => return Err("aud".to_owned()),
    }
    if let Some(azp) = text("azp")
        && azp != client_id
    {
        return Err("azp".to_owned());
    }
    let number = |name: &str| claims.get(name).and_then(Value::as_i64);
    if !number("exp").is_some_and(|exp| exp + CLAIM_SKEW_SECONDS > now) {
        return Err("exp".to_owned());
    }
    if !number("iat").is_some_and(|iat| iat - CLAIM_SKEW_SECONDS <= now) {
        return Err("iat".to_owned());
    }
    if !text("sub").is_some_and(|sub| !sub.trim().is_empty()) {
        return Err("sub".to_owned());
    }
    Ok(())
}

/// A masked email for display (`s•••@gmail.com`).
#[must_use]
pub fn mask_email(email: &str) -> String {
    match email.split_once('@') {
        Some((local, domain)) => {
            let first: String = local.chars().take(1).collect();
            format!("{first}\u{2022}\u{2022}\u{2022}@{domain}")
        }
        None => "\u{2022}\u{2022}\u{2022}".to_owned(),
    }
}

/// The keyed hash of a session id kept in a link intent or a flow record: the raw id never
/// sits in the cache.
fn session_mark(id: &str) -> laravel::Result<String> {
    Ok(keyed_hex(
        &app_key()?,
        &[b"xitekit.social.session", id.as_bytes()],
    ))
}

fn same_session(mark: &str, id: &str) -> laravel::Result<bool> {
    Ok(crate::two_factor::constant_time_eq(
        mark.as_bytes(),
        session_mark(id)?.as_bytes(),
    ))
}

/// `template` (with `{provider}`) in the current language, naming the provider by `label`.
fn named(template: &str, label: &str) -> String {
    xitekit_core::lang::text(
        &template.replace("{provider}", ":provider"),
        &[("provider", &label)],
    )
}

fn fresh(issued_at: i64) -> bool {
    let age = now_seconds() - issued_at;
    (0..=FLOW_SECONDS).contains(&age)
}

/// Read and delete a single-use cache entry: only the request whose delete removed it gets it.
async fn take<T: for<'de> Deserialize<'de>>(key: &str) -> laravel::Result<Option<T>> {
    let Some(value) = cache::get::<T>(key).await? else {
        return Ok(None);
    };
    Ok(cache::forget(key).await?.then_some(value))
}

/// Count a hit under `key` for a minute: the seconds left when over `limit`.
async fn over_limit(key: &str, limit: i64) -> laravel::Result<Option<u64>> {
    let until_key = format!("{key}:until");
    let count = cache::increment_or_add(key, 1, 60.seconds()).await?;
    cache::add(&until_key, now_seconds() + 60, 60.seconds()).await?;
    if count <= limit {
        return Ok(None);
    }
    let until = cache::get::<i64>(&until_key)
        .await?
        .unwrap_or_else(|| now_seconds() + 60);
    Ok(Some(
        u64::try_from((until - now_seconds()).max(1)).unwrap_or(1),
    ))
}

/// The client's IPv4 address or IPv6 `/64` network: one bucket per network, as laravel-rust
/// 0.7 counts guests and logins.
fn address(request: &Request) -> String {
    request.ip_network()
}

fn log_refusal(provider: &str, reason: RefusalReason, detail: &str) {
    let detail: String = detail
        .chars()
        .filter(|character| !character.is_control())
        .take(DETAIL_LIMIT)
        .collect();
    tracing::info!(
        provider,
        reason = reason.code(),
        detail,
        "social sign-in refused"
    );
}

fn flow_key(id: &str) -> String {
    format!("xksoc:flow:{id}")
}

fn intent_key(id: &str) -> String {
    format!("xksoc:intent:{id}")
}

fn failed_key(provider: &str, address: &str) -> String {
    format!("xksoc:failed:{provider}:{address}")
}

/// A redirect to a provider; an Inertia visit gets `409` with `X-Inertia-Location`, so the
/// browser leaves with a full page load (as laravel-rust's `social::redirect`).
fn leave_for(request: &Request, url: String) -> Response {
    if request.header("x-inertia").is_some() {
        return Redirect::to(url.clone())
            .status(StatusCode::CONFLICT)
            .with_header("x-inertia-location", url)
            .into_response();
    }
    Redirect::to(url).into_response()
}

fn see_other(to: &str) -> Response {
    Redirect::to(to)
        .status(StatusCode::SEE_OTHER)
        .into_response()
}

fn not_found() -> Response {
    crate::two_factor::no_store(error_body(StatusCode::NOT_FOUND, "Not Found"))
}

/// `no-store` and `no-referrer` on start and callback answers (D215 item 5).
fn callback_headers(response: Response) -> Response {
    crate::two_factor::no_store(response).with_header("referrer-policy", "no-referrer")
}

fn error_body(status: StatusCode, message: &str) -> Response {
    (status, Json(xitekit_core::ErrorBody::new(message))).into_response()
}

fn json_answer(answer: &SocialResponse) -> Response {
    match serde_json::to_value(answer) {
        Ok(body) => Json(body).into_response(),
        Err(_) => error_body(StatusCode::INTERNAL_SERVER_ERROR, "Server Error"),
    }
}

async fn read_body(request: &mut Request) -> laravel::Result<(Map<String, Value>, Option<String>)> {
    request.load_input().await?;
    let body = request
        .content()
        .filter(|bytes| !bytes.is_empty())
        .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok());
    let Some(Value::Object(mut body)) = body else {
        return Ok((Map::new(), None));
    };
    let provider = body
        .get("provider")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let values = match body.remove("values") {
        Some(Value::Object(values)) => values,
        _ => Map::new(),
    };
    Ok((values, provider))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn claims() -> Value {
        json!({
            "iss": "https://accounts.google.com",
            "aud": "client",
            "sub": "1234",
            "exp": NOW + 3600,
            "iat": NOW - 10,
        })
    }

    fn check(claims: &Value) -> Result<(), String> {
        check_claims(claims, GOOGLE_ISSUERS, "client", NOW)
    }

    #[test]
    fn google_claims() {
        assert_eq!(check(&claims()), Ok(()));
        let mut other = claims();
        other["iss"] = json!("https://accounts.google.com.evil");
        assert_eq!(check(&other), Err("iss".into()));
        let mut other = claims();
        other["aud"] = json!("someone-else");
        assert_eq!(check(&other), Err("aud".into()));
        let mut other = claims();
        other["aud"] = json!(["client", "other"]);
        assert_eq!(check(&other), Err("aud".into()), "an array needs azp");
        other["azp"] = json!("client");
        assert_eq!(check(&other), Ok(()));
        other["azp"] = json!("other");
        assert_eq!(check(&other), Err("aud".into()));
        let mut other = claims();
        other["exp"] = json!(NOW - CLAIM_SKEW_SECONDS - 1);
        assert_eq!(check(&other), Err("exp".into()));
        let mut other = claims();
        other["iat"] = json!(NOW + CLAIM_SKEW_SECONDS + 1);
        assert_eq!(check(&other), Err("iat".into()));
        let mut other = claims();
        other["sub"] = json!(" ");
        assert_eq!(check(&other), Err("sub".into()));
        other["sub"] = json!(1234);
        assert_eq!(check(&other), Err("sub".into()));
        assert_eq!(check(&Value::Null), Err("iss".into()));
        assert_eq!(
            check_claims(&claims(), GOOGLE_ISSUERS, "", NOW),
            Err("no client id".into())
        );
    }

    #[test]
    fn reserved_parameters_panic_in_any_case() {
        for name in ["scope", "STATE", "response_mode", "Nonce", "redirect_uri"] {
            let config = SocialProviderConfig::telegram("/auth/telegram/redirect");
            let outcome =
                std::panic::catch_unwind(move || config.parameter(name, "x").parameters.len());
            assert!(outcome.is_err(), "{name}");
        }
        let config = SocialProviderConfig::google("/auth/google/redirect").parameter("hl", "uk");
        assert_eq!(config.parameters.len(), 2);
    }

    #[test]
    fn masks_and_names() {
        assert_eq!(
            mask_email("sasha@gmail.com"),
            "s\u{2022}\u{2022}\u{2022}@gmail.com"
        );
        assert!(core_auth::is_display_account(&mask_email("1234567@x.test")));
        assert_eq!(
            named(PROVIDER_FAILED, "Google").matches("Google").count(),
            2
        );
    }

    #[test]
    fn identity_debug_hides_the_subject() {
        let identity = SocialIdentity {
            provider: "google".into(),
            subject: "109876543210".into(),
            display: "s\u{2022}\u{2022}\u{2022}@gmail.com".into(),
            verified_email: None,
            hosted_domain: None,
        };
        assert!(!format!("{identity:?}").contains("109876543210"));
    }
}

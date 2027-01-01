//! Phone accounts on laravel-rust (D109): sign-in by one-time code, phone sign-up, reset by
//! code and number change, with the code rules, the failure budgets and the sending limits.
//!
//! The application implements [`PhoneAccounts`] (finding, creating and updating accounts by
//! E.164 number) and an [`OtpSender`] (SMS or a messenger); xitekit picks no provider. The
//! library keeps codes, pending requests and counters in the application's cache under opaque
//! ids (use the `database` or `redis` store in production) and only the ids in the session.
//!
//! # Wiring
//!
//! ```text
//! POST /_xk/auth/login-code       phone.request_code(&mut req, Purpose::SignIn, Map::new())
//! POST /_xk/auth/register         phone.request_code(&mut req, Purpose::SignUp, fields)
//! POST /_xk/auth/forgot-password  phone.request_code(&mut req, Purpose::Reset, Map::new())
//! GET  /login/code                phone.code_page(&req)       -> auth.otp, or back to the number
//! POST /_xk/auth/code             phone.verify(&mut req)      -> Verified::{SignIn, SignUp}
//!                                 then two_factor.sign_in_after_code(..) (or signed_in), never
//!                                 a bare login
//! GET  /reset-password            phone.reset_page(&req)      -> auth.reset with `code`
//! POST /_xk/auth/reset-password   phone.reset(&mut req)       -> the login page
//! profile number change           re-authenticate, then phone.request_change(..) and
//!                                 phone.confirm_change(..)
//! ```
//!
//! Put the code endpoints behind [`PageForm`](crate::PageForm) on their pages, so a `422` goes
//! back to the page for an Inertia visit, and every number form, code page and endpoint behind
//! [`NoStore`], so every answer (errors and pages included) carries `Cache-Control: no-store`.
//! Their request bodies must never be logged (D109 item 2). Numbers and client addresses never
//! appear in cache keys: they are keyed by an HMAC under `APP_KEY`.
//!
//! # Answers that name no number
//!
//! Every accepted code request answers `auth.otp.sent` and goes to the code page, whether a code
//! was sent or not: unknown numbers, numbers that may not get a code and silently limited numbers
//! get a pending request of the same shape, expiry and try counter. Every bad code is
//! `auth.otp.invalid` under `code`. Only the per-client caps (distinct numbers per session,
//! requests per client address) answer differently, and they are keyed by session or client,
//! never by number.

use std::sync::Arc;

use laravel::cache;
use laravel::http::{
    IntoResponse, Json, Middleware, Next, Redirect, Request, Response, StatusCode,
};
use laravel::time::ToSpan;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use xitekit_core::{LocalHref, auth};

use crate::Client;
use crate::two_factor::{
    app_key, constant_time_eq, keyed_hex, no_store, now_seconds, random_token, read_values, text,
};

/// Route middleware that marks every answer `Cache-Control: no-store` (exactly): the number
/// forms, the code pages and their endpoints (D109 item 2), and every two-factor route (the
/// challenge page and endpoint, the settings page and `/_xk/profile/two-factor/*`, D76 item 8),
/// refusals, redirects and validation errors included. Also at the crate root,
/// `xitekit_laravel_rust::NoStore`. Put it outermost on those routes (before `FormValues`,
/// `PageForm`, `RedirectIfAuthenticated` and `Authenticate`), so it sees the final answer.
/// Answers of the `web` group and of global middleware (an asset-version `409`, `CheckPageUrl`,
/// `IdleTimeout`) never reach it; the two-factor guard marks its own answers.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoStore;

impl Middleware for NoStore {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        Ok(no_store(next.run(request).await))
    }
}

/// `auth.otp.sent`: the answer of every accepted code request (D109).
pub const OTP_SENT: &str = "If this number can receive a code, we have sent one.";
/// `auth.otp.invalid`: the answer of every bad code (D109).
pub const OTP_INVALID: &str = "This code is invalid or has expired.";
/// The answer of a malformed number, or one from a country the form does not offer.
pub const PHONE_INVALID: &str = "Enter a valid phone number.";
/// The toast after a reset by code.
pub const PASSWORD_RESET: &str = "Your password has been reset.";
/// A mismatched password confirmation on a code page.
pub const PASSWORD_MISMATCH: &str = "The password confirmation does not match.";

const SESSION_CODE: &str = "_xk_otp.code";
const SESSION_RESET: &str = "_xk_otp.reset";
const SESSION_CHANGE: &str = "_xk_otp.change";
const SESSION_NUMBERS: &str = "_xk_otp.numbers";
/// Whether a guest session waits for a code of a sign-in, a sign-up or a reset.
pub(crate) fn code_pending(session: &laravel::session::Session) -> bool {
    session.has(SESSION_CODE) || session.has(SESSION_RESET)
}

/// How long counters of a number outlive its codes, so a void survives every code it voids.
const GENERATION_SECONDS: i64 = 24 * 60 * 60;
const DAY_SECONDS: i64 = 24 * 60 * 60;
const HOUR_SECONDS: i64 = 60 * 60;

/// What a code is for (D109 item 3: a code is bound to its purpose).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Purpose {
    /// Sign-in by code.
    SignIn,
    /// Phone sign-up: the code creates the account.
    SignUp,
    /// Reset by code.
    Reset,
    /// A number change of a signed-in actor.
    Change,
}

impl Purpose {
    /// The purpose as a word (`sign_in`, `sign_up`, `reset`, `change`).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SignIn => "sign_in",
            Self::SignUp => "sign_up",
            Self::Reset => "reset",
            Self::Change => "change",
        }
    }

    fn session_key(self) -> &'static str {
        match self {
            Self::SignIn | Self::SignUp => SESSION_CODE,
            Self::Reset => SESSION_RESET,
            Self::Change => SESSION_CHANGE,
        }
    }
}

/// A number in E.164 (`+` and 7 to 15 digits, no leading zero), with the region it was entered
/// for. Two numbers are equal when their E.164 forms are: one E.164 number is one account.
///
/// Never a non-geographic number (D114: +800, +808, +870, +878, +881, +882, +883, +888,
/// +979): a phone account needs a number with a region, so neither the account store nor the
/// code sender ever sees one.
#[derive(Clone, Serialize, Deserialize)]
#[serde(try_from = "StoredNumber")]
pub struct PhoneNumber {
    e164: String,
    country: String,
}

#[derive(Deserialize)]
struct StoredNumber {
    e164: String,
    country: String,
}

impl TryFrom<StoredNumber> for PhoneNumber {
    type Error = &'static str;

    fn try_from(stored: StoredNumber) -> Result<Self, Self::Error> {
        let digits = stored.e164.strip_prefix('+').unwrap_or_default();
        let e164 = (7..=15).contains(&digits.len())
            && !digits.starts_with('0')
            && digits.bytes().all(|b| b.is_ascii_digit());
        let region =
            stored.country.len() == 2 && stored.country.bytes().all(|b| b.is_ascii_uppercase());
        if !e164 || !region {
            return Err("a stored phone number is E.164 with a region");
        }
        if xitekit_core::is_non_geographic(&stored.e164) {
            return Err("a non-geographic number is no account number (D114)");
        }
        Ok(Self {
            e164: stored.e164,
            country: stored.country,
        })
    }
}

impl PartialEq for PhoneNumber {
    fn eq(&self, other: &Self) -> bool {
        self.e164 == other.e164
    }
}

impl Eq for PhoneNumber {}

impl std::hash::Hash for PhoneNumber {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.e164.hash(state);
    }
}

/// The `values` of a submitted xitekit form (`{values: {..}}`, or a flat body).
///
/// # Errors
///
/// When the body cannot be read.
pub async fn submitted_values(request: &mut Request) -> laravel::Result<Map<String, Value>> {
    read_values(request).await
}

impl std::fmt::Debug for PhoneNumber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // A number is personal data: only its prefix goes into debug output.
        write!(f, "PhoneNumber({}…)", prefix(&self.e164, 4))
    }
}

impl PhoneNumber {
    /// Read a `phone` value (`{number, country}`, `phone.schema.json`): `None` unless `number`
    /// is E.164 (spaces, dashes, dots and brackets dropped) and `country` is one of `countries`
    /// (ISO 3166-1 alpha-2, compared without case), and the calling code is not
    /// non-geographic (D114: `country: null` and +800, +808, +870, +878, +881, +882, +883, +888,
    /// +979 are refused like any malformed number). The check is offline and only syntactic: an
    /// application that needs the region's numbering plan checks more in
    /// [`PhoneAccounts::accepts`].
    #[must_use]
    pub fn parse(value: &Value, countries: &[&str]) -> Option<Self> {
        let object = value.as_object()?;
        let raw = object.get("number")?.as_str()?;
        let country = object.get("country")?.as_str()?.to_ascii_uppercase();
        if !countries
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(&country))
        {
            return None;
        }
        let mut chars = raw.trim().chars();
        if chars.next() != Some('+') {
            return None;
        }
        let digits: String = chars
            .filter(|c| !matches!(c, ' ' | '-' | '.' | '(' | ')'))
            .collect();
        let plain = digits.chars().all(|c| c.is_ascii_digit());
        if !plain || !(7..=15).contains(&digits.len()) || digits.starts_with('0') {
            return None;
        }
        if xitekit_core::is_non_geographic(&format!("+{digits}")) {
            return None;
        }
        Some(Self {
            e164: format!("+{digits}"),
            country,
        })
    }

    /// The number in E.164, such as `+380501234567`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.e164
    }

    /// The region the number was entered for, such as `UA`.
    #[must_use]
    pub fn country(&self) -> &str {
        &self.country
    }
}

fn prefix(number: &str, len: usize) -> &str {
    number.get(..len).unwrap_or(number)
}

/// One message for the [`OtpSender`]: a code, or a notice without one (`code: None`, such as
/// the notice to the old number of a number change).
#[derive(Clone)]
#[non_exhaustive]
pub struct OtpMessage {
    /// The number in E.164.
    pub number: String,
    /// The code, or `None` for a notice.
    pub code: Option<String>,
    /// What the code is for.
    pub purpose: Purpose,
    /// The locale to write the text in.
    pub locale: String,
}

impl std::fmt::Debug for OtpMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OtpMessage")
            .field("number", &format_args!("{}…", prefix(&self.number, 4)))
            .field("code", &self.code.as_ref().map(|_| "[redacted]"))
            .field("purpose", &self.purpose)
            .field("locale", &self.locale)
            .finish()
    }
}

/// Delivers codes (D109 item 5). The text is the application's: it SHOULD name the purpose and
/// say not to share the code, MAY use the origin-bound format (`@host #code`), and carries no
/// other link. An error never changes the answer; the library drops it after a warning that
/// names neither the number nor the code. Queue the delivery and return quickly, so a sent and
/// an unsent code take the same time. The library never hands it a non-geographic number
/// (D114); an application that calls its sender directly keeps that rule itself (+979 is
/// premium-rate).
pub trait OtpSender: Send + Sync + 'static {
    /// Deliver `message`.
    fn send(&self, message: OtpMessage) -> impl Future<Output = Result<(), String>> + Send;
}

/// The accounts side of the phone flows, implemented by the application.
pub trait PhoneAccounts<U>: Send + Sync + 'static {
    /// The active account with `number`, or `None` (unknown, suspended, or not allowed to sign in
    /// by code).
    fn find(&self, number: &PhoneNumber)
    -> impl Future<Output = laravel::Result<Option<U>>> + Send;

    /// Create the account of a phone sign-up from `fields` (the values bound to the code) and
    /// `password` (`None` when the application uses no passwords), in one step that fails when
    /// an active account has the number meanwhile: then `None`.
    fn create(
        &self,
        number: &PhoneNumber,
        fields: &Map<String, Value>,
        password: Option<&str>,
    ) -> impl Future<Output = laravel::Result<Option<U>>> + Send;

    /// Set `password` after a reset by code and revoke all the account's sessions, its
    /// remember-me and remember-device tokens (D109 item 2).
    fn reset_password(
        &self,
        user: &U,
        password: &str,
    ) -> impl Future<Output = laravel::Result<()>> + Send;

    /// Give `user` the number `to`, in one step that fails when an active account has it
    /// meanwhile: then `false`. On success end the account's other sessions.
    fn change_number(
        &self,
        user: &U,
        to: &PhoneNumber,
    ) -> impl Future<Output = laravel::Result<bool>> + Send;

    /// The key of `user` that binds a number change to it (its id, say).
    fn actor_key(&self, user: &U) -> String;

    /// Whether a well-formed number may get codes at all; a refused number gets the answers of
    /// an unknown number (blocked prefixes, premium ranges). All by default.
    fn accepts(&self, number: &PhoneNumber) -> bool {
        let _ = number;
        true
    }

    /// The locale of the messages for this request.
    fn locale(&self, request: &Request) -> String {
        let _ = request;
        "en".to_owned()
    }

    /// Whether code pages ask for a password (a phone sign-up's code page and the reset page).
    fn uses_passwords(&self) -> bool {
        true
    }

    /// The problem of a new `password`, or `None`. At least 8 characters by default.
    fn password_problem(&self, password: &str) -> Option<String> {
        (password.chars().count() < 8)
            .then(|| crate::tr("The password must be at least 8 characters."))
    }

    /// An operator alert (a spent budget). Never carries a code.
    fn on_event(&self, event: PhoneEvent) -> impl Future<Output = ()> + Send {
        let _ = event;
        async {}
    }
}

/// An alert of the phone flows (D109 items 3 and 4).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PhoneEvent {
    /// The failure budget of a number prefix is spent: its codes are refused until the window
    /// ends.
    PrefixFailuresSpent(String),
    /// The global failure budget is spent: every code is refused until the window ends.
    GlobalFailuresSpent,
    /// The sending budget of a number prefix is spent.
    PrefixSendsSpent(String),
    /// The global sending budget is spent.
    GlobalSendsSpent,
}

/// The limits of the phone flows. The defaults are D109's: codes of 6 digits (8 for a reset)
/// valid for 10 minutes with 3 tries, 10 failed codes per number per 15 minutes (each further
/// lock twice as long, at most an hour), one code per number a minute and 5 in any 24 hours,
/// 3 numbers per guest session. The prefix and global budgets depend on the traffic: set them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct OtpLimits {
    /// How long a code and its pending request live.
    pub code_seconds: i64,
    /// Digits of a sign-in, sign-up or change code (at least 6).
    pub digits: u32,
    /// Digits of a reset code (at least 6).
    pub reset_digits: u32,
    /// Wrong submits per code; the last one voids it.
    pub tries_per_code: i64,
    /// Failed code submits per number per [`OtpLimits::number_window_seconds`].
    pub number_failures: i64,
    /// The window of [`OtpLimits::number_failures`].
    pub number_window_seconds: i64,
    /// The longest lock of a number after repeated spent budgets.
    pub number_lock_max_seconds: i64,
    /// Characters of the E.164 number (with `+`) that make its prefix.
    pub prefix_len: usize,
    /// Failed code submits per prefix per hour.
    pub prefix_failures: i64,
    /// Failed code submits per hour in all.
    pub global_failures: i64,
    /// Seconds between two codes to one number.
    pub send_interval_seconds: i64,
    /// Codes per number in any 24 hours (a rolling window, D111).
    pub sends_per_day: i64,
    /// Codes per prefix per hour.
    pub prefix_sends: i64,
    /// Codes per hour in all.
    pub global_sends: i64,
    /// Distinct numbers per guest session.
    pub numbers_per_session: usize,
    /// Code requests per client address per hour.
    pub requests_per_client: i64,
}

impl Default for OtpLimits {
    fn default() -> Self {
        Self {
            code_seconds: 10 * 60,
            digits: 6,
            reset_digits: 8,
            tries_per_code: 3,
            number_failures: 10,
            number_window_seconds: 15 * 60,
            number_lock_max_seconds: HOUR_SECONDS,
            prefix_len: 6,
            prefix_failures: 200,
            global_failures: 2_000,
            send_interval_seconds: 60,
            sends_per_day: 5,
            prefix_sends: 200,
            global_sends: 2_000,
            numbers_per_session: 3,
            requests_per_client: 30,
        }
    }
}

impl OtpLimits {
    /// Whether the limits are within D109's MUSTs (codes of at least 6 digits valid for at most
    /// 10 minutes, at most 3 tries per code, a per-number failure budget).
    #[must_use]
    pub fn within_d109(&self) -> bool {
        self.code_seconds > 0
            && self.code_seconds <= 10 * 60
            && self.digits >= 6
            && self.reset_digits >= 6
            && self.digits <= 12
            && self.reset_digits <= 12
            && (1..=3).contains(&self.tries_per_code)
            && self.number_failures >= 1
            && self.number_window_seconds > 0
            && self.prefix_len >= 2
            && self.prefix_failures >= 1
            && self.global_failures >= 1
            && self.send_interval_seconds >= 1
            && self.sends_per_day >= 1
            && self.prefix_sends >= 1
            && self.global_sends >= 1
            && self.numbers_per_session >= 1
            && self.requests_per_client >= 1
    }
}

/// The pages of the phone flows.
#[derive(Debug, Clone)]
pub struct PhonePages {
    /// The login page a reset ends at.
    pub login: LocalHref,
    /// The sign-in-by-code page (asks for the number); a code page without a pending request
    /// goes back there.
    pub sign_in: LocalHref,
    /// The `auth.otp` code page.
    pub code: LocalHref,
    /// The forgot page (asks for the number).
    pub forgot: LocalHref,
    /// The reset-by-code page.
    pub reset: LocalHref,
    /// The page that confirms a number change.
    pub change: LocalHref,
}

type Toast = Arc<dyn Fn(Redirect, &str) -> Redirect + Send + Sync>;

/// The phone flows over the application's accounts `A` and sender `S`.
pub struct PhoneAuth<U, A, S> {
    accounts: A,
    sender: S,
    pages: PhonePages,
    countries: Vec<String>,
    limits: OtpLimits,
    toast: Toast,
    _user: std::marker::PhantomData<fn() -> U>,
}

impl<U, A, S> std::fmt::Debug for PhoneAuth<U, A, S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhoneAuth")
            .field("pages", &self.pages)
            .field("countries", &self.countries)
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

/// The pending request of a session, kept in the cache under its id.
#[derive(Serialize, Deserialize)]
struct Pending {
    number: PhoneNumber,
    purpose: Purpose,
    #[serde(default)]
    fields: Map<String, Value>,
    /// The HMAC of the code; `None` when no code was sent (any code fails).
    mac: Option<String>,
    /// The number's void counter when the code was made.
    generation: i64,
    /// The actor of a number change.
    #[serde(default)]
    actor: Option<String>,
}

/// A correct code (D109 item 2).
#[derive(Debug)]
#[non_exhaustive]
pub enum Verified<U> {
    /// Sign-in by code: sign `U` in through
    /// [`TwoFactor::sign_in_after_code`](crate::two_factor::TwoFactor::sign_in_after_code)
    /// (a new session id; an enrolled actor gets the D76 challenge).
    SignIn(U),
    /// A phone sign-up created `U`; signing it in is the application's choice.
    SignUp(U),
}

impl<U, A, S> PhoneAuth<U, A, S>
where
    U: Send + Sync,
    A: PhoneAccounts<U>,
    S: OtpSender,
{
    /// The flows over `accounts` and `sender`, for numbers of `countries` (the regions the
    /// number forms offer). `toast` puts a success message on an Inertia redirect, the
    /// application's way (a flashed `xk.notify` toast, say).
    ///
    /// # Panics
    ///
    /// When `countries` is empty: the flows would refuse every number.
    pub fn new<I>(
        accounts: A,
        sender: S,
        pages: PhonePages,
        countries: I,
        toast: impl Fn(Redirect, &str) -> Redirect + Send + Sync + 'static,
    ) -> Self
    where
        I: IntoIterator,
        I::Item: Into<String>,
    {
        let countries: Vec<String> = countries.into_iter().map(Into::into).collect();
        assert!(
            !countries.is_empty(),
            "PhoneAuth needs at least one country"
        );
        Self {
            accounts,
            sender,
            pages,
            countries,
            limits: OtpLimits::default(),
            toast: Arc::new(toast),
            _user: std::marker::PhantomData,
        }
    }

    /// Other limits.
    ///
    /// # Panics
    ///
    /// When `limits` break D109's MUSTs ([`OtpLimits::within_d109`]).
    #[must_use]
    pub fn limits(mut self, limits: OtpLimits) -> Self {
        assert!(limits.within_d109(), "these limits break D109: {limits:?}");
        self.limits = limits;
        self
    }

    /// The application's accounts.
    pub fn accounts(&self) -> &A {
        &self.accounts
    }

    /// The sender.
    pub fn sender(&self) -> &S {
        &self.sender
    }

    /// The `phone` field of the number forms.
    #[must_use]
    pub fn phone_input(&self) -> xitekit_core::Field {
        auth::phone_input(self.countries.iter().cloned())
    }

    /// The number of `values` under `phone`, or the `422` (`phone`) of a malformed number.
    ///
    /// # Errors
    ///
    /// The `422`.
    pub fn number(&self, values: &Map<String, Value>) -> laravel::Result<PhoneNumber> {
        let countries: Vec<&str> = self.countries.iter().map(String::as_str).collect();
        values
            .get(auth::PHONE)
            .and_then(|value| PhoneNumber::parse(value, &countries))
            .ok_or_else(|| invalid(auth::PHONE, &crate::tr(PHONE_INVALID)))
    }

    /// A code request (D109 item 2): the sign-in-by-code form ([`Purpose::SignIn`]), a phone
    /// sign-up ([`Purpose::SignUp`], with the application's other `fields`, already validated)
    /// or a reset request ([`Purpose::Reset`]). Reads the number from the request's `phone`.
    ///
    /// A code goes out only to an active account (sign-in, reset) or to a number without one
    /// (sign-up), under the sending limits; every accepted request answers the same: `200`
    /// `{redirect, message: auth.otp.sent}` to a JSON client, `303` with the toast to an Inertia
    /// visit, to the code page (the reset page for a reset). A malformed number is a `422` under
    /// `phone`; a spent per-client cap is the throttle message under `phone` (Inertia) or `429`
    /// with `Retry-After`.
    ///
    /// # Errors
    ///
    /// The `422` answers above; cache, session and account failures.
    ///
    /// # Panics
    ///
    /// For [`Purpose::Change`]: use [`PhoneAuth::request_change`].
    pub async fn request_code(
        &self,
        request: &mut Request,
        purpose: Purpose,
        fields: Map<String, Value>,
    ) -> laravel::Result<Response> {
        assert!(purpose != Purpose::Change, "use request_change");
        let values = read_values(request).await?;
        let number = self.number(&values)?;
        if let Some(refusal) = self.client_cap(request, &number).await? {
            return refusal;
        }
        // D114: a non-geographic number (which `parse` already refuses) takes the unknown
        // number's path: shadow schedule, no budget, no code.
        let eligible = !xitekit_core::is_non_geographic(number.as_str())
            && self.accounts.accepts(&number)
            && match purpose {
                Purpose::SignUp => self.accounts.find(&number).await?.is_none(),
                _ => self.accounts.find(&number).await?.is_some(),
            };
        self.issue(request, purpose, &number, fields, None, eligible)
            .await?;
        let to = match purpose {
            Purpose::Reset => &self.pages.reset,
            _ => &self.pages.code,
        };
        Ok(self.sent(request, to))
    }

    /// The `auth.otp` form of this session's pending sign-in or sign-up (with the new password
    /// for a sign-up when the application uses passwords), or the `303` back to the
    /// sign-in-by-code page when the session has none.
    ///
    /// # Errors
    ///
    /// Cache and session failures.
    pub async fn code_page(
        &self,
        request: &Request,
    ) -> laravel::Result<Result<xitekit_core::Form, Response>> {
        Ok(match self.pending(request, Purpose::SignIn).await? {
            Some((_, pending))
                if pending.purpose == Purpose::SignUp && self.accounts.uses_passwords() =>
            {
                Ok(auth::otp_sign_up())
            }
            Some(_) => Ok(auth::otp()),
            None => Err(see_other(&self.pages.sign_in)),
        })
    }

    /// The `auth.reset` form with `code` of this session's pending reset, or the `303` back to
    /// the forgot page.
    ///
    /// # Errors
    ///
    /// Cache and session failures.
    pub async fn reset_page(
        &self,
        request: &Request,
    ) -> laravel::Result<Result<xitekit_core::Form, Response>> {
        Ok(match self.pending(request, Purpose::Reset).await? {
            Some(_) => Ok(auth::reset_code()),
            None => Err(see_other(&self.pages.forgot)),
        })
    }

    /// `POST` of the code page: check the code of this session's pending sign-in or sign-up.
    /// A sign-up's password inputs are checked first (as D20, without using a try). A wrong,
    /// expired, used or void code, a locked number, a number taken meanwhile and a session
    /// without a pending request are all `422` `auth.otp.invalid` under `code`.
    ///
    /// # Errors
    ///
    /// The `422` answers above; cache, session and account failures.
    pub async fn verify(&self, request: &mut Request) -> laravel::Result<Verified<U>> {
        let values = read_values(request).await?;
        let Some((id, pending)) = self.pending(request, Purpose::SignIn).await? else {
            return Err(code_invalid());
        };
        let password = if pending.purpose == Purpose::SignUp && self.accounts.uses_passwords() {
            Some(self.new_password(&values)?)
        } else {
            None
        };
        if !self
            .check(&id, &pending, &text(&values, auth::CODE))
            .await?
        {
            return Err(code_invalid());
        }
        request.session()?.forget(SESSION_CODE);
        request.session()?.forget(SESSION_NUMBERS);
        match pending.purpose {
            Purpose::SignUp => {
                let created = self
                    .accounts
                    .create(&pending.number, &pending.fields, password.as_deref())
                    .await?;
                created.map(Verified::SignUp).ok_or_else(code_invalid)
            }
            _ => {
                let user = self.accounts.find(&pending.number).await?;
                user.map(Verified::SignIn).ok_or_else(code_invalid)
            }
        }
    }

    /// `POST` of the reset page: the new password (checked first), then the code of this
    /// session's pending reset. Success sets the password through
    /// [`PhoneAccounts::reset_password`], voids the number's outstanding codes, never signs in
    /// and ends at the login page with [`PASSWORD_RESET`]. An application with the new-browser step
    /// (D256) calls [`NewBrowser::reset_completed`](crate::new_browser::NewBrowser::reset_completed)
    /// in its `reset_password`: this reset is the way out of a lock.
    ///
    /// # Errors
    ///
    /// `422` `auth.otp.invalid` under `code` for every bad code; cache, session and account
    /// failures.
    pub async fn reset(&self, request: &mut Request) -> laravel::Result<Response> {
        let values = read_values(request).await?;
        let Some((id, pending)) = self.pending(request, Purpose::Reset).await? else {
            return Err(code_invalid());
        };
        let password = self.new_password(&values)?;
        if !self
            .check(&id, &pending, &text(&values, auth::CODE))
            .await?
        {
            return Err(code_invalid());
        }
        request.session()?.forget(SESSION_RESET);
        request.session()?.forget(SESSION_NUMBERS);
        let Some(user) = self.accounts.find(&pending.number).await? else {
            return Err(code_invalid());
        };
        self.accounts.reset_password(&user, &password).await?;
        void_codes(&pending.number).await?;
        let login = self.pages.login.clone();
        if Client::of(request) == Client::Json {
            return Ok(no_store(
                Json(auth::AuthResponse::redirect(login).message(crate::tr(PASSWORD_RESET)))
                    .into_response(),
            ));
        }
        let redirect = Redirect::to(login.as_str()).status(StatusCode::SEE_OTHER);
        Ok(no_store(
            (self.toast)(redirect, &crate::tr(PASSWORD_RESET)).into_response(),
        ))
    }

    /// A number change of `user` to the request's `phone` (D109 item 6). Call it only after
    /// re-authentication: `current_password` for an account with a password (MUST), otherwise
    /// a code to the current number. Answers like a code request (to the change page) for a
    /// free and a taken number alike; a code goes to the new number only when it is free, and
    /// the old number gets a notice (`code: None`), both under the sending limits.
    ///
    /// # Errors
    ///
    /// As [`PhoneAuth::request_code`].
    pub async fn request_change(
        &self,
        request: &mut Request,
        user: &U,
        current: Option<&PhoneNumber>,
    ) -> laravel::Result<Response> {
        let values = read_values(request).await?;
        let number = self.number(&values)?;
        if let Some(refusal) = self.client_cap(request, &number).await? {
            return refusal;
        }
        // D114: a non-geographic number (which `parse` already refuses) takes the unknown
        // number's path: shadow schedule, no budget, no code.
        let eligible = !xitekit_core::is_non_geographic(number.as_str())
            && self.accounts.accepts(&number)
            && current != Some(&number)
            && self.accounts.find(&number).await?.is_none();
        let actor = self.accounts.actor_key(user);
        let sent = self
            .issue(
                request,
                Purpose::Change,
                &number,
                Map::new(),
                Some(actor),
                eligible,
            )
            .await?;
        if sent
            && let Some(current) = current
            && self.number_schedule(current, true).await?
        {
            self.deliver(request, current, None, Purpose::Change)
                .await?;
        }
        Ok(self.sent(request, &self.pages.change))
    }

    /// Confirm the number change of `user` with the request's `code`: the new number, after
    /// [`PhoneAccounts::change_number`] took it. Voids the pending codes of both numbers.
    ///
    /// # Errors
    ///
    /// `422` `auth.otp.invalid` under `code` for every bad code, a change of another actor and a
    /// number taken meanwhile; cache, session and account failures.
    pub async fn confirm_change(
        &self,
        request: &mut Request,
        user: &U,
        current: Option<&PhoneNumber>,
    ) -> laravel::Result<PhoneNumber> {
        let values = read_values(request).await?;
        let Some((id, pending)) = self.pending(request, Purpose::Change).await? else {
            return Err(code_invalid());
        };
        let actor = self.accounts.actor_key(user);
        if pending.actor.as_deref() != Some(actor.as_str()) {
            return Err(code_invalid());
        }
        if !self
            .check(&id, &pending, &text(&values, auth::CODE))
            .await?
        {
            return Err(code_invalid());
        }
        request.session()?.forget(SESSION_CHANGE);
        request.session()?.forget(SESSION_NUMBERS);
        if !self.accounts.change_number(user, &pending.number).await? {
            return Err(code_invalid());
        }
        void_codes(&pending.number).await?;
        if let Some(current) = current {
            void_codes(current).await?;
        }
        Ok(pending.number)
    }

    // -----------------------------------------------------------------------------------------

    fn sent(&self, request: &Request, to: &LocalHref) -> Response {
        if Client::of(request) == Client::Json {
            return no_store(
                Json(auth::AuthResponse::redirect(to.clone()).message(crate::tr(OTP_SENT)))
                    .into_response(),
            );
        }
        let redirect = Redirect::to(to.as_str()).status(StatusCode::SEE_OTHER);
        no_store((self.toast)(redirect, &crate::tr(OTP_SENT)).into_response())
    }

    fn new_password(&self, values: &Map<String, Value>) -> laravel::Result<String> {
        // Passwords are taken as typed (D20: no trim).
        let raw = |name: &str| {
            values
                .get(name)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        };
        let password = raw("password");
        if let Some(problem) = self.accounts.password_problem(&password) {
            return Err(invalid("password", &problem));
        }
        if !constant_time_eq(password.as_bytes(), raw("password_confirmation").as_bytes()) {
            return Err(invalid("password", &crate::tr(PASSWORD_MISMATCH)));
        }
        Ok(password)
    }

    /// The per-client caps (D109 item 4): distinct numbers per guest session and requests per
    /// client address. `Some` is the answer (throttle message under `phone`, or `429`).
    async fn client_cap(
        &self,
        request: &Request,
        number: &PhoneNumber,
    ) -> laravel::Result<Option<laravel::Result<Response>>> {
        let session = request.session()?;
        let now = now_seconds();
        let mut numbers: Vec<(String, i64)> = session.get(SESSION_NUMBERS).unwrap_or_default();
        numbers.retain(|(_, seen)| now - seen < HOUR_SECONDS);
        let mine = number_key(number.as_str())?;
        let known = numbers.iter().any(|(seen, _)| *seen == mine);
        if !known && numbers.len() >= self.limits.numbers_per_session {
            let oldest = numbers.iter().map(|(_, seen)| *seen).min().unwrap_or(now);
            return Ok(Some(throttled(
                request,
                (oldest + HOUR_SECONDS - now).max(1),
            )));
        }
        let key = format!("xk_otp:client:{}", number_key(&request.ip_network())?);
        let count = cache::increment_or_add(&key, 1, HOUR_SECONDS.seconds()).await?;
        if count > self.limits.requests_per_client {
            return Ok(Some(throttled(request, HOUR_SECONDS)));
        }
        if !known {
            numbers.push((mine, now));
        }
        session.put(SESSION_NUMBERS, &numbers);
        Ok(None)
    }

    /// Store this session's pending request for `number` and `purpose`, sending a code when
    /// `eligible` and the sending limits allow. `true` when a code went out.
    async fn issue(
        &self,
        request: &Request,
        purpose: Purpose,
        number: &PhoneNumber,
        fields: Map<String, Value>,
        actor: Option<String>,
        eligible: bool,
    ) -> laravel::Result<bool> {
        // Every accepted request runs a per-number schedule, so a known and an unknown number
        // get a new pending request (new expiry, fresh tries) at the same moments. Requests
        // that send nothing run a shadow one: they never hold back the number's real codes
        // (D111 counts sends), so sign-ups with someone's number cannot block their sign-in.
        let allowed = self.number_schedule(number, eligible).await?;
        let send = allowed && eligible && self.wide_budgets(number).await?;
        let session = request.session()?;
        let key = purpose.session_key();
        if !allowed
            && let Some((_, existing)) = self.pending(request, purpose).await?
            && existing.number == *number
            && existing.purpose == purpose
        {
            // A silently refused re-request keeps the pending request, its expiry and tries.
            return Ok(false);
        }
        if let Some(old) = session.get::<String>(key) {
            forget_pending(&old).await?;
        }
        let id = random_token()?;
        let digits = match purpose {
            Purpose::Reset => self.limits.reset_digits,
            _ => self.limits.digits,
        };
        let code = generate_code(digits)?;
        let mac = mac(number, purpose, &id, &code)?;
        let pending = Pending {
            number: number.clone(),
            purpose,
            fields,
            mac: send.then_some(mac),
            generation: generation(number).await?,
            actor,
        };
        cache::put(
            &pending_key(&id),
            &pending,
            self.limits.code_seconds.seconds(),
        )
        .await?;
        session.put(key, &id);
        if send {
            self.deliver(request, number, Some(code), purpose).await?;
        }
        Ok(send)
    }

    /// The per-number schedule (one code per interval, at most the cap over the last 24 hours,
    /// D111): the real one for requests that may send a code, a shadow one with the same rules
    /// for those that may not. A refusal is silent, and a refusal by the cap does not take the
    /// interval.
    async fn number_schedule(&self, number: &PhoneNumber, real: bool) -> laravel::Result<bool> {
        let n = number_key(number.as_str())?;
        let kind = if real { "real" } else { "shadow" };
        let interval = format!("xk_otp:interval:{kind}:{n}");
        if !cache::add(&interval, 1, self.limits.send_interval_seconds.seconds()).await? {
            return Ok(false);
        }
        // Only the request that won the interval key reaches here, so the read and write of the
        // window do not race while the interval outlasts a request.
        let window = format!("xk_otp:window:{kind}:{n}");
        let now = now_seconds();
        let mut sends: Vec<i64> = cache::get(&window).await?.unwrap_or_default();
        sends.retain(|at| now - at < DAY_SECONDS);
        if i64::try_from(sends.len()).unwrap_or(i64::MAX) >= self.limits.sends_per_day {
            cache::forget(&interval).await?;
            return Ok(false);
        }
        sends.push(now);
        cache::put(&window, &sends, DAY_SECONDS.seconds()).await?;
        Ok(true)
    }

    /// The per-prefix and global sending budgets, counted only for codes that go out.
    async fn wide_budgets(&self, number: &PhoneNumber) -> laravel::Result<bool> {
        let prefix = prefix(number.as_str(), self.limits.prefix_len).to_owned();
        let prefix_key = number_key(&prefix)?;
        let in_prefix = cache::increment_or_add(
            &format!("xk_otp:sends:prefix:{prefix_key}"),
            1,
            HOUR_SECONDS.seconds(),
        )
        .await?;
        if in_prefix > self.limits.prefix_sends {
            if in_prefix == self.limits.prefix_sends + 1 {
                self.accounts
                    .on_event(PhoneEvent::PrefixSendsSpent(prefix))
                    .await;
            }
            return Ok(false);
        }
        let all = cache::increment_or_add("xk_otp:sends:all", 1, HOUR_SECONDS.seconds()).await?;
        if all > self.limits.global_sends {
            if all == self.limits.global_sends + 1 {
                self.accounts.on_event(PhoneEvent::GlobalSendsSpent).await;
            }
            return Ok(false);
        }
        Ok(true)
    }

    async fn deliver(
        &self,
        request: &Request,
        number: &PhoneNumber,
        code: Option<String>,
        purpose: Purpose,
    ) -> laravel::Result<()> {
        // D114, defence in depth: no code or notice ever goes to a non-geographic number
        // (+979 is premium-rate); the caller answers as for any other request.
        if xitekit_core::is_non_geographic(number.as_str()) {
            return Ok(());
        }
        let message = OtpMessage {
            number: number.as_str().to_owned(),
            code,
            purpose,
            locale: self.accounts.locale(request),
        };
        // The provider's error may name the number: only the purpose is logged.
        if self.sender.send(message).await.is_err() {
            tracing::warn!(
                purpose = purpose.as_str(),
                "a one-time code was not delivered"
            );
        }
        Ok(())
    }

    /// This session's live pending request for `purpose` (sign-in and sign-up share one).
    async fn pending(
        &self,
        request: &Request,
        purpose: Purpose,
    ) -> laravel::Result<Option<(String, Pending)>> {
        let session = request.session()?;
        let key = purpose.session_key();
        let Some(id) = session.get::<String>(key) else {
            return Ok(None);
        };
        match cache::get::<Pending>(&pending_key(&id)).await? {
            Some(pending) => Ok(Some((id, pending))),
            None => {
                session.forget(key);
                Ok(None)
            }
        }
    }

    /// Check `code` against `pending` under every try and failure budget (D109 item 3); the
    /// correct code is consumed once, even under concurrent submits.
    async fn check(&self, id: &str, pending: &Pending, code: &str) -> laravel::Result<bool> {
        let limits = &self.limits;
        let lifetime = limits.code_seconds.seconds();
        let tries = cache::increment_or_add(&tries_key(id), 1, lifetime).await?;
        if tries > limits.tries_per_code {
            forget_pending(id).await?;
            return Ok(false);
        }
        let n = number_key(pending.number.as_str())?;
        let plain = prefix(pending.number.as_str(), limits.prefix_len);
        let prefix = number_key(plain)?;
        let (reserved, spent) = self.reserve(&n, &prefix, plain).await?;
        let expected = mac(&pending.number, pending.purpose, id, code)?;
        let matches = pending
            .mac
            .as_deref()
            .is_some_and(|mac| constant_time_eq(mac.as_bytes(), expected.as_bytes()));
        let current = matches && generation(&pending.number).await? == pending.generation;
        if reserved && current && cache::add(&consumed_key(id), 1, lifetime).await? {
            self.release(&n, &prefix).await?;
            forget_pending(id).await?;
            return Ok(true);
        }
        if spent {
            self.lock_out(&n).await?;
        }
        if tries >= limits.tries_per_code {
            forget_pending(id).await?;
        }
        Ok(false)
    }

    /// Count one evaluation toward the number, prefix and global failure budgets before it is
    /// made, so parallel submits never get more evaluations than the budgets; `false` when one
    /// is spent (or the number is locked), and then the code is not accepted. The second value
    /// is `true` for the one evaluation that spent the number's budget.
    async fn reserve(
        &self,
        number: &str,
        prefix: &str,
        plain_prefix: &str,
    ) -> laravel::Result<(bool, bool)> {
        let limits = &self.limits;
        let now = now_seconds();
        if cache::get::<i64>(&lock_key(number))
            .await?
            .is_some_and(|until| until > now)
        {
            return Ok((false, false));
        }
        let window = limits.number_window_seconds.seconds();
        let mine = cache::increment_or_add(&fails_key(number), 1, window).await?;
        let in_prefix = cache::increment_or_add(
            &format!("xk_otp:fails:prefix:{prefix}"),
            1,
            HOUR_SECONDS.seconds(),
        )
        .await?;
        let all = cache::increment_or_add("xk_otp:fails:all", 1, HOUR_SECONDS.seconds()).await?;
        if in_prefix == limits.prefix_failures + 1 {
            self.accounts
                .on_event(PhoneEvent::PrefixFailuresSpent(plain_prefix.to_owned()))
                .await;
        }
        if all == limits.global_failures + 1 {
            self.accounts
                .on_event(PhoneEvent::GlobalFailuresSpent)
                .await;
        }
        let ok = mine <= limits.number_failures
            && in_prefix <= limits.prefix_failures
            && all <= limits.global_failures;
        Ok((ok, mine == limits.number_failures))
    }

    /// Give back the evaluation of a correct code (only failures count).
    async fn release(&self, number: &str, prefix: &str) -> laravel::Result<()> {
        cache::decrement(&fails_key(number), 1).await?;
        cache::decrement(&format!("xk_otp:fails:prefix:{prefix}"), 1).await?;
        cache::decrement("xk_otp:fails:all", 1).await?;
        Ok(())
    }

    /// A number whose failure budget was spent in a window is locked for that window, each
    /// further lock twice as long, up to `number_lock_max_seconds`; the escalation is forgotten
    /// a day after the last lock.
    async fn lock_out(&self, number: &str) -> laravel::Result<()> {
        let limits = &self.limits;
        let memory = DAY_SECONDS.seconds();
        let strikes =
            cache::increment_or_add(&format!("xk_otp:strikes:{number}"), 1, memory).await?;
        cache::touch(&format!("xk_otp:strikes:{number}"), memory).await?;
        let level = u32::try_from(strikes - 1).unwrap_or(u32::MAX).min(16);
        let seconds = limits
            .number_window_seconds
            .saturating_mul(1_i64 << level)
            .min(
                limits
                    .number_lock_max_seconds
                    .max(limits.number_window_seconds),
            );
        cache::put(
            &lock_key(number),
            now_seconds() + seconds,
            seconds.seconds(),
        )
        .await?;
        Ok(())
    }
}

fn pending_key(id: &str) -> String {
    format!("xk_otp:pending:{id}")
}

fn tries_key(id: &str) -> String {
    format!("xk_otp:tries:{id}")
}

fn consumed_key(id: &str) -> String {
    format!("xk_otp:consumed:{id}")
}

fn fails_key(number: &str) -> String {
    format!("xk_otp:fails:{number}")
}

fn lock_key(number: &str) -> String {
    format!("xk_otp:lock:{number}")
}

fn generation_key(number: &str) -> String {
    format!("xk_otp:generation:{number}")
}

/// Forget a pending request. Its try counter stays until it expires, so a submit that loaded
/// the request before it was forgotten still counts on top of the earlier tries.
async fn forget_pending(id: &str) -> laravel::Result<()> {
    cache::forget(&pending_key(id)).await?;
    Ok(())
}

/// The cache key part of a number, prefix or client address: an HMAC under `APP_KEY`, so cache
/// keys, stores and their logs never hold one.
fn number_key(text: &str) -> laravel::Result<String> {
    let mut key = keyed_hex(&app_key()?, &[b"xitekit-otp-key", text.as_bytes()]);
    key.truncate(32);
    Ok(key)
}

async fn generation(number: &PhoneNumber) -> laravel::Result<i64> {
    Ok(
        cache::get::<i64>(&generation_key(&number_key(number.as_str())?))
            .await?
            .unwrap_or(0),
    )
}

/// Void every outstanding code of `number` (a reset, a number change).
async fn void_codes(number: &PhoneNumber) -> laravel::Result<()> {
    cache::increment_or_add(
        &generation_key(&number_key(number.as_str())?),
        1,
        GENERATION_SECONDS.seconds(),
    )
    .await?;
    Ok(())
}

/// The HMAC of a code under the application key, bound to the number, the purpose and the
/// pending request (so the session that asked for it).
fn mac(number: &PhoneNumber, purpose: Purpose, id: &str, code: &str) -> laravel::Result<String> {
    Ok(keyed_hex(
        &app_key()?,
        &[
            b"xitekit-otp",
            number.as_str().as_bytes(),
            purpose.as_str().as_bytes(),
            id.as_bytes(),
            code.as_bytes(),
        ],
    ))
}

/// `digits` decimal digits from the operating system's CSPRNG, uniform (rejection sampling),
/// never all zeros: the spec's cases submit all zeros as the wrong code (D111).
fn generate_code(digits: u32) -> laravel::Result<String> {
    loop {
        let mut code = String::with_capacity(digits as usize);
        while code.len() < digits as usize {
            let mut byte = [0u8; 1];
            getrandom::fill(&mut byte).map_err(|_| laravel::Error::msg("no random bytes"))?;
            if byte[0] < 250 {
                code.push(char::from(b'0' + byte[0] % 10));
            }
        }
        if code.bytes().any(|digit| digit != b'0') {
            return Ok(code);
        }
    }
}

fn invalid(field: &str, message: &str) -> laravel::Error {
    crate::invalid(&xitekit_core::validation_error(field, message))
}

fn code_invalid() -> laravel::Error {
    invalid(auth::CODE, &crate::tr(OTP_INVALID))
}

fn see_other(to: &LocalHref) -> Response {
    no_store(
        Redirect::to(to.as_str())
            .status(StatusCode::SEE_OTHER)
            .into_response(),
    )
}

/// A spent per-client cap (D26): the throttle message under `phone` for an Inertia visit,
/// `429` with `Retry-After` otherwise.
fn throttled(request: &Request, seconds: i64) -> laravel::Result<Response> {
    let seconds = u64::try_from(seconds).unwrap_or(1);
    if Client::of(request) == Client::Inertia {
        return Err(invalid(auth::PHONE, &crate::throttle_message(seconds)));
    }
    Ok(no_store(crate::too_many_attempts(seconds)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_e164_of_an_offered_country() {
        let read = |number: &str, country: &str| {
            PhoneNumber::parse(
                &serde_json::json!({"number": number, "country": country}),
                &["UA", "PL"],
            )
            .map(|n| n.as_str().to_owned())
        };
        assert_eq!(
            read("+380 50 123-45-67", "ua").as_deref(),
            Some("+380501234567")
        );
        assert_eq!(
            read("+48 (12) 345.67.89", "PL").as_deref(),
            Some("+48123456789")
        );
        assert_eq!(read("380501234567", "UA"), None);
        assert_eq!(read("+0501234567", "UA"), None);
        assert_eq!(read("+38050", "UA"), None);
        assert_eq!(read("+3805012345678901", "UA"), None);
        assert_eq!(read("+38050123456a", "UA"), None);
        assert_eq!(read("+380501234567", "DE"), None);
        assert!(PhoneNumber::parse(&serde_json::json!("+380501234567"), &["UA"]).is_none());
        let number = PhoneNumber::parse(
            &serde_json::json!({"number": "+380501234567", "country": "UA"}),
            &["UA"],
        )
        .unwrap();
        assert!(!format!("{number:?}").contains("1234567"));
    }

    #[test]
    fn non_geographic_numbers_are_no_account_numbers() {
        for value in [
            serde_json::json!({"number": "+80012345678", "country": "UA"}),
            serde_json::json!({"number": "+979 1234 5678", "country": "UA"}),
            serde_json::json!({"number": "+80012345678", "country": null}),
        ] {
            assert!(PhoneNumber::parse(&value, &["UA"]).is_none(), "{value}");
        }
        let stored = serde_json::json!({"e164": "+88212345678", "country": "UA"});
        assert!(serde_json::from_value::<PhoneNumber>(stored).is_err());
        for stored in [
            serde_json::json!({"e164": "80012345678", "country": "UA"}),
            serde_json::json!({"e164": "+800 1234 5678", "country": "UA"}),
            serde_json::json!({"e164": "+380501234567", "country": "ua"}),
        ] {
            assert!(serde_json::from_value::<PhoneNumber>(stored).is_err());
        }
        let stored = serde_json::json!({"e164": "+380501234567", "country": "UA"});
        assert!(serde_json::from_value::<PhoneNumber>(stored).is_ok());
    }

    #[test]
    fn codes_are_digits_of_the_asked_length() {
        for digits in [6, 8] {
            let code = generate_code(digits).unwrap();
            assert_eq!(code.len(), digits as usize);
            assert!(code.bytes().all(|b| b.is_ascii_digit()));
        }
        let codes: std::collections::HashSet<String> =
            (0..50).map(|_| generate_code(8).unwrap()).collect();
        assert!(codes.len() > 45);
    }

    #[test]
    fn codes_are_never_all_zeros() {
        for _ in 0..200 {
            assert_ne!(generate_code(1).unwrap(), "0");
        }
    }

    #[test]
    fn limits_follow_d109() {
        assert!(OtpLimits::default().within_d109());
        let loose = OtpLimits {
            tries_per_code: 5,
            ..OtpLimits::default()
        };
        assert!(!loose.within_d109());
        let short = OtpLimits {
            digits: 4,
            ..OtpLimits::default()
        };
        assert!(!short.within_d109());
        let long = OtpLimits {
            code_seconds: 3600,
            ..OtpLimits::default()
        };
        assert!(!long.within_d109());
    }

    #[test]
    fn messages_redact_codes() {
        let message = OtpMessage {
            number: "+380501234567".into(),
            code: Some("123456".into()),
            purpose: Purpose::SignIn,
            locale: "en".into(),
        };
        let shown = format!("{message:?}");
        assert!(!shown.contains("123456") && !shown.contains("1234567"));
    }
}

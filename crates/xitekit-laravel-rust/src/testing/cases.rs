//! A runner of the spec's sign-in access cases (D91, `subject: "auth"`) and the backend test
//! adapter it provisions through.
//!
//! The application implements [`CaseBackend`]: an [`Application`] configured from the case's
//! `input.json` `auth` (pages, endpoints and [`AuthFlow::limits`]), the actor's credentials
//! stored the way the application keeps them ([`CaseActor`]: password, reset token, TOTP secret,
//! recovery codes, last accepted step, the policy flag), and a signed-in session for cases that
//! start as the actor. [`run_auth_case`] then replays `request.json` on the case clock and checks
//! every answer against `expected.<actor>.protocol.json`, plus the leak values.
//!
//! ```no_run
//! use laravel::Application;
//! use laravel::testing::TestResponse;
//! use xitekit_laravel_rust::testing::cases::{AuthCase, CaseActor, CaseBackend, run_auth_case};
//!
//! struct Backend;
//!
//! impl CaseBackend for Backend {
//!     fn application(&self, case: &AuthCase) -> Application {
//!         // routes on case.flow's pages and endpoints, TwoFactor::limits(case.flow.limits())
//! #       unimplemented!()
//!     }
//!
//!     async fn provision(&self, actor: &CaseActor) -> laravel::Result<()> {
//!         // hash actor.password, store actor.two_factor, the reset token, the policy flag
//! #       Ok(())
//!     }
//!
//!     async fn sign_in(&self, app: &Application, actor: &CaseActor) -> Vec<TestResponse> {
//!         // the login and challenge answers of a session that passed the second factor
//! #       unimplemented!()
//!     }
//!
//!     fn validate(&self, schema: &str, body: &serde_json::Value) -> Result<(), String> {
//!         // the spec's JSON Schema at the pinned version
//! #       Ok(())
//!     }
//! }
//!
//! # async fn test() {
//! run_auth_case(&Backend, "vendor/xitekit-spec/fixtures/access/two-factor-challenge").await;
//! # }
//! ```
//!
//! Before anything runs (D139, the runner profile of `docs/case-dsl.md`), each case file is
//! validated against its schema through the backend's `validate` (`case.json`, `input.json`,
//! `actor.json`, `request.json`, each `expected.<actor>.protocol.json`): the case objects are
//! closed, so an unknown key fails the case instead of being ignored; the backend's `validate`
//! must refuse an unknown key against each case schema, or every case fails. An expected file
//! for an actor `case.json` does not list fails too. A failed check or replay names the case,
//! its `since` and [`SPEC_VERSION`](xitekit_core::SPEC_VERSION), then each actor and step.
//!
//! What the runner does (D91, `docs/fixtures.md`): the server clock stands at `clock` and moves
//! to `clock + at` on a step with `at`; `restart: true` drops every cookie without `Expires` or
//! `Max-Age` first (so the backend must set `SESSION_EXPIRE_ON_CLOSE=true`); a step under `/_xk/`
//! without `headers` is a plain-JSON call, a page step without `headers` an Inertia visit, and a
//! step with `headers` sends exactly those (plus `X-Inertia-Version` on an Inertia `GET`); a
//! `GET` that expects `302` may get `303`; an `auth.schema.json#/$defs/response` answer compares
//! only `redirect`; `ignore` pointers must exist and are left out of the comparison; `has`
//! pointers must exist; a step without `body` follows the empty-or-`{message}` rules by status.
//! A step with `sameAs` (D106) is the unknown-account twin of an earlier one: its answer must
//! equal the twin's once the unknown email is replaced by the known one (submits: status,
//! `Location`, whole body; visits: status, `component`, `url`, `props.errors`, `props.schema`,
//! `props.xk.head`, `props.xk.notify` without toast ids; both: [`twin_cookie_names`] of the
//! `Set-Cookie` lines, D174), a pair visit must carry exactly the preset's message
//! (as the JSON pair of the same endpoint expects it), and a pair's auth response is compared
//! with its `message`. The backend lifts its submit limits for such a case.
//! A step with `headAs` (D196) is a challenge page visit whose `props.xk.head` must equal the
//! named login page visit's once `title` is left out of both.
//! A phone case (D111, `auth.identifier: "phone"`) names accounts by `values.phone.number`
//! instead; a code submit names none, so it pairs like a visit, right after its twin's request.
//! Its backend is configured with [`AuthFlow::otp_limits`] (the case's per-number limits, no
//! per-session or per-client cap), issues no all-zero code (the library never does), and
//! reports the codes of its sender fake ([`CaseBackend::sent_codes`]) for `effects.sms`.
//! `Location` is compared exactly unless the backend names its own [`CaseBackend::origin`], and
//! a `validation-error` body's top-level `message` (laravel-rust always adds it) is not compared
//! when the case has none, except on a live validation step (`/validate`, D102), whose `422`
//! is exactly `{errors}` ([`validate_answer`](crate::validate_answer)). An
//! `options.schema.json` body's `cursor: null` counts as absent
//! (D101), and `bodyFile` names the expected body in a file of the case. Malformed cases (no steps, no actors, ids that differ between the
//! request and the expected steps, a key the runner does not support) panic. Every credential of the actor, the TOTP secret, its recovery codes and
//! every submitted secret value are leak values of every step; the case's `leaks` add their
//! values on their `steps`. Leak values are matched as text (also decoded from JSON, HTML and
//! percent encoding), and a value of 7 or more digits also by any 7 consecutive of its digits
//! inside one JSON string; the `ignored` list of any `meta` is not scanned (it echoes the
//! client's input). A table case's `GET` of `table.url` without `headers` is the plain-JSON data
//! call, and each actor's Inertia visit of that page must carry `expected.<actor>.schema.json`
//! as `props.schema`; the page step of a dashboard or detail case is compared on `props.schema`.
//! Table schemas (the table page's, a lazy table widget's `table`) are compared with absent
//! `actions`, `buttons` lists and `filters` read as empty and absent `selectable` and column
//! `sortable` / `filterable` / `searchable` as `false`: the schemas give these no default, the
//! expected files write them out, and the builders leave them out, which means the same. An
//! Inertia page body (`page.schema.json`) is compared without Inertia's own page-object keys
//! the expected body leaves out (`encryptHistory`, `sharedProps`, merged, deferred or once
//! props: the protocol's, not the spec's), and its table `props.schema` with those defaults.
//!
//! The D126 steps work in both runners: `vars` and `{{name}}` placeholders (one pass per
//! actor; percent-encoded in a URL; a whole-URL placeholder must be a page link outside
//! `/_xk/`; a whole-string body placeholder keeps the captured JSON type), `capture` on an
//! expected step (a body pointer to a string or safe integer, or exactly one `header:<Name>`;
//! captured values of 4 or more characters are leak values of the actor's later answers),
//! `multipart` bodies with the synthetic files of `docs/fixtures.md`, and `OPTIONS` steps that
//! send exactly their headers without body or cookie. `statusIn` (an `OPTIONS` step, a
//! foreign-origin `POST`, D163, and a plain Inertia visit of a sign-in page signed in, D199)
//! compares the status and the headers only; a redirect of the last must be empty. In a resource case `restart` drops every
//! cookie and, unless the case is a guest one, signs the actor in again
//! ([`ResourceCaseBackend::sign_in`]); the old session is left alive. Divergences from the
//! schema text: captured values under 4 characters are not leak values (a small key would
//! match any answer, as with submitted secrets), and an empty string or a float is no capture.
//!
//! D151 `as` steps (resource cases): the step goes out as that other actor of `actor.json`, in
//! a login session of its own ([`ResourceCaseBackend::sign_in`] before its first `as` step, its
//! own cookie jar, never restarted, set up afresh for each running actor), at the current case
//! time. Its captures fill the running actor's placeholders; once an `as` step captures a
//! name, a step that would send that name's `vars` fallback fails. Its answer is not scanned
//! for leaks (the running actor never receives it); `effects` hold after every step.
//!
//! D153 `becomes` steps (resource cases): before the step the runner calls
//! [`ResourceCaseBackend::change_access`] to give the running actor that profile's roles,
//! abilities and attributes; its login session, cookies and CSRF token stay.
//!
//! D158: in an auth case that lists `effects.mail`, the runner reads the backend's mail fake
//! ([`CaseBackend::sent_mail`]) after every step and compares the new mails with the entries
//! naming that step, in order; each link must be on [`CaseBackend::origin`] (also under a
//! forged `X-Forwarded-Host`) and is captured as a `localHref` for later steps. At the end no
//! answer body or `Location` may carry a mailed link (but the visit of that link) or a token
//! captured from a link page (but that page). Sign-up and reset-request answers are compared
//! whole.
//!
//! D161: `at` and `restart` run in cursor and `idleSession` cases as in any other (the clock
//! moves first, then a restart signs in again); in an `idleSession` case the jars keep every
//! cookie that a line clears (stricter than D161, which names the session cookie), so it goes
//! on being sent whatever its `Expires`, until a new value replaces it. A `401` with no expected body accepts no body or
//! exactly `{message}`. [`AuthCase::lifts_submit_limits`] tells the backend to lift the D26
//! submit limits in mail cases too.
//!
//! D160: a value captured from `/secret/value` is a leak value of the actor's later answers
//! (headers included) whatever its length. It fails when it is not a string, is shorter than
//! [`MIN_CREATED_SECRET`], sits in a header of its own answer, comes without `/model/key`,
//! equals an earlier captured secret or holds one another with it, or holds a submitted value
//! (of any step's body or multipart fields, also with whitespace removed) or the created key,
//! ignoring ASCII case. Containment is looked for only with values of four or more characters
//! (D160 item 3 as amended in 0.8.0-alpha.24); equality at any length. The minimum length is
//! stricter than D160, which states none.
//!
//! D162: in a case with `signOut`, a `jarFrom` step names the sign-out step (`POST` to its
//! endpoint), is sent with the cookies from just before it, keeps its answer's cookies out of
//! the jar and fails when answered `2xx`. D163 item 3: a CSP nonce that two answers of one
//! actor's run share fails the later step (a stricter reading than the two documents D163
//! names). D164: `HEAD` steps are sent as such; `anonymous` also goes on a media endpoint
//! step.
//!
//! D225: a `csrf` step keeps the session's cookies but claims a cross-site sender with no
//! token or a wrong one; the jar takes its answer's cookies as on any step, so the positive
//! control after it proves the session survived.
//!
//! D157: in a `detail` case that declares `detail.ability`, every `403` and `404` must be bare:
//! no body, no `Content-Type`, `Cache-Control` exactly `no-store`.
//!
//! D156: in a `notifications` case a `sameAs` read (of an unknown id) must answer exactly what
//! its twin (an earlier read of another actor's id) answered: status, headers but `Date` and
//! `Set-Cookie`, [`twin_cookie_names`] of the `Set-Cookie` lines (D174), and body bytes. D159: header names compare case-insensitively and each
//! name's lines in order (trimmed); `X-Request-Id` and `X-Trace-Id` pass as one fresh value of
//! the same length and skeleton in both answers or in neither; a CSP `'nonce-…'` source passes
//! against a nonce of the same length at the same position. Other per-request headers
//! (timings, other trace ids, rate-limit counters, `ETag`, `Age`) stay compared, so the test
//! adapter turns them off. A request id that two compared answers of a case share fails (it
//! is fresh per answer). Divergence: D159 names notifications twins only; the runner also
//! compares the refused-read group (D104) and the `404` groups of dashboard and detail cases
//! this way, which before dropped `X-Request-Id` entirely. `notifications.perPage` is the page size the test adapter
//! configures. D175: in a `detail` case a `sameAs` call of an unknown activity block names an
//! earlier call of another block of the same record with the same query (one that became
//! unseen after a `becomes`), and the two are compared the same way.
//!
//! D155 `factor.uri`: a `totp` factor with `uri` names a value captured from
//! `/setup/otpauthUri` of an `enable` answer. Every body value that is exactly `TOTP` becomes
//! the RFC 6238 code of that URI's secret (its `algorithm` and `digits`) at step
//! `floor(time / 30) + offset`. The step fails when the name was never captured from
//! `/setup/otpauthUri` (its `vars` fallback is never used), the URI's `secret` differs from
//! `/setup/secret` of the same answer or is not base32, the URI names a `period` other than
//! 30, an unknown `algorithm` or `digits` other than 6 and 8, or the body holds no marker.
//!
//! The D135 steps of an `auth` case: `setCookies: "strict"` checks every `Set-Cookie` line of
//! the answer with [`set_cookies_strict_problems`] at the case's clock plus the step's `at`
//! (`Secure`; `HttpOnly` except on `XSRF-TOKEN`; `SameSite` `Lax` or `Strict`; `Path=/`; no
//! `Domain`; at least one live cookie). A request step with `jarFrom` sends the cookies the
//! jar held before the named step (the pre-sign-in session) and keeps the answer's cookies out
//! of the jar, so a page visit with them proves the sign-in changed the session id (D173: a
//! challenge submit after the cap may name an earlier submit instead, a replayed client-side
//! session; only an empty snapshot fails there). A backend
//! whose answers must pass these presents its requests as HTTPS (`APP_URL=https://...`).
//!
//! D138: in an `auth` case with `auth.rememberDevice`, `rememberDevice` (`issued` or `none`)
//! checks the challenge submit's lines with [`remember_device_problems`], that cookie never
//! counts as the live session cookie of `setCookies`, and the jar keeps the last issued device
//! cookie until the case ends, past its expiry and every line that clears it (a stolen copy):
//! revocation and expiry must happen on the server.
//!
//! D172 in the same cases: a `deviceOf` step (a login submit only) earns the named other
//! actor's device cookie in a jar of its own (its password, then its TOTP code with
//! `remember_device`), signs that actor in from a fresh jar holding only the cookie and
//! requires the skip, then sends the step with the cookie in place of the running actor's; an
//! answer that sets the device cookie on that step fails. An `account` step calls
//! [`CaseBackend::change_account`] after its restart, and a new password joins the leak
//! values. A device pair (`sameAs` on a wrong-password login sent with a token in the jar,
//! its twin sent before any token) compares the two answers like a D106 pair.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use laravel::Application;
use laravel::testing::{MakesHttpRequests, TestRequest, TestResponse};
use laravel::time::Timestamp;
use serde::Deserialize;
use serde_json::Value;

use crate::phone::{OtpLimits, Purpose};
use crate::two_factor::TwoFactorLimits;

/// A page and the endpoint its form posts to.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct FlowPage {
    /// The page URL.
    pub url: String,
    /// The endpoint.
    pub endpoint: String,
}

/// The reset flow: page, endpoint and where a successful reset ends (`login` or `challenge`).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct ResetFlow {
    /// The page URL.
    pub url: String,
    /// The endpoint.
    pub endpoint: String,
    /// `login` (default) or `challenge`.
    #[serde(default = "login")]
    pub ends_at: String,
}

/// The sign-up flow (D107): page, endpoint and the guest page an accepted sign-up ends at.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct RegisterFlow {
    /// The page URL.
    pub url: String,
    /// The endpoint.
    pub endpoint: String,
    /// The done page (default: the login page).
    pub done: Option<String>,
    /// D158: the lifetime of the sign-up link in minutes. A case that declares it records mail
    /// ([`CaseBackend::sent_mail`]).
    pub link_minutes: Option<u32>,
}

fn login() -> String {
    "login".to_owned()
}

/// The per-actor throttle of a case.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct FlowThrottle {
    /// Failed codes per window that lock the actor's checks.
    pub max_failures: i64,
    /// The window in seconds.
    pub window_seconds: i64,
}

/// The login submit limit a backend is configured with (D178): `max_attempts` failed logins
/// per email within `decay_seconds` lock that email.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct FlowLoginThrottle {
    /// Failed logins per window that lock the email.
    pub max_attempts: u32,
    /// The window in seconds.
    pub decay_seconds: u32,
}

/// The per-number limits of a phone case (D111): the backend is configured with them, so the
/// runner knows which codes its sender fake records.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct FlowCodes {
    /// At most one code per number in this many seconds, across purposes.
    pub resend_seconds: i64,
    /// At most this many codes per number in 24 hours.
    pub daily_cap: i64,
    /// Failed code submits per number before its codes are locked.
    pub failure_budget: i64,
}

/// `input.json` `auth.rememberDevice` (D138): the challenge offers to remember the device, with
/// this cookie for this many days in the backend's test configuration.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct FlowRememberDevice {
    /// The cookie's name (`__Host-xk_device` in the spec's cases).
    pub cookie: String,
    /// The lifetime in days (1 to 30).
    pub max_days: u32,
}

/// `input.json` `auth` (D91 item 4): the flow a backend is configured with.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct AuthFlow {
    /// The login page and endpoint.
    pub login: FlowPage,
    /// The login submit limit the backend's test adapter sets (D178): a case that declares it
    /// lifts no limit and runs with an empty limiter on the case clock.
    pub login_throttle: Option<FlowLoginThrottle>,
    /// The challenge page and endpoint.
    pub challenge: Option<FlowPage>,
    /// The forgot-password (reset-link) page and endpoint (D106).
    pub forgot: Option<FlowPage>,
    /// The sign-up page and endpoint (D107).
    pub register: Option<RegisterFlow>,
    /// The reset page and endpoint.
    pub reset: Option<ResetFlow>,
    /// The two-factor settings page and endpoint.
    pub settings: Option<FlowPage>,
    /// The `profile.password` page and endpoint (D236): a password change is an actor change.
    pub password: Option<FlowPage>,
    /// Paths the enrollment guard lets through (sign-out, the locale switch).
    #[serde(default)]
    pub exempt: Vec<String>,
    /// The intended page after sign-in.
    pub home: String,
    /// How long a challenge or a pending setup lives.
    pub lifetime_seconds: Option<i64>,
    /// Failed codes a challenge or a pending setup allows.
    pub max_attempts: Option<i64>,
    /// The per-actor throttle.
    pub throttle: Option<FlowThrottle>,
    /// How accounts are named: `email` (the default) or `phone` (D111).
    pub identifier: Option<String>,
    /// The sign-in-by-code number form of a phone case (D111).
    pub code_login: Option<FlowPage>,
    /// The `auth.otp` code page of a phone case (D111).
    pub code: Option<FlowPage>,
    /// The per-number limits of a phone case (D111).
    pub codes: Option<FlowCodes>,
    /// Remember-device on the challenge (D138); `None`: no box.
    pub remember_device: Option<FlowRememberDevice>,
}

impl AuthFlow {
    /// The two-factor limits the case states, the defaults for what it leaves out.
    #[must_use]
    pub fn limits(&self) -> TwoFactorLimits {
        let mut limits = TwoFactorLimits::default();
        if let Some(seconds) = self.lifetime_seconds {
            limits.lifetime_seconds = seconds;
        }
        if let Some(attempts) = self.max_attempts {
            limits.max_attempts = attempts;
        }
        if let Some(throttle) = self.throttle {
            limits.max_failures = throttle.max_failures;
            limits.window_seconds = throttle.window_seconds;
        }
        limits
    }

    /// Whether the case's accounts are named by phone number (D111).
    #[must_use]
    pub fn is_phone(&self) -> bool {
        self.identifier.as_deref() == Some("phone")
    }

    /// The phone limits of a phone case (D111): its per-number limits, the other D109 defaults,
    /// and no per-session or per-client cap, since the case asks for many distinct numbers
    /// from one session.
    #[must_use]
    pub fn otp_limits(&self) -> Option<OtpLimits> {
        let codes = self.codes?;
        Some(OtpLimits {
            send_interval_seconds: codes.resend_seconds,
            sends_per_day: codes.daily_cap,
            number_failures: codes.failure_budget,
            numbers_per_session: usize::MAX,
            requests_per_client: i64::MAX,
            ..OtpLimits::default()
        })
    }
}

/// The number of a phone case actor (`phone.schema.json`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct CasePhone {
    /// The region the number was entered for.
    pub country: String,
    /// The number in E.164.
    pub number: String,
}

/// A confirmed second factor of a case actor.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct CaseTwoFactor {
    /// The TOTP secret in base32.
    pub secret: String,
    /// Recovery codes in clear; the backend stores what it keeps (hashes).
    pub recovery_codes: Vec<String>,
    /// The last accepted TOTP step, if any.
    pub last_step: Option<u64>,
}

/// An actor of `actor.json` (D91 item 1). Synthetic test material.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct CaseActor {
    /// The actor's name in the case (`member`).
    #[serde(skip)]
    pub name_in_case: String,
    /// The record key.
    pub id: Value,
    /// The e-mail address.
    pub email: String,
    /// The phone number of a phone case (D111).
    pub phone: Option<CasePhone>,
    /// The display name.
    pub name: String,
    /// The password in clear.
    pub password: Option<String>,
    /// A password reset token the backend accepts for this actor.
    pub reset_token: Option<String>,
    /// A confirmed second factor.
    pub two_factor: Option<CaseTwoFactor>,
    /// The policy requires two-factor for this actor.
    #[serde(default)]
    pub two_factor_required: bool,
    /// Roles.
    #[serde(default)]
    pub roles: Vec<String>,
    /// Abilities.
    #[serde(default)]
    pub abilities: Vec<String>,
    /// Attributes the case's scope reads (`team_id`).
    #[serde(default)]
    pub attributes: BTreeMap<String, Value>,
}

impl CaseActor {
    /// The actor value a scope condition names (`where[].actor`): `id`, or a key of
    /// `attributes`.
    #[must_use]
    pub fn attribute(&self, name: &str) -> Option<&Value> {
        if name == "id" {
            Some(&self.id)
        } else {
            self.attributes.get(name)
        }
    }

    /// Every secret value of the actor: never in an answer.
    #[must_use]
    pub fn secrets(&self) -> Vec<String> {
        let mut secrets: Vec<String> = self
            .password
            .iter()
            .chain(&self.reset_token)
            .cloned()
            .collect();
        if let Some(two_factor) = &self.two_factor {
            secrets.push(two_factor.secret.clone());
            secrets.extend(two_factor.recovery_codes.iter().cloned());
        }
        secrets
    }
}

/// A loaded sign-in case.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct AuthCase {
    /// The case directory.
    pub dir: PathBuf,
    /// `case.json` `id`.
    pub id: String,
    /// `case.json`.
    pub case: Value,
    /// The actors of `actor.json`, by their name in the case.
    pub actors: BTreeMap<String, CaseActor>,
    /// `input.json` `auth`.
    pub flow: AuthFlow,
    /// `request.json` `steps`.
    pub steps: Vec<Value>,
}

fn read(path: &Path) -> Value {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("{} is not JSON: {error}", path.display()))
}

impl AuthCase {
    /// `case.json` `since` (D116): the spec minor that first required this case, such as
    /// `1.0.0`. A backend that claims "conforms to 1.N" passes every required case whose `since`
    /// is at most 1.N; `None` before the case carries one.
    #[must_use]
    pub fn since(&self) -> Option<&str> {
        self.case["since"].as_str()
    }

    /// Load the case in `dir`.
    ///
    /// # Panics
    ///
    /// When a file is missing or malformed, or the case is not a sign-in case.
    #[must_use]
    #[track_caller]
    pub fn load(dir: impl AsRef<Path>) -> Self {
        let dir = dir.as_ref().to_path_buf();
        let case = read(&dir.join("case.json"));
        assert_eq!(
            case["subject"],
            "auth",
            "{}: not a sign-in case",
            dir.display()
        );
        let mut actors: BTreeMap<String, CaseActor> =
            serde_json::from_value(read(&dir.join("actor.json")))
                .unwrap_or_else(|error| panic!("{}: actor.json: {error}", dir.display()));
        for (name, actor) in &mut actors {
            actor.name_in_case.clone_from(name);
        }
        let flow: AuthFlow = serde_json::from_value(read(&dir.join("input.json"))["auth"].clone())
            .unwrap_or_else(|error| panic!("{}: input.json auth: {error}", dir.display()));
        let steps = read(&dir.join("request.json"))["steps"]
            .as_array()
            .cloned()
            .unwrap_or_else(|| panic!("{}: request.json has no steps", dir.display()));
        assert!(!steps.is_empty(), "{}: no steps", dir.display());
        for step in &steps {
            assert!(
                step["id"].as_str().is_some_and(|id| !id.is_empty()),
                "{}: a step without id",
                dir.display()
            );
        }
        let id = case["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| panic!("{}: case.json has no id", dir.display()))
            .to_owned();
        check_pairs(
            &id,
            &steps,
            flow.remember_device
                .is_some()
                .then_some(&flow.login.endpoint),
        );
        Self {
            id,
            dir,
            case,
            actors,
            flow,
            steps,
        }
    }

    /// The case clock.
    ///
    /// # Panics
    ///
    /// When `clock` is not an RFC 3339 instant.
    #[must_use]
    pub fn clock(&self) -> Timestamp {
        self.case["clock"]
            .as_str()
            .and_then(|clock| clock.parse().ok())
            .unwrap_or_else(|| panic!("{}: clock is not an instant", self.id))
    }

    /// Whether the case has enumeration pairs (`sameAs`, D106): its backend lifts the D26
    /// submit limits, so a throttled answer never stands in for a refused one.
    #[must_use]
    pub fn has_pairs(&self) -> bool {
        self.steps.iter().any(|step| step.get("sameAs").is_some())
    }

    /// Whether an actor's expected answers list `effects.mail` (D158).
    ///
    /// # Panics
    ///
    /// When an `expected.<actor>.protocol.json` of the case cannot be read.
    #[must_use]
    pub fn records_mail(&self) -> bool {
        self.actors.keys().any(|name| {
            let path = self.dir.join(format!("expected.{name}.protocol.json"));
            path.exists() && read(&path).pointer("/effects/mail").is_some()
        })
    }

    /// Whether the backend lifts the D26 login and reset submit limits for the case: one with
    /// enumeration pairs (D106) or recorded mail (D161 item 3; per-address mail limits stay).
    #[must_use]
    pub fn lifts_submit_limits(&self) -> bool {
        self.has_pairs() || self.records_mail()
    }

    /// `guest` or `actor` (the default).
    #[must_use]
    pub fn starts_as_guest(&self) -> bool {
        self.case["session"] == "guest"
    }

    /// The actors the case runs, in `case.json` order.
    #[must_use]
    pub fn case_actors(&self) -> Vec<&CaseActor> {
        let names = self.case["actors"]
            .as_array()
            .filter(|names| !names.is_empty())
            .unwrap_or_else(|| panic!("{}: case.json names no actors", self.id));
        names
            .iter()
            .filter_map(Value::as_str)
            .map(|name| {
                self.actors
                    .get(name)
                    .unwrap_or_else(|| panic!("{}: no actor `{name}`", self.id))
            })
            .collect()
    }
}

/// The application side of the sign-in cases: D91's backend test adapter.
pub trait CaseBackend {
    /// A test application on `case.flow`: its pages and endpoints, `limits()`, the reset end
    /// and the exempt paths, with `SESSION_EXPIRE_ON_CLOSE=true`; without the submit limits
    /// (D26) when [`AuthCase::lifts_submit_limits`] (D106, D161).
    fn application(&self, case: &AuthCase) -> Application;

    /// Store `actor` as the application keeps it: the password hash, the reset token, the
    /// encrypted TOTP secret, recovery-code hashes, the last accepted step and the policy flag.
    /// Runs inside the application (`Application::scope`) at the case clock.
    fn provision(&self, actor: &CaseActor) -> impl Future<Output = laravel::Result<()>>;

    /// A session of `actor` that passed the second factor (or, without one, signed in), for
    /// cases that do not start as a guest: the responses in order, whose cookies the runner
    /// keeps. Runs at the case clock.
    fn sign_in(
        &self,
        app: &Application,
        actor: &CaseActor,
    ) -> impl Future<Output = Vec<TestResponse>>;

    /// Validate `body` against `schema` (`page.schema.json`, `validation-error.schema.json`,
    /// `auth.schema.json#/$defs/response` ...) with the spec's schemas at the pinned version.
    ///
    /// # Errors
    ///
    /// The schema errors, as text.
    fn validate(&self, schema: &str, body: &Value) -> Result<(), String>;

    /// The test server's own origin (`https://localhost`), when the application answers some
    /// redirects with an absolute same-origin `Location`; `None` compares `Location` exactly.
    fn origin(&self) -> Option<&str> {
        None
    }

    /// The rows of `table` with exactly `columns`, as [`ResourceCaseBackend::table_rows`], for
    /// a case whose expected files list `effects.db` (D107: the actor's row after the
    /// sign-ups). Rows the case does not list by `id` are ignored, so a backend may keep other
    /// accounts or pending sign-ups there. The default panics: a backend that runs such a case
    /// reads its own users.
    fn table_rows(
        &self,
        app: &Application,
        table: &str,
        columns: &[String],
    ) -> impl Future<Output = Vec<Value>> {
        let _ = (app, columns);
        let table = table.to_owned();
        async move { panic!("the backend reads no effects (table `{table}`)") }
    }

    /// The one-time codes the backend's sender fake recorded, oldest first: number and
    /// purpose, never the code, and no notices
    /// ([`FakeOtpSender::codes`](crate::testing::FakeOtpSender::codes)). For a phone case that
    /// lists `effects.sms` (D111). The default panics.
    fn sent_codes(&self, app: &Application) -> impl Future<Output = Vec<(String, Purpose)>> {
        let _ = app;
        async { panic!("the backend has no sender fake") }
    }

    /// Every mail the backend's mail fake recorded since the application started, oldest
    /// first, for a case that lists `effects.mail` (D158). The runner reads it after every
    /// step, compares the new mails with the entries naming the step and requires each link on
    /// [`origin`](Self::origin). The default panics.
    fn sent_mail(&self, app: &Application) -> impl Future<Output = Vec<SentMail>> {
        let _ = app;
        async { panic!("the backend has no mail fake") }
    }

    /// Change `actor`'s account for an `account` step (D172), by the application's own path
    /// for that change, writing the account and token stores as that path does in
    /// production: a password change that proved the actor, or "log out other sessions".
    /// Both revoke the actor's remembered devices. Runs inside the application
    /// (`Application::scope`) at the step's case time, after its `restart`. The default
    /// panics: a backend that runs such a case implements it.
    fn change_account(
        &self,
        actor: &CaseActor,
        change: &AccountChange,
    ) -> impl Future<Output = laravel::Result<()>> {
        let message = format!(
            "the backend changes no account ({}: {change:?})",
            actor.name_in_case
        );
        async move { panic!("{message}") }
    }
}

/// An `account` step's change of the running actor's account (D172).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AccountChange {
    /// A password change that proved the actor, to this new password.
    Password(String),
    /// "Log out other sessions".
    OtherSessions,
}

impl AccountChange {
    /// The change an `account` object of the case DSL names.
    ///
    /// # Panics
    ///
    /// On an object the case DSL does not define.
    #[must_use]
    pub fn of(account: &Value) -> Self {
        match (account["change"].as_str(), account.get("password")) {
            (Some("password"), Some(Value::String(password))) if !password.is_empty() => {
                Self::Password(password.clone())
            }
            (Some("other-sessions"), None) => Self::OtherSessions,
            _ => panic!("account {account} is no D172 change"),
        }
    }
}

/// Why a mail was sent (D158 `effects.mail[].purpose`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MailPurpose {
    /// The link that finishes a sign-up of a new email (D107).
    SignUp,
    /// A password reset link (D106).
    Reset,
}

impl MailPurpose {
    /// `sign-up` or `reset`, as the case DSL writes it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SignUp => "sign-up",
            Self::Reset => "reset",
        }
    }
}

/// A mail the backend's mail fake recorded (D158): the address, why it was sent and the one
/// link it carries, absolute as the mail has it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SentMail {
    /// The address the mail went to.
    pub to: String,
    /// Why it was sent.
    pub purpose: MailPurpose,
    /// The link, absolute (`https://app.example/reset-password/..`).
    pub link: String,
}

impl SentMail {
    /// A recorded mail.
    #[must_use]
    pub fn new(to: impl Into<String>, purpose: MailPurpose, link: impl Into<String>) -> Self {
        Self {
            to: to.into(),
            purpose,
            link: link.into(),
        }
    }
}

#[derive(Debug, Clone)]
struct JarCookie {
    name: String,
    value: String,
    persistent: bool,
}

/// The browser's cookies, as `Set-Cookie` gave them (values sent back as received).
#[derive(Debug, Default, Clone)]
struct Jar {
    cookies: Vec<JarCookie>,
}

impl Jar {
    fn take(&mut self, response: &TestResponse) {
        self.take_lines(response, false);
    }

    /// D161: in an `idleSession` case a line that clears a cookie leaves it in the jar, so the
    /// session cookie is sent whatever its `Expires` or `Max-Age` says until a new value
    /// replaces it: the server must end an idle session itself. Stricter than D161 names: it
    /// holds for every cookie (a cleared remember-me cookie is sent again too).
    fn take_keeping_cleared(&mut self, response: &TestResponse) {
        self.take_lines(response, true);
    }

    fn take_lines(&mut self, response: &TestResponse, keep_cleared: bool) {
        for header in response.headers().get_all("set-cookie") {
            let Ok(header) = header.to_str() else {
                continue;
            };
            let mut parts = header.split(';').map(str::trim);
            let Some((name, value)) = parts.next().and_then(|pair| pair.split_once('=')) else {
                continue;
            };
            let mut persistent = false;
            let mut removed = false;
            for attribute in parts {
                let (key, val) = attribute.split_once('=').unwrap_or((attribute, ""));
                if key.eq_ignore_ascii_case("max-age") {
                    persistent = true;
                    removed |= val.trim().parse::<i64>().is_ok_and(|age| age <= 0);
                } else if key.eq_ignore_ascii_case("expires") {
                    persistent = true;
                    removed |= val.contains("1970");
                }
            }
            if removed && keep_cleared {
                continue;
            }
            self.cookies.retain(|cookie| cookie.name != name);
            if !removed {
                self.cookies.push(JarCookie {
                    name: name.to_owned(),
                    value: value.to_owned(),
                    persistent,
                });
            }
        }
    }

    fn restart(&mut self) {
        self.cookies.retain(|cookie| cookie.persistent);
    }

    fn header(&self) -> Option<String> {
        (!self.cookies.is_empty()).then(|| {
            self.cookies
                .iter()
                .map(|cookie| format!("{}={}", cookie.name, cookie.value))
                .collect::<Vec<_>>()
                .join("; ")
        })
    }
}

const SECRET_KEYS: &[&str] = &[
    "password",
    "password_confirmation",
    "current_password",
    "code",
    "recovery_code",
    "token",
];

/// Submitted secret values of a step body (passwords, codes, tokens), at least 4 characters.
fn submitted_secrets(body: &Value, into: &mut Vec<String>) {
    match body {
        Value::Object(map) => {
            for (key, value) in map {
                match value {
                    Value::String(text) if SECRET_KEYS.contains(&key.as_str()) => {
                        if text.len() >= 4 {
                            into.push(text.clone());
                        }
                    }
                    other => submitted_secrets(other, into),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| submitted_secrets(item, into)),
        _ => {}
    }
}

fn build(app: &Application, step: &Value, jar: &Jar, table_page: Option<&str>) -> TestRequest {
    let url = step["url"].as_str().expect("step url");
    let method = step["method"].as_str().unwrap_or("GET");
    let mut request = match method {
        "GET" => app.get(url),
        "POST" => app.post(url),
        "PUT" => app.put(url),
        "PATCH" => app.patch(url),
        "DELETE" => app.delete(url),
        // D164: a media `HEAD`, with the step's headers as a `GET` would carry them.
        "HEAD" => app.request(laravel::http::Method::HEAD, url),
        // D126: a preflight sends exactly its headers, without body or cookie.
        "OPTIONS" => {
            assert!(
                step.get("body").is_none() && step.get("multipart").is_none(),
                "an OPTIONS step sends no body"
            );
            let mut request = app.request(laravel::http::Method::OPTIONS, url);
            for (name, value) in step["headers"].as_object().into_iter().flatten() {
                request = request.header(name, value.as_str().unwrap_or_default());
            }
            return request;
        }
        other => panic!("step method {other}"),
    };
    match step.get("headers").and_then(Value::as_object) {
        Some(headers) => {
            let inertia = headers
                .iter()
                .any(|(name, value)| name.eq_ignore_ascii_case("x-inertia") && value == "true");
            for (name, value) in headers {
                request = request.header(name, value.as_str().unwrap_or_default());
            }
            if inertia && method == "GET" {
                request = request.header("X-Inertia-Version", "");
            }
        }
        // A `GET` of the case's `table.url` is the plain-JSON table data call
        // (`docs/fixtures.md`).
        None if url.starts_with("/_xk/")
            || (method == "GET"
                && table_page.is_some_and(|page| url.split('?').next() == Some(page))) =>
        {
            request = request
                .header("Accept", "application/json")
                .header("X-Xitekit", "1");
        }
        None => {
            request = crate::testing::inertia_visit(request, "");
        }
    }
    if let Some(body) = step.get("body") {
        request = request
            .header("Content-Type", "application/json")
            .body(serde_json::to_vec(body).expect("a JSON body"));
    } else if let Some(multipart) = step.get("multipart") {
        let (content_type, body) = multipart_body(multipart);
        request = request.header("Content-Type", content_type).body(body);
    }
    if let Some(cookies) = jar.header() {
        request = request.header("Cookie", cookies);
    }
    // D169: an `anonymous` step carries no CSRF token either. This runner never sends a
    // token: every other step passes laravel-rust's CSRF check through the test client's
    // `Sec-Fetch-Site: same-origin`, so an anonymous step claims a cross-site sender instead
    // (no effect on the reads of anonymous media steps).
    if step["anonymous"] == true {
        request = request.header("sec-fetch-site", "cross-site");
    }
    // D225: a forged request carries the session's cookies but claims a cross-site sender and
    // no token, or a wrong one.
    match step["csrf"].as_str() {
        Some("absent") => request = request.header("sec-fetch-site", "cross-site"),
        Some("wrong") => {
            request = request
                .header("sec-fetch-site", "cross-site")
                .header("X-XSRF-TOKEN", WRONG_CSRF_TOKEN)
                .header("X-CSRF-TOKEN", WRONG_CSRF_TOKEN);
        }
        Some(other) => panic!("{}: unknown `csrf` value {other:?} (D225)", step["id"]),
        None => {}
    }
    request
}

/// D225: the token a `csrf: "wrong"` step sends.
const WRONG_CSRF_TOKEN: &str = "xitekit-wrong-csrf-token";

/// The boundary of every multipart body the runner builds: it never occurs in a synthetic part.
const BOUNDARY: &str = "xitekit-case-boundary-7f3a9c";

/// The 70-byte 1×1 PNG of `docs/fixtures.md` (D126).
const SYNTHETIC_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x64, 0x60, 0xf8, 0x5f,
    0x0f, 0x00, 0x02, 0x87, 0x01, 0x80, 0xeb, 0x47, 0xba, 0x92, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// D214, D216, D218, D220: the one range a `Range` header asks of a `size`-byte file:
/// `bytes=<start>-<end>` as written, a suffix `bytes=-<n>` (n > 0) as the last n bytes (the whole
/// file when n is larger) and an open-ended `bytes=<start>-` starting inside the file as start to
/// the last byte; `None` for any other header. Numbers have at most six digits, as the case
/// schema's `Range` steps (`check:cases` reads the same shapes).
fn asked_range(header: &str, size: u64) -> Option<(u64, u64)> {
    let (start, end) = header.strip_prefix("bytes=")?.split_once('-')?;
    let digits = |text: &str| {
        (!text.is_empty() && text.len() <= 6 && text.bytes().all(|b| b.is_ascii_digit()))
            .then(|| text.parse::<u64>().ok())
            .flatten()
    };
    match (start.is_empty(), end.is_empty()) {
        (true, false) => digits(end)
            .filter(|&n| n > 0 && size > 0)
            .map(|n| (size.saturating_sub(n), size - 1)),
        (false, true) => digits(start).filter(|&s| s < size).map(|s| (s, size - 1)),
        (false, false) => digits(start).zip(digits(end)),
        (true, true) => None,
    }
}

/// A synthetic file of `docs/fixtures.md` (D126), also what a test adapter stores for a seeded
/// media row of that `kind` (D130): `text` repeats to `size`, the others are padded (zero bytes
/// after the PNG, spaces after the markup) or cut to `size`.
///
/// # Panics
///
/// On a kind `docs/fixtures.md` does not name.
pub fn synthetic_file(kind: &str, size: Option<usize>) -> Vec<u8> {
    let (mut bytes, pad): (Vec<u8>, u8) = match kind {
        "text" => (b"xitekit synthetic file\n".to_vec(), 0),
        "png" => (SYNTHETIC_PNG.to_vec(), 0),
        "svg-script" => (
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>\n".to_vec(),
            b' ',
        ),
        "html" => (b"<!doctype html><script>alert(1)</script>\n".to_vec(), b' '),
        other => panic!("multipart kind `{other}`"),
    };
    let Some(size) = size else {
        return bytes;
    };
    if kind == "text" {
        let unit = bytes.clone();
        while bytes.len() < size {
            bytes.extend_from_slice(&unit);
        }
    }
    bytes.resize(size, pad);
    bytes
}

/// D214: a served range is the whole synthetic file without `Content-Range` (200), or the asked
/// part with `Content-Range: bytes <start>-<end>/<size>` (206). Bodies compare as lossy UTF-8,
/// as `file` does.
fn range_problems(
    id: &str,
    file: &Value,
    range: &Value,
    status: u16,
    response: &TestResponse,
) -> Vec<String> {
    let kind = file["kind"]
        .as_str()
        .unwrap_or_else(|| panic!("{id}: `file` without a kind"));
    let whole = synthetic_file(kind, None);
    let bound = |key: &str| {
        range[key]
            .as_u64()
            .and_then(|at| usize::try_from(at).ok())
            .unwrap_or_else(|| panic!("{id}: `file.range.{key}` must be a byte index"))
    };
    let (start, end) = (bound("start"), bound("end"));
    // D216, D218: an unsatisfiable or reversed range reaches here only on a 200 (the whole
    // file); an end past the file ends a 206 at its last byte.
    let end = end.min(whole.len().saturating_sub(1));
    // Every value, unreadable bytes included, as `header_problems` reads them.
    let joined = |name: &str| {
        let values: Vec<String> = response
            .headers()
            .get_all(name)
            .iter()
            .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())
            .collect();
        (!values.is_empty()).then(|| values.join(", "))
    };
    let content_range = joined("content-range");
    let (bytes, want_range) = if status == 206 {
        (
            &whole[start..=end],
            Some(format!("bytes {start}-{end}/{}", whole.len())),
        )
    } else {
        (&whole[..], None)
    };
    let mut problems = Vec::new();
    if response.text() != String::from_utf8_lossy(bytes) {
        problems.push(format!(
            "{id}: a {status} to a range is not {} of the synthetic `{kind}` file",
            if status == 206 {
                "the asked part"
            } else {
                "the whole"
            }
        ));
    }
    // The body compares as lossy UTF-8, so a stated length must also be the exact byte count.
    if let Some(length) = joined("content-length")
        && length != bytes.len().to_string()
    {
        problems.push(format!(
            "{id}: Content-Length {length} on a {status} to a range, expected {}",
            bytes.len()
        ));
    }
    if content_range != want_range {
        problems.push(format!(
            "{id}: Content-Range {content_range:?} on a {status} to a range, expected {want_range:?}"
        ));
    }
    problems
}

/// D216: the `416` to a range past the end of a served file: no body, exactly
/// `Cache-Control: no-store`, `Content-Range: bytes */<size>`, and no
/// `Access-Control-Allow-Origin` when the step pins it absent.
fn unsatisfiable_problems(
    id: &str,
    expected: &Value,
    size: usize,
    response: &TestResponse,
) -> Vec<String> {
    let joined = |name: &str| {
        let values: Vec<String> = response
            .headers()
            .get_all(name)
            .iter()
            .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())
            .collect();
        (!values.is_empty()).then(|| values.join(", "))
    };
    let mut problems = Vec::new();
    if !response.text().is_empty() {
        problems.push(format!(
            "{id}: a 416 to a range past the end or reversed has a body"
        ));
    }
    let want = format!("bytes */{size}");
    if joined("content-range").as_deref() != Some(want.as_str()) {
        problems.push(format!(
            "{id}: Content-Range {:?} on a 416, expected {want:?}",
            joined("content-range")
        ));
    }
    if joined("cache-control").as_deref() != Some("no-store") {
        problems.push(format!(
            "{id}: Cache-Control {:?} on a 416, expected \"no-store\"",
            joined("cache-control")
        ));
    }
    let cors_absent = expected["headers"]
        .as_object()
        .into_iter()
        .flatten()
        .any(|(name, value)| {
            name.eq_ignore_ascii_case("access-control-allow-origin") && value.is_null()
        });
    if cors_absent && joined("access-control-allow-origin").is_some() {
        problems.push(format!(
            "{id}: Access-Control-Allow-Origin on a 416, expected none"
        ));
    }
    problems
}

/// A `multipart/form-data` body of a step (D126): text `fields`, then the synthetic `parts`
/// with their declared `filename` and `mime` as written.
fn multipart_body(multipart: &Value) -> (String, Vec<u8>) {
    let mut body = Vec::new();
    let framed = |text: &str| {
        assert!(
            !text.contains(BOUNDARY) && !text.contains(['"', '\r', '\n']),
            "a multipart name or value breaks the framing: {text}"
        );
    };
    for (name, value) in multipart["fields"].as_object().into_iter().flatten() {
        framed(name);
        assert!(
            !value.as_str().unwrap_or_default().contains(BOUNDARY),
            "a multipart field holds the boundary"
        );
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{}\r\n",
                value.as_str().expect("a text multipart field")
            )
            .as_bytes(),
        );
    }
    for part in multipart["parts"].as_array().into_iter().flatten() {
        let name = part["name"].as_str().expect("a part name");
        let filename = part["filename"].as_str().expect("a part filename");
        framed(name);
        framed(filename);
        let size = part["size"]
            .as_u64()
            .map(|size| usize::try_from(size).expect("a part size"));
        let mut head = format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\n"
        );
        if let Some(mime) = part["mime"].as_str() {
            head.push_str(&format!("Content-Type: {mime}\r\n"));
        }
        head.push_str("\r\n");
        body.extend_from_slice(head.as_bytes());
        body.extend_from_slice(&synthetic_file(
            part["kind"].as_str().expect("a part kind"),
            size,
        ));
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={BOUNDARY}"), body)
}

/// `Location` without the backend's own `origin` (`http://localhost/login` is `/login`).
fn same_origin_path<'a>(origin: Option<&str>, location: &'a str) -> &'a str {
    origin
        .and_then(|origin| location.strip_prefix(origin))
        .filter(|path| path.starts_with('/'))
        .unwrap_or(location)
}

/// The body rules of a step without `body` (`docs/fixtures.md`): a redirect has none; a 400,
/// 403 or 404 (and the D126 statuses 401, 405, 413, 415, and D225's 419) has none or exactly
/// `{message}`; a 429 has exactly `{message}`.
fn bare_body_problem(id: &str, status: u16, text: &str) -> Option<String> {
    let message_only = || {
        serde_json::from_str::<Value>(text).is_ok_and(|body| {
            body.as_object().is_some_and(|map| {
                map.len() == 1 && map.get("message").is_some_and(Value::is_string)
            })
        })
    };
    let fine = match status {
        301..=303 | 307 | 308 | 204 => text.is_empty(),
        400 | 401 | 403 | 404 | 405 | 413 | 415 | 419 => text.is_empty() || message_only(),
        429 => message_only(),
        _ => true,
    };
    (!fine).then(|| format!("{id}: a {status} answers {text}"))
}

/// Remove the value at `pointer`; `false` when there is none.
fn remove_pointer(value: &mut Value, pointer: &str) -> bool {
    let Some((parent, last)) = pointer.rsplit_once('/') else {
        return false;
    };
    let last = last.replace("~1", "/").replace("~0", "~");
    match value.pointer_mut(parent) {
        Some(Value::Object(map)) => map.remove(&last).is_some(),
        Some(Value::Array(items)) => match last.parse::<usize>() {
            Ok(index) if index < items.len() => {
                items[index] = Value::Null;
                true
            }
            _ => false,
        },
        _ => false,
    }
}

fn check_step(
    backend: &dyn Checks,
    dir: &Path,
    step: &Value,
    expected: &Value,
    response: &TestResponse,
    now: i64,
) -> Vec<String> {
    let id = expected["id"].as_str().unwrap_or_default();
    for key in expected
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, _)| key)
    {
        assert!(
            [
                "id",
                "status",
                "location",
                "headers",
                "schema",
                "body",
                "bodyFile",
                "ignore",
                "has",
                "capture",
                "file",
                "headersLike",
                "csp",
                "document",
                "bodyValues",
                "pageTitle",
                "statusIn",
                "setCookies",
                "rememberDevice",
                "temporaryLocation",
                "export",
                "reissue"
            ]
            .contains(&key.as_str()),
            "{id}: the runner does not support `{key}`"
        );
    }
    // `bodyFile`: the expected body in a file of the case directory.
    let body_file = expected
        .get("bodyFile")
        .and_then(Value::as_str)
        .map(|file| read(&dir.join(file)));
    let expected_body = expected.get("body").or(body_file.as_ref());
    let mut problems = Vec::new();
    let status = response.status().as_u16();
    if expected.get("bodyValues").is_some() {
        assert!(
            expected["status"] == 200
                && expected["schema"].is_string()
                && ["body", "bodyFile", "file", "document"]
                    .iter()
                    .all(|other| expected.get(*other).is_none()),
            "{id}: `bodyValues` goes on a schema-only `200` step"
        );
    }
    if expected.get("pageTitle").is_some() {
        assert!(
            expected["status"] == 200
                && expected["schema"] == "page.schema.json"
                && ["body", "bodyFile", "file", "document"]
                    .iter()
                    .all(|other| expected.get(*other).is_none()),
            "{id}: `pageTitle` goes on a schema-only `200` page step"
        );
    }
    // `statusIn` (D133): an `OPTIONS` step whose status is the framework's, from a list; D163
    // and D199 add a foreign-origin POST and a plain Inertia visit. Status and headers only.
    if let Some(allowed) = expected.get("statusIn").and_then(Value::as_array) {
        // D163 item 2: also `[200, 403]` on a credentialed `POST` from a foreign `Origin`.
        let foreign_post = step["method"] == "POST"
            && step["headers"]
                .as_object()
                .into_iter()
                .flatten()
                .any(|(name, value)| {
                    name.eq_ignore_ascii_case("origin")
                        // D169 item 1: the opaque `null` origin is a foreign one.
                        && value
                            .as_str()
                            .is_some_and(|value| Some(value) != backend.origin())
                });
        // D199: also `[200, 302, 303]` on a plain Inertia visit (a signed-in visit of a sign-in
        // page, which `check:cases` places): the app may show the page or send the actor home.
        let plain_visit = step["method"] == "GET"
            && step["headers"] == serde_json::json!({ "X-Inertia": "true" })
            && step["url"]
                .as_str()
                .is_some_and(|url| !url.contains(['?', '#']) && !url.starts_with("/_xk/"));
        // D214: also `[200, 206]` with `file.range` on a served `Range` of a media file; D216:
        // `[200, 416]` when the range starts past the end of the file.
        let range = expected["file"].get("range");
        let size = range.map(|_| {
            synthetic_file(
                expected["file"]["kind"]
                    .as_str()
                    .unwrap_or_else(|| panic!("{id}: `file` without a kind")),
                None,
            )
            .len()
        });
        if let Some(range) = range {
            assert!(
                range["start"].as_u64().is_some() && range["end"].as_u64().is_some(),
                "{id}: `file.range` has integer `start` and `end`"
            );
        }
        // D216, D218: a start at or past the end, or after the end, is unsatisfiable or invalid.
        let past_end = range.is_some_and(|range| {
            let bounds = range["start"].as_u64().zip(range["end"].as_u64());
            bounds.is_some_and(|(start, end)| {
                start > end
                    || usize::try_from(start)
                        .ok()
                        .zip(size)
                        .is_some_and(|(s, n)| s >= n)
            })
        });
        let step_header = |wanted: &str| {
            step["headers"]
                .as_object()
                .into_iter()
                .flatten()
                .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
                .map(|(_, value)| value)
        };
        let ranged = range.is_some() && step["method"] == "GET" && step_header("range").is_some();
        // D220: a suffix or an open-ended header asks for the bytes it computes to, never with If-Range.
        let asked = step_header("range")
            .and_then(Value::as_str)
            .zip(size)
            .and_then(|(header, size)| asked_range(header, size as u64));
        assert!(
            range.is_none()
                || (ranged
                    && step_header("if-range").is_none()
                    && asked
                        == range
                            .and_then(|range| range["start"].as_u64().zip(range["end"].as_u64()))),
            "{id}: `file.range` goes on a GET step whose Range header asks for that range"
        );
        assert!(
            step["method"] == "OPTIONS" || foreign_post || plain_visit || ranged,
            "{id}: `statusIn` goes on OPTIONS steps, foreign-origin POSTs, plain Inertia visits and served ranges"
        );
        for other in [
            "status",
            "body",
            "bodyFile",
            "schema",
            "has",
            "capture",
            "location",
            "file",
            "document",
            "bodyValues",
            "pageTitle",
        ] {
            assert!(
                expected.get(other).is_none() || (ranged && other == "file"),
                "{id}: `statusIn` goes with no `{other}`"
            );
        }
        assert!(
            allowed.len() > 1
                && allowed.iter().all(|want| {
                    want.as_u64().is_some_and(|want| {
                        [200, 204, 206, 302, 303, 400, 403, 404, 405, 416].contains(&want)
                    })
                }),
            "{id}: `statusIn` lists two or more of 200, 204, 206, 302, 303, 400, 403, 404, 405, 416"
        );
        let mut listed: Vec<u64> = allowed.iter().filter_map(Value::as_u64).collect();
        listed.sort_unstable();
        if foreign_post {
            assert!(
                listed == [200, 403],
                "{id}: `statusIn` on a foreign-origin POST is exactly [200, 403]"
            );
        }
        if plain_visit {
            assert!(
                listed == [200, 302, 303],
                "{id}: `statusIn` on a plain Inertia visit is exactly [200, 302, 303]"
            );
        }
        if ranged && past_end {
            assert!(
                listed == [200, 416],
                "{id}: `statusIn` on a served range past the end or reversed is exactly [200, 416]"
            );
        } else if ranged {
            assert!(
                listed == [200, 206],
                "{id}: `statusIn` on a served range is exactly [200, 206]"
            );
        }
        assert!(
            ranged || !listed.contains(&206),
            "{id}: `statusIn` lists 206 only on a served range"
        );
        assert!(
            (ranged && past_end) || !listed.contains(&416),
            "{id}: `statusIn` lists 416 only on a served range past the end or reversed"
        );
        if !allowed
            .iter()
            .any(|want| want.as_u64() == Some(u64::from(status)))
        {
            problems.push(format!(
                "{id}: status {status}, expected one of {allowed:?}"
            ));
        }
        // A redirect pins no body (`docs/fixtures.md`); a `200` body is only leak-scanned.
        if plain_visit && matches!(status, 302 | 303) {
            problems.extend(bare_body_problem(id, status, &response.text()));
        }
        // D216: a 416 has no body, `no-store` and `Content-Range: bytes */<size>`; of the
        // step's headers only a pinned-absent `Access-Control-Allow-Origin` applies.
        if past_end && status == 416 {
            problems.extend(unsatisfiable_problems(
                id,
                expected,
                size.unwrap_or_default(),
                response,
            ));
            return problems;
        }
        if let Some(range) = range.filter(|_| status == 200 || (status == 206 && !past_end)) {
            problems.extend(range_problems(
                id,
                &expected["file"],
                range,
                status,
                response,
            ));
        }
        problems.extend(header_problems(id, expected, response));
        return problems;
    }
    let want = expected["status"].as_u64().unwrap_or_default();
    let redirect_get = want == 302 && step["method"] == "GET" && status == 303;
    if u64::from(status) != want && !redirect_get {
        problems.push(format!(
            "{id}: status {status}, expected {want}: {}",
            response.text().chars().take(300).collect::<String>()
        ));
        return problems;
    }
    if let Some(location) = expected.get("location").and_then(Value::as_str)
        && response
            .header("location")
            .map(|found| same_origin_path(backend.origin(), found))
            != Some(location)
    {
        problems.push(format!(
            "{id}: location {:?}, expected {location}",
            response.header("location")
        ));
    }
    if let Some(rule) = expected.get("temporaryLocation") {
        assert!(
            want == 302
                && (step["method"] == "GET" || step["method"] == "HEAD")
                && expected.get("location").is_none(),
            "{id}: `temporaryLocation` goes on a GET or HEAD step expecting 302, without `location`"
        );
        problems.extend(temporary_location_problems(
            id,
            rule,
            response.header("location"),
            step["url"].as_str().unwrap_or_default(),
            now,
        ));
        // D143 item 3: the `302` has no body.
        if !response.text().is_empty() {
            problems.push(format!("{id}: the 302 to the storage has a body"));
        }
    }
    problems.extend(header_problems(id, expected, response));
    // `document: true` (D133): a full page load, its HTML not compared.
    if expected["document"] == true {
        assert_eq!(step["method"], "GET", "{id}: `document` goes on GET steps");
        for other in ["body", "bodyFile", "schema", "has", "capture", "file"] {
            assert!(
                expected.get(other).is_none(),
                "{id}: `document` goes with no `{other}`"
            );
        }
        let html = response.header("content-type").is_some_and(|kind| {
            kind.split(';')
                .next()
                .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("text/html"))
        });
        if !html {
            problems.push(format!(
                "{id}: not an HTML document ({:?})",
                response.header("content-type")
            ));
        }
        return problems;
    }
    // `export` (D245): the body is a table export file, read and compared cell by cell.
    if let Some(export) = expected.get("export") {
        assert!(
            expected["status"] == 200
                && ["body", "bodyFile", "schema", "file", "document"]
                    .iter()
                    .all(|other| expected.get(*other).is_none()),
            "{id}: `export` goes on a `200` step without a body, schema, file or document"
        );
        if status != 200 {
            problems.push(format!("{id}: status {status}, expected 200"));
            return problems;
        }
        match export_file(dir, expected, response) {
            Some(Ok(file)) => problems.extend(
                super::export_file::row_problems(
                    &file.rows,
                    export["rows"]
                        .as_array()
                        .map(Vec::as_slice)
                        .unwrap_or_default(),
                )
                .into_iter()
                .map(|problem| format!("{id}: {problem}")),
            ),
            Some(Err(problem)) => problems.push(format!("{id}: {problem}")),
            None => panic!("{id}: `export.format` is csv or xlsx"),
        }
        return problems;
    }
    // `file {kind}` (D130): the body is that synthetic file. The test response gives its body
    // as text only, so both sides are compared as lossy UTF-8.
    if let Some(kind) = expected.get("file").map(|file| {
        for other in ["body", "bodyFile", "schema", "has", "capture"] {
            assert!(
                expected.get(other).is_none(),
                "{id}: `file` goes with no `{other}`"
            );
        }
        assert!(
            file.get("range").is_none(),
            "{id}: `file.range` goes only with `statusIn`"
        );
        file["kind"]
            .as_str()
            .unwrap_or_else(|| panic!("{id}: `file` without a kind"))
    }) {
        let want = String::from_utf8_lossy(&synthetic_file(kind, None)).into_owned();
        if response.text() != want {
            problems.push(format!("{id}: the body is not the synthetic `{kind}` file"));
        }
        return problems;
    }
    let schema = expected["schema"].as_str();
    let has = expected.get("has").and_then(Value::as_array);
    if schema.is_none() && expected_body.is_none() && has.is_none() {
        problems.extend(bare_body_problem(id, status, &response.text()));
        return problems;
    }
    let Ok(mut actual) = serde_json::from_str::<Value>(&response.text()) else {
        problems.push(format!("{id}: the answer is not JSON"));
        return problems;
    };
    // `bodyValues` (D133): exact values at pointers of the whole answer, an Inertia visit's
    // `encryptHistory` for one.
    for (pointer, want) in expected
        .get("bodyValues")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        if actual.pointer(pointer) != Some(want) {
            problems.push(format!(
                "{id}: {pointer} is {:?}, expected {want}",
                actual.pointer(pointer)
            ));
        }
    }
    // `pageTitle` (D177): every non-empty source of the page's own title equals it.
    if let Some(want) = expected.get("pageTitle").and_then(Value::as_str) {
        assert_eq!(
            xitekit_core::head_text(want, xitekit_core::MAX_HEAD_TITLE).as_deref(),
            Some(want),
            "{id}: `pageTitle` is a title cleaned as D125 item 2 says"
        );
        problems.extend(page_title_problems(id, &actual, want));
    }
    // The page step of a dashboard or detail case is an Inertia visit compared on the page
    // payload, `props.schema` (D16; `docs/fixtures.md`).
    if compares_payload(step, schema) {
        if actual["component"] != "Xitekit" {
            problems.push(format!("{id}: not a xitekit page"));
            return problems;
        }
        // The whole visit too: `props` holds nothing else a page may not carry (no figures of
        // lazy widgets or gated parts beside `schema`).
        if let Err(error) = backend.validate("page.schema.json", &actual) {
            problems.push(format!("{id}: not valid against page.schema.json: {error}"));
        }
        actual = actual["props"]["schema"].take();
        if schema == Some("table.schema.json") {
            table_defaults(&mut actual);
        }
    }
    if let Some(schema) = schema {
        if schema == "page.schema.json" && actual["component"] != "Xitekit" {
            problems.push(format!("{id}: not a xitekit page"));
        }
        if let Err(error) = backend.validate(schema, &actual) {
            problems.push(format!("{id}: not valid against {schema}: {error}"));
        }
    }
    for pointer in has.into_iter().flatten().filter_map(Value::as_str) {
        if actual.pointer(pointer).is_none() {
            problems.push(format!("{id}: {pointer} is missing"));
        }
    }
    let table_page = compares_payload(step, schema) && schema == Some("table.schema.json");
    let defaulted = expected_body.filter(|_| table_page).map(|body| {
        let mut body = body.clone();
        table_defaults(&mut body);
        body
    });
    if let Some(body) = defaulted.as_ref().or(expected_body) {
        let ignore: Vec<&str> = expected
            .get("ignore")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        problems.extend(
            body_problems(schema, body, &actual, &ignore, strict_message(step))
                .into_iter()
                .map(|problem| format!("{id}: {problem}")),
        );
    }
    problems
}

/// The expected `headers` (exact; `null` for absent), `headersLike` (D133: a case-insensitive
/// pattern over the whole value, repeated headers joined with `, `, a missing header fails) and
/// `csp: "strict"` of a step.
fn header_problems(id: &str, expected: &Value, response: &TestResponse) -> Vec<String> {
    let mut problems = Vec::new();
    let joined = |name: &str| {
        let values: Vec<String> = response
            .headers()
            .get_all(name)
            .iter()
            .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())
            .collect();
        (!values.is_empty()).then(|| values.join(", "))
    };
    // Every value of a repeated header, unreadable bytes included: a `null` header is absent.
    for (name, value) in expected
        .get("headers")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let found = joined(name);
        if found.as_deref() != value.as_str() {
            problems.push(format!("{id}: header {name} {found:?}, expected {value}"));
        }
    }
    for (name, pattern) in expected
        .get("headersLike")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let pattern = pattern.as_str().expect("a headersLike pattern");
        let regex = regex::RegexBuilder::new(&format!("^(?:{pattern})$"))
            .case_insensitive(true)
            .build()
            .unwrap_or_else(|error| panic!("{id}: headersLike {name}: {error}"));
        // ASCII only: a look-alike such as `no-ſtore` would match case-insensitively.
        match joined(name) {
            Some(value) if value.is_ascii() && regex.is_match(&value) => {}
            found => problems.push(format!(
                "{id}: header {name} {found:?}, expected to match {pattern}"
            )),
        }
    }
    if let Some(rule) = expected.get("csp") {
        assert_eq!(
            rule, "strict",
            "{id}: the runner knows `csp: \"strict\"` only"
        );
        let policy = joined("content-security-policy").unwrap_or_default();
        for problem in csp_strict_problems(&policy) {
            problems.push(format!("{id}: the CSP is not strict: {problem}"));
        }
    }
    problems
}

/// D143: how the `Location` of a signed media redirect differs from `rule`: an absolute URL
/// without userinfo or fragment on `rule.origin`, at exactly `rule.path`, with
/// `rule.expiresParam` once as Unix seconds after `now` and at most `rule.maxSeconds` after it,
/// `rule.dispositionParam` once equal to `rule.disposition` when given and absent otherwise,
/// and no value of the query of `request_url` in it, raw or decoded. It is not followed.
fn temporary_location_problems(
    id: &str,
    rule: &Value,
    location: Option<&str>,
    request_url: &str,
    now: i64,
) -> Vec<String> {
    let text = |key: &str| {
        rule[key]
            .as_str()
            .unwrap_or_else(|| panic!("{id}: temporaryLocation.{key}"))
    };
    let (origin, path, expires_param, disposition_param) = (
        text("origin"),
        text("path"),
        text("expiresParam"),
        text("dispositionParam"),
    );
    let max_seconds = rule["maxSeconds"]
        .as_i64()
        .unwrap_or_else(|| panic!("{id}: temporaryLocation.maxSeconds"));
    let Some(location) = location else {
        return vec![format!("{id}: no Location for temporaryLocation")];
    };
    let mut problems = Vec::new();
    let Some((scheme, rest)) = location.split_once("://") else {
        return vec![format!(
            "{id}: Location {location:?} is not an absolute URL"
        )];
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, target) = rest.split_at(authority_end);
    if authority.contains('@') || location.contains('#') {
        problems.push(format!(
            "{id}: Location {location:?} carries userinfo or a fragment"
        ));
    }
    if format!("{scheme}://{authority}") != origin {
        problems.push(format!(
            "{id}: Location {location:?} is not on the storage origin {origin}"
        ));
    }
    let (found_path, query) = target.split_once('?').unwrap_or((target, ""));
    if found_path != path {
        problems.push(format!(
            "{id}: Location path {found_path:?}, expected {path:?}"
        ));
    }
    let params: Vec<(String, String)> = query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            // A storage reads its parameter names as sent: `e%78pires` is not `expires`.
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (name.to_owned(), query_decoded(value))
        })
        .collect();
    let values = |name: &str| -> Vec<&str> {
        params
            .iter()
            .filter(|(found, _)| found == name)
            .map(|(_, value)| value.as_str())
            .collect()
    };
    match values(expires_param)[..] {
        [expires] => match expires.parse::<i64>().ok().filter(|_| {
            expires.bytes().all(|byte| byte.is_ascii_digit()) && !expires.starts_with('0')
        }) {
            Some(expires) if now < expires && expires <= now + max_seconds => {}
            _ => problems.push(format!(
                "{id}: Location {expires_param} {expires:?} is not after the case time {now} \
                 and at most {max_seconds} s after it"
            )),
        },
        ref found => problems.push(format!(
            "{id}: Location carries {expires_param} {} times, expected once",
            found.len()
        )),
    }
    let dispositions = values(disposition_param);
    match rule.get("disposition").and_then(Value::as_str) {
        Some(want) if dispositions[..] != [want] => problems.push(format!(
            "{id}: Location {disposition_param} {dispositions:?}, expected exactly [{want:?}]"
        )),
        None if !dispositions.is_empty() => problems.push(format!(
            "{id}: Location carries {disposition_param} {dispositions:?}, expected none"
        )),
        _ => {}
    }
    let request_query = request_url.split_once('?').map_or("", |(_, query)| query);
    for value in request_query
        .split('&')
        .filter_map(|pair| pair.split_once('=').map(|(_, value)| value))
        .filter(|value| !value.is_empty())
    {
        if location.contains(value) || query_decoded(location).contains(&query_decoded(value)) {
            problems.push(format!(
                "{id}: Location repeats {value:?} of the request's query"
            ));
        }
    }
    problems
}

/// A query component decoded as `application/x-www-form-urlencoded`: `+` is a space, `%XX` a
/// byte, the bytes read as UTF-8 (lossy).
fn query_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escape = (bytes[index] == b'%')
            .then(|| text.get(index + 1..index + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match (escape, bytes[index]) {
            (Some(byte), _) => {
                out.push(byte);
                index += 3;
            }
            (None, b'+') => {
                out.push(b' ');
                index += 1;
            }
            (None, byte) => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The `tamper` forms of a signed URL (D134, `case-request.schema.json`), on the raw query.
fn tampered(url: &str, mode: &str) -> Vec<String> {
    let (path, query) = url
        .split_once('?')
        .filter(|(_, query)| !query.is_empty())
        .unwrap_or_else(|| panic!("`tamper` needs a URL with a query"));
    let params: Vec<&str> = if query.is_empty() {
        Vec::new()
    } else {
        query.split('&').collect()
    };
    let changed = |param: &str| -> String {
        let (name, value) = param.split_once('=').unwrap_or((param, ""));
        let mut chars = value.chars();
        let first = match chars.next() {
            Some(c @ ('0'..='8' | 'a'..='y' | 'A'..='Y')) => {
                char::from(u8::try_from(c).unwrap_or(b'0') + 1)
            }
            Some('9') => '0',
            Some('z') => 'a',
            Some('Z') => 'A',
            _ => '0',
        };
        format!("{name}={first}{}", chars.as_str())
    };
    let join = |params: &[String]| format!("{path}?{}", params.join("&"));
    let owned: Vec<String> = params.iter().map(|param| (*param).to_owned()).collect();
    match mode {
        "values" => (0..owned.len())
            .map(|at| {
                let mut params = owned.clone();
                params[at] = changed(&owned[at]);
                join(&params)
            })
            .collect(),
        "truncate" => {
            let mut url = url.to_owned();
            url.pop();
            vec![url]
        }
        "append" => vec![format!("{url}&x=1")],
        "repeat" => owned
            .iter()
            .enumerate()
            .flat_map(|(at, param)| {
                let copy = changed(param);
                let mut after = owned.clone();
                after.push(copy.clone());
                let mut before = owned.clone();
                before.insert(at, copy);
                let mut exact = owned.clone();
                exact.push(param.clone());
                [join(&after), join(&before), join(&exact)]
            })
            .collect(),
        other => panic!("unknown tamper mode `{other}`"),
    }
}

/// One `Set-Cookie` line, split as the spec's `scripts/lib.mjs` splits it: the name, the value
/// without surrounding quotes, and the attributes with lower-case names.
struct SetCookie<'l> {
    name: &'l str,
    value: &'l str,
    attributes: Vec<(String, Option<&'l str>)>,
}

impl<'l> SetCookie<'l> {
    fn parse(line: &'l str) -> Self {
        let mut parts = line.split(';');
        let pair = parts.next().unwrap_or_default();
        let (name, raw) = match pair.split_once('=') {
            Some((name, raw)) => (name.trim(), raw.trim()),
            None => ("", ""),
        };
        let value = if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
            &raw[1..raw.len() - 1]
        } else {
            raw
        };
        let attributes = parts
            .map(|attribute| match attribute.split_once('=') {
                Some((key, value)) => (key.trim().to_ascii_lowercase(), Some(value.trim())),
                None => (attribute.trim().to_ascii_lowercase(), None),
            })
            .collect();
        Self {
            name,
            value,
            attributes,
        }
    }

    fn all(&self, key: &str) -> Vec<Option<&'l str>> {
        self.attributes
            .iter()
            .filter(|(found, _)| found == key)
            .map(|(_, value)| *value)
            .collect()
    }

    /// Each `Max-Age` as a number of seconds, `None` when it is not an integer.
    fn max_ages(&self) -> Vec<Option<i64>> {
        self.all("max-age")
            .into_iter()
            .map(|value| {
                let value = value.unwrap_or_default();
                let digits = value.strip_prefix('-').unwrap_or(value);
                (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())).then(
                    || {
                        value.parse::<i64>().unwrap_or(if value.starts_with('-') {
                            i64::MIN
                        } else {
                            i64::MAX
                        })
                    },
                )
            })
            .collect()
    }

    /// Each `Expires` as a time, `None` when it is not an HTTP-date in GMT. Stricter than the
    /// reference's `Date.parse`: a date RFC 2822 cannot read (dashed, a wrong weekday) is
    /// `None`, which can only fail a backend.
    fn expiries(&self) -> Vec<Option<Timestamp>> {
        self.all("expires")
            .into_iter()
            .map(|value| {
                let value = value.unwrap_or_default();
                value
                    .ends_with(" GMT")
                    .then(|| laravel::time::fmt::rfc2822::parse(value).ok())
                    .flatten()
                    .map(|expires| expires.timestamp())
            })
            .collect()
    }

    /// Each `Expires` ending ` GMT` that [`SetCookie::expiries`] cannot read but a browser's
    /// lenient parser (the reference's `Date.parse`) can: dashes for spaces, any weekday or none.
    /// A twin comparison must not pass a cleared cookie as set because of its date's format.
    fn loose_expiries(&self) -> Vec<Timestamp> {
        self.all("expires")
            .into_iter()
            .flatten()
            .filter(|value| {
                value.ends_with(" GMT") && laravel::time::fmt::rfc2822::parse(value).is_err()
            })
            .filter_map(|value| {
                let spaced = value.replace('-', " ");
                let date = spaced
                    .split_once(',')
                    .map_or(spaced.as_str(), |(_, date)| date)
                    .trim();
                laravel::time::civil::DateTime::strptime("%d %b %Y %H:%M:%S GMT", date)
                    .ok()
                    .and_then(|date| laravel::time::tz::Offset::UTC.to_timestamp(date).ok())
            })
            .collect()
    }

    /// An unambiguous clear (D138): an empty value, a `Max-Age` of 0 or less, or a valid
    /// `Expires` at or before `now`.
    fn clears(&self, now: Timestamp) -> bool {
        self.value.is_empty()
            || self
                .max_ages()
                .iter()
                .any(|age| age.is_some_and(|age| age <= 0))
            || self
                .expiries()
                .iter()
                .any(|expires| expires.is_some_and(|expires| expires <= now))
    }

    fn secure_problems(&self, at: &str, problems: &mut Vec<String>) {
        if self.all("secure").is_empty() {
            problems.push(format!("{at}: no Secure"));
        }
        let same_site = self.all("samesite");
        if same_site.is_empty()
            || same_site.iter().any(|value| {
                !value.is_some_and(|value| {
                    value.eq_ignore_ascii_case("lax") || value.eq_ignore_ascii_case("strict")
                })
            })
        {
            problems.push(format!("{at}: SameSite is not Lax or Strict"));
        }
        let path = self.all("path");
        if path.is_empty() || path.iter().any(|value| *value != Some("/")) {
            problems.push(format!("{at}: Path is not /"));
        }
        if !self.all("domain").is_empty() {
            problems.push(format!("{at}: has Domain"));
        }
    }
}

/// The strict `Set-Cookie` rule of `docs/fixtures.md` (D135) over one answer's `Set-Cookie`
/// lines as sent (one cookie each, never joined) at the case time `now`:
/// `setCookiesStrictProblems` of the spec's `scripts/lib.mjs`, vectors `fixtures/cookies/strict`.
/// Every cookie, cleared ones included, has `Secure`, `SameSite=Lax` or `Strict`, `Path=/`, no
/// `Domain` (every occurrence counts, names in any case) and `HttpOnly` unless its name is
/// exactly `XSRF-TOKEN`; at least one is a live session cookie, which the remember-device
/// cookie `device_cookie` never is (D138).
#[must_use]
pub fn set_cookies_strict_problems(
    lines: &[String],
    now: Timestamp,
    device_cookie: Option<&str>,
) -> Vec<String> {
    if lines.is_empty() {
        return vec!["no Set-Cookie".to_owned()];
    }
    let mut problems = Vec::new();
    let mut live = false;
    for (index, line) in lines.iter().enumerate() {
        let cookie = SetCookie::parse(line);
        let name = cookie.name;
        let label = if name.is_empty() { "unnamed" } else { name };
        let at = format!("cookie {index} ({label})");
        if name.is_empty() {
            problems.push(format!("{at}: no name"));
        }
        cookie.secure_problems(&at, &mut problems);
        let http_only = !cookie.all("httponly").is_empty();
        let csrf = name == "XSRF-TOKEN";
        if !http_only && !csrf {
            problems.push(format!("{at}: no HttpOnly"));
        }
        // Conservative: an occurrence that clears, or one that does not parse, clears.
        let cleared = cookie
            .max_ages()
            .iter()
            .any(|age| age.is_none_or(|age| age <= 0))
            || cookie
                .expiries()
                .iter()
                .any(|expires| expires.is_none_or(|expires| expires <= now));
        if http_only && !csrf && Some(name) != device_cookie && !cookie.value.is_empty() && !cleared
        {
            live = true;
        }
    }
    if !live {
        problems.push(
            "no live session cookie (HttpOnly, not XSRF-TOKEN, a value, not cleared)".to_owned(),
        );
    }
    problems
}

/// What a `sameAs` pair compares of each answer's `Set-Cookie` lines (D174): one entry per
/// line, its name, followed by `; cleared` when the line unambiguously clears its cookie (an
/// empty value, a `Max-Age` of 0 or less, an `Expires` at or before `now`), in code-unit order,
/// duplicates kept. `twinCookieNames` of the spec's `scripts/lib.mjs`, vectors
/// `fixtures/cookies/twin-names`.
#[must_use]
pub fn twin_cookie_names(lines: &[String], now: Timestamp) -> Vec<String> {
    let mut names: Vec<String> = lines
        .iter()
        .map(|line| {
            let cookie = SetCookie::parse(line);
            if cookie.clears(now)
                || cookie
                    .loose_expiries()
                    .iter()
                    .any(|expires| *expires <= now)
            {
                format!("{}; cleared", cookie.name)
            } else {
                cookie.name.to_owned()
            }
        })
        .collect();
    // JavaScript sorts strings by UTF-16 code units.
    names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    names
}

/// The remember-device rule of `docs/fixtures.md` (D138) over one answer's `Set-Cookie` lines
/// at the case time `now`: `rememberDeviceProblems` of the spec's `scripts/lib.mjs`, vectors
/// `fixtures/cookies/remember-device`. When `issued`: exactly one line sets `cookie` (others of
/// that name only clear it), persistent for at most `max_days` (`Expires` with 60 s of slack), a
/// value of 22 or more cookie octets, `Secure`, `HttpOnly`, `SameSite=Lax` or `Strict`,
/// `Path=/`, no `Domain`. Otherwise every line of that name is an unambiguous clear.
#[must_use]
pub fn remember_device_problems(
    lines: &[String],
    now: Timestamp,
    cookie: &str,
    max_days: u32,
    issued: bool,
) -> Vec<String> {
    let parsed: Vec<SetCookie<'_>> = lines.iter().map(|line| SetCookie::parse(line)).collect();
    let set: Vec<&SetCookie<'_>> = parsed
        .iter()
        .filter(|c| c.name == cookie && !c.clears(now))
        .collect();
    if !issued {
        return if set.is_empty() {
            Vec::new()
        } else {
            vec![format!("{cookie} is set")]
        };
    }
    let [c] = set.as_slice() else {
        return vec![format!("{} lines set {cookie}, not one", set.len())];
    };
    let mut problems = Vec::new();
    let ages = c.max_ages();
    let expiries = c.expiries();
    if ages.iter().any(Option::is_none) || expiries.iter().any(Option::is_none) {
        problems.push("an unparseable Max-Age or Expires".to_owned());
    }
    let octet =
        |byte: u8| matches!(byte, 0x21 | 0x23..=0x2B | 0x2D..=0x3A | 0x3C..=0x5B | 0x5D..=0x7E);
    if c.value.len() < 22 || !c.value.bytes().all(octet) {
        problems.push("the value is not 22 or more cookie octets".to_owned());
    }
    if ages.is_empty() && expiries.is_empty() {
        problems.push("no Max-Age or Expires (a session cookie)".to_owned());
    }
    let limit = i64::from(max_days) * 86_400;
    if ages.iter().flatten().any(|age| *age > limit) {
        problems.push(format!("Max-Age above {limit}"));
    }
    let latest = now
        .checked_add(laravel::time::SignedDuration::from_secs(limit + 60))
        .unwrap_or(Timestamp::MAX);
    if expiries
        .iter()
        .any(|expires| expires.is_none_or(|expires| expires > latest))
    {
        problems.push(format!("Expires later than {max_days} days"));
    }
    if c.all("httponly").is_empty() {
        problems.push("no HttpOnly".to_owned());
    }
    let mut attributes = Vec::new();
    c.secure_problems("the cookie", &mut attributes);
    problems.extend(
        attributes
            .into_iter()
            .map(|problem| problem.trim_start_matches("the cookie: ").to_owned()),
    );
    problems
}

/// The strict CSP rule of `docs/fixtures.md` (D133): comma-joined policies pass when one
/// does; `cspStrictProblems` of the spec's `scripts/lib.mjs`, vectors `fixtures/csp/strict`.
#[must_use]
pub fn csp_strict_problems(value: &str) -> Vec<String> {
    let policies: Vec<&str> = value
        .split(',')
        .map(str::trim)
        .filter(|policy| !policy.is_empty())
        .collect();
    if policies.is_empty() {
        return vec!["no policy".to_owned()];
    }
    let results: Vec<Vec<String>> = policies
        .iter()
        .map(|policy| csp_policy_problems(policy))
        .collect();
    if results.iter().any(Vec::is_empty) {
        Vec::new()
    } else {
        results.into_iter().next().unwrap_or_default()
    }
}

fn csp_policy_problems(policy: &str) -> Vec<String> {
    let mut directives: Vec<(String, Vec<String>)> = Vec::new();
    // Directive tokens split on ASCII whitespace, as browsers parse them (the JS reference
    // trims Unicode whitespace too; no vector tells them apart).
    for part in policy.split(';') {
        let mut tokens = part
            .split(['\t', '\n', '\x0c', '\r', ' '])
            .filter(|token| !token.is_empty())
            .map(str::to_ascii_lowercase);
        let Some(name) = tokens.next() else {
            continue;
        };
        if !directives.iter().any(|(known, _)| *known == name) {
            directives.push((name, tokens.collect()));
        }
    }
    let get = |name: &str| {
        directives
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, sources)| sources.as_slice())
    };
    let mut problems = Vec::new();
    let only = |problems: &mut Vec<String>, name: &str, allowed: &[&str]| {
        let fits = get(name)
            .is_some_and(|sources| sources.len() == 1 && allowed.contains(&sources[0].as_str()));
        if !fits {
            problems.push(format!("{name} is {}", allowed.join(" or ")));
        }
    };
    let is_scheme = |token: &str| {
        token.strip_suffix(':').is_some_and(|scheme| {
            scheme.starts_with(|c: char| c.is_ascii_lowercase())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "+.-".contains(c))
        })
    };
    let unsafe_script = |token: &String| {
        token.contains('*')
            || is_scheme(token)
            || [
                "'unsafe-inline'",
                "'unsafe-eval'",
                "'unsafe-hashes'",
                "'wasm-unsafe-eval'",
            ]
            .contains(&token.as_str())
    };
    let default = get("default-src");
    let default_none = default.is_some_and(|sources| sources.len() == 1 && sources[0] == "'none'");
    match default {
        None => problems.push("default-src is present".to_owned()),
        Some(sources) if !sources.iter().any(|token| token == "'self'") && !default_none => {
            problems.push("default-src holds 'self' (or is 'none')".to_owned());
        }
        Some(sources) if sources.iter().any(unsafe_script) => {
            problems.push("default-src has no wildcard, scheme source or unsafe keyword".to_owned())
        }
        Some(_) => {}
    }
    for name in ["script-src", "script-src-elem", "script-src-attr"] {
        if get(name).is_some_and(|sources| sources.iter().any(unsafe_script)) {
            problems.push(format!(
                "{name} has no wildcard, scheme source or unsafe keyword"
            ));
        }
    }
    if get("object-src").is_some() {
        only(&mut problems, "object-src", &["'none'"]);
    } else if !default_none {
        problems.push("object-src is 'none'".to_owned());
    }
    only(&mut problems, "base-uri", &["'self'", "'none'"]);
    let form_ok = get("form-action").is_some_and(|sources| {
        sources.iter().any(|token| token == "'self'")
            && !sources
                .iter()
                .any(|token| token.contains('*') || is_scheme(token))
    });
    if !form_ok {
        problems.push("form-action holds 'self' and no wildcard or scheme source".to_owned());
    }
    only(&mut problems, "frame-ancestors", &["'none'", "'self'"]);
    problems
}

/// Whether `step` is the page step of a dashboard or detail case, compared on the page payload.
fn compares_payload(step: &Value, schema: Option<&str>) -> bool {
    match schema {
        Some("dashboard.schema.json" | "detail.schema.json") => is_page_visit(step),
        // D249: the change log's list page, the visit with `X-Inertia: true` (its plain `GET`
        // is the data call).
        Some("table.schema.json") => {
            step["method"].as_str().unwrap_or("GET") == "GET"
                && step["headers"]["X-Inertia"] == "true"
        }
        _ => false,
    }
}

/// `body` as a step is compared and captured on: a page step's `props.schema` (D16).
fn page_payload(step: &Value, schema: Option<&str>, mut body: Value) -> Value {
    if compares_payload(step, schema) && body["component"] == "Xitekit" {
        body["props"]["schema"].take()
    } else {
        body
    }
}

/// Whether `step` is sent as an Inertia visit of a page: a `GET` outside `/_xk/` without its
/// own headers ([`build`]).
fn is_page_visit(step: &Value) -> bool {
    step["method"].as_str().unwrap_or("GET") == "GET"
        && step.get("headers").is_none()
        && step["url"]
            .as_str()
            .is_some_and(|url| !url.starts_with("/_xk/"))
}

/// Whether a `422` must carry no top-level `message`: a live validation step, a `POST` to a
/// path ending in `/validate` (D102).
fn strict_message(step: &Value) -> bool {
    step["method"] == "POST"
        && step["url"].as_str().is_some_and(|url| {
            url.split(['?', '#'])
                .next()
                .is_some_and(|path| path.ends_with("/validate"))
        })
}

/// How an answer's body differs from the expected `body`: the whole body after `ignore`
/// pointers (each must exist), with the runner's leniencies: an
/// `auth.schema.json#/$defs/response` compares only `redirect`; a `validation-error` body's
/// `message` is not compared when the case has none (unless `strict_message`, D102); an
/// `options.schema.json` body's `cursor: null` counts as absent unless the case names a cursor
/// (D101).
fn body_problems(
    schema: Option<&str>,
    body: &Value,
    actual: &Value,
    ignore: &[&str],
    strict_message: bool,
) -> Vec<String> {
    if schema == Some("auth.schema.json#/$defs/response") {
        return if actual.get("redirect") == body.get("redirect") {
            Vec::new()
        } else {
            vec![format!(
                "redirect {}, expected {}",
                actual["redirect"], body["redirect"]
            )]
        };
    }
    let mut problems = Vec::new();
    let mut actual = actual.clone();
    let mut body = body.clone();
    for pointer in ignore {
        if !remove_pointer(&mut actual, pointer) {
            problems.push(format!("{pointer} is missing"));
        }
        remove_pointer(&mut body, pointer);
    }
    // A table, alone or in a lazy table widget's answer, is compared with its defaults
    // written out, as the expected files write them.
    if schema == Some("dashboard.schema.json#/$defs/tableWidgetResponse") {
        for value in [&mut actual, &mut body] {
            if let Some(table) = value.get_mut("table") {
                table_defaults(table);
            }
        }
    }
    if schema == Some("page.schema.json") {
        inertia_page_keys(&mut actual, &body);
        for value in [&mut actual, &mut body] {
            if let Some(table) = value
                .pointer_mut("/props/schema")
                .filter(|schema| schema["kind"] == "table")
            {
                table_defaults(table);
            }
        }
    }
    // Laravel's 422 also carries `message` (the first error), which
    // `validation-error.schema.json` allows; it is not compared when the case has none.
    if schema == Some("validation-error.schema.json")
        && !strict_message
        && body.get("message").is_none()
        && let Some(map) = actual.as_object_mut()
    {
        map.remove("message");
    }
    if schema == Some("options.schema.json")
        && body.get("cursor").is_none()
        && let Some(map) = actual.as_object_mut()
        && map.get("cursor").is_some_and(Value::is_null)
    {
        map.remove("cursor");
    }
    if actual != body {
        problems.push(format!("body {actual}, expected {body}"));
    }
    problems
}

/// Replay the case in `dir` against `backend`, once per actor of the case, and panic with
/// every difference from `expected.<actor>.protocol.json` and every leaked value.
///
/// # Panics
///
/// When an answer differs, a leak value comes back, or the case files are broken.
pub async fn run_auth_case(backend: &impl CaseBackend, dir: impl AsRef<Path>) {
    assert_case_files(&AuthChecks(backend), dir.as_ref());
    let case = AuthCase::load(dir);
    let mut problems = Vec::new();
    for actor in case.case_actors() {
        problems.extend(run_actor(backend, &case, actor).await);
    }
    assert!(
        problems.is_empty(),
        "{}",
        report(&case.id, &case.case, &problems)
    );
}

/// Answer checks a backend provides: schema validation and its own origin.
trait Checks {
    fn validate(&self, schema: &str, body: &Value) -> Result<(), String>;
    fn origin(&self) -> Option<&str>;
}

struct AuthChecks<'a, B>(&'a B);

impl<B: CaseBackend> Checks for AuthChecks<'_, B> {
    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        self.0.validate(schema, body)
    }

    fn origin(&self) -> Option<&str> {
        self.0.origin()
    }
}

struct ResourceChecks<'a, B>(&'a B);

impl<B: ResourceCaseBackend> Checks for ResourceChecks<'_, B> {
    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        self.0.validate(schema, body)
    }

    fn origin(&self) -> Option<&str> {
        self.0.origin()
    }
}

/// The schema of each case file (D139), by file name; `expected.<actor>.protocol.json` is
/// matched apart.
const CASE_FILES: [(&str, &str); 4] = [
    ("case.json", "case.schema.json"),
    ("input.json", "case-input.schema.json"),
    ("actor.json", "case-actors.schema.json"),
    ("request.json", "case-request.schema.json"),
];

/// Every problem of the case files in `dir` before anything runs (D139): each file valid
/// against its schema (closed objects, so an unknown key fails instead of being ignored), an
/// expected file for every actor `case.json` lists and none for another, and the steps of each
/// aligned one to one by `id` with `request.json`.
fn case_files_problems(checks: &impl Checks, dir: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    let mut files: Vec<Option<Value>> = CASE_FILES
        .iter()
        .map(|(name, schema)| valid_file(checks, dir, name, schema, &mut problems))
        .collect();
    let request = files.pop().flatten();
    let case = files.swap_remove(0);
    let actors: Vec<String> = case
        .as_ref()
        .and_then(|case| case["actors"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|actor| actor.as_str().map(str::to_owned))
        .collect();
    let request_ids: Vec<Value> = request
        .as_ref()
        .and_then(|request| request["steps"].as_array())
        .into_iter()
        .flatten()
        .map(|step| step["id"].clone())
        .collect();
    for actor in &actors {
        let name = format!("expected.{actor}.protocol.json");
        if let Some(expected) = valid_file(
            checks,
            dir,
            &name,
            "case-protocol.schema.json",
            &mut problems,
        ) {
            let ids: Vec<Value> = expected["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|step| step["id"].clone())
                .collect();
            if ids != request_ids {
                problems.push(format!(
                    "{name}: the steps {} do not align with request.json {}",
                    Value::from(ids),
                    Value::from(request_ids.clone())
                ));
            }
        }
    }
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let file = entry.file_name().to_string_lossy().into_owned();
        if let Some(actor) = file
            .strip_prefix("expected.")
            .and_then(|rest| rest.strip_suffix(".protocol.json"))
            && !actors.iter().any(|listed| listed == actor)
        {
            problems.push(format!("{file}: `{actor}` is not an actor of case.json"));
        }
    }
    problems
}

/// The case file `name` of `dir`, with its problems against `schema` added to `problems`.
fn valid_file(
    checks: &impl Checks,
    dir: &Path,
    name: &str,
    schema: &str,
    problems: &mut Vec<String>,
) -> Option<Value> {
    let Ok(text) = std::fs::read_to_string(dir.join(name)) else {
        problems.push(format!("{name} is missing"));
        return None;
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        problems.push(format!("{name} is not JSON"));
        return None;
    };
    if let Err(error) = checks.validate(schema, &value) {
        problems.push(format!("{name} is not valid against {schema}: {error}"));
    }
    Some(value)
}

/// Panics with every [`case_files_problems`]: a broken case never runs, and never passes.
fn assert_case_files(checks: &impl Checks, dir: &Path) {
    let mut problems = validator_problems(checks);
    problems.extend(case_files_problems(checks, dir));
    let case = std::fs::read_to_string(dir.join("case.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or(Value::Null);
    assert!(
        problems.is_empty(),
        "{} (since {}; spec {}): the case files are not valid:\n{}",
        dir.display(),
        case["since"].as_str().unwrap_or("?"),
        xitekit_core::SPEC_VERSION,
        problems.join("\n")
    );
}

/// The backend's `validate` must know the case schemas and keep their objects closed: a
/// validator that accepts what it does not know would make the file checks vacuous (D139).
fn validator_problems(checks: &impl Checks) -> Vec<String> {
    let probe = serde_json::json!({"xkUnknownKey": true});
    [
        "case.schema.json",
        "case-input.schema.json",
        "case-actors.schema.json",
        "case-request.schema.json",
        "case-protocol.schema.json",
    ]
    .into_iter()
    .filter(|schema| checks.validate(schema, &probe).is_ok())
    .map(|schema| format!("the backend's validate accepts an unknown key against {schema}"))
    .collect()
}

/// The failure report of a case (D139): the case, the spec minor it is required `since`, the
/// spec version the runner runs, then every problem, each led by its actor and step.
fn report(id: &str, case: &Value, problems: &[String]) -> String {
    format!(
        "{id} (since {}; spec {}):\n{}",
        case["since"].as_str().unwrap_or("?"),
        xitekit_core::SPEC_VERSION,
        problems.join("\n")
    )
}

fn expected_steps(id: &str, dir: &Path, actor: &str, steps: &[Value]) -> Vec<Value> {
    let expected = read(&dir.join(format!("expected.{actor}.protocol.json")))["steps"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let request_ids: Vec<&Value> = steps.iter().map(|step| &step["id"]).collect();
    let expected_ids: Vec<&Value> = expected.iter().map(|step| &step["id"]).collect();
    assert_eq!(
        request_ids, expected_ids,
        "{id}: the request and expected steps differ"
    );
    expected
}

async fn run_actor(backend: &impl CaseBackend, case: &AuthCase, actor: &CaseActor) -> Vec<String> {
    let expected = expected_steps(&case.id, &case.dir, &actor.name_in_case, &case.steps);
    let app = backend.application(case);
    let clock = case.clock();
    app.travel_to(clock);
    if let Err(error) = app.scope(async || backend.provision(actor).await).await {
        return vec![format!("provisioning {}: {error}", actor.name_in_case)];
    }
    // D172: the other actors whose remember-device tokens `deviceOf` steps present.
    for name in case
        .steps
        .iter()
        .filter_map(|step| step["deviceOf"].as_str())
        .collect::<std::collections::BTreeSet<_>>()
    {
        let other = case
            .actors
            .get(name)
            .unwrap_or_else(|| panic!("{}: `deviceOf` names no actor `{name}`", case.id));
        assert!(
            other.name_in_case != actor.name_in_case,
            "{}: `deviceOf` names the running actor",
            case.id
        );
        if let Err(error) = app.scope(async || backend.provision(other).await).await {
            return vec![format!("provisioning {name}: {error}")];
        }
    }
    let change_account = |change: &AccountChange| {
        let change = change.clone();
        let app = &app;
        Box::pin(async move {
            app.scope(async || backend.change_account(actor, &change).await)
                .await
        }) as Pin<Box<dyn Future<Output = laravel::Result<()>> + '_>>
    };
    let mut jar = Jar::default();
    if !case.starts_as_guest() {
        for response in backend.sign_in(&app, actor).await {
            jar.take(&response);
        }
        app.travel_to(clock);
    }
    let effects = read(
        &case
            .dir
            .join(format!("expected.{}.protocol.json", actor.name_in_case)),
    );
    // D158: the mail fake, read after every step of a case that lists `effects.mail`.
    let sent =
        || Box::pin(backend.sent_mail(&app)) as Pin<Box<dyn Future<Output = Vec<SentMail>> + '_>>;
    let mail = effects.pointer("/effects/mail").map(|mail| {
        let expected = mail
            .as_array()
            .unwrap_or_else(|| panic!("{}: effects.mail is not a list", case.id));
        for entry in expected {
            assert!(
                entry["capture"].as_str().is_some_and(is_var_name),
                "{}: an effects.mail entry without a capture name",
                case.id
            );
            assert!(
                case.steps.iter().any(|step| step["id"] == entry["step"]),
                "{}: effects.mail names no step {}",
                case.id,
                entry["step"]
            );
        }
        MailRecord {
            expected,
            origin: backend
                .origin()
                .unwrap_or_else(|| panic!("{}: a mail case needs the backend's origin", case.id)),
            whole: [
                case.flow
                    .register
                    .as_ref()
                    .map(|flow| flow.endpoint.as_str()),
                case.flow.forgot.as_ref().map(|flow| flow.endpoint.as_str()),
            ]
            .into_iter()
            .flatten()
            .collect(),
            sent: &sent,
        }
    });
    let codes_sent = || {
        Box::pin(async { backend.sent_codes(&app).await.len() })
            as Pin<Box<dyn Future<Output = usize> + '_>>
    };
    let replay = Replay {
        checks: &AuthChecks(backend),
        dir: &case.dir,
        case_id: &case.id,
        case: &case.case,
        steps: &case.steps,
        expected: &expected,
        clock,
        restart: Restart::KeepPersistent,
        table_page: None,
        signed_media: false,
        remember_device: case.flow.remember_device.as_ref(),
        device_of: Some(DeviceOf {
            flow: &case.flow,
            actors: &case.actors,
        }),
        change_account: Some(&change_account),
        sign_in_as: None,
        change_access: None,
        mail,
        idle_session: false,
        sign_out: None,
        codes_sent: case.flow.is_phone().then_some(&codes_sent as _),
    };
    let mut problems = replay.run(&app, actor, jar).await;
    // D111: a phone case without `effects.sms` expects no code at all.
    let sms = sms_effects(&case.id, &effects)
        .cloned()
        .or_else(|| case.flow.is_phone().then(Vec::new));
    if let Some(sms) = &sms {
        let sent: Vec<Value> = backend
            .sent_codes(&app)
            .await
            .into_iter()
            .map(|(number, purpose)| {
                serde_json::json!({"number": number, "purpose": purpose.as_str().replace('_', "-")})
            })
            .collect();
        if &sent != sms {
            problems.push(format!(
                "{}: effects.sms: the sender recorded {}, expected {}",
                actor.name_in_case,
                Value::from(sent),
                Value::from(sms.clone())
            ));
        }
    }
    if effects.pointer("/effects/audit").is_some() {
        problems.push(format!(
            "{}: effects.audit: the auth runner records no audit entries",
            actor.name_in_case
        ));
    }
    let submitted_numbers: Vec<&str> = if case.flow.is_phone() {
        case.steps
            .iter()
            .filter_map(|step| step.pointer("/body/values/phone/number")?.as_str())
            .collect()
    } else {
        Vec::new()
    };
    match db_effects(&case.id, &effects) {
        // Accounts the case does not list (another user, a pending sign-up kept in the same
        // table) are the backend's own: only the listed rows are compared.
        Some(tables) => problems.extend(
            tables_problems(&case.id, tables, async |table: &str, columns: &[String]| {
                let listed: Vec<&Value> = tables[table]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|row| &row["id"])
                    .collect();
                backend
                    .table_rows(&app, table, columns)
                    .await
                    .into_iter()
                    // D111: a pending phone sign-up is session state only, so a row with a
                    // number the case submitted is compared too (and fails as unlisted).
                    .filter(|row| {
                        listed.iter().any(|id| same_value(&row["id"], id))
                            || row["phone"]
                                .as_str()
                                .is_some_and(|phone| submitted_numbers.contains(&phone))
                    })
                    .collect()
            })
            .await,
        ),
        // D158: a mail case pins the sign-up through its mail and the sign-ins after it.
        None if case.flow.register.is_some() && effects.pointer("/effects/mail").is_none() => {
            problems.push(format!(
                "{}: a sign-up case lists the actor's row in effects.db (D107)",
                actor.name_in_case
            ))
        }
        None => {}
    }
    problems
}

/// `effects.db` of an expected file. `effects` holds `db`, `audit` (resource cases), `sms`
/// (phone cases) and `mail` (D158), the effects the case DSL defines (D139).
fn db_effects<'a>(
    case_id: &str,
    expected: &'a Value,
) -> Option<&'a serde_json::Map<String, Value>> {
    let effects = expected.get("effects")?;
    assert!(
        effects
            .as_object()
            .is_some_and(|effects| !effects.is_empty()
                && effects
                    .keys()
                    .all(|key| ["db", "audit", "sms", "mail"].contains(&key.as_str()))),
        "{case_id}: effects holds a key the case DSL does not define"
    );
    effects.get("db").map(|db| {
        db.as_object()
            .unwrap_or_else(|| panic!("{case_id}: effects.db is not an object"))
    })
}

/// `effects.sms` of an expected file (D111): the codes the sender fake recorded.
fn sms_effects<'a>(case_id: &str, expected: &'a Value) -> Option<&'a Vec<Value>> {
    expected.pointer("/effects/sms").map(|sms| {
        sms.as_array()
            .unwrap_or_else(|| panic!("{case_id}: effects.sms is not a list"))
    })
}

/// The rows `effects.db.<table>` lists, and every column they name.
fn listed_rows<'a>(
    case_id: &str,
    table: &str,
    listed: &'a Value,
) -> (Vec<&'a serde_json::Map<String, Value>>, Vec<String>) {
    let want: Vec<&serde_json::Map<String, Value>> = listed
        .as_array()
        .unwrap_or_else(|| panic!("{case_id}: effects.db.{table} is not a list"))
        .iter()
        .map(|row| {
            row.as_object()
                .filter(|row| row.contains_key("id"))
                .unwrap_or_else(|| panic!("{case_id}: effects.db.{table}: a row without id"))
        })
        .collect();
    let mut columns: Vec<String> = Vec::new();
    for row in &want {
        for column in row.keys() {
            if !columns.contains(column) {
                columns.push(column.clone());
            }
        }
    }
    (want, columns)
}

/// How the backend's tables differ from `tables` (rows matched by `id`).
async fn tables_problems(
    case_id: &str,
    tables: &serde_json::Map<String, Value>,
    rows: impl AsyncFn(&str, &[String]) -> Vec<Value>,
) -> Vec<String> {
    let mut problems = Vec::new();
    for (table, listed) in tables {
        let (want, columns) = listed_rows(case_id, table, listed);
        let got = rows(table, &columns).await;
        problems.extend(rows_problems(table, &want, &got, &[]));
    }
    problems
}

/// D126 item 4: signs the same actor in again after a `restart` outside `auth` cases.
type SignInAgain<'a> = &'a dyn Fn() -> Pin<Box<dyn Future<Output = Vec<TestResponse>> + 'a>>;

/// D151: signs another actor of `actor.json` in, in a login session of its own, for `as` steps.
type SignInAs<'a> = &'a dyn Fn(&str) -> Pin<Box<dyn Future<Output = Vec<TestResponse>> + 'a>>;

/// D153: changes the running actor's access to that of another actor of `actor.json`.
type ChangeAccess<'a> = &'a dyn Fn(&str) -> Pin<Box<dyn Future<Output = ()> + 'a>>;

/// D172: changes the running actor's account, and answers why it could not.
type ChangeAccount<'a> =
    &'a dyn Fn(&AccountChange) -> Pin<Box<dyn Future<Output = laravel::Result<()>> + 'a>>;

/// D172: what a `deviceOf` step needs: the sign-in flow and the other actors.
#[derive(Clone, Copy)]
struct DeviceOf<'a> {
    flow: &'a AuthFlow,
    actors: &'a BTreeMap<String, CaseActor>,
}

/// D158: the mail an auth case expects and the backend's mail fake.
struct MailRecord<'a> {
    /// `effects.mail`.
    expected: &'a [Value],
    /// The application's own origin, every link's.
    origin: &'a str,
    /// The sign-up and reset-request endpoints, whose answers are compared whole.
    whole: Vec<&'a str>,
    /// Every mail recorded so far.
    sent: &'a dyn Fn() -> Pin<Box<dyn Future<Output = Vec<SentMail>> + 'a>>,
}

/// D158: the `localHref` (path and query) of a mailed `link`, or why it is not a page link
/// on the application's own `origin`.
fn mail_link_local(link: &str, origin: &str) -> Result<String, String> {
    let local = link
        .strip_prefix(origin)
        .filter(|rest| rest.starts_with('/'))
        .map(|rest| rest.split('#').next().unwrap_or_default())
        .ok_or_else(|| format!("the link {link} is not on the application's origin {origin}"))?;
    xitekit_core::check_local_href(local)
        .map_err(|_| format!("the link {link} is no page link on {origin}"))?;
    Ok(local.to_owned())
}

/// D158: what identifies a mailed link in an answer: the link itself and each path segment
/// and decoded query value of 16 characters or more (its token), but the address it was sent
/// to, which pages of that account show.
fn link_parts(local: &str, to: &str) -> Vec<String> {
    let (path, query) = local.split_once('?').unwrap_or((local, ""));
    let values = query
        .split('&')
        .map(|pair| percent_decoded(pair.split_once('=').map_or("", |(_, value)| value)));
    let mut parts = vec![local.to_owned()];
    for part in path.split('/').map(percent_decoded).chain(values) {
        if part.chars().count() >= 16 && !part.eq_ignore_ascii_case(to) && !parts.contains(&part) {
            parts.push(part);
        }
    }
    parts
}

/// D158: whether `text` carries `value` as it is or as JSON or HTML write a `&`.
fn carries(text: &str, value: &str) -> bool {
    text.contains(value)
        || (value.contains('&')
            && (text.contains(&value.replace('&', "&amp;"))
                || text.contains(&value.replace('&', "\\u0026"))))
}

/// D151 item 1: the step keys an `as` step never carries.
const NOT_WITH_AS: [&str; 8] = [
    "restart",
    "at",
    "jarFrom",
    "tamper",
    "queryFrom",
    "anonymous",
    "factor",
    "sameAs",
];

/// D126 placeholders of one actor: the case's fallbacks (`vars`) and the values the actor's
/// earlier answers issued (`capture`).
struct Placeholders {
    case_id: String,
    vars: BTreeMap<String, String>,
    captured: BTreeMap<String, Value>,
    /// D151 item 2: names an `as` step captures, whose `vars` fallback is never sent.
    from_others: std::collections::BTreeSet<String>,
    /// D155: for each name captured from `/setup/otpauthUri`, the `/setup/secret` of the same
    /// answer.
    setup_secrets: BTreeMap<String, Option<String>>,
}

/// How a captured or fallback value reads as text: a string as it is, a number in decimal.
fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

impl Placeholders {
    fn new(case_id: &str, request: &Value) -> Self {
        let vars = request["vars"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, value)| {
                let value = value
                    .as_str()
                    .unwrap_or_else(|| panic!("{case_id}: vars.{name} is not a string"));
                (name.clone(), value.to_owned())
            })
            .collect();
        Self {
            case_id: case_id.to_owned(),
            vars,
            captured: BTreeMap::new(),
            from_others: std::collections::BTreeSet::new(),
            setup_secrets: BTreeMap::new(),
        }
    }

    /// D155: `step` with each whole `TOTP` body value replaced by the code of the setup its
    /// `factor.uri` names, at the step `floor(unix_seconds / 30) + offset`; or why it cannot
    /// be sent. Any other step is returned as it is.
    fn totp(&self, mut step: Value, unix_seconds: i64) -> Result<Value, String> {
        let id = step["id"].as_str().unwrap_or_default().to_owned();
        let factor = &step["factor"];
        let Some(name) = factor["uri"]
            .as_str()
            .filter(|_| factor["type"] == "totp")
            .map(str::to_owned)
        else {
            return Ok(step);
        };
        let name = name.as_str();
        let offset = factor["offset"].as_i64().unwrap_or(0);
        if !(-1..=1).contains(&offset) {
            return Err(format!(
                "{id}: factor.offset {offset} is not -1 to 1 with `uri`"
            ));
        }
        let (Some(uri), Some(answer_secret)) =
            (self.captured.get(name), self.setup_secrets.get(name))
        else {
            return Err(format!(
                "{id}: factor.uri {name} was never captured from /setup/otpauthUri"
            ));
        };
        let code = setup_totp_code(
            &value_text(uri),
            answer_secret.as_deref(),
            unix_seconds,
            offset,
        )
        .map_err(|problem| format!("{id}: factor.uri {name}: {problem}"))?;
        let mut replaced = 0;
        if let Some(body) = step.get_mut("body") {
            replace_totp_marker(body, &code, &mut replaced);
        }
        if replaced == 0 {
            return Err(format!(
                "{id}: factor.uri {name} but no `TOTP` value in the body"
            ));
        }
        Ok(step)
    }

    /// The placeholder names `step` uses: in its text and as its `queryFrom`.
    fn names(step: &Value) -> Vec<String> {
        let text = step.to_string();
        let mut names: Vec<String> = text
            .split("{{")
            .skip(1)
            .filter_map(|rest| rest.split_once("}}"))
            .map(|(name, _)| name.to_owned())
            .filter(|name| is_var_name(name))
            .collect();
        names.extend(step["queryFrom"].as_str().map(str::to_owned));
        names
    }

    /// The value of `name`: the captured one, else the fallback.
    fn value(&self, name: &str) -> Value {
        if let Some(value) = self.captured.get(name) {
            return value.clone();
        }
        let fallback = self.vars.get(name).unwrap_or_else(|| {
            panic!(
                "{}: placeholder {{{{{name}}}}} is not in vars",
                self.case_id
            )
        });
        Value::String(fallback.clone())
    }

    /// The name of a string that is exactly one placeholder.
    fn whole(text: &str) -> Option<&str> {
        let name = text.strip_prefix("{{")?.strip_suffix("}}")?;
        is_var_name(name).then_some(name)
    }

    /// `template` with every placeholder replaced by `insert(value)`, in one pass: inserted
    /// text is never scanned again.
    fn fill(&self, template: &str, insert: impl Fn(&Value) -> String) -> String {
        let mut out = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(start) = rest.find("{{") {
            out.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            let end = after
                .find("}}")
                .unwrap_or_else(|| panic!("{}: a `{{{{` without `}}}}`", self.case_id));
            let name = &after[..end];
            assert!(
                is_var_name(name),
                "{}: malformed placeholder `{{{{{name}}}}}`",
                self.case_id
            );
            out.push_str(&insert(&self.value(name)));
            rest = &after[end + 2..];
        }
        out.push_str(rest);
        out
    }

    fn body(&self, value: &Value) -> Value {
        match value {
            Value::String(text) => match Self::whole(text) {
                Some(name) => self.value(name),
                None => Value::String(self.fill(text, value_text)),
            },
            Value::Array(items) => Value::Array(items.iter().map(|item| self.body(item)).collect()),
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(key, item)| (key.clone(), self.body(item)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }

    /// The step with its placeholders filled (D126 item 1), or why it cannot be sent.
    fn step(&self, step: &Value) -> Result<Value, String> {
        let id = step["id"].as_str().unwrap_or_default();
        // D151 item 2: the refusal of a fallback looks exactly like the refusal under test.
        if let Some(name) = Self::names(step)
            .into_iter()
            .find(|name| self.from_others.contains(name) && !self.captured.contains_key(name))
        {
            return Err(format!(
                "{id}: {{{{{name}}}}} has no value from its `as` step (not run, failed or captured nothing); its fallback is never sent"
            ));
        }
        let mut step = step.clone();
        let url = step["url"].as_str().unwrap_or_default().to_owned();
        let changes = ["tamper", "queryFrom", "anonymous"]
            .iter()
            .filter(|key| step.get(**key).is_some())
            .count();
        // D164: `anonymous` also goes on a media endpoint step, whose url is a plain path.
        let altered = step.get("tamper").is_some() || step.get("queryFrom").is_some();
        assert!(
            changes <= 1 && (!altered || Self::whole(&url).is_some()),
            "{}: {id}: one of tamper, queryFrom and anonymous; tamper and queryFrom on a url that is one placeholder",
            self.case_id
        );
        let url = match Self::whole(&url) {
            Some(name) => {
                let value = value_text(&self.value(name));
                let local = xitekit_core::check_local_href(&value).is_ok();
                // The prefix test reads the path as a server decodes it (`/%5Fxk/` is `/_xk/`).
                let path = value.split(['?', '#']).next().unwrap_or_default();
                let decoded = percent_decoded(path);
                if !local || decoded.starts_with("/_xk/") || decoded == "/_xk" {
                    return Err(format!(
                        "{id}: {{{{{name}}}}} is no page link outside /_xk/: {value}"
                    ));
                }
                // The fragment never reaches the server.
                value.split('#').next().unwrap_or_default().to_owned()
            }
            None => self.fill(&url, |value| {
                xitekit_core::encode_uri_component(&value_text(value))
            }),
        };
        // D134: this URL's path with the grant of another captured URL.
        let url = match step["queryFrom"].as_str() {
            Some(other) => {
                let other = value_text(&self.value(other));
                let path = url.split('?').next().unwrap_or_default();
                match other.split_once('?') {
                    Some((_, query)) => format!("{path}?{query}"),
                    None => path.to_owned(),
                }
            }
            None => url,
        };
        step["url"] = Value::String(url);
        if let Some(headers) = step.get_mut("headers").and_then(Value::as_object_mut) {
            for (name, value) in headers.iter_mut() {
                let filled = self.fill(value.as_str().unwrap_or_default(), value_text);
                if !filled.bytes().all(|byte| (0x20..=0x7e).contains(&byte)) {
                    return Err(format!("{id}: header {name} is not visible ASCII"));
                }
                *value = Value::String(filled);
            }
        }
        if let Some(body) = step.get("body") {
            step["body"] = self.body(body);
        }
        if let Some(fields) = step
            .pointer_mut("/multipart/fields")
            .and_then(Value::as_object_mut)
        {
            for (name, value) in fields.iter_mut() {
                let text = value.as_str().unwrap_or_else(|| {
                    panic!(
                        "{}: {id}: multipart field {name} is not a string",
                        self.case_id
                    )
                });
                *value = Value::String(self.fill(text, value_text));
            }
        }
        Ok(step)
    }

    /// Keep what `expected.capture` names from `response` (D126): a body pointer to a string or
    /// a safe integer, or exactly one `header:<Name>`. The captured values, or why not.
    fn capture(
        &mut self,
        id: &str,
        step: &Value,
        expected: &Value,
        response: &TestResponse,
    ) -> Result<Vec<Value>, String> {
        let Some(capture) = expected.get("capture").and_then(Value::as_object) else {
            return Ok(Vec::new());
        };
        // A page step's pointers name the payload it is compared on.
        let body = serde_json::from_str::<Value>(&response.text())
            .ok()
            .map(|body| page_payload(step, expected["schema"].as_str(), body));
        let mut kept = Vec::new();
        for (name, from) in capture {
            assert!(
                self.vars.contains_key(name),
                "{}: captured {name} is not in vars",
                self.case_id
            );
            let from = from.as_str().unwrap_or_default();
            let headers: Vec<Option<&str>> = from
                .strip_prefix("header:")
                .map(|header| {
                    response
                        .headers()
                        .get_all(header)
                        .iter()
                        .map(|value| value.to_str().ok())
                        .collect()
                })
                .unwrap_or_default();
            let Some(value) = captured_value(from, body.as_ref(), &headers) else {
                return Err(format!("{id}: nothing to capture as {name} at {from}"));
            };
            self.captured.insert(name.clone(), value.clone());
            if from == "/setup/otpauthUri" {
                let secret = body
                    .as_ref()
                    .and_then(|body| body.pointer("/setup/secret"))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                self.setup_secrets.insert(name.clone(), secret);
            } else {
                self.setup_secrets.remove(name);
            }
            kept.push(value);
        }
        Ok(kept)
    }
}

/// D160: the values of `captured` (in `capture` order) taken from `/secret/value`.
fn captured_secrets(expected: &Value, captured: &[Value]) -> Vec<Value> {
    let Some(capture) = expected.get("capture").and_then(Value::as_object) else {
        return Vec::new();
    };
    capture
        .values()
        .zip(captured)
        .filter(|(from, _)| from.as_str() == Some("/secret/value"))
        .map(|(_, value)| value.clone())
        .collect()
}

/// The shortest created secret the runner accepts: a key shorter than this is guessable, and
/// a value this short would match unrelated text in a leak scan.
pub const MIN_CREATED_SECRET: usize = 16;

/// D160 item 3 for one created secret, read from its create answer: a string of at least
/// [`MIN_CREATED_SECRET`] characters, absent from the answer's headers (it goes in the body
/// only), with a `/model/key`, and alike none of `earlier` or `submitted` nor the key
/// ([`secret_capture_problems`]).
fn created_secret_problems(
    secret: &Value,
    response: &TestResponse,
    earlier: &[String],
    submitted: &[String],
) -> Vec<String> {
    let Some(text) = secret.as_str() else {
        return vec!["is not a string".to_owned()];
    };
    let mut problems = Vec::new();
    if text.chars().count() < MIN_CREATED_SECRET {
        problems.push(format!("is shorter than {MIN_CREATED_SECRET} characters"));
    }
    for (name, value) in response.headers() {
        if value.to_str().is_ok_and(|value| value.contains(text)) {
            problems.push(format!("is in the header `{name}` of its own answer"));
        }
    }
    let created_key = serde_json::from_str::<Value>(&response.text())
        .ok()
        .and_then(|body| body.pointer("/model/key").map(value_text));
    if created_key.is_none() {
        problems.push("comes without /model/key".to_owned());
    }
    problems.extend(secret_capture_problems(
        text,
        created_key.as_deref(),
        earlier,
        submitted,
    ));
    problems
}

/// The submitted values of a step: the strings and numbers of its `body` and
/// `multipart.fields`, trimmed and non-blank, at any depth.
fn step_strings(step: &Value) -> Vec<String> {
    let mut strings = body_strings(&step["body"]);
    if let Some(fields) = step.pointer("/multipart/fields") {
        strings.extend(body_strings(fields));
    }
    strings
}

/// The non-blank strings and the numbers of a step `body`, trimmed, at any depth.
fn body_strings(body: &Value) -> Vec<String> {
    match body {
        Value::String(text) if !text.trim().is_empty() => vec![text.trim().to_owned()],
        Value::Number(number) => vec![number.to_string()],
        Value::Array(items) => items.iter().flat_map(body_strings).collect(),
        Value::Object(map) => map.values().flat_map(body_strings).collect(),
        _ => Vec::new(),
    }
}

/// D163 item 3: the values of the `'nonce-…'` sources of an answer's CSP lines (enforced and
/// report-only).
fn csp_nonces(response: &TestResponse) -> std::collections::BTreeSet<String> {
    nonces_in(
        [
            "content-security-policy",
            "content-security-policy-report-only",
        ]
        .into_iter()
        .flat_map(|name| response.headers().get_all(name).iter())
        .filter_map(|line| line.to_str().ok()),
    )
}

/// The distinct `'nonce-…'` values of CSP lines (the prefix in any ASCII case).
fn nonces_in<'a>(lines: impl Iterator<Item = &'a str>) -> std::collections::BTreeSet<String> {
    lines
        .flat_map(|line| line.split([';', ' ', ',']))
        .filter_map(|source| {
            let inner = source.trim().strip_prefix('\'')?.strip_suffix('\'')?;
            (inner.len() > 6 && inner[..6].eq_ignore_ascii_case("nonce-"))
                .then(|| inner[6..].to_owned())
        })
        .collect()
}

/// D160 item 3: whether a created `secret` is alike an earlier secret of the case (equal, or
/// one inside the other), holds a submitted value (equal or inside, also with its whitespace
/// removed) or holds the key it was created under. Comparisons ignore ASCII case. A value is
/// looked for inside another only from four characters, the floor of a leak value (D126): a
/// short key such as `3` is in most random secrets; equality counts at any length.
pub fn secret_capture_problems(
    secret: &str,
    created_key: Option<&str>,
    earlier: &[String],
    submitted: &[String],
) -> Vec<String> {
    let secret = secret.to_ascii_lowercase();
    let holds = |outer: &str, inner: &str| {
        outer == inner || (inner.chars().count() >= 4 && outer.contains(inner))
    };
    let mut problems = Vec::new();
    if let Some(other) = earlier
        .iter()
        .map(|other| other.to_ascii_lowercase())
        .find(|other| holds(&secret, other) || holds(other, &secret))
    {
        problems.push(if other == secret {
            "equals an earlier created secret".to_owned()
        } else {
            "and an earlier created secret hold one another".to_owned()
        });
    }
    let held = submitted.iter().any(|value| {
        let value = value.to_ascii_lowercase();
        let joined: String = value.split_whitespace().collect();
        holds(&secret, &value) || holds(&secret, &joined)
    });
    if held {
        problems.push("holds a submitted value".to_owned());
    }
    if let Some(key) = created_key
        && holds(&secret, &key.to_ascii_lowercase())
    {
        problems.push("holds the created key".to_owned());
    }
    problems
}

/// Every string of `value` that is exactly `TOTP` becomes `code`; `count` counts them.
fn replace_totp_marker(value: &mut Value, code: &str, count: &mut usize) {
    match value {
        Value::String(text) if text == "TOTP" => {
            *text = code.to_owned();
            *count += 1;
        }
        Value::Array(items) => items
            .iter_mut()
            .for_each(|item| replace_totp_marker(item, code, count)),
        Value::Object(map) => map
            .values_mut()
            .for_each(|item| replace_totp_marker(item, code, count)),
        _ => {}
    }
}

/// D155: the RFC 6238 code of the `otpauth://totp/` URI of a setup at the step
/// `floor(unix_seconds / 30) + offset`, with the URI's `algorithm` and `digits`; or why the
/// URI fails: its `secret` is missing, not base32 or not `answer_secret` (`/setup/secret` of
/// the same answer), or it names a `period` other than 30, an unknown `algorithm` or `digits`
/// other than 6 and 8. Parameters are read once each, percent-decoded.
fn setup_totp_code(
    uri: &str,
    answer_secret: Option<&str>,
    unix_seconds: i64,
    offset: i64,
) -> Result<String, String> {
    use crate::two_factor::{TOTP_PERIOD, Totp, TotpAlgorithm, TotpSecret};
    let Some(rest) = uri.strip_prefix("otpauth://totp/") else {
        return Err("is not an otpauth://totp/ URI".to_owned());
    };
    let rest = rest.split('#').next().unwrap_or_default();
    let query = rest.split_once('?').map_or("", |(_, query)| query);
    let mut params: BTreeMap<String, String> = BTreeMap::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        // Keys are matched in lower case, so `Period=60` is never left out as unknown.
        let key = percent_decoded(key).to_ascii_lowercase();
        if params.insert(key.clone(), percent_decoded(value)).is_some() {
            return Err(format!("names `{key}` twice"));
        }
    }
    let Some(secret) = params.get("secret") else {
        return Err("names no secret".to_owned());
    };
    if answer_secret != Some(secret.as_str()) {
        return Err("its secret is not /setup/secret of its answer".to_owned());
    }
    let Some(secret) = TotpSecret::from_base32_any(secret) else {
        return Err("its secret is not base32".to_owned());
    };
    if let Some(period) = params.get("period")
        && period != &TOTP_PERIOD.to_string()
    {
        return Err(format!("period {period} is not {TOTP_PERIOD}"));
    }
    let mut totp = Totp::new().algorithm(match params.get("algorithm").map(String::as_str) {
        None | Some("SHA1") => TotpAlgorithm::Sha1,
        Some("SHA256") => TotpAlgorithm::Sha256,
        Some("SHA512") => TotpAlgorithm::Sha512,
        Some(other) => return Err(format!("algorithm {other} is unknown")),
    });
    match params.get("digits").map(String::as_str) {
        None | Some("6") => {}
        Some("8") => totp = totp.eight_digits(),
        Some(other) => return Err(format!("digits {other} is neither 6 nor 8")),
    }
    let step = unix_seconds.div_euclid(TOTP_PERIOD) + offset;
    let step = u64::try_from(step).map_err(|_| "the step is before 1970".to_owned())?;
    Ok(totp.code(&secret, step))
}

/// `text` with every `%XX` escape decoded (bytes read as Latin-1: enough for a prefix test).
fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < bytes.len() {
        let escape = (bytes[index] == b'%')
            .then(|| text.get(index + 1..index + 3))
            .flatten()
            .filter(|hex| hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match escape {
            Some(byte) => {
                out.push(char::from(byte));
                index += 3;
            }
            None => {
                out.push(char::from(bytes[index]));
                index += 1;
            }
        }
    }
    out
}

/// What `from` (a body pointer, or `header:<Name>` with that header's values) captures: a
/// non-empty string or a safe integer from the body, the one value of exactly one header.
fn captured_value(from: &str, body: Option<&Value>, headers: &[Option<&str>]) -> Option<Value> {
    let value = if from.starts_with("header:") {
        match headers {
            [Some(value)] => Value::String((*value).to_owned()),
            _ => return None,
        }
    } else {
        body?.pointer(from)?.clone()
    };
    let fits = match &value {
        Value::String(text) => !text.is_empty(),
        Value::Number(number) => number
            .as_i64()
            .is_some_and(|int| int.unsigned_abs() <= 9_007_199_254_740_991),
        _ => false,
    };
    fits.then_some(value)
}

fn is_var_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_alphanumeric())
}

/// One actor's run of a case's steps against a started application.
struct Replay<'a> {
    checks: &'a dyn Checks,
    dir: &'a Path,
    case_id: &'a str,
    case: &'a Value,
    steps: &'a [Value],
    expected: &'a [Value],
    clock: Timestamp,
    /// What `restart` does (D126).
    restart: Restart<'a>,
    /// The `table.url` of a table case: its `GET` steps are plain-JSON calls, and its Inertia
    /// page carries the schema of `expected.<actor>.schema.json`.
    table_page: Option<&'a str>,
    /// D134: a case with `media.signed`, whose placeholder URL steps are signed media requests.
    signed_media: bool,
    /// D138: the remember-device cookie of an auth case.
    remember_device: Option<&'a FlowRememberDevice>,
    /// D172: the flow and the actors of an auth case, for `deviceOf` steps.
    device_of: Option<DeviceOf<'a>>,
    /// D172: changes the running actor's account for `account` steps (auth cases only).
    change_account: Option<ChangeAccount<'a>>,
    /// D151: signs another actor in for `as` steps (resource cases only).
    sign_in_as: Option<SignInAs<'a>>,
    /// D153: gives the running actor another profile's access (resource cases only).
    change_access: Option<ChangeAccess<'a>>,
    /// D158: the recorded mail of an auth case that lists `effects.mail`.
    mail: Option<MailRecord<'a>>,
    /// D161: a case with `idleSession`, whose jar keeps cookies that a line clears.
    idle_session: bool,
    /// D162: the `signOut.endpoint` of a case outside `auth`, whose `jarFrom` steps send the
    /// signed-out session's cookies.
    sign_out: Option<&'a str>,
    /// D227: how many codes the sender fake of a phone auth case recorded, read around each
    /// csrf step: a refused submit sends nothing.
    codes_sent: Option<&'a dyn Fn() -> Pin<Box<dyn Future<Output = usize> + 'a>>>,
}

impl Replay<'_> {
    /// `expected.<actor>.schema.json` against the `props.schema` of the table page as the
    /// actor's Inertia visit gets it (`docs/fixtures.md`: the schema this actor receives).
    async fn schema_problems(
        &self,
        app: &Application,
        actor: &CaseActor,
        jar: &Jar,
        page: &str,
        needles: &[&str],
    ) -> Vec<String> {
        let path = self
            .dir
            .join(format!("expected.{}.schema.json", actor.name_in_case));
        if !path.exists() {
            return Vec::new();
        }
        let expected = read(&path);
        let visit = build(
            app,
            &serde_json::json!({"id": "page", "method": "GET", "url": page,
                "headers": {"X-Inertia": "true"}}),
            jar,
            None,
        )
        .await;
        if visit.status().as_u16() != 200 {
            return vec![format!("page {page}: status {}", visit.status().as_u16())];
        }
        // The page carries the rows too: the case's leaks hold for it as for every step.
        let mut problems: Vec<String> = leak_problems(&visit, needles, needles)
            .into_iter()
            .map(|message| format!("page {page}: leak: {message}"))
            .collect();
        let Ok(body) = serde_json::from_str::<Value>(&visit.text()) else {
            return vec![format!("page {page}: not JSON")];
        };
        let mut actual = body["props"]["schema"].clone();
        let mut expected = expected;
        table_defaults(&mut actual);
        table_defaults(&mut expected);
        if actual != expected {
            problems.push(format!("page {page}: schema {actual}, expected {expected}"));
        }
        problems
    }
}

/// D245: the export file of an `export` step read as its format says (`None` for another
/// format): CSV with the delimiter of the case table's `export.delimiter`.
fn export_file(
    dir: &Path,
    expected: &Value,
    response: &TestResponse,
) -> Option<Result<super::export_file::ReadFile, String>> {
    match expected["export"]["format"].as_str()? {
        "csv" => {
            let input = read(&dir.join("input.json"));
            let delimiter = input["table"]["export"]["delimiter"]
                .as_str()
                .and_then(|text| text.chars().next())
                .unwrap_or(',');
            Some(super::export_file::read_csv(response.bytes(), delimiter))
        }
        "xlsx" => Some(super::export_file::read_xlsx(response.bytes())),
        _ => None,
    }
}

/// D245: the leak scan of an `export` step also reads the decoded file: the CSV text, every
/// XML part of the XLSX package and every cell string.
fn export_leak_problems(
    dir: &Path,
    expected: &Value,
    response: &TestResponse,
    needles: &[&str],
    digit_needles: &[&str],
) -> Vec<String> {
    if expected.get("export").is_none() || response.status() != 200 {
        return Vec::new();
    }
    let Some(Ok(file)) = export_file(dir, expected, response) else {
        return Vec::new();
    };
    let mut problems: Vec<String> = needles
        .iter()
        .filter(|needle| {
            !needle.is_empty() && file.texts.iter().any(|text| text.contains(**needle))
        })
        .map(|needle| format!("the export file leaks `{needle}`"))
        .collect();
    if let Some(needle) = digit_leak(&file.texts, digit_needles) {
        problems.push(format!("the export file leaks the digits of `{needle}`"));
    }
    problems
}

/// What the case's `leaks` scan finds in `response` (`docs/fixtures.md`): every needle as a
/// substring of the body (without `meta.ignored`) or a header, and a needle of 7 or more digits
/// in `digit_needles` also by any 7 consecutive of its digits inside the digits of one string of a JSON body, which
/// catches formatted forms of a number (`+1 202 555 0143`) and never a mask's 4-digit tail.
fn leak_problems(response: &TestResponse, needles: &[&str], digit_needles: &[&str]) -> Vec<String> {
    let mut problems = Vec::new();
    let body = scanned_body(response);
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        crate::testing::assert_no_leak_in(response, body.clone(), needles);
    }));
    if let Err(panic) = caught {
        problems.push(
            panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned()))
                .unwrap_or_default(),
        );
    }
    let declared_json = response.header("x-inertia").is_some()
        || response
            .header("content-type")
            .is_some_and(|value| value.to_ascii_lowercase().contains("json"));
    let raw = response.text();
    match body_texts(&raw) {
        None if declared_json && !digit_needles.is_empty() => problems.push(format!(
            "the body is not valid JSON, so its digits cannot be scanned (status {})",
            response.status()
        )),
        texts => {
            if let Some(needle) = digit_leak(&texts.unwrap_or_default(), digit_needles) {
                problems.push(format!(
                    "the body leaks the digits of `{needle}` (status {})",
                    response.status()
                ));
            }
        }
    }
    problems
}

/// The strings and integers the digit scan reads, without `meta.ignored`: the whole body when
/// it is one JSON value, else every object or array embedded in it, as sent and with HTML
/// entities decoded (an Inertia `data-page`, a value followed by stray bytes). The body is read
/// lossily, so an invalid byte inside a string keeps it JSON; `None` when nothing is JSON.
fn body_texts(body: &str) -> Option<Vec<String>> {
    if let Some(texts) = crate::testing::whole_json_texts(body, true) {
        return Some(texts);
    }
    let unescaped = super::html_unescape(body);
    let mut found: Option<Vec<String>> = None;
    for text in [body, unescaped.as_str()] {
        if let Some(texts) = crate::testing::json_texts(text, true) {
            found.get_or_insert_with(Vec::new).extend(texts);
        }
    }
    found
}

/// ASCII digits of `text` (NFKC folds other decimal digits only for a few scripts; the cases'
/// values are ASCII).
fn digits_of(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

/// The first needle with 7 or more digits whose 7-digit run occurs in the digits of one of
/// `texts` (strings, keys and integers of the body).
fn digit_leak<'n>(texts: &[String], needles: &[&'n str]) -> Option<&'n str> {
    let received: Vec<String> = texts.iter().map(|text| digits_of(text)).collect();
    needles.iter().copied().find(|needle| {
        let digits = digits_of(needle);
        digits.len() >= 7
            && (0..=digits.len() - 7).any(|start| {
                let run = &digits[start..start + 7];
                received.iter().any(|text| text.contains(run))
            })
    })
}

/// The body the `leaks` scan reads: a JSON body without the `ignored` list of any `meta`
/// object (table data, a page's `props.data`, a widget's data), which echoes the client's own
/// input (`docs/fixtures.md`).
fn scanned_body(response: &TestResponse) -> String {
    let text = response.text();
    match serde_json::from_str::<Value>(&text) {
        Ok(mut body) => {
            if strip_ignored(&mut body) {
                body.to_string()
            } else {
                text
            }
        }
        Err(_) => text,
    }
}

/// Drop `ignored` from every `meta` object in `value`; whether any was dropped.
fn strip_ignored(value: &mut Value) -> bool {
    let mut stripped = false;
    match value {
        Value::Object(map) => {
            if let Some(Value::Object(meta)) = map.get_mut("meta") {
                stripped |= meta.remove("ignored").is_some();
            }
            for item in map.values_mut() {
                stripped |= strip_ignored(item);
            }
        }
        Value::Array(items) => {
            for item in items {
                stripped |= strip_ignored(item);
            }
        }
        _ => {}
    }
    stripped
}

/// Inertia's own page-object keys that the spec's page bodies do not fix (history
/// encryption, shared, merged, deferred or once props): dropped from `actual` when `expected`
/// does not name them.
fn inertia_page_keys(actual: &mut Value, expected: &Value) {
    const KEYS: [&str; 10] = [
        "clearHistory",
        "deepMergeProps",
        "deferredProps",
        "encryptHistory",
        "matchPropsOn",
        "mergeProps",
        "onceProps",
        "prependProps",
        "scrollProps",
        "sharedProps",
    ];
    if let Some(page) = actual.as_object_mut() {
        for key in KEYS {
            if expected.get(key).is_none() {
                page.remove(key);
            }
        }
    }
}

/// `schema` with the table defaults written out, as the expected files write them: no
/// `actions`, `buttons` lists or `filters` is an empty list, no `selectable` is `false`, and a
/// column without `sortable`, `filterable` or `searchable` is not.
fn table_defaults(schema: &mut Value) {
    let Some(table) = schema.as_object_mut() else {
        return;
    };
    for list in ["actions", "filters"] {
        table
            .entry(list)
            .or_insert_with(|| Value::Array(Vec::new()));
    }
    table.entry("selectable").or_insert(Value::Bool(false));
    if let Some(buttons) = table
        .entry("buttons")
        .or_insert_with(|| Value::Object(serde_json::Map::new()))
        .as_object_mut()
    {
        for list in ["global", "row"] {
            buttons
                .entry(list)
                .or_insert_with(|| Value::Array(Vec::new()));
        }
    }
    for column in table
        .get_mut("columns")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
    {
        for flag in ["sortable", "filterable", "searchable"] {
            column.entry(flag).or_insert(Value::Bool(false));
        }
    }
}

/// What a `restart` step does to the actor's cookies (D126).
enum Restart<'a> {
    /// `auth` cases: the browser restarts and keeps its persistent cookies (D76).
    KeepPersistent,
    /// Guest resource cases: every cookie goes.
    DropAll,
    /// Signed-in resource cases: every cookie goes and the actor signs in again.
    SignInAgain(SignInAgain<'a>),
}

/// A refused inbox read: status, `Content-Type` and body.
type RefusedRead = (u16, Option<String>, String);

/// A step's answer as an enumeration pair compares it (D106).
#[derive(Debug)]
struct Answer {
    status: u16,
    location: Option<String>,
    body: Result<Value, String>,
    /// [`twin_cookie_names`] of the answer's `Set-Cookie` lines (D174).
    cookies: Vec<String>,
    /// The account the step names: the email or phone number of its submit, else of the last
    /// submit that named one (a code submit, a visit).
    identifier: Option<String>,
}

impl Answer {
    fn of(response: &TestResponse, identifier: Option<String>, cookies: Vec<String>) -> Self {
        let text = response.text();
        Self {
            status: response.status().as_u16(),
            location: response.header("location").map(str::to_owned),
            body: serde_json::from_str(&text).map_err(|_| text),
            cookies,
            identifier,
        }
    }

    /// The answer with every string exactly `from` replaced by `to`.
    fn renamed(&self, from: &str, to: &str) -> Self {
        Self {
            status: self.status,
            location: self
                .location
                .as_deref()
                .map(|location| replace_text(location, from, to)),
            body: self
                .body
                .as_ref()
                .map(|body| rename(body, from, to))
                .map_err(|text| replace_text(text, from, to)),
            cookies: self.cookies.clone(),
            identifier: self.identifier.clone(),
        }
    }

    /// What a twin visit compares (D106 item 3): `component`, `url`, `props.errors`,
    /// `props.schema`, `props.xk.head` (D174) and `props.xk.notify` without toast ids.
    fn visit(&self) -> Value {
        let Ok(body) = &self.body else {
            return Value::Null;
        };
        let mut notify = body
            .pointer("/props/xk/notify")
            .cloned()
            .unwrap_or(Value::Null);
        if let Some(toasts) = notify.as_array_mut() {
            for toast in toasts {
                if let Some(toast) = toast.as_object_mut() {
                    toast.remove("id");
                }
            }
        }
        serde_json::json!({
            "component": body.get("component"),
            "url": body.get("url"),
            "errors": body.pointer("/props/errors"),
            "schema": body.pointer("/props/schema"),
            "head": body.pointer("/props/xk/head"),
            "notify": notify,
        })
    }
}

/// D196: a challenge page visit's `props.xk.head` without `title` equals the login page
/// visit's it names (`headAs`): every other key equal. A head missing on either side fails,
/// so two missing heads never pass.
fn head_as_problems(
    id: &str,
    login: &str,
    answer: &Answer,
    theirs: Option<&Answer>,
) -> Vec<String> {
    let Some(theirs) = theirs else {
        return vec![format!("{id}: headAs {login} was not answered")];
    };
    let head = |answer: &Answer| {
        let mut head = answer
            .body
            .as_ref()
            .ok()
            .and_then(|body| body.pointer("/props/xk/head"))
            .cloned()
            .unwrap_or(Value::Null);
        if let Some(fields) = head.as_object_mut() {
            fields.remove("title");
        }
        head
    };
    let (mine, login_head) = (head(answer), head(theirs));
    if !mine.is_object() || !login_head.is_object() {
        return vec![format!(
            "{id}: no props.xk.head to compare with {login}'s (D196)"
        )];
    }
    if mine == login_head {
        Vec::new()
    } else {
        vec![format!(
            "{id}: head unlike {login}'s without its title (D196): {mine} against {login_head}"
        )]
    }
}

fn replace_text(text: &str, from: &str, to: &str) -> String {
    if text == from {
        to.to_owned()
    } else {
        text.to_owned()
    }
}

fn rename(value: &Value, from: &str, to: &str) -> Value {
    match value {
        Value::String(text) => Value::String(replace_text(text, from, to)),
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| rename(item, from, to)).collect())
        }
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), rename(item, from, to)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// An unknown-account twin against its known twin (D106 item 3), the unknown email replaced by
/// the known one: submits by status, `Location` and the whole body; visits by status and
/// [`Answer::visit`]; both by their `Set-Cookie` names (D174).
fn twin_problems(
    id: &str,
    twin: &str,
    submit: bool,
    known: &Answer,
    answer: &Answer,
) -> Vec<String> {
    let (Some(known_name), Some(unknown_name)) = (&known.identifier, &answer.identifier) else {
        panic!("{id}: a pair that names no account");
    };
    let renamed = answer.renamed(unknown_name, known_name);
    let mut problems: Vec<String> = cookie_difference(id, twin, &renamed.cookies, &known.cookies)
        .into_iter()
        .map(|problem| format!("{problem}: the account shows"))
        .collect();
    let same = if submit {
        (renamed.status, &renamed.location, &renamed.body)
            == (known.status, &known.location, &known.body)
    } else {
        renamed.status == known.status && renamed.visit() == known.visit()
    };
    if same {
    } else if submit {
        problems.push(format!(
            "{id}: answers {renamed:?}, unlike its known twin {twin} ({known:?}): the account shows"
        ));
    } else {
        problems.push(format!(
            "{id}: the visit shows {}, unlike its known twin {twin} ({}): the account shows",
            renamed.visit(),
            known.visit()
        ));
    }
    problems
}

/// D174: a twin whose [`twin_cookie_names`] differ from its twin's.
fn cookie_difference(id: &str, twin: &str, mine: &[String], theirs: &[String]) -> Option<String> {
    (mine != theirs)
        .then(|| format!("{id}: sets cookies {mine:?}, unlike its twin {twin} ({theirs:?})"))
}

/// The expected answer of the JSON pair that sends what the Inertia pair before a visit sends
/// (same endpoint and known values, no `X-Inertia`, itself the known side of a pair): it names
/// the preset's message for the visits.
fn preset_answer<'a>(
    case_id: &str,
    id: &str,
    steps: &[Value],
    expected: &'a [Value],
    submit: Option<&Value>,
) -> &'a Value {
    let known = submit
        .and_then(|submit| submit.get("sameAs"))
        .and_then(|twin| steps.iter().find(|step| &step["id"] == twin))
        .unwrap_or_else(|| panic!("{case_id}: {id}: a twin visit without its twin submit"));
    steps
        .iter()
        .filter(|step| {
            step["url"] == known["url"]
                && step["body"] == known["body"]
                && step.get("sameAs").is_none()
                && step.pointer("/headers/X-Inertia") != Some(&Value::from("true"))
                && steps.iter().any(|twin| twin["sameAs"] == step["id"])
        })
        .find_map(|step| {
            expected
                .iter()
                .find(|answer| answer["id"] == step["id"])
                .and_then(|answer| answer.get("body"))
        })
        .unwrap_or_else(|| {
            panic!(
                "{case_id}: {id}: no JSON pair sends what {} sends, so none names the preset's message",
                known["id"]
            )
        })
}

/// A pair visit carries exactly the preset's message (D106 item 3), as `json_answer` (the JSON
/// pair's expected body) names it: `props.errors` `{email}`, or one `success` toast.
fn pair_message_problems(id: &str, visit: &Answer, json_answer: &Value) -> Vec<String> {
    let Ok(body) = &visit.body else {
        return vec![format!("{id}: the visit is not JSON")];
    };
    if let Some(listed) = json_answer.get("errors").and_then(Value::as_object) {
        let errors = body.pointer("/props/errors");
        assert!(!listed.is_empty(), "{id}: the JSON pair names no error");
        let want: serde_json::Map<String, Value> = listed
            .iter()
            .map(|(key, messages)| {
                let message = messages
                    .as_array()
                    .filter(|messages| messages.len() == 1 && messages[0].is_string())
                    .unwrap_or_else(|| panic!("{id}: the JSON pair's `{key}` is not one message"));
                (key.clone(), message[0].clone())
            })
            .collect();
        let want = Value::Object(want);
        return if errors == Some(&want) {
            Vec::new()
        } else {
            vec![format!(
                "{id}: props.errors {errors:?}, expected exactly {want}"
            )]
        };
    }
    let message = json_answer
        .get("message")
        .unwrap_or_else(|| panic!("{id}: the JSON pair names no message"));
    let notify = visit.visit()["notify"].clone();
    let want = serde_json::json!([{ "type": "success", "message": message }]);
    if notify == want {
        Vec::new()
    } else {
        vec![format!(
            "{id}: props.xk.notify {notify}, expected exactly {want}"
        )]
    }
}

/// The pair rules of D106 item 3 a runner relies on: a twin repeats an earlier step that is no
/// twin, with the same method, URL and headers and a body that differs only in the account it
/// names (`values.email`, or `values.phone.number`, D111); a submit that names no account (a
/// code) repeats its twin's body after the twin of its twin's request; a twin visit opens the
/// same page right after its twin submit; pair steps
/// carry no `at`, `restart` or `factor`.
/// `login` is the login endpoint of a case with `auth.rememberDevice`, where a pair may also
/// be a device pair (D172): one wrong-password login sent before any token was issued and
/// again with one, the same body twice.
fn check_pairs(case_id: &str, steps: &[Value], login: Option<&String>) {
    let index = |id: &Value| steps.iter().position(|step| &step["id"] == id);
    for (at, step) in steps.iter().enumerate() {
        let id = step["id"].as_str().unwrap_or_default();
        // D172: the other actor's token goes only on a plain login submit of the running
        // actor's own session.
        if step.get("deviceOf").is_some() {
            assert!(
                step["method"] == "POST" && login.is_some_and(|login| step["url"] == **login),
                "{case_id}: {id}: `deviceOf` goes on a login submit"
            );
            for key in ["sameAs", "account", "jarFrom", "anonymous", "as", "tamper"] {
                assert!(
                    step.get(key).is_none(),
                    "{case_id}: {id}: a `deviceOf` step with `{key}`"
                );
            }
        }
        let Some(twin_id) = step.get("sameAs") else {
            continue;
        };
        let twin_at = index(twin_id)
            .filter(|&twin_at| twin_at < at)
            .unwrap_or_else(|| panic!("{case_id}: {id}: sameAs names no earlier step"));
        let twin = &steps[twin_at];
        assert!(
            twin.get("sameAs").is_none(),
            "{case_id}: {id}: sameAs names a twin"
        );
        for pair in [step, twin] {
            for key in ["at", "restart", "factor"] {
                assert!(
                    pair.get(key).is_none(),
                    "{case_id}: {}: a pair step with `{key}`",
                    pair["id"].as_str().unwrap_or_default()
                );
            }
        }
        for key in ["method", "url", "headers"] {
            assert_eq!(
                step.get(key),
                twin.get(key),
                "{case_id}: {id}: the twin's {key} differs"
            );
        }
        assert_eq!(
            step.get("body").is_some(),
            twin.get("body").is_some(),
            "{case_id}: {id}: a submit and a visit are no pair"
        );
        let named = step
            .get("body")
            .zip(twin.get("body"))
            .and_then(|(body, twin_body)| Some((body, twin_body, identifier(body)?)));
        let device_pair = login.is_some_and(|login| step["url"] == **login)
            && step.get("body").is_some()
            && step.get("body") == twin.get("body");
        if device_pair {
            for pair in [step, twin] {
                for key in ["deviceOf", "account", "jarFrom"] {
                    assert!(
                        pair.get(key).is_none(),
                        "{case_id}: {}: a device pair step with `{key}`",
                        pair["id"].as_str().unwrap_or_default()
                    );
                }
            }
        } else if let Some((body, twin_body, (pointer, unknown))) = named {
            let known = twin_body.pointer(pointer).and_then(Value::as_str);
            assert!(
                known.is_some_and(|known| known != unknown),
                "{case_id}: {id}: the twin does not name another account at {pointer}"
            );
            let mut swapped = body.clone();
            if let Some(slot) = swapped.pointer_mut(pointer) {
                *slot = Value::from(known);
            }
            assert_eq!(
                &swapped, twin_body,
                "{case_id}: {id}: the twin changes more than the account"
            );
        } else if step.get("body").is_some() {
            // A submit that names no account (a code, D111): the same body, after the twin of
            // the request its twin follows (D111 item 2).
            assert_eq!(
                step.get("body"),
                twin.get("body"),
                "{case_id}: {id}: a twin that names no account sends its twin's body"
            );
            let request = |before: usize| {
                steps[..before]
                    .iter()
                    .rev()
                    .find(|step| step.get("body").and_then(identifier).is_some())
            };
            assert!(
                request(at)
                    .zip(request(twin_at))
                    .is_some_and(|(request, twin_request)| request["sameAs"] == twin_request["id"]),
                "{case_id}: {id}: a code twin follows the twin of its twin's request"
            );
        } else {
            let submit = at.checked_sub(1).map(|before| &steps[before]);
            let twin_submit = twin_at.checked_sub(1).map(|before| &steps[before]);
            assert!(
                submit
                    .zip(twin_submit)
                    .is_some_and(|(submit, twin_submit)| {
                        submit.get("body").is_some() && submit["sameAs"] == twin_submit["id"]
                    }),
                "{case_id}: {id}: a twin visit follows its twin submit"
            );
        }
    }
}

/// D157: what keeps a refusal from being bare: a body, a `Content-Type`, or a `Cache-Control`
/// other than exactly `no-store`.
fn bare_refusal_problems(response: &TestResponse) -> Vec<String> {
    let mut problems = Vec::new();
    let body = response.text();
    if !body.is_empty() {
        problems.push(format!(
            "body {:?}",
            body.chars().take(120).collect::<String>()
        ));
    }
    if let Some(kind) = response.header("content-type") {
        problems.push(format!("Content-Type {kind}"));
    }
    let cache: Vec<&str> = response
        .headers()
        .get_all("cache-control")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect();
    if cache != ["no-store"] {
        problems.push(format!(
            "Cache-Control {cache:?}, expected exactly no-store"
        ));
    }
    problems
}

/// D156 item 2: in a resource case `sameAs` goes in `notifications` cases, on a read of
/// one id (`POST /_xk/notifications/{id}/read`) whose twin is an earlier read of another id
/// that is no twin itself, and (D175) in `detail` cases, on a `GET` of an unknown activity
/// block whose twin is an earlier `GET` of another block of the same record with the same
/// query; pair steps carry no `at`, `restart` or `as`, and the twin step no `becomes` (the
/// named step may change the access first).
fn check_read_twins(case_id: &str, case: &Value, steps: &[Value]) {
    let read_of = |step: &Value| {
        (step["method"] == "POST")
            .then(|| step["url"].as_str())
            .flatten()
            .and_then(|url| url.strip_prefix("/_xk/notifications/"))
            .and_then(|rest| rest.strip_suffix("/read"))
            .filter(|id| !id.is_empty() && !id.contains('/'))
            .map(str::to_owned)
    };
    for (at, step) in steps.iter().enumerate() {
        let Some(twin_id) = step.get("sameAs") else {
            continue;
        };
        let id = step["id"].as_str().unwrap_or_default();
        assert!(
            case["subject"] == "notifications" || case["subject"] == "detail",
            "{case_id}: {id}: sameAs goes in auth, notifications and detail cases"
        );
        let twin = steps[..at]
            .iter()
            .find(|earlier| &earlier["id"] == twin_id)
            .unwrap_or_else(|| panic!("{case_id}: {id}: sameAs names no earlier step"));
        assert!(
            twin.get("sameAs").is_none(),
            "{case_id}: {id}: sameAs names a twin"
        );
        assert!(
            steps[..at]
                .iter()
                .all(|earlier| earlier.get("sameAs") != Some(twin_id)),
            "{case_id}: {id}: {twin_id} already has a twin"
        );
        if case["subject"] == "detail" {
            check_block_twin(case_id, id, step, twin);
            continue;
        }
        let (read, twin_read) = (read_of(step), read_of(twin));
        assert!(
            read.is_some() && twin_read.is_some() && read != twin_read,
            "{case_id}: {id}: sameAs pairs reads of two ids"
        );
        for pair in [step, twin] {
            for key in ["at", "restart", "as", "becomes"] {
                assert!(
                    pair.get(key).is_none(),
                    "{case_id}: {}: a pair step with `{key}`",
                    pair["id"].as_str().unwrap_or_default()
                );
            }
        }
    }
}

/// D175: an unknown activity block call and its twin, a call of another block of the same
/// record: both `GET` with the same query and headers, the path differing only in its last
/// segment; neither with `at`, `restart` or `as`, the unknown call without `becomes`.
fn check_block_twin(case_id: &str, id: &str, step: &Value, twin: &Value) {
    let split = |step: &Value| {
        let url = step["url"].as_str().unwrap_or_default();
        let (path, query) = url
            .split_once(['?', '#'])
            .map_or((url, ""), |(path, _)| (path, &url[path.len()..]));
        let (parent, block) = path.rsplit_once('/').unwrap_or_default();
        (parent.to_owned(), block.to_owned(), query.to_owned())
    };
    let (parent, block, query) = split(step);
    let (twin_parent, twin_block, twin_query) = split(twin);
    let activity = |parent: &str| {
        parent
            .strip_prefix("/_xk/detail/")
            .is_some_and(|rest| rest.ends_with("/activity") && rest.matches('/').count() == 2)
    };
    assert!(
        step["method"] == "GET"
            && twin["method"] == "GET"
            && activity(&parent)
            && parent == twin_parent
            && !block.is_empty()
            && !twin_block.is_empty()
            && block != twin_block
            && query == twin_query
            && step["headers"] == twin["headers"]
            && step.pointer("/headers/X-Xitekit") == Some(&Value::from("1")),
        "{case_id}: {id}: sameAs in a detail case pairs calls of two blocks of one record with one query"
    );
    for (pair, keys) in [
        (step, &["at", "restart", "as", "becomes"][..]),
        (twin, &["at", "restart", "as"][..]),
    ] {
        for key in keys {
            assert!(
                pair.get(*key).is_none(),
                "{case_id}: {}: a pair step with `{key}`",
                pair["id"].as_str().unwrap_or_default()
            );
        }
    }
}

/// An answer as a read twin compares it: status, headers, body bytes.
type Wire = (u16, Vec<(String, Vec<u8>)>, Vec<u8>);

/// D156 item 2, D159: what a read twin compares: the status, every header but `Date` and
/// `Set-Cookie` (names lower-case, lines in order), and the body bytes. [`wire_difference`]
/// compares two of them.
fn wire(response: &TestResponse) -> Wire {
    let headers = response
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_ascii_lowercase(),
                value.as_bytes().to_vec(),
            )
        })
        .filter(|(name, _)| !matches!(name.as_str(), "date" | "set-cookie"))
        .collect();
    (
        response.status().as_u16(),
        headers,
        response.text().into_bytes(),
    )
}

/// A header value without optional whitespace (SP, HTAB) at either end.
fn trimmed(value: &[u8]) -> &[u8] {
    let start = value
        .iter()
        .position(|byte| !matches!(byte, b' ' | b'\t'))
        .unwrap_or(value.len());
    let end = value
        .iter()
        .rposition(|byte| !matches!(byte, b' ' | b'\t'))
        .map_or(start, |end| end + 1);
    &value[start..end]
}

/// D159 item 2: whether the `X-Request-Id` (or `X-Trace-Id`) lines of two twins pass: none in
/// either, or one each, 1 to 128 characters of `[A-Za-z0-9._:-]`, different values of the
/// same length and skeleton (every alphanumeric read as `x`). Known limit (D159 security
/// note): alphanumerics inside the shape are free, so `own-abcd` and `unk-wxyz` pass; only
/// [`repeated_request_ids`] catches a constant value per class across a case.
fn request_ids_pass(this: &[&[u8]], twin: &[&[u8]]) -> bool {
    match (this, twin) {
        ([], []) => true,
        ([this], [twin]) => {
            let valid = |id: &[u8]| {
                (1..=128).contains(&id.len())
                    && id
                        .iter()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"._:-".contains(byte))
            };
            let skeleton = |id: &[u8]| {
                id.iter()
                    .map(|byte| {
                        if byte.is_ascii_alphanumeric() {
                            b'x'
                        } else {
                            *byte
                        }
                    })
                    .collect::<Vec<u8>>()
            };
            valid(this) && valid(twin) && this != twin && skeleton(this) == skeleton(twin)
        }
        _ => false,
    }
}

/// D159 item 3: the prefix (`'nonce-` as written) and the `=` padding count of a whole
/// `'nonce-…'` source expression, or `None` for anything else.
fn nonce_source(source: &[u8]) -> Option<(&[u8], usize)> {
    let inner = source.strip_prefix(b"'")?.strip_suffix(b"'")?;
    if inner.len() < 6 || !inner[..6].eq_ignore_ascii_case(b"nonce-") {
        return None;
    }
    let value = &inner[6..];
    let padding = value.iter().rev().take_while(|byte| **byte == b'=').count();
    let base = &value[..value.len() - padding];
    (padding <= 2
        && (16..=256).contains(&base.len())
        && base
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || b"+/_-".contains(byte)))
    .then(|| (&source[..7], padding))
}

/// Whether `byte` separates CSP tokens: ASCII whitespace as the CSP grammar reads it, `;`
/// between directives and `,` between policies.
fn csp_separator(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\x0c' | b'\r' | b';' | b',')
}

/// A CSP line cut into tokens and the separator runs between them, so a twin's line compares
/// position by position.
fn csp_tokens(line: &[u8]) -> Vec<&[u8]> {
    let mut tokens = Vec::new();
    let mut start = 0;
    while start < line.len() {
        let kind = csp_separator(line[start]);
        let end = line[start..]
            .iter()
            .position(|byte| csp_separator(*byte) != kind)
            .map_or(line.len(), |offset| start + offset);
        tokens.push(&line[start..end]);
        start = end;
    }
    tokens
}

/// Whether a directive takes a source list in which a nonce may stand (the fetch directives:
/// `default-src`, `script-src`, `script-src-elem` and the like).
fn takes_sources(name: &[u8]) -> bool {
    let name = name.to_ascii_lowercase();
    name.ends_with(b"-src") || name.ends_with(b"-src-elem") || name.ends_with(b"-src-attr")
}

/// D159 item 3: two CSP lines are alike when they differ only in whole nonce sources of a
/// source-list directive, at the same position, with the same prefix, padding and length. An
/// equal nonce in both passes too (the spec compares the shape, not freshness, of nonces).
fn csp_lines_alike(this: &[u8], twin: &[u8]) -> bool {
    let (this, twin) = (csp_tokens(this), csp_tokens(twin));
    if this.len() != twin.len() {
        return false;
    }
    let mut directive: Option<&[u8]> = None;
    this.iter().zip(&twin).all(|(mine, theirs)| {
        if csp_separator(mine[0]) {
            if mine.iter().any(|byte| matches!(byte, b';' | b',')) {
                directive = None;
            }
            return mine == theirs;
        }
        let Some(name) = directive else {
            directive = Some(mine);
            return mine == theirs;
        };
        mine == theirs
            || (takes_sources(name)
                && mine.len() == theirs.len()
                && nonce_source(mine).is_some()
                && nonce_source(mine) == nonce_source(theirs))
    })
}

/// D159 item 2: a request id is fresh per answer, so a value that two compared answers of a
/// case share fails, wherever they stand in their groups (alikeness of twins is not
/// transitive: a constant id per class would pass every comparison with the first answer).
fn repeated_request_ids<'w>(answers: impl IntoIterator<Item = (&'w str, &'w Wire)>) -> Vec<String> {
    let mut seen: BTreeMap<(String, Vec<u8>), &str> = BTreeMap::new();
    let mut problems = Vec::new();
    for (step, wire) in answers {
        for (name, value) in &wire.1 {
            let name = name.to_ascii_lowercase();
            if matches!(name.as_str(), "x-request-id" | "x-trace-id") {
                let key = (name.clone(), trimmed(value).to_vec());
                match seen.get(&key) {
                    Some(first) if *first != step => problems.push(format!(
                        "{step}: {name} repeats the value of {first}: a request id is fresh"
                    )),
                    Some(_) => {}
                    None => {
                        seen.insert(key, step);
                    }
                }
            }
        }
    }
    problems
}

/// What differs between two [`wire`] answers (D156 item 2, D159), or `None` when they are
/// alike: the status, the header names whose lines differ (names case-insensitive, lines per
/// name in order, the order across names not compared; request ids and CSP nonces as D159
/// items 2 and 3 allow), or the body.
fn wire_difference(this: &Wire, twin: &Wire) -> Option<String> {
    if this.0 != twin.0 {
        return Some(format!("status {}, its twin {}", this.0, twin.0));
    }
    let lines = |headers: &'_ [(String, Vec<u8>)], name: &str| -> Vec<Vec<u8>> {
        headers
            .iter()
            .filter(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| trimmed(value).to_vec())
            .collect()
    };
    let names: std::collections::BTreeSet<String> = this
        .1
        .iter()
        .chain(&twin.1)
        .map(|(name, _)| name.to_ascii_lowercase())
        .collect();
    let differing: Vec<String> = names
        .into_iter()
        .filter(|name| {
            let (mine, theirs) = (lines(&this.1, name), lines(&twin.1, name));
            let (mine, theirs): (Vec<&[u8]>, Vec<&[u8]>) = (
                mine.iter().map(Vec::as_slice).collect(),
                theirs.iter().map(Vec::as_slice).collect(),
            );
            let alike = match name.as_str() {
                "x-request-id" | "x-trace-id" => request_ids_pass(&mine, &theirs),
                "content-security-policy" | "content-security-policy-report-only" => {
                    mine.len() == theirs.len()
                        && mine
                            .iter()
                            .zip(&theirs)
                            .all(|(mine, theirs)| csp_lines_alike(mine, theirs))
                }
                _ => mine == theirs,
            };
            !alike
        })
        .collect();
    if !differing.is_empty() {
        return Some(format!("header {}", differing.join(", ")));
    }
    (this.2 != twin.2).then(|| "the body".to_owned())
}

/// D172: the `redirect` of a `200` auth answer.
fn redirect_of(response: &TestResponse) -> Option<String> {
    if response.status() != 200 {
        return None;
    }
    let body: Value = serde_json::from_str(&response.text()).ok()?;
    body["redirect"].as_str().map(str::to_owned)
}

/// The account a submit body names, and where: `values.email`, or the number of
/// `values.phone` (D111).
fn identifier(body: &Value) -> Option<(&'static str, &str)> {
    ["/values/email", "/values/phone/number"]
        .into_iter()
        .find_map(|pointer| Some((pointer, body.pointer(pointer)?.as_str()?)))
}

impl Replay<'_> {
    /// D172: earns `name`'s remember-device cookie in a jar of its own, at the step's case
    /// time: its password, then the challenge with its TOTP code and `remember_device`.
    async fn earn_device(
        &self,
        app: &Application,
        id: &str,
        name: &str,
        unix_seconds: i64,
    ) -> Result<JarCookie, String> {
        use crate::two_factor::{TOTP_PERIOD, Totp, TotpSecret};
        let DeviceOf { flow, actors } = self
            .device_of
            .unwrap_or_else(|| panic!("{}: {id}: `deviceOf` goes in auth cases", self.case_id));
        let device = self.remember_device.unwrap_or_else(|| {
            panic!(
                "{}: {id}: `deviceOf` needs auth.rememberDevice",
                self.case_id
            )
        });
        let challenge = flow
            .challenge
            .as_ref()
            .unwrap_or_else(|| panic!("{}: {id}: `deviceOf` needs the challenge", self.case_id));
        let other = actors.get(name).unwrap_or_else(|| {
            panic!("{}: {id}: `deviceOf` names no actor `{name}`", self.case_id)
        });
        let secret = other
            .two_factor
            .as_ref()
            .and_then(|two_factor| TotpSecret::from_base32_any(&two_factor.secret))
            .unwrap_or_else(|| panic!("{}: {id}: {name} has no base32 secret", self.case_id));
        let step = u64::try_from(unix_seconds.div_euclid(TOTP_PERIOD)).expect("a step after 1970");
        let code = Totp::new().code(&secret, step);
        let mut jar = Jar::default();
        let login = serde_json::json!({
            "method": "POST",
            "url": flow.login.endpoint,
            "body": {"values": {"email": other.email, "password": other.password, "remember": false}},
        });
        let response = build(app, &login, &jar, None).await;
        if redirect_of(&response).as_deref() != Some(challenge.url.as_str()) {
            return Err(format!(
                "{id}: deviceOf {name}: its password answered {} {}, not the challenge",
                response.status(),
                response.text()
            ));
        }
        jar.take(&response);
        let submit = serde_json::json!({
            "method": "POST",
            "url": challenge.endpoint,
            "body": {"values": {"code": code, "recovery_code": "", "remember_device": true}},
        });
        let response = build(app, &submit, &jar, None).await;
        if redirect_of(&response).as_deref() != Some(flow.home.as_str()) {
            return Err(format!(
                "{id}: deviceOf {name}: its code answered {}, not the sign-in",
                response.status()
            ));
        }
        let now = Timestamp::from_second(unix_seconds).expect("a case time");
        response
            .headers()
            .get_all("set-cookie")
            .iter()
            .map(|line| String::from_utf8_lossy(line.as_bytes()).into_owned())
            .find_map(|line| {
                let cookie = SetCookie::parse(&line);
                (cookie.name == device.cookie && !cookie.clears(now)).then(|| JarCookie {
                    name: device.cookie.clone(),
                    value: cookie.value.to_owned(),
                    persistent: true,
                })
            })
            .ok_or_else(|| format!("{id}: deviceOf {name}: its code issued no device cookie"))
    }

    /// D172: `name`'s own password with only its earned cookie skips its challenge, so the
    /// token works for its owner and the actor binding is the only cause of a refusal.
    async fn device_works(
        &self,
        app: &Application,
        id: &str,
        name: &str,
        cookie: &JarCookie,
    ) -> Option<String> {
        let DeviceOf { flow, actors } = self.device_of?;
        let other = &actors[name];
        let jar = Jar {
            cookies: vec![cookie.clone()],
        };
        let login = serde_json::json!({
            "method": "POST",
            "url": flow.login.endpoint,
            "body": {"values": {"email": other.email, "password": other.password, "remember": false}},
        });
        let response = build(app, &login, &jar, None).await;
        (redirect_of(&response).as_deref() != Some(flow.home.as_str())).then(|| {
            format!(
                "{id}: deviceOf {name}: the cookie does not skip its owner's challenge ({} {})",
                response.status(),
                response.text()
            )
        })
    }

    /// D106: an unknown-account twin answers like its known twin, the unknown email aside;
    /// a pair visit carries exactly the preset's message.
    fn pair_problems(
        &self,
        id: &str,
        step: &Value,
        answer: &Answer,
        answers: &BTreeMap<String, Answer>,
        previous: Option<&Value>,
    ) -> Vec<String> {
        let twin = step["sameAs"].as_str().unwrap_or_default();
        let Some(known) = answers.get(twin) else {
            return vec![format!("{id}: its twin {twin} was not answered")];
        };
        let submit = step.get("body").is_some();
        let mut problems = twin_problems(id, twin, submit, known, answer);
        if !submit {
            let json_answer = preset_answer(self.case_id, id, self.steps, self.expected, previous);
            let renamed = answer.renamed(
                answer.identifier.as_deref().unwrap_or_default(),
                known.identifier.as_deref().unwrap_or_default(),
            );
            problems.extend(pair_message_problems(id, &renamed, json_answer));
        }
        problems
    }

    /// The names `as` steps capture (D151), after checking each `as` step: another actor than
    /// the running ones, outside `auth` cases, without the keys of [`NOT_WITH_AS`], and no step
    /// using a name before the `as` step that captures it.
    fn captured_by_others(&self) -> std::collections::BTreeSet<String> {
        let mut names = std::collections::BTreeSet::new();
        let mut used = std::collections::BTreeSet::new();
        for step in self.steps {
            let id = step["id"].as_str().unwrap_or_default();
            used.extend(Placeholders::names(step));
            if let Some(profile) = step.get("becomes") {
                self.check_becomes(step, profile);
            }
            let Some(other) = step.get("as") else {
                continue;
            };
            let other = other
                .as_str()
                .unwrap_or_else(|| panic!("{}: {id}: `as` is not an actor name", self.case_id));
            assert_ne!(
                self.case["subject"], "auth",
                "{}: {id}: `as` goes in resource cases",
                self.case_id
            );
            assert!(
                self.case["actors"]
                    .as_array()
                    .is_some_and(|running| running.iter().all(|name| name != other)),
                "{}: {id}: `as` names an actor the case runs",
                self.case_id
            );
            for key in NOT_WITH_AS {
                assert!(
                    step.get(key).is_none(),
                    "{}: {id}: `as` goes without `{key}`",
                    self.case_id
                );
            }
            for name in self
                .expected
                .iter()
                .find(|expected| expected["id"] == step["id"])
                .and_then(|expected| expected["capture"].as_object())
                .into_iter()
                .flatten()
                .map(|(name, _)| name)
            {
                assert!(
                    !used.contains(name),
                    "{}: {id}: {name} is used before the `as` step that captures it",
                    self.case_id
                );
                names.insert(name.clone());
            }
        }
        // A name both actors capture would let the running actor's own value stand in for the
        // other's (and a later own capture overwrite it).
        let own: std::collections::BTreeSet<&String> = self
            .steps
            .iter()
            .filter(|step| step.get("as").is_none())
            .filter_map(|step| {
                self.expected
                    .iter()
                    .find(|expected| expected["id"] == step["id"])
            })
            .filter_map(|expected| expected["capture"].as_object())
            .flat_map(|capture| capture.keys())
            .collect();
        if let Some(name) = names.iter().find(|name| own.contains(name)) {
            panic!(
                "{}: {name} is captured both by an `as` step and by the running actor",
                self.case_id
            );
        }
        names
    }

    /// D153 item 1: `becomes` names an actor the case neither runs nor sends `as` steps as,
    /// outside `auth` cases, without `as` or the keys of [`NOT_WITH_AS`].
    fn check_becomes(&self, step: &Value, profile: &Value) {
        let id = step["id"].as_str().unwrap_or_default();
        let profile = profile
            .as_str()
            .unwrap_or_else(|| panic!("{}: {id}: `becomes` is not an actor name", self.case_id));
        assert_ne!(
            self.case["subject"], "auth",
            "{}: {id}: `becomes` goes in resource cases",
            self.case_id
        );
        assert!(
            self.case["actors"]
                .as_array()
                .is_some_and(|running| running.iter().all(|name| name != profile)),
            "{}: {id}: `becomes` names an actor the case runs",
            self.case_id
        );
        assert!(
            self.steps.iter().all(|step| step["as"] != profile),
            "{}: {id}: `becomes` names an actor that `as` steps send as",
            self.case_id
        );
        for key in std::iter::once("as").chain(NOT_WITH_AS) {
            assert!(
                step.get(key).is_none(),
                "{}: {id}: `becomes` goes without `{key}`",
                self.case_id
            );
        }
        // D153 item 2: after the first change only re-checked calls follow, so a refusal has
        // one cause.
        let after = self
            .steps
            .iter()
            .skip_while(|other| other.get("becomes").is_none());
        for later in after {
            for key in ["as", "restart", "at", "jarFrom"] {
                assert!(
                    later.get(key).is_none(),
                    "{}: {}: no `{key}` after a `becomes`",
                    self.case_id,
                    later["id"].as_str().unwrap_or_default()
                );
            }
        }
    }

    async fn run(&self, app: &Application, actor: &CaseActor, mut jar: Jar) -> Vec<String> {
        let mut always = actor.secrets();
        let leaks: Vec<(Option<Vec<String>>, Vec<String>)> = self.case["leaks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|leak| {
                leak["actors"]
                    .as_array()
                    .is_none_or(|actors| actors.iter().any(|name| name == &actor.name_in_case))
            })
            .map(|leak| {
                let steps = leak["steps"].as_array().map(|steps| {
                    steps
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                });
                let values = leak["values"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                (steps, values)
            })
            .collect();
        let mut problems = Vec::new();
        if let Some(page) = self.table_page.filter(|_| self.case["subject"] == "table") {
            // Before the steps, which may change rows (and with them a filter's options).
            let mut needles: Vec<&str> = always.iter().map(String::as_str).collect();
            for (steps, values) in &leaks {
                if steps.is_none() {
                    needles.extend(values.iter().map(String::as_str));
                }
            }
            problems.extend(self.schema_problems(app, actor, &jar, page, &needles).await);
        }
        let mut last_at = 0;
        // D157: refusals of a detail case with a page ability are bare.
        let bare_refusals = self.case["subject"] == "detail"
            && read(&self.dir.join("input.json"))["detail"]["ability"].is_string();
        // D104 security note: every refused inbox read answers the same bytes.
        let mut refused_reads: Vec<(String, Wire)> = Vec::new();
        // D134 item 3: every refused signed media request answers the same bytes.
        let mut signed_refusals: Vec<(String, RefusedRead)> = Vec::new();
        // D95, D99: in a dashboard or detail case, the `404`s of URLs that differ only in their
        // last segment (an owner, a record) answer the same bytes: out of reach is unknown.
        let mut not_found: BTreeMap<String, Vec<(String, Wire)>> = BTreeMap::new();
        // D106: each step's answer, for the unknown-account twins that repeat it.
        let mut answers: BTreeMap<String, Answer> = BTreeMap::new();
        // D156, D175: the wire answers of notifications steps and of detail pair steps.
        let mut wires: BTreeMap<String, Wire> = BTreeMap::new();
        let mut previous: Option<&Value> = None;
        let mut last_named: Option<String> = None;
        let mut placeholders =
            Placeholders::new(self.case_id, &read(&self.dir.join("request.json")));
        placeholders.from_others = self.captured_by_others();
        // D151: each other actor's login session, signed in before its first `as` step.
        let mut other_jars: BTreeMap<String, Jar> = BTreeMap::new();
        // D126: values the actor's answers issued are leak values of its later answers. Short
        // ones (a small key) are left out, as for submitted secrets: they match any answer.
        let mut captured_leaks: Vec<String> = Vec::new();
        // D160: the secrets captured so far, and every string a step submits.
        let mut secrets: Vec<String> = Vec::new();
        let mut submitted: Vec<String> = self.steps.iter().flat_map(step_strings).collect();
        // D135: the cookies as they stood before each step, for a later `jarFrom`.
        let mut jars_before: BTreeMap<String, Jar> = BTreeMap::new();
        // D163 item 3: the CSP nonces of the answers so far.
        let mut seen_nonces: Vec<String> = Vec::new();
        let mut kept_device: Option<String> = None;
        // D158: how many mails the fake held before the step, each captured link with its
        // name, each token captured from a link page with that page's step, and every answer
        // (step, body, `Location`) for the echo check at the end.
        let mut mails_seen = match &self.mail {
            Some(mail) => (mail.sent)().await.len(),
            None => 0,
        };
        let mut mail_links: Vec<(String, String, String)> = Vec::new();
        let mut link_tokens: Vec<(String, String)> = Vec::new();
        let mut echoes: Vec<(String, String, Option<String>)> = Vec::new();
        for declared in self.steps {
            let id = declared["id"].as_str().unwrap_or_default();
            let Some(expected) = self.expected.iter().find(|expected| expected["id"] == id) else {
                problems.push(format!("{id}: no expected answer"));
                continue;
            };
            if let Some(at) = declared["at"].as_i64() {
                assert!(at >= last_at, "{}: {id} goes back in time", self.case_id);
                last_at = at;
                let time = self
                    .clock
                    .checked_add(laravel::time::SignedDuration::from_secs(at))
                    .expect("a step time");
                app.travel_to(time);
            }
            // The step's case time (D126 `at`), for `temporaryLocation`.
            let case_now = self.clock.as_second() + last_at;
            if declared["restart"] == true {
                match &self.restart {
                    Restart::SignInAgain(sign_in) => {
                        jar = Jar::default();
                        for response in sign_in().await {
                            jar.take(&response);
                        }
                        let now = self
                            .clock
                            .checked_add(laravel::time::SignedDuration::from_secs(last_at))
                            .expect("a step time");
                        app.travel_to(now);
                    }
                    Restart::DropAll => jar = Jar::default(),
                    Restart::KeepPersistent => jar.restart(),
                }
            }
            // D153: the access changes before the step; the session, cookies and CSRF token stay.
            if let Some(profile) = declared["becomes"].as_str() {
                let change = self.change_access.unwrap_or_else(|| {
                    panic!("{}: {id}: `becomes` goes in resource cases", self.case_id)
                });
                change(profile).await;
            }
            // D172: the account changes after the step's `restart`, before its request.
            if let Some(account) = declared.get("account") {
                let change = self.change_account.unwrap_or_else(|| {
                    panic!("{}: {id}: `account` goes in auth cases", self.case_id)
                });
                assert!(
                    declared["restart"] == true,
                    "{}: {id}: an `account` step restarts",
                    self.case_id
                );
                let account = AccountChange::of(account);
                if let AccountChange::Password(password) = &account {
                    always.push(password.clone());
                }
                if let Err(error) = change(&account).await {
                    problems.push(format!("{id}: changing the account: {error}"));
                }
                let now = self
                    .clock
                    .checked_add(laravel::time::SignedDuration::from_secs(last_at))
                    .expect("a step time");
                app.travel_to(now);
            }
            let step = match placeholders
                .step(declared)
                .and_then(|step| placeholders.totp(step, case_now))
            {
                Ok(step) => step,
                Err(problem) => {
                    problems.push(problem);
                    continue;
                }
            };
            let step = &step;
            submitted.extend(step_strings(step));
            if let Some(body) = step.get("body") {
                submitted_secrets(body, &mut always);
            }
            if let Some(fields) = step.pointer("/multipart/fields") {
                submitted_secrets(fields, &mut always);
            }
            jars_before.insert(id.to_owned(), jar.clone());
            let other = match step["as"].as_str() {
                Some(name) => {
                    if !other_jars.contains_key(name) {
                        let sign_in = self.sign_in_as.unwrap_or_else(|| {
                            panic!("{}: {id}: `as` goes in resource cases", self.case_id)
                        });
                        let mut other_jar = Jar::default();
                        for response in sign_in(name).await {
                            other_jar.take(&response);
                        }
                        // A login session of its own: a session cookie unlike the running
                        // actor's.
                        let own_session = other_jar.cookies.iter().any(|cookie| {
                            cookie.name != "XSRF-TOKEN"
                                && !jar.cookies.iter().any(|mine| {
                                    mine.name == cookie.name && mine.value == cookie.value
                                })
                        });
                        if !own_session {
                            problems.push(format!(
                                "{id}: signing `{name}` in gave no session cookie of its own"
                            ));
                        }
                        // The sign-in may move the clock: the step runs at the case time.
                        let now = self
                            .clock
                            .checked_add(laravel::time::SignedDuration::from_secs(last_at))
                            .expect("a step time");
                        app.travel_to(now);
                        other_jars.insert(name.to_owned(), other_jar);
                    }
                    Some(name)
                }
                None => None,
            };
            // D134: a cookieless step leaves the login session as it was.
            let anonymous = step["anonymous"] == true;
            let no_cookies = Jar::default();
            // D135: the cookies from before an earlier sign-in step; the answer's cookies are
            // discarded, so neither jar changes.
            // D162: outside `auth` cases the named step is the sign-out, and the snapshot is
            // the signed-out session's cookies.
            let signed_out = self.case["subject"] != "auth";
            let earlier = step["jarFrom"].as_str().map(|from| {
                if signed_out {
                    let endpoint = self.sign_out.unwrap_or_else(|| {
                        panic!(
                            "{}: {id}: `jarFrom` goes in `auth` cases and cases with `signOut`",
                            self.case_id
                        )
                    });
                    let named = self.steps.iter().find(|other| other["id"] == from);
                    assert!(
                        named.is_some_and(
                            |named| named["method"] == "POST" && named["url"] == endpoint
                        ),
                        "{}: {id}: `jarFrom` names no sign-out step",
                        self.case_id
                    );
                }
                jars_before.get(from).unwrap_or_else(|| {
                    panic!("{}: {id}: `jarFrom` names no earlier step", self.case_id)
                })
            });
            // D173: a challenge submit replays the client-side session from before an earlier
            // submit; the server's own count must answer it.
            let replayed_challenge = earlier.is_some() && !signed_out && step["method"] != "GET";
            if replayed_challenge {
                let endpoint = self
                    .device_of
                    .and_then(|of| of.flow.challenge.as_ref())
                    .map(|challenge| challenge.endpoint.as_str());
                let on_challenge = |other: &Value| {
                    other["method"] == "POST"
                        && endpoint.is_some_and(|endpoint| other["url"] == endpoint)
                        && other.pointer("/headers/X-Inertia") != Some(&Value::from("true"))
                };
                let from = step["jarFrom"].as_str().unwrap_or_default();
                let named = self.steps.iter().find(|other| other["id"] == from);
                assert!(
                    on_challenge(step) && named.is_some_and(on_challenge),
                    "{}: {id}: a `jarFrom` submit in an `auth` case is a plain-JSON challenge submit naming an earlier one",
                    self.case_id
                );
            }
            if let Some(earlier) = earlier.filter(|_| replayed_challenge)
                && !earlier
                    .cookies
                    .iter()
                    .any(|cookie| cookie.name != "XSRF-TOKEN")
            {
                problems.push(format!(
                    "{id}: the `jarFrom` snapshot holds no cookie but `XSRF-TOKEN`"
                ));
            }
            // The replay proves the session id changed only when the snapshot holds the
            // session cookie the sign-in replaced: a cookie other than `XSRF-TOKEN` that the
            // jar still holds under the same name with another value.
            if let Some(earlier) = earlier.filter(|_| !signed_out && !replayed_challenge) {
                let replaced = earlier.cookies.iter().any(|old| {
                    old.name != "XSRF-TOKEN"
                        && jar
                            .cookies
                            .iter()
                            .any(|now| now.name == old.name && now.value != old.value)
                });
                if !replaced {
                    problems.push(format!(
                        "{id}: the `jarFrom` snapshot holds no session cookie the sign-in replaced"
                    ));
                }
            }
            // D172: another actor's remember-device cookie in place of the running actor's,
            // earned and shown skipping its owner's challenge just before the step.
            let device_of = match step["deviceOf"].as_str() {
                Some(name) => {
                    let earned = match self.earn_device(app, id, name, case_now).await {
                        Ok(cookie) => self
                            .device_works(app, id, name, &cookie)
                            .await
                            .map_or(Ok(cookie), Err),
                        Err(problem) => Err(problem),
                    };
                    match earned {
                        Ok(cookie) => {
                            let mut with = jar.clone();
                            with.cookies.retain(|kept| kept.name != cookie.name);
                            with.cookies.push(cookie);
                            Some(with)
                        }
                        Err(problem) => {
                            problems.push(problem);
                            continue;
                        }
                    }
                }
                None => None,
            };
            let cookies = match (earlier, other) {
                (_, Some(other)) => &other_jars[other],
                (Some(earlier), None) => earlier,
                (None, None) if anonymous => &no_cookies,
                (None, None) => device_of.as_ref().unwrap_or(&jar),
            };
            // D134: every altered form of the URL must get the expected answer.
            let mut sent: Vec<Value> = match step["tamper"].as_str() {
                Some(mode) => tampered(step["url"].as_str().unwrap_or_default(), mode)
                    .into_iter()
                    .map(|url| {
                        let mut variant = step.clone();
                        variant["url"] = Value::String(url);
                        variant
                    })
                    .collect(),
                None => vec![step.clone()],
            };
            let step = &sent.pop().expect("a request per step");
            let mut needles: Vec<&str> = always.iter().map(String::as_str).collect();
            for (steps, values) in &leaks {
                if steps
                    .as_ref()
                    .is_none_or(|steps| steps.iter().any(|step| step == id))
                {
                    needles.extend(values.iter().map(String::as_str));
                }
            }
            // Captured values are matched whole: a re-issued URL or token shares digit runs
            // (a timestamp) with the earlier one.
            let digit_needles = needles.clone();
            let captured_now = captured_leaks.clone();
            needles.extend(captured_now.iter().map(String::as_str));
            // D134: a signed media request (`url` one placeholder) is refused with one bare `404`.
            let signed_request = self.signed_media
                && declared["url"]
                    .as_str()
                    .is_some_and(|url| Placeholders::whole(url).is_some());
            for (index, variant) in sent.iter().enumerate() {
                let response = build(app, variant, cookies, self.table_page).await;
                let mut found = check_step(
                    self.checks,
                    self.dir,
                    variant,
                    expected,
                    &response,
                    case_now,
                );
                found.extend(leak_problems(&response, &needles, &digit_needles));
                found.extend(export_leak_problems(
                    self.dir,
                    expected,
                    &response,
                    &needles,
                    &digit_needles,
                ));
                if signed_request {
                    found.extend(signed_refusal_problem(expected, &response));
                    signed_refusals.push((format!("{id} #{}", index + 1), refused_read(&response)));
                }
                problems.extend(
                    found
                        .into_iter()
                        .map(|problem| format!("{id}: {problem} (altered form {})", index + 1)),
                );
            }
            let codes_before = match (self.codes_sent, step.get("csrf")) {
                (Some(codes), Some(_)) => Some(codes().await),
                _ => None,
            };
            let response = build(app, step, cookies, self.table_page).await;
            if let (Some(before), Some(codes)) = (codes_before, self.codes_sent)
                && codes().await != before
            {
                problems.push(format!(
                    "{id}: the sender recorded a code for a refused csrf step (D227)"
                ));
            }
            if earlier.is_some() && signed_out && response.status().is_success() {
                problems.push(format!(
                    "{id}: the signed-out session's cookies were served ({})",
                    response.status()
                ));
            }
            // D163 item 3: every answer draws its own CSP nonces.
            for nonce in csp_nonces(&response) {
                if seen_nonces.contains(&nonce) {
                    problems.push(format!("{id}: CSP nonce repeated from an earlier answer"));
                } else {
                    seen_nonces.push(nonce);
                }
            }
            if let Some(other) = other {
                if step["method"] != "OPTIONS" {
                    let other_jar = other_jars.get_mut(other).expect("a signed-in other actor");
                    if self.idle_session {
                        other_jar.take_keeping_cleared(&response);
                    } else {
                        other_jar.take(&response);
                    }
                }
            } else if step["method"] != "OPTIONS" && !anonymous && earlier.is_none() {
                if self.idle_session {
                    jar.take_keeping_cleared(&response);
                } else {
                    jar.take(&response);
                }
            }
            // The answer's `Set-Cookie` lines, one cookie each, at the step's case time.
            let lines: Vec<String> = response
                .headers()
                .get_all("set-cookie")
                .iter()
                .map(|line| String::from_utf8_lossy(line.as_bytes()).into_owned())
                .collect();
            let now = self
                .clock
                .checked_add(laravel::time::SignedDuration::from_secs(last_at))
                .expect("a step time");
            let device = self.remember_device.map(|device| device.cookie.as_str());
            // D138: the jar keeps the last issued device cookie until the case ends, past its
            // expiry and every line that clears it, as a stolen copy would: revocation and
            // expiry must happen on the server.
            // A `jarFrom` answer changes neither jar (D135, D173).
            if let Some(device) = device.filter(|_| earlier.is_none()) {
                for line in &lines {
                    let cookie = SetCookie::parse(line);
                    // A clear with a placeholder value (`deleted; Max-Age=0`) never replaces
                    // the copy.
                    if cookie.name == device && !cookie.clears(now) {
                        // D172: an answer to another actor's token issues nothing to this
                        // actor's jar.
                        if step.get("deviceOf").is_some() {
                            problems.push(format!(
                                "{id}: the answer to another actor's remember-device token sets {device}"
                            ));
                            continue;
                        }
                        kept_device = Some(cookie.value.to_owned());
                    }
                }
                if let Some(kept) = &kept_device {
                    jar.cookies.retain(|cookie| cookie.name != device);
                    jar.cookies.push(JarCookie {
                        name: device.to_owned(),
                        value: kept.clone(),
                        persistent: true,
                    });
                }
            }
            // D135: strict session cookies.
            if let Some(rule) = expected.get("setCookies") {
                assert_eq!(
                    rule, "strict",
                    "{id}: the runner knows `setCookies: \"strict\"` only"
                );
                problems.extend(
                    set_cookies_strict_problems(&lines, now, device)
                        .into_iter()
                        .map(|problem| format!("{id}: Set-Cookie is not strict: {problem}")),
                );
            }
            // D138: the remember-device cookie of a challenge submit.
            if let Some(want) = expected.get("rememberDevice") {
                let remembered = self
                    .remember_device
                    .unwrap_or_else(|| panic!("{id}: `rememberDevice` needs auth.rememberDevice"));
                let issued = match want.as_str() {
                    Some("issued") => true,
                    Some("none") => false,
                    other => panic!("{id}: rememberDevice {other:?}"),
                };
                problems.extend(
                    remember_device_problems(
                        &lines,
                        now,
                        &remembered.cookie,
                        remembered.max_days,
                        issued,
                    )
                    .into_iter()
                    .map(|problem| format!("{id}: remember-device cookie: {problem}")),
                );
            }
            let step_problems =
                check_step(self.checks, self.dir, step, expected, &response, case_now);
            let answered = step_problems.is_empty();
            problems.extend(step_problems);
            if answered {
                match placeholders.capture(id, step, expected, &response) {
                    Ok(values) => {
                        // D246: a `reissue` value (the actor's own view id) is answered again.
                        let reissued: Vec<&str> = expected["reissue"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .collect();
                        let names: Vec<&String> = expected["capture"]
                            .as_object()
                            .map(|capture| capture.keys().collect())
                            .unwrap_or_default();
                        assert!(
                            step.get("as").is_none() || reissued.is_empty(),
                            "{id}: `reissue` goes on a step the running actor sends"
                        );
                        captured_leaks.extend(
                            names
                                .iter()
                                .zip(&values)
                                .filter(|(name, _)| !reissued.contains(&name.as_str()))
                                .map(|(_, value)| value_text(value))
                                .filter(|text| text.chars().count() >= 4),
                        );
                        // D160: every created secret is a leak value, whatever its length.
                        for secret in captured_secrets(expected, &values) {
                            problems.extend(
                                created_secret_problems(&secret, &response, &secrets, &submitted)
                                    .into_iter()
                                    .map(|problem| format!("{id}: created secret {problem}")),
                            );
                            if let Some(text) = secret.as_str()
                                && !captured_leaks.iter().any(|leak| leak == text)
                            {
                                captured_leaks.push(text.to_owned());
                            }
                            secrets.push(value_text(&secret));
                        }
                    }
                    Err(problem) => problems.push(problem),
                }
            } else if expected.get("capture").is_some() {
                problems.push(format!("{id}: nothing captured from a failed step"));
            }
            if let Some(mail) = &self.mail {
                let sent = (mail.sent)().await;
                if sent.len() < mails_seen {
                    problems.push(format!("{id}: effects.mail: the mail fake lost mails"));
                }
                let recorded: Vec<&SentMail> = sent.iter().skip(mails_seen).collect();
                mails_seen = sent.len();
                let listed: Vec<&Value> = mail
                    .expected
                    .iter()
                    .filter(|entry| entry["step"] == id)
                    .collect();
                let got: Vec<(&str, &str)> = recorded
                    .iter()
                    .map(|sent| (sent.to.as_str(), sent.purpose.as_str()))
                    .collect();
                let want: Vec<(&str, &str)> = listed
                    .iter()
                    .map(|entry| {
                        (
                            entry["to"].as_str().unwrap_or_default(),
                            entry["purpose"].as_str().unwrap_or_default(),
                        )
                    })
                    .collect();
                if got == want {
                    for (sent, entry) in recorded.iter().zip(&listed) {
                        let name = entry["capture"].as_str().unwrap_or_default();
                        assert!(
                            placeholders.vars.contains_key(name),
                            "{}: captured {name} is not in vars",
                            self.case_id
                        );
                        match mail_link_local(&sent.link, mail.origin) {
                            Ok(local) => {
                                placeholders
                                    .captured
                                    .insert(name.to_owned(), Value::String(local.clone()));
                                mail_links.push((name.to_owned(), local, sent.to.clone()));
                            }
                            Err(problem) => problems.push(format!("{id}: effects.mail: {problem}")),
                        }
                    }
                } else {
                    problems.push(format!(
                        "{id}: effects.mail: the fake recorded {got:?}, expected {want:?}"
                    ));
                }
                // A link page: what it gave to capture is its own token.
                if let Some(name) = declared["url"].as_str().and_then(Placeholders::whole)
                    && mail.expected.iter().any(|entry| entry["capture"] == name)
                {
                    for from in expected
                        .get("capture")
                        .and_then(Value::as_object)
                        .into_iter()
                        .flat_map(|capture| capture.keys())
                    {
                        if let Some(token) = placeholders.captured.get(from) {
                            link_tokens.push((id.to_owned(), value_text(token)));
                        }
                    }
                }
                // Every header too: a `Location`, `Refresh` or `Link` may carry a link.
                let headers: Vec<String> = response
                    .headers()
                    .iter()
                    .map(|(name, value)| {
                        format!("{name}: {}", String::from_utf8_lossy(value.as_bytes()))
                    })
                    .collect();
                echoes.push((id.to_owned(), response.text(), Some(headers.join("\n"))));
            }
            if let Some((_, named)) = step.get("body").and_then(identifier) {
                last_named = Some(named.to_owned());
            }
            let answer = Answer::of(
                &response,
                last_named.clone(),
                twin_cookie_names(&lines, now),
            );
            let paired = step.get("sameAs").is_some()
                || self.steps.iter().any(|other| other["sameAs"] == step["id"]);
            // D158: so are the sign-up and reset-request answers of a mail case, so that a
            // pending email answers like a new one.
            let whole = self.mail.as_ref().is_some_and(|mail| {
                step["method"] == "POST"
                    && step["url"]
                        .as_str()
                        .is_some_and(|url| mail.whole.contains(&url))
            });
            // D106 item 3: on pair steps an auth response is compared whole, `message` included.
            if (paired || whole)
                && expected["schema"] == "auth.schema.json#/$defs/response"
                && let (Some(want), Ok(body)) = (expected.get("body"), &answer.body)
                && body != want
            {
                problems.push(format!("{id}: body {body}, expected exactly {want}"));
            }
            // D156, D175: notifications and detail twins compare their wire answers; in a detail
            // case only pair steps join, so D159's fresh request ids bind compared answers only.
            if self.case["subject"] == "notifications"
                || (self.case["subject"] == "detail" && paired)
            {
                let this = wire(&response);
                if self.case["subject"] == "detail" && expected["status"] != 404 {
                    problems.push(format!("{id}: a detail pair step expects a 404 (D175)"));
                }
                if let Some(twin) = step["sameAs"].as_str() {
                    match wires.get(twin) {
                        Some(known) => {
                            if let Some(difference) = wire_difference(&this, known) {
                                problems.push(format!(
                                    "{id}: answers unlike its twin {twin}: {difference}"
                                ));
                            }
                            // D174: `wire_difference` leaves `Set-Cookie` out; the names count.
                            match answers.get(twin) {
                                Some(theirs) => problems.extend(cookie_difference(
                                    id,
                                    twin,
                                    &answer.cookies,
                                    &theirs.cookies,
                                )),
                                None => {
                                    problems.push(format!("{id}: its twin {twin} was not answered"))
                                }
                            }
                        }
                        None => problems.push(format!("{id}: its twin {twin} was not answered")),
                    }
                }
                wires.insert(id.to_owned(), this);
            } else if step.get("sameAs").is_some() {
                problems.extend(self.pair_problems(id, step, &answer, &answers, previous));
            }
            if let Some(login) = step["headAs"].as_str() {
                problems.extend(head_as_problems(id, login, &answer, answers.get(login)));
            }
            answers.insert(id.to_owned(), answer);
            previous = Some(declared);
            // D151: another actor's answer joins none of the running actor's same-bytes groups.
            if other.is_none()
                && self.case["subject"] == "notifications"
                && expected["status"] == 404
                && step["url"]
                    .as_str()
                    .is_some_and(|url| url.ends_with("/read"))
            {
                refused_reads.push((id.to_owned(), wire(&response)));
            }
            // D157: in a detail case with a page ability, a refusal of the page or an activity
            // call is bare: no body, no type, `Cache-Control: no-store`.
            if bare_refusals && matches!(expected["status"].as_u64(), Some(403 | 404)) {
                problems.extend(
                    bare_refusal_problems(&response)
                        .into_iter()
                        .map(|problem| format!("{id}: a refusal is not bare: {problem}")),
                );
            }
            // D130: a media refusal is bare: no body and no type, whatever the cause.
            if self.case["subject"] == "media"
                && expected["status"] == 404
                && (!response.text().is_empty() || response.header("content-type").is_some())
            {
                problems.push(format!(
                    "{id}: a media 404 answers {:?} {:?}, not a bare 404",
                    response.header("content-type"),
                    response.text().chars().take(120).collect::<String>()
                ));
            }
            if other.is_none()
                && matches!(
                    self.case["subject"].as_str(),
                    Some("dashboard" | "detail" | "media")
                )
                && expected["status"] == 404
                && let Some((path, _)) = step["url"]
                    .as_str()
                    .and_then(|url| url.split(['?', '#']).next())
                    .and_then(|path| path.rsplit_once('/'))
            {
                not_found
                    .entry(path.to_owned())
                    .or_default()
                    .push((id.to_owned(), wire(&response)));
            }
            if signed_request {
                problems.extend(
                    signed_refusal_problem(expected, &response)
                        .into_iter()
                        .map(|problem| format!("{id}: {problem}")),
                );
                if expected["status"] == 404 && other.is_none() {
                    signed_refusals.push((id.to_owned(), refused_read(&response)));
                }
            }
            // D151 item 2: the running actor never receives another actor's answer.
            if other.is_none() {
                problems.extend(
                    leak_problems(&response, &needles, &digit_needles)
                        .into_iter()
                        .chain(export_leak_problems(
                            self.dir,
                            expected,
                            &response,
                            &needles,
                            &digit_needles,
                        ))
                        .map(|message| format!("{id}: leak: {message}")),
                );
            }
        }
        // D158: no answer (body or header) carries a mailed link but the visit of that link,
        // nor a token of a link page but that page. A link is also found by its long path
        // segments and query values (a token re-encoded or alone).
        for (step, body, location) in &echoes {
            let visited = self
                .steps
                .iter()
                .find(|declared| declared["id"] == step.as_str())
                .and_then(|declared| declared["url"].as_str())
                .and_then(Placeholders::whole);
            let text = [body.as_str(), location.as_deref().unwrap_or_default()];
            for (name, local, to) in &mail_links {
                if visited != Some(name.as_str())
                    && link_parts(local, to)
                        .iter()
                        .any(|part| text.iter().any(|text| carries(text, part)))
                {
                    problems.push(format!("{step}: the answer carries the mailed link {name}"));
                }
            }
            for (page, token) in &link_tokens {
                if page != step && text.iter().any(|text| carries(text, token)) {
                    problems.push(format!(
                        "{step}: the answer carries the token of link page {page}"
                    ));
                }
            }
        }
        // Every answer a twin or a same-bytes group compares, once per step.
        let compared: BTreeMap<&str, &Wire> = wires
            .iter()
            .map(|(id, wire)| (id.as_str(), wire))
            .chain(refused_reads.iter().map(|(id, wire)| (id.as_str(), wire)))
            .chain(
                not_found
                    .values()
                    .flatten()
                    .map(|(id, wire)| (id.as_str(), wire)),
            )
            .collect();
        problems.extend(repeated_request_ids(compared));
        for answers in not_found.values() {
            let (first, answer) = &answers[0];
            for (id, other) in &answers[1..] {
                if let Some(difference) = wire_difference(other, answer) {
                    problems.push(format!(
                        "{id}: answers unlike {first} ({difference}): out of reach must answer \
                         like unknown"
                    ));
                }
            }
        }
        if let Some((first, answer)) = refused_reads.first() {
            for (id, other) in &refused_reads[1..] {
                if let Some(difference) = wire_difference(other, answer) {
                    problems.push(format!(
                        "{id}: answers unlike {first} ({difference}): another actor's id must \
                         answer like an unknown one"
                    ));
                }
            }
        }
        if let Some((first, answer)) = signed_refusals.first() {
            for (id, other) in &signed_refusals[1..] {
                if other != answer {
                    problems.push(format!(
                        "{id}: a refused signed media URL answers {other:?}, unlike {first} \
                         ({answer:?})"
                    ));
                }
            }
        }
        problems
    }
}

/// D134 item 3: a refused signed media request is a bare `404` (no body, no type).
fn signed_refusal_problem(expected: &Value, response: &TestResponse) -> Option<String> {
    (expected["status"] == 404
        && (!response.text().is_empty() || response.header("content-type").is_some()))
    .then(|| {
        format!(
            "a refused signed media URL answers {:?} {:?}, not a bare 404",
            response.header("content-type"),
            response.text().chars().take(120).collect::<String>()
        )
    })
}

fn refused_read(response: &TestResponse) -> RefusedRead {
    (
        response.status().as_u16(),
        response.header("content-type").map(str::to_owned),
        response.text(),
    )
}

/// Where an `async_select` field's options come from in a case (D101): the case resource's
/// own rows in the actor's scope, ordered by the resource key, labelled by `label`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[non_exhaustive]
pub struct CaseSource {
    /// The label column.
    pub label: String,
    /// With a `key`, the record itself is not an option (D149).
    #[serde(default)]
    pub exclude_self: bool,
    /// The search runs through the case's engine, not SQL (D152).
    #[serde(default)]
    pub engine: bool,
    /// Dependency field name → the column its value must equal (D150).
    #[serde(default)]
    pub filter: std::collections::BTreeMap<String, String>,
}

/// A form field of a case's `input.json` (`case-input.schema.json#/$defs/formField`). Keys the
/// runner does not model yet are kept in `rest`.
#[derive(Debug, Clone, Deserialize)]
#[non_exhaustive]
pub struct CaseField {
    /// The field name (a column of the resource).
    pub name: String,
    /// The field type (`text`, `async_select` ...).
    #[serde(rename = "type")]
    pub field_type: String,
    /// The label.
    pub label: Option<String>,
    /// The ability the actor needs to see the field.
    pub see: Option<String>,
    /// The ability the actor needs to change the field.
    pub update: Option<String>,
    /// Required.
    #[serde(default)]
    pub required: bool,
    /// The options source of an `async_select` field (D101).
    pub source: Option<CaseSource>,
    /// Every other key.
    #[serde(flatten)]
    pub rest: BTreeMap<String, Value>,
}

/// The form of a case's `input.json`.
#[derive(Debug, Clone, Deserialize)]
#[non_exhaustive]
pub struct CaseForm {
    /// The form id.
    pub id: String,
    /// The form endpoint.
    pub endpoint: String,
    /// The title.
    pub title: Option<String>,
    /// The ability every call of the form needs (D94: `403` before any field lookup).
    pub save: Option<String>,
    /// The fields.
    pub fields: Vec<CaseField>,
    /// Every other key.
    #[serde(flatten)]
    pub rest: BTreeMap<String, Value>,
}

/// The case resource: one table of `seed.sql`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct CaseResource {
    /// The resource name.
    pub name: String,
    /// The table.
    pub table: String,
    /// The key column.
    pub key: String,
    /// The label column.
    pub label: Option<String>,
    /// The `updated_at` column.
    pub updated_at: Option<String>,
    /// Every other key (relations, not modelled yet).
    #[serde(flatten)]
    pub rest: BTreeMap<String, Value>,
}

/// One condition of the case scope: the row's `column` equals the actor's attribute `actor`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct CaseScopeWhere {
    /// The row column.
    pub column: String,
    /// The actor attribute.
    pub actor: String,
}

/// The case scope: rows whose columns equal the actor's attributes, all rows with `bypass`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct CaseScope {
    /// The ability that sees every row.
    pub bypass: Option<String>,
    /// The conditions, all of them.
    #[serde(rename = "where", default)]
    pub conditions: Vec<CaseScopeWhere>,
}

/// The change log of a `changeLog` case (D249, `case-input.schema.json#/$defs/changeLog`).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct CaseChangeLog {
    /// The entries table (spatie `activity_log` layout).
    pub table: String,
    /// The list URL; entries are at `{url}/{id}`.
    pub url: String,
    /// The change log ability (`403` without it).
    pub ability: String,
    /// The ability that shows unregistered entries masked; nobody when absent.
    pub unregistered: Option<String>,
    /// Rows per page (default 25).
    pub per_page: Option<u32>,
    /// The causer user store.
    pub causers: CaseChangeLogCausers,
    /// The registry, in registration order.
    pub subjects: Vec<CaseChangeLogSubject>,
}

/// The causer store of a change-log case.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct CaseChangeLogCausers {
    /// The causer morph name.
    #[serde(rename = "type")]
    pub kind: String,
    /// The user table (key `id`).
    pub table: String,
    /// The name column.
    pub label: String,
    /// The users the actor may see.
    pub scope: Option<CaseScope>,
}

/// One registered subject of a change-log case.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct CaseChangeLogSubject {
    /// The morph name.
    #[serde(rename = "type")]
    pub kind: String,
    /// The title.
    pub title: String,
    /// The record table (key `id`).
    pub table: String,
    /// The read ability; open when absent.
    pub ability: Option<String>,
    /// The row scope.
    pub scope: Option<CaseScope>,
    /// The scope snapshot columns.
    pub scope_snapshot: Option<Vec<String>>,
    /// The declared fields, in order.
    pub fields: Vec<CaseChangeLogField>,
}

/// One declared field of a change-log subject.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct CaseChangeLogField {
    /// The attribute name.
    pub name: String,
    /// The label.
    pub label: String,
    /// The `see` ability; open when absent.
    pub see: Option<String>,
    /// A sensitive field: `{unmask?}`.
    pub sensitive: Option<CaseChangeLogSensitive>,
    /// A declared secret.
    #[serde(default)]
    pub secret: bool,
}

/// The `sensitive` declaration of a change-log field.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct CaseChangeLogSensitive {
    /// The unmask ability; nobody unmasks when absent.
    pub unmask: Option<String>,
}

/// The palette of a `palette` case (D105, `case-input.schema.json#/$defs/palette`): who may
/// search, the shortest term, and the modules over the case resource.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct CasePalette {
    /// The ability to use the palette (`403` without it).
    pub ability: String,
    /// The shortest term searched (default 2).
    pub min_length: Option<u8>,
    /// The modules, in answer order.
    pub modules: Vec<CasePaletteModule>,
    /// The results per module page (1 to 50, default 50, D148).
    pub page_size: Option<u8>,
    /// The lifetime of a palette cursor the test adapter configures (1 to 1440, D161).
    pub cursor_minutes: Option<u32>,
}

/// A palette module over the case resource (D105).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct CasePaletteModule {
    /// The module id.
    pub id: String,
    /// The module title.
    pub title: String,
    /// The ability to see the module.
    pub see: String,
    /// The columns searched.
    pub search: Vec<CasePaletteColumn>,
    /// The result title column.
    pub title_column: String,
    /// The result subtitle column.
    pub subtitle_column: Option<String>,
    /// The result URL, with `{key}`.
    pub url: String,
}

/// A searched column of a palette module: with `unmask`, matched only for actors holding it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct CasePaletteColumn {
    /// The column.
    pub column: String,
    /// The ability to match the column's unmasked value.
    pub unmask: Option<String>,
}

/// The inbox of a `notifications` case (D104, `case-input.schema.json#/$defs/notifications`):
/// the table and its columns, and the menu badges counted over the case resource.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct CaseNotifications {
    /// The table.
    pub table: String,
    /// The key column.
    pub key: String,
    /// The column holding the owner's actor `id`.
    pub owner: String,
    /// The title column.
    pub title: String,
    /// The message column, when the case has one.
    #[serde(default)]
    pub message: Option<String>,
    /// The URL column.
    pub url: String,
    /// The read-at column (`NULL` when unread).
    pub read_at: String,
    /// The created-at column.
    pub created_at: String,
    /// The page size the test adapter configures (D156); `None` when the case pages nothing.
    #[serde(default)]
    pub per_page: Option<u32>,
    /// D170: a signed-in app page whose Inertia visit names the actor's own channel in
    /// `props.xk.notifications.channel`.
    #[serde(default)]
    pub page: Option<String>,
    /// The menu badges.
    #[serde(default)]
    pub badges: Vec<CaseBadge>,
}

/// A menu badge of a `notifications` case (D104): for an actor holding `see`, the number of
/// rows of the case resource inside the actor's scope that meet every condition (`0` is no
/// badge).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct CaseBadge {
    /// The menu entry id.
    pub id: String,
    /// The ability that puts the entry in the actor's menu.
    pub see: String,
    /// The conditions, all of them.
    #[serde(rename = "where", default)]
    pub conditions: Vec<CaseBadgeWhere>,
}

/// One condition of a badge: the row's `column` is one of `values`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct CaseBadgeWhere {
    /// The row column.
    pub column: String,
    /// The accepted values.
    #[serde(rename = "in")]
    pub values: Vec<Value>,
}

/// A loaded resource case (a SEC-1 access case that is not about sign-in: options, forms,
/// tables), replayed by [`run_resource_case`].
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ResourceCase {
    /// The case directory.
    pub dir: PathBuf,
    /// `case.json` `id`.
    pub id: String,
    /// `case.json`.
    pub case: Value,
    /// The actors of `actor.json`, by their name in the case.
    pub actors: BTreeMap<String, CaseActor>,
    /// `input.json`.
    pub input: Value,
    /// `input.json` `form`, when the case has one.
    pub form: Option<CaseForm>,
    /// `input.json` `resource`.
    pub resource: CaseResource,
    /// `input.json` `scope`, when the case has one.
    pub scope: Option<CaseScope>,
    /// `seed.sql` (SQLite).
    pub seed: String,
    /// `request.json` `steps`.
    pub steps: Vec<Value>,
    /// The inbox of a `notifications` case (D104).
    pub notifications: Option<CaseNotifications>,
    /// The palette of a `palette` case (D105).
    pub palette: Option<CasePalette>,
    /// The change log of a `changeLog` case (D249).
    pub change_log: Option<CaseChangeLog>,
}

impl ResourceCase {
    /// `case.json` `since` (D116): the spec minor that first required this case, such as
    /// `1.0.0`. A backend that claims "conforms to 1.N" passes every required case whose `since`
    /// is at most 1.N; `None` before the case carries one.
    #[must_use]
    pub fn since(&self) -> Option<&str> {
        self.case["since"].as_str()
    }

    /// Load the case in `dir`.
    ///
    /// # Panics
    ///
    /// When a file is missing or malformed, or the case is a sign-in case.
    #[must_use]
    #[track_caller]
    pub fn load(dir: impl AsRef<Path>) -> Self {
        let dir = dir.as_ref().to_path_buf();
        let case = read(&dir.join("case.json"));
        assert_ne!(
            case["subject"],
            "auth",
            "{}: a sign-in case: use run_auth_case",
            dir.display()
        );
        let id = case["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| panic!("{}: case.json has no id", dir.display()))
            .to_owned();
        let mut actors: BTreeMap<String, CaseActor> =
            serde_json::from_value(read(&dir.join("actor.json")))
                .unwrap_or_else(|error| panic!("{id}: actor.json: {error}"));
        for (name, actor) in &mut actors {
            actor.name_in_case.clone_from(name);
        }
        let input = read(&dir.join("input.json"));
        let form = input
            .get("form")
            .map(|form| serde_json::from_value(form.clone()))
            .transpose()
            .unwrap_or_else(|error| panic!("{id}: input.json form: {error}"));
        let change_log: Option<CaseChangeLog> = input
            .get("changeLog")
            .map(|log| serde_json::from_value(log.clone()))
            .transpose()
            .unwrap_or_else(|error| panic!("{id}: input.json changeLog: {error}"));
        assert_eq!(
            change_log.is_some(),
            case["subject"] == "changeLog",
            "{id}: input.json changeLog goes with the subject `changeLog` (D249)"
        );
        // A change-log case has no resource: the entries table stands in for it.
        let resource = match &change_log {
            Some(log) => CaseResource {
                name: "change-log".into(),
                table: log.table.clone(),
                key: "id".into(),
                label: None,
                updated_at: None,
                rest: BTreeMap::new(),
            },
            None => serde_json::from_value(input["resource"].clone())
                .unwrap_or_else(|error| panic!("{id}: input.json resource: {error}")),
        };
        let scope = input
            .get("scope")
            .map(|scope| serde_json::from_value(scope.clone()))
            .transpose()
            .unwrap_or_else(|error| panic!("{id}: input.json scope: {error}"));
        let notifications = input
            .get("notifications")
            .map(|notifications| serde_json::from_value(notifications.clone()))
            .transpose()
            .unwrap_or_else(|error| panic!("{id}: input.json notifications: {error}"));
        assert_eq!(
            notifications.is_some(),
            case["subject"] == "notifications",
            "{id}: input.json notifications goes with the subject `notifications` (D104)"
        );
        assert!(
            notifications.is_none() || case["clock"].is_string(),
            "{id}: a notifications case needs a clock (D104)"
        );
        let palette: Option<CasePalette> = input
            .get("palette")
            .map(|palette| serde_json::from_value(palette.clone()))
            .transpose()
            .unwrap_or_else(|error| panic!("{id}: input.json palette: {error}"));
        assert_eq!(
            palette.is_some(),
            case["subject"] == "palette",
            "{id}: input.json palette goes with the subject `palette` (D105)"
        );
        if let Some(palette) = &palette {
            assert!(
                palette
                    .min_length
                    .is_none_or(|length| (1..=10).contains(&length)),
                "{id}: palette minLength is 1 to 10"
            );
            assert!(
                palette
                    .page_size
                    .is_none_or(|size| (1..=50).contains(&size)),
                "{id}: palette pageSize is 1 to 50 (D148)"
            );
            assert!(
                input.get("scope").is_some(),
                "{id}: a palette case has a scope"
            );
        }
        let seed = std::fs::read_to_string(dir.join("seed.sql"))
            .unwrap_or_else(|error| panic!("{id}: seed.sql: {error}"));
        let steps = read(&dir.join("request.json"))["steps"]
            .as_array()
            .cloned()
            .unwrap_or_else(|| panic!("{id}: request.json has no steps"));
        assert!(!steps.is_empty(), "{id}: no steps");
        for step in &steps {
            assert!(
                step["id"].as_str().is_some_and(|step| !step.is_empty()),
                "{id}: a step without id"
            );
        }
        check_read_twins(&id, &case, &steps);
        Self {
            dir,
            id,
            case,
            actors,
            input,
            form,
            resource,
            scope,
            seed,
            steps,
            notifications,
            palette,
            change_log,
        }
    }

    /// The case clock.
    ///
    /// # Panics
    ///
    /// When `clock` is not an RFC 3339 instant.
    #[must_use]
    pub fn clock(&self) -> Timestamp {
        self.case["clock"]
            .as_str()
            .and_then(|clock| clock.parse().ok())
            .unwrap_or_else(|| panic!("{}: clock is not an instant", self.id))
    }

    /// The actors the case runs, in `case.json` order.
    #[must_use]
    pub fn case_actors(&self) -> Vec<&CaseActor> {
        self.case["actors"]
            .as_array()
            .filter(|names| !names.is_empty())
            .unwrap_or_else(|| panic!("{}: case.json names no actors", self.id))
            .iter()
            .filter_map(Value::as_str)
            .map(|name| {
                self.actors
                    .get(name)
                    .unwrap_or_else(|| panic!("{}: no actor `{name}`", self.id))
            })
            .collect()
    }
}

/// The application side of the resource cases: the backend test adapter. It builds the case's
/// form (its `async_select` fields over the case resource through `source`, D101), table or
/// page from `input.json` on its own builders, and serves them inside the case scope.
pub trait ResourceCaseBackend {
    /// A test application for `case`, with a fresh database holding `case.seed`.
    fn application(&self, case: &ResourceCase) -> impl Future<Output = Application>;

    /// A session of `actor` (the responses in order, whose cookies the runner keeps). The
    /// application must then answer as `actor`, with its abilities and attributes. Called again
    /// on a D126 `restart` for a new login session of the same actor: it must leave the earlier
    /// session alive (no logout, no rotation of the actor's other sessions), or a case that
    /// binds tokens to the login session passes for the wrong reason.
    fn sign_in(
        &self,
        app: &Application,
        case: &ResourceCase,
        actor: &CaseActor,
    ) -> impl Future<Output = Vec<TestResponse>>;

    /// D153: give `actor` (running, signed in) the roles, abilities and attributes of
    /// `profile`, through the application's own path for such a change (the call an
    /// administrator's change makes), writing the user store only: keep the actor's id, login
    /// session, cookies and CSRF token, and never touch sessions, signed-URL or handle stores
    /// or figure caches (a cache goes only where that path drops it in production). An
    /// application that ends a user's sessions on such a change has that switched off here.
    /// The default panics: a backend that runs such a case implements it.
    fn change_access(
        &self,
        app: &Application,
        case: &ResourceCase,
        actor: &CaseActor,
        profile: &CaseActor,
    ) -> impl Future<Output = ()> {
        let _ = (app, case);
        let message = format!(
            "the backend changes no access ({} becomes {})",
            actor.name_in_case, profile.name_in_case
        );
        async move { panic!("{message}") }
    }

    /// Validate `body` against `schema` (`options.schema.json` ...) with the spec's schemas at
    /// the pinned version.
    ///
    /// # Errors
    ///
    /// The schema errors, as text.
    fn validate(&self, schema: &str, body: &Value) -> Result<(), String>;

    /// The test server's own origin, as for [`CaseBackend::origin`].
    fn origin(&self) -> Option<&str> {
        None
    }

    /// Every row of `table` with exactly `columns`, each a JSON object (text, integer, real or
    /// `null`; a number and its decimal text compare equal), for a case whose expected files
    /// list `effects.db` (D104). The default panics:
    /// a backend that runs such a case reads its own database.
    fn table_rows(
        &self,
        app: &Application,
        table: &str,
        columns: &[String],
    ) -> impl Future<Output = Vec<Value>> {
        let _ = (app, columns);
        let table = table.to_owned();
        async move { panic!("the backend reads no effects (table `{table}`)") }
    }

    /// Every audit entry the application wrote during the replay, oldest first, each as its
    /// JSON object (`common.schema.json#/$defs/auditEntry`), for a case whose expected files
    /// list `effects.audit` (D139: the complete list, in order). The default panics: a
    /// backend that runs such a case reads its own audit log.
    fn audit_entries(&self, app: &Application) -> impl Future<Output = Vec<Value>> {
        let _ = app;
        async { panic!("the backend reads no audit log") }
    }
}

/// Replay the resource case in `dir` (D101 `access/options-scope` and later SEC-1 cases)
/// against `backend`, once per actor in a fresh application, and panic with every difference
/// from `expected.<actor>.protocol.json` and every value the case's `leaks` name for that actor.
/// A step under `/_xk/` without `headers` is a plain-JSON call with `X-Xitekit: 1`; a step
/// with `headers` sends exactly those; bodies are compared whole (`ignore` pointers aside).
///
/// # Panics
///
/// When an answer differs, a leak value comes back, or the case files are broken.
pub async fn run_resource_case(backend: &impl ResourceCaseBackend, dir: impl AsRef<Path>) {
    assert_case_files(&ResourceChecks(backend), dir.as_ref());
    let case = ResourceCase::load(dir);
    let mut problems = Vec::new();
    for actor in case.case_actors() {
        let expected = expected_steps(&case.id, &case.dir, &actor.name_in_case, &case.steps);
        let app = backend.application(&case).await;
        let seeded = seeded_rows(backend, &app, &case, &actor.name_in_case).await;
        let clock = case.clock();
        app.travel_to(clock);
        let mut jar = Jar::default();
        if case.case["session"] != "guest" {
            for response in backend.sign_in(&app, &case, actor).await {
                jar.take(&response);
            }
            app.travel_to(clock);
        }
        // D151: another actor's own login session, set up afresh for each running actor.
        let sign_in_as = |name: &str| {
            let other = case
                .actors
                .get(name)
                .unwrap_or_else(|| panic!("{}: `as` names no actor `{name}`", case.id));
            Box::pin(backend.sign_in(&app, &case, other))
                as Pin<Box<dyn Future<Output = Vec<TestResponse>> + '_>>
        };
        // D153: the running actor's access becomes another profile's; its session stays.
        let change_access = |name: &str| {
            let profile = case
                .actors
                .get(name)
                .unwrap_or_else(|| panic!("{}: `becomes` names no actor `{name}`", case.id));
            Box::pin(backend.change_access(&app, &case, actor, profile))
                as Pin<Box<dyn Future<Output = ()> + '_>>
        };
        // D126 item 4: a new login session of the same actor; the old one stays alive.
        let sign_in_again = || {
            Box::pin(backend.sign_in(&app, &case, actor))
                as Pin<Box<dyn Future<Output = Vec<TestResponse>> + '_>>
        };
        let replay = Replay {
            checks: &ResourceChecks(backend),
            dir: &case.dir,
            case_id: &case.id,
            case: &case.case,
            steps: &case.steps,
            expected: &expected,
            clock,
            // A guest case has no actor session to start again: a restart only drops cookies.
            restart: if case.case["session"] == "guest" {
                Restart::DropAll
            } else {
                Restart::SignInAgain(&sign_in_again)
            },
            signed_media: case.input["media"]["signed"].is_object(),
            table_page: match case.case["subject"].as_str() {
                Some("table") => case.input["table"]["url"].as_str(),
                // D249: the list URL answers the plain-JSON data call too.
                Some("changeLog") => case.input["changeLog"]["url"].as_str(),
                _ => None,
            },
            remember_device: None,
            device_of: None,
            change_account: None,
            sign_in_as: Some(&sign_in_as),
            change_access: Some(&change_access),
            mail: None,
            idle_session: case.input.get("idleSession").is_some(),
            sign_out: case
                .input
                .pointer("/signOut/endpoint")
                .and_then(Value::as_str),
            codes_sent: None,
        };
        let mut found = replay.run(&app, actor, jar).await;
        found.extend(effects_problems(backend, &app, &case, &actor.name_in_case, &seeded).await);
        problems.extend(
            found
                .into_iter()
                .map(|problem| format!("{}: {problem}", actor.name_in_case)),
        );
    }
    assert!(
        problems.is_empty(),
        "{}",
        report(&case.id, &case.case, &problems)
    );
}

/// How the database after the replay differs from `effects.db` of the actor's expected file
/// (D104): each listed table holds the listed rows, with the listed columns, in any order, and
/// its other rows as seeded.
/// The rows of each `effects.db` table right after seeding, on the listed columns: what the
/// rows a case does not list must still hold after the replay.
async fn seeded_rows(
    backend: &impl ResourceCaseBackend,
    app: &Application,
    case: &ResourceCase,
    actor: &str,
) -> BTreeMap<String, Vec<Value>> {
    let expected = read(&case.dir.join(format!("expected.{actor}.protocol.json")));
    let mut seeded = BTreeMap::new();
    for (table, listed) in db_effects(&case.id, &expected).into_iter().flatten() {
        let (_, columns) = listed_rows(&case.id, table, listed);
        seeded.insert(
            table.clone(),
            backend.table_rows(app, table, &columns).await,
        );
    }
    seeded
}

/// How the rows `effects.db` does not list differ from the seed: `case-protocol.schema.json`
/// compares the listed rows only, so every other row must be as seeded (on the listed
/// columns) and no row may appear that the seed did not hold.
fn unlisted_problems(
    table: &str,
    want: &[&serde_json::Map<String, Value>],
    seeded: &[Value],
    got: &[Value],
) -> Vec<String> {
    let mut problems = Vec::new();
    for row in got {
        let id = &row["id"];
        if want.iter().any(|listed| same_value(&listed["id"], id)) {
            continue;
        }
        match seeded.iter().find(|seed| same_value(&seed["id"], id)) {
            None => problems.push(format!("effects: {table} has an unseeded row {id}")),
            Some(seed) if seed != row => problems.push(format!(
                "effects: {table} row {id} changed: {row}, seeded {seed}"
            )),
            Some(_) => {}
        }
    }
    problems
}

async fn effects_problems(
    backend: &impl ResourceCaseBackend,
    app: &Application,
    case: &ResourceCase,
    actor: &str,
    seeded: &BTreeMap<String, Vec<Value>>,
) -> Vec<String> {
    let expected = read(&case.dir.join(format!("expected.{actor}.protocol.json")));
    let mut problems = Vec::new();
    if expected.pointer("/effects/sms").is_some() {
        problems.push("effects.sms: the resource runner records no messages".to_owned());
    }
    if expected.pointer("/effects/mail").is_some() {
        problems.push("effects.mail: the resource runner records no mail".to_owned());
    }
    if let Some(audit) = expected.pointer("/effects/audit") {
        let got = Value::from(backend.audit_entries(app).await);
        if &got != audit {
            problems.push(format!(
                "effects: the audit log holds {got}, expected {audit}"
            ));
        }
    }
    let Some(tables) = db_effects(&case.id, &expected) else {
        problems.extend(match &case.notifications {
            Some(inbox) => vec![format!(
                "{}: expected.{actor}.protocol.json lists no effects.db.{} (D104)",
                case.id, inbox.table
            )],
            None => Vec::new(),
        });
        return problems;
    };
    if let Some(inbox) = &case.notifications
        && (tables.len() != 1 || !tables.contains_key(&inbox.table))
    {
        problems.push(format!(
            "effects.db must list exactly the `{}` table (D104)",
            inbox.table
        ));
    }
    for (table, listed) in tables {
        let (want, columns) = listed_rows(&case.id, table, listed);
        let mut got = backend.table_rows(app, table, &columns).await;
        problems.extend(unlisted_problems(
            table,
            &want,
            seeded.get(table).map_or(&[][..], Vec::as_slice),
            &got,
        ));
        got.retain(|row| {
            want.iter()
                .any(|listed| same_value(&listed["id"], &row["id"]))
        });
        problems.extend(rows_problems(
            table,
            &want,
            &got,
            &repeater_columns(case, table),
        ));
    }
    problems
}

/// How `got` differs from `want`: rows matched by `id`, each compared on its own listed
/// columns; a row missing on either side is a difference. A number and its decimal text are
/// the same value (a text key column reads as text).
fn same_value(a: &Value, b: &Value) -> bool {
    a == b
        || match (a, b) {
            (Value::Number(number), Value::String(text))
            | (Value::String(text), Value::Number(number)) => number.to_string() == *text,
            _ => false,
        }
}

/// D142: the columns of `table` that hold a top-level repeater of the case form as JSON text
/// (the case DSL stores no repeater inside a group).
fn repeater_columns<'c>(case: &'c ResourceCase, table: &str) -> Vec<&'c str> {
    if case.resource.table != table {
        return Vec::new();
    }
    case.form
        .iter()
        .flat_map(|form| &form.fields)
        .filter(|field| field.field_type == "repeater")
        .map(|field| field.name.as_str())
        .collect()
}

/// `a` and `b` as `same_value`, or both JSON text of the same list (D142).
fn same_json(a: &Value, b: &Value) -> bool {
    let parse = |value: &Value| {
        value
            .as_str()
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .filter(Value::is_array)
    };
    same_value(a, b) || matches!((parse(a), parse(b)), (Some(a), Some(b)) if a == b)
}

fn rows_problems(
    table: &str,
    want: &[&serde_json::Map<String, Value>],
    got: &[Value],
    json_columns: &[&str],
) -> Vec<String> {
    let same = same_value;
    let mut problems = Vec::new();
    if want.len() != got.len() {
        problems.push(format!(
            "effects: {table} has {} rows, expected {}",
            got.len(),
            want.len()
        ));
    }
    for row in want {
        let id = &row["id"];
        let Some(actual) = got.iter().find(|actual| same(&actual["id"], id)) else {
            problems.push(format!("effects: {table} has no row {id}"));
            continue;
        };
        for (column, value) in *row {
            let equal = if json_columns.contains(&column.as_str()) {
                same_json(&actual[column], value)
            } else {
                same(&actual[column], value)
            };
            if !equal {
                problems.push(format!(
                    "effects: {table} row {id}: {column} {}, expected {value}",
                    actual[column]
                ));
            }
        }
    }
    problems
}

/// D177: the page's own title, from each of its sources cleaned as D125 item 2 (`head.title`,
/// the last shared, payload and form page breadcrumb, the payload title), checked against
/// `want`, so the
/// answer passes whichever source a renderer prefers. A page with none conforms: its document
/// title is then the dictionary title.
fn page_title_problems(id: &str, page: &Value, want: &str) -> Vec<String> {
    let text = |pointer: &str| page.pointer(pointer).and_then(Value::as_str);
    let last = |pointer: &str| {
        page.pointer(pointer)
            .and_then(Value::as_array)
            .and_then(|crumbs| crumbs.last())
            .and_then(|crumb| crumb["title"].as_str())
    };
    [
        ("props.xk.head.title", text("/props/xk/head/title")),
        (
            "props.xk.page.breadcrumbs",
            last("/props/xk/page/breadcrumbs"),
        ),
        (
            "props.schema.breadcrumbs",
            last("/props/schema/breadcrumbs"),
        ),
        (
            "props.schema.page.breadcrumbs",
            last("/props/schema/page/breadcrumbs"),
        ),
        ("props.schema.title", text("/props/schema/title")),
    ]
    .into_iter()
    .filter_map(|(source, value)| {
        let title = xitekit_core::head_text(value?, xitekit_core::MAX_HEAD_TITLE)?;
        (title != want)
            .then(|| format!("{id}: the page title {title:?} from {source} is not {want:?} (D177)"))
    })
    .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn asked_range_computes_suffix_and_open_ended_ranges() {
        use super::asked_range;
        assert_eq!(asked_range("bytes=0-9", 70), Some((0, 9)));
        assert_eq!(asked_range("bytes=60-1000", 70), Some((60, 1000)));
        assert_eq!(asked_range("bytes=-10", 70), Some((60, 69)));
        assert_eq!(asked_range("bytes=-100", 70), Some((0, 69)));
        assert_eq!(asked_range("bytes=60-", 70), Some((60, 69)));
        for none in [
            "bytes=-0",
            "bytes=70-",
            "bytes=-",
            "bytes=0-1,5-6",
            "bytes=1234567-",
        ] {
            assert_eq!(asked_range(none, 70), None, "{none}");
        }
        assert_eq!(asked_range("bytes=-5", 0), None);
    }

    use super::{
        Answer, Checks, Placeholders, body_problems, captured_value, case_files_problems,
        digit_leak, head_as_problems, is_page_visit, multipart_body, nonces_in,
        page_title_problems, strip_ignored, synthetic_file, table_defaults, unlisted_problems,
        validator_problems,
    };
    use serde_json::{Value, json};

    #[test]
    fn the_challenge_head_is_the_login_head_but_its_title_d196() {
        let page = |head: Value| Answer {
            status: 200,
            location: None,
            body: Ok(json!({ "component": "Xitekit", "props": { "xk": { "head": head } } })),
            cookies: Vec::new(),
            identifier: None,
        };
        let login = page(json!({ "appName": "Acme", "title": "Sign in" }));
        let same = page(json!({ "appName": "Acme", "title": "Two-factor authentication" }));
        assert!(head_as_problems("c", "l", &same, Some(&login)).is_empty());
        let described = page(json!({ "appName": "Acme", "description": "Account 3" }));
        let problems = head_as_problems("c", "l", &described, Some(&login));
        assert!(problems[0].starts_with("c: head unlike l's without its title (D196)"));
        let renamed = page(json!({ "appName": "Account 3" }));
        assert_eq!(head_as_problems("c", "l", &renamed, Some(&login)).len(), 1);
        let login_described = page(json!({ "appName": "Acme", "description": "Sign in" }));
        assert_eq!(
            head_as_problems("c", "l", &same, Some(&login_described)).len(),
            1
        );
        let colour =
            |dark: &str| page(json!({ "appName": "Acme", "themeColor": { "dark": dark } }));
        assert_eq!(
            head_as_problems("c", "l", &colour("#000"), Some(&colour("#111"))).len(),
            1
        );
        assert!(head_as_problems("c", "l", &colour("#000"), Some(&colour("#000"))).is_empty());
        let headless = Answer {
            status: 200,
            location: None,
            body: Ok(json!({ "component": "Xitekit", "props": { "xk": {} } })),
            cookies: Vec::new(),
            identifier: None,
        };
        assert_eq!(
            head_as_problems("c", "l", &headless, Some(&headless)),
            ["c: no props.xk.head to compare with l's (D196)"]
        );
        assert_eq!(
            head_as_problems("c", "l", &same, None),
            ["c: headAs l was not answered"]
        );
    }

    #[test]
    fn every_source_of_the_page_title_is_compared_d177() {
        let want = "Two-factor authentication";
        let page = |props: Value| json!({ "component": "Xitekit", "props": props });
        // None of them: the dictionary title, which conforms.
        let bare = page(json!({ "xk": { "head": { "appName": "Acme" } }, "schema": {} }));
        assert!(page_title_problems("s", &bare, want).is_empty());
        // The preset title, cleaned as D125 item 2, from head and payload alike.
        let preset = page(json!({
            "xk": { "head": { "title": " Two-factor\u{2028}authentication " } },
            "schema": { "title": "Two-factor   authentication" },
        }));
        assert_eq!(
            page_title_problems("s", &preset, "Two-factor authentication"),
            Vec::<String>::new()
        );
        // A blank source is absent; any other one must match, whichever a renderer prefers.
        // A non-string or blank last entry is absent, even when an earlier crumb differs.
        let absent = page(json!({
            "xk": { "head": { "title": 7 }, "page": { "breadcrumbs": [] } },
            "schema": { "breadcrumbs": [{ "title": "Member User" }, { "title": "\u{feff} " }] },
        }));
        assert!(page_title_problems("s", &absent, want).is_empty());
        // Two sources off, two problems.
        let both = page(json!({
            "xk": { "head": { "title": "Member User" } },
            "schema": { "title": "Member User" },
        }));
        assert_eq!(page_title_problems("s", &both, want).len(), 2);
        for props in [
            json!({ "xk": { "head": { "title": "Code for Member User" } } }),
            json!({ "schema": { "breadcrumbs": [{ "title": "Member User" }] } }),
            json!({ "xk": { "head": { "title": "  " }, "page": { "breadcrumbs": [{ "title": "Two-factor authentication" }, { "title": "Member User" }] } } }),
            json!({ "xk": { "head": { "title": want } }, "schema": { "page": { "breadcrumbs": [{ "title": "Member User" }] } } }),
            json!({ "xk": { "head": { "title": want } }, "schema": { "title": "Member User" } }),
        ] {
            let problems = page_title_problems("s", &page(props.clone()), want);
            assert_eq!(problems.len(), 1, "{props}");
            assert!(problems[0].contains("Member User"), "{problems:?}");
        }
    }

    #[test]
    fn nonces_are_read_once_per_answer_from_every_csp_line() {
        let lines = [
            "script-src 'self' 'nonce-abc123'; style-src 'NONCE-abc123' 'nonce-def456'",
            "default-src 'self'; script-src 'nonce-ghi789', 'nonce-'",
        ];
        let nonces: Vec<String> = nonces_in(lines.into_iter()).into_iter().collect();
        assert_eq!(nonces, ["abc123", "def456", "ghi789"]);
    }

    /// A validator that refuses only `{"unknown": ..}` documents.
    struct Refuses;

    impl Checks for Refuses {
        fn validate(&self, _schema: &str, body: &Value) -> Result<(), String> {
            if body.get("unknown").is_some() || body.get("xkUnknownKey").is_some() {
                Err("unknown key".to_owned())
            } else {
                Ok(())
            }
        }

        fn origin(&self) -> Option<&str> {
            None
        }
    }

    struct AcceptsAll;

    impl Checks for AcceptsAll {
        fn validate(&self, _schema: &str, _body: &Value) -> Result<(), String> {
            Ok(())
        }

        fn origin(&self) -> Option<&str> {
            None
        }
    }

    fn case_dir(files: &[(&str, Value)]) -> tempfile::TempDir {
        let dir = tempfile::TempDir::new().unwrap();
        let mut all = vec![
            ("case.json", json!({"actors": ["a"]})),
            ("input.json", json!({})),
            ("actor.json", json!({})),
            (
                "request.json",
                json!({"steps": [{"id": "one"}, {"id": "two"}]}),
            ),
            (
                "expected.a.protocol.json",
                json!({"steps": [{"id": "one"}, {"id": "two"}]}),
            ),
        ];
        for (name, value) in files {
            all.retain(|(existing, _)| existing != name);
            all.push((name, value.clone()));
        }
        for (name, value) in all {
            std::fs::write(dir.path().join(name), value.to_string()).unwrap();
        }
        dir
    }

    #[test]
    fn case_files_are_checked_before_running_d139() {
        assert!(case_files_problems(&Refuses, case_dir(&[]).path()).is_empty());
        for (name, bad) in [
            ("case.json", json!({"actors": ["a"], "unknown": 1})),
            ("actor.json", json!({"unknown": 1})),
            (
                "request.json",
                json!({"steps": [{"id": "one"}, {"id": "two"}], "unknown": 1}),
            ),
            (
                "expected.a.protocol.json",
                json!({"steps": [], "unknown": 1}),
            ),
        ] {
            let problems = case_files_problems(&Refuses, case_dir(&[(name, bad)]).path());
            assert!(
                problems.iter().any(|problem| problem.starts_with(name)),
                "{name}: {problems:?}"
            );
        }
        let misaligned = json!({"steps": [{"id": "two"}, {"id": "one"}]});
        let problems = case_files_problems(
            &Refuses,
            case_dir(&[("expected.a.protocol.json", misaligned)]).path(),
        );
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("do not align"))
        );
        let stray = json!({"steps": [{"id": "one"}, {"id": "two"}]});
        let problems = case_files_problems(
            &Refuses,
            case_dir(&[("expected.b.protocol.json", stray)]).path(),
        );
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("`b` is not an actor"))
        );
        let dir = case_dir(&[]);
        std::fs::remove_file(dir.path().join("expected.a.protocol.json")).unwrap();
        let problems = case_files_problems(&Refuses, dir.path());
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("is missing"))
        );
    }

    #[test]
    fn a_validator_that_accepts_unknown_keys_is_refused_d139() {
        assert!(validator_problems(&Refuses).is_empty());
        assert_eq!(validator_problems(&AcceptsAll).len(), 5);
    }

    fn placeholders(captured: &[(&str, Value)]) -> Placeholders {
        let mut placeholders = Placeholders::new(
            "case",
            &json!({"vars": {"token": "never-issued", "link": "/admin/none", "key": "0"}}),
        );
        for (name, value) in captured {
            placeholders
                .captured
                .insert((*name).to_owned(), value.clone());
        }
        placeholders
    }

    #[test]
    fn placeholders_fill_once_encode_urls_and_keep_types() {
        let fallback = placeholders(&[]);
        let step = json!({
            "id": "s", "method": "POST", "url": "/_xk/x?t={{token}}&k={{key}}",
            "headers": {"X-Xitekit-Parent": "{{token}}"},
            "body": {"token": "{{token}}", "key": "{{key}}", "text": "a {{token}} b"},
        });
        let filled = fallback.step(&step).unwrap();
        assert_eq!(filled["url"], "/_xk/x?t=never-issued&k=0");
        assert_eq!(filled["body"]["key"], "0");

        // A captured value wins; inside a URL it is encoded, inserted text is not rescanned,
        // and a whole-string body placeholder keeps the JSON type.
        let captured = placeholders(&[("token", json!("a b/{{key}}")), ("key", json!(42))]);
        let filled = captured.step(&step).unwrap();
        assert_eq!(filled["url"], "/_xk/x?t=a%20b%2F%7B%7Bkey%7D%7D&k=42");
        assert_eq!(filled["headers"]["X-Xitekit-Parent"], "a b/{{key}}");
        assert_eq!(filled["body"]["token"], "a b/{{key}}");
        assert_eq!(filled["body"]["key"], 42);
        assert_eq!(filled["body"]["text"], "a a b/{{key}} b");

        // A whole-URL placeholder is inserted raw and must be a page link outside /_xk/.
        let link = json!({"id": "s", "method": "GET", "url": "{{link}}"});
        assert_eq!(fallback.step(&link).unwrap()["url"], "/admin/none");
        for bad in [
            "/_xk/form/x",
            "//evil.example/x",
            "https://evil.example",
            "/a/../b",
            "/%5Fxk/form/x",
            "/%5fxk",
            "/_xk",
        ] {
            let refused = placeholders(&[("link", json!(bad))]).step(&link);
            assert!(refused.is_err(), "{bad}");
        }
        // A header value must stay visible ASCII.
        let header = placeholders(&[("token", json!("caf\u{e9}"))]).step(&step);
        assert!(header.unwrap_err().contains("visible ASCII"));
    }

    #[test]
    fn distinct_created_secrets_pass_d160() {
        let earlier = vec!["k7Qx9mPa2LrTw4Vb".to_owned()];
        let submitted = vec![
            "Deploy key".to_owned(),
            "Backup key".to_owned(),
            "4".to_owned(),
        ];
        assert!(
            secret_capture_problems("Zt4wNc8bVy1Hq0Ls", Some("4"), &earlier, &submitted).is_empty()
        );
        // A short key or value is not looked for inside a random secret.
        assert!(
            secret_capture_problems("a3b3c3d3e3f3g3h3", Some("3"), &[], &["ab".to_owned()])
                .is_empty()
        );
    }

    #[test]
    fn a_repeated_or_derived_created_secret_fails_d160() {
        let earlier = vec!["k7Qx9mPa2LrTw4Vb".to_owned()];
        assert_eq!(
            secret_capture_problems("k7Qx9mPa2LrTw4Vb", None, &earlier, &[]),
            ["equals an earlier created secret"]
        );
        assert_eq!(
            secret_capture_problems("K7QX9MPA2LRTW4VB", None, &earlier, &[]),
            ["equals an earlier created secret"]
        );
        // One secret inside another, either way round.
        for inside in ["pre-k7Qx9mPa2LrTw4Vb", "Qx9m"] {
            assert_eq!(
                secret_capture_problems(inside, None, &earlier, &[]),
                ["and an earlier created secret hold one another"]
            );
        }
        let submitted = vec!["Deploy key".to_owned()];
        for derived in [
            "Deploy key-0001aa",
            "DEPLOY KEY-0001aa",
            "deploykey0001aaaa",
        ] {
            let problems = secret_capture_problems(derived, None, &[], &submitted);
            assert!(
                problems.contains(&"holds a submitted value".to_owned()),
                "{derived}: {problems:?}"
            );
        }
        assert_eq!(
            secret_capture_problems("1234", Some("1234"), &[], &[]),
            ["holds the created key"]
        );
        assert_eq!(
            secret_capture_problems("key-10045-xxxxxxx", Some("10045"), &[], &[]),
            ["holds the created key"]
        );
    }

    #[test]
    fn submitted_values_come_from_body_and_multipart_d160() {
        let step = serde_json::json!({
            "body": {"values": {"name": " Deploy key ", "blank": " ", "n": 12345, "list": ["a"]}},
            "multipart": {"fields": {"note": "Field text"}}
        });
        let mut strings = step_strings(&step);
        strings.sort();
        assert_eq!(strings, ["12345", "Deploy key", "Field text", "a"]);
    }

    #[test]
    fn captured_secrets_follow_the_capture_order_d160() {
        let expected = serde_json::json!({"capture": {"a": "/model/key", "b": "/secret/value"}});
        let captured = [serde_json::json!(3), serde_json::json!("k7Qx9mPa2LrTw4Vb")];
        assert_eq!(
            captured_secrets(&expected, &captured),
            [serde_json::json!("k7Qx9mPa2LrTw4Vb")]
        );
    }

    #[test]
    fn captures_take_non_empty_strings_safe_integers_and_one_header() {
        let body = json!({"s": "abc", "e": "", "i": 9_007_199_254_740_991_i64,
            "big": 9_007_199_254_740_992_i64, "f": 1.5, "b": true, "o": {}, "n": null});
        assert_eq!(captured_value("/s", Some(&body), &[]), Some(json!("abc")));
        assert_eq!(
            captured_value("/i", Some(&body), &[]),
            Some(json!(9_007_199_254_740_991_i64))
        );
        for refused in ["/e", "/big", "/f", "/b", "/o", "/n", "/missing"] {
            assert_eq!(captured_value(refused, Some(&body), &[]), None, "{refused}");
        }
        assert_eq!(captured_value("/s", None, &[]), None);
        assert_eq!(
            captured_value("header:X-K", None, &[Some("v")]),
            Some(json!("v"))
        );
        assert_eq!(captured_value("header:X-K", None, &[]), None);
        assert_eq!(
            captured_value("header:X-K", None, &[Some("v"), Some("w")]),
            None
        );
        assert_eq!(captured_value("header:X-K", None, &[None]), None);
        assert_eq!(captured_value("header:X-K", None, &[Some("")]), None);
    }

    /// D151: the running actor sends the value an `as` step captured into the shared store,
    /// and never the `vars` fallback of such a name.
    #[test]
    fn a_value_captured_by_an_as_step_is_sent_never_its_fallback_d151() {
        let step = json!({"id": "use", "method": "POST", "url": "/_xk/x",
            "body": {"token": "{{token}}"}});
        let mut store = placeholders(&[]);
        store.from_others.insert("token".to_owned());
        let refused = store.step(&step).unwrap_err();
        assert!(refused.contains("fallback is never sent"), "{refused}");
        store
            .captured
            .insert("token".to_owned(), json!("issued-to-peer"));
        assert_eq!(
            store.step(&step).unwrap()["body"]["token"],
            "issued-to-peer"
        );
        // A name no `as` step captures still falls back.
        let own = json!({"id": "own", "method": "GET", "url": "/_xk/x?k={{key}}"});
        assert_eq!(store.step(&own).unwrap()["url"], "/_xk/x?k=0");
    }

    #[test]
    #[should_panic(expected = "not in vars")]
    fn an_undeclared_placeholder_breaks_the_case() {
        let _ = placeholders(&[]).step(&json!({"id": "s", "url": "/x?{{other}}"}));
    }

    #[test]
    #[should_panic(expected = "malformed placeholder")]
    fn a_malformed_placeholder_breaks_the_case() {
        let _ = placeholders(&[]).step(&json!({"id": "s", "url": "/x?{{Bad}}"}));
    }

    /// D133: the spec's strict CSP vectors (`fixtures/csp/strict`).
    #[test]
    fn the_strict_csp_rule_follows_the_vectors() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../vendor/xitekit-spec/fixtures/csp/strict/case.json");
        let case: Value =
            serde_json::from_str(&std::fs::read_to_string(path).expect("the vectors"))
                .expect("JSON");
        let vectors = case["vectors"].as_array().expect("vectors");
        assert!(vectors.len() > 10);
        for vector in vectors {
            let input = vector["input"].as_str().expect("input");
            let problems = super::csp_strict_problems(input);
            assert_eq!(
                problems.is_empty(),
                vector["expected"] == true,
                "{input}: {problems:?} ({})",
                vector["note"]
            );
        }
    }

    /// D174: the spec's twin cookie name vectors (`fixtures/cookies/twin-names`).
    #[test]
    fn twin_cookie_names_follow_the_vectors() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../vendor/xitekit-spec/fixtures/cookies/twin-names/case.json");
        let case: Value =
            serde_json::from_str(&std::fs::read_to_string(path).expect("the vectors"))
                .expect("JSON");
        let vectors = case["vectors"].as_array().expect("vectors");
        assert!(vectors.len() > 10);
        for vector in vectors {
            let lines: Vec<String> = vector["input"]["setCookie"]
                .as_array()
                .expect("setCookie")
                .iter()
                .map(|line| line.as_str().expect("a line").to_owned())
                .collect();
            let now: Timestamp = vector["input"]["now"]
                .as_str()
                .and_then(|now| now.parse().ok())
                .expect("now");
            let want: Vec<String> =
                serde_json::from_value(vector["expected"].clone()).expect("expected names");
            assert_eq!(
                super::twin_cookie_names(&lines, now),
                want,
                "{}",
                vector["note"]
            );
        }
    }

    /// D135: the spec's strict `Set-Cookie` vectors (`fixtures/cookies/strict`).
    #[test]
    fn the_strict_cookie_rule_follows_the_vectors() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../vendor/xitekit-spec/fixtures/cookies/strict/case.json");
        let case: Value =
            serde_json::from_str(&std::fs::read_to_string(path).expect("the vectors"))
                .expect("JSON");
        let vectors = case["vectors"].as_array().expect("vectors");
        assert!(vectors.len() > 10);
        for vector in vectors {
            let lines: Vec<String> = vector["input"]["setCookie"]
                .as_array()
                .expect("setCookie")
                .iter()
                .map(|line| line.as_str().expect("a line").to_owned())
                .collect();
            let now: Timestamp = vector["input"]["now"]
                .as_str()
                .and_then(|now| now.parse().ok())
                .expect("now");
            let problems = super::set_cookies_strict_problems(
                &lines,
                now,
                vector["input"]["deviceCookie"].as_str(),
            );
            assert_eq!(
                problems.is_empty(),
                vector["expected"] == true,
                "{lines:?}: {problems:?} ({})",
                vector["note"]
            );
        }
    }

    /// A placeholder clear (`deleted; Max-Age=0`) is a clear, so it never replaces the device
    /// cookie the runner keeps.
    #[test]
    fn a_placeholder_clear_is_a_clear() {
        let now: Timestamp = "2026-12-06T12:00:00Z".parse().unwrap();
        for line in [
            "__Host-xk_device=deleted; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age=0",
            "__Host-xk_device=deleted; Path=/; Expires=Thu, 01 Jan 1970 00:00:00 GMT",
            "__Host-xk_device=; Path=/",
        ] {
            assert!(super::SetCookie::parse(line).clears(now), "{line}");
        }
        let issued = "__Host-xk_device=q7Zr2mVb8Kx4Lp9Wd3Ns6Ty1; Path=/; Max-Age=86400";
        assert!(!super::SetCookie::parse(issued).clears(now));
    }

    #[test]
    fn the_remember_device_rule_follows_the_vectors() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../vendor/xitekit-spec/fixtures/cookies/remember-device/case.json");
        let case: Value =
            serde_json::from_str(&std::fs::read_to_string(path).expect("the vectors"))
                .expect("JSON");
        let vectors = case["vectors"].as_array().expect("vectors");
        assert!(vectors.len() > 10);
        for vector in vectors {
            let input = &vector["input"];
            let lines: Vec<String> = input["setCookie"]
                .as_array()
                .expect("setCookie")
                .iter()
                .map(|line| line.as_str().expect("a line").to_owned())
                .collect();
            let now: Timestamp = input["now"]
                .as_str()
                .and_then(|now| now.parse().ok())
                .expect("now");
            let device = &input["device"];
            let problems = super::remember_device_problems(
                &lines,
                now,
                device["cookie"].as_str().expect("cookie"),
                u32::try_from(device["maxDays"].as_u64().expect("maxDays")).expect("days"),
                device["issued"] == true,
            );
            assert_eq!(
                problems.is_empty(),
                vector["expected"] == true,
                "{lines:?}: {problems:?} ({})",
                vector["note"]
            );
        }
    }

    #[test]
    fn synthetic_files_follow_the_fixtures_doc() {
        use base64::Engine;
        let png = base64::engine::general_purpose::STANDARD
            .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==")
            .unwrap();
        assert_eq!(synthetic_file("png", None), png);
        assert_eq!(png.len(), 70);
        let padded = synthetic_file("png", Some(100));
        assert_eq!(&padded[..70], &png[..]);
        assert!(padded[70..].iter().all(|byte| *byte == 0));
        assert_eq!(synthetic_file("text", None), b"xitekit synthetic file\n");
        let text = synthetic_file("text", Some(50));
        assert_eq!(
            &text[..],
            b"xitekit synthetic file\nxitekit synthetic file\nxite"
        );
        assert_eq!(synthetic_file("text", Some(3)), b"xit");
        let svg = synthetic_file("svg-script", Some(80));
        assert!(svg.starts_with(b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>"));
        assert!(svg[..72].ends_with(b"</svg>\n"));
        assert!(svg[72..].iter().all(|byte| *byte == b' '));
        assert_eq!(svg.len(), 80);
        assert_eq!(
            synthetic_file("html", None),
            b"<!doctype html><script>alert(1)</script>\n"
        );
    }

    #[test]
    fn multipart_bodies_send_fields_then_parts_as_declared() {
        let (content_type, body) = multipart_body(&json!({
            "fields": {"field": "avatar"},
            "parts": [
                {"name": "file", "filename": "a.png", "mime": "image/png", "kind": "html"},
                {"name": "other", "filename": "b.txt", "kind": "text", "size": 4},
            ],
        }));
        let boundary = content_type
            .strip_prefix("multipart/form-data; boundary=")
            .unwrap();
        let text = String::from_utf8(body).unwrap();
        assert_eq!(
            text,
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"field\"\r\n\r\navatar\r\n\
                 --{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.png\"\r\n\
                 Content-Type: image/png\r\n\r\n<!doctype html><script>alert(1)</script>\n\r\n\
                 --{boundary}\r\nContent-Disposition: form-data; name=\"other\"; filename=\"b.txt\"\r\n\
                 \r\nxite\r\n--{boundary}--\r\n"
            )
        );
    }

    #[test]
    fn access_cases_carry_since() {
        let access = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../vendor/xitekit-spec/fixtures/access");
        let auth = super::AuthCase::load(access.join("account-enumeration"));
        assert_eq!(auth.since(), Some("1.0.0"));
        let resource = super::ResourceCase::load(access.join("options-scope"));
        assert_eq!(resource.since(), Some("1.0.0"));
        // Every required case is the 1.0 baseline (D116 item 3), grown since by steps, but
        // `two-factor-shared-lock` (D191), `signed-media-cells` (D210),
        // `signed-media-blocks` (D211), `detail-sections` (D212), `password-change` (D236) and
        // `column-hidden-stack-child` (XIT-515), `table-export` (D245), `table-views` (D246) and `change-log` (D249), added since with the spec minor they
        // first shipped in (a repin must not move them);
        // the optional
        // `login-throttle` (D178) carries no `since`.
        let mut carried = 0;
        for entry in std::fs::read_dir(access).unwrap().flatten() {
            let case = super::read(&entry.path().join("case.json"));
            if entry.file_name() == "login-throttle" {
                assert!(case.get("since").is_none(), "{}", entry.path().display());
                continue;
            }
            let since = match entry.file_name().to_str().unwrap_or_default() {
                "two-factor-shared-lock"
                | "signed-media-cells"
                | "signed-media-blocks"
                | "detail-sections"
                | "password-change" => "1.4.0",
                "column-hidden-stack-child" => "1.5.0",
                "table-export" | "table-views" => "1.7.0",
                "change-log" => "1.9.0",
                _ => "1.0.0",
            };
            assert_eq!(case["since"], since, "{}", entry.path().display());
            carried += 1;
        }
        assert!(carried >= 30, "only {carried} access cases");
    }

    use super::*;

    #[test]
    fn a_restart_keeps_only_persistent_cookies() {
        let mut jar = Jar::default();
        for (name, value, persistent) in [("session", "s1", false), ("remember_web", "r1", true)] {
            jar.cookies.push(JarCookie {
                name: name.into(),
                value: value.into(),
                persistent,
            });
        }
        assert_eq!(jar.header().as_deref(), Some("session=s1; remember_web=r1"));
        jar.restart();
        assert_eq!(jar.header().as_deref(), Some("remember_web=r1"));
        jar.restart();
        jar.cookies.clear();
        assert_eq!(jar.header(), None);
    }

    #[test]
    fn ignored_pointers_must_exist() {
        let mut body = serde_json::json!({"errors": {"code": ["x"]}, "a/b": 1});
        assert!(remove_pointer(&mut body, "/errors/code/0"));
        assert!(remove_pointer(&mut body, "/a~1b"));
        assert!(!remove_pointer(&mut body, "/errors/email/0"));
        assert!(!remove_pointer(&mut body, "/errors/code/3"));
        assert_eq!(body, serde_json::json!({"errors": {"code": [null]}}));
    }

    #[test]
    fn only_the_test_origin_is_dropped_from_a_location() {
        let origin = Some("http://localhost");
        assert_eq!(same_origin_path(origin, "http://localhost/login"), "/login");
        assert_eq!(same_origin_path(origin, "/login"), "/login");
        assert_eq!(
            same_origin_path(None, "http://localhost/login"),
            "http://localhost/login"
        );
        assert_eq!(
            same_origin_path(origin, "https://evil.example/login"),
            "https://evil.example/login"
        );
        assert_eq!(
            same_origin_path(origin, "http://localhost.evil/x"),
            "http://localhost.evil/x"
        );
    }

    #[test]
    fn temporary_locations_are_checked_d143() {
        let rule = json!({"origin": "https://storage.test", "path": "/m/3/logo.svg",
            "expiresParam": "expires", "dispositionParam": "rcd", "maxSeconds": 60,
            "disposition": "attachment; filename=\"logo.svg\""});
        let request = "/media/3?expires=1000300&signature=SiGnAtUrE";
        let good = "https://storage.test/m/3/logo.svg?expires=1000060\
            &rcd=attachment%3B%20filename%3D%22logo.svg%22";
        let check = |location: &str| {
            super::temporary_location_problems("s", &rule, Some(location), request, 1_000_000)
        };
        assert!(check(good).is_empty(), "{:?}", check(good));
        for bad in [
            "https://other.test/m/3/logo.svg?expires=1000060&rcd=attachment%3B%20filename%3D%22logo.svg%22",
            "https://storage.test/m/1/logo.svg?expires=1000060&rcd=attachment%3B%20filename%3D%22logo.svg%22",
            "https://storage.test/m/3/logo.svg?expires=1000061&rcd=attachment%3B%20filename%3D%22logo.svg%22",
            "https://storage.test/m/3/logo.svg?expires=1000000&rcd=attachment%3B%20filename%3D%22logo.svg%22",
            "https://storage.test/m/3/logo.svg?expires=1000060",
            "https://storage.test/m/3/logo.svg?expires=1000060&expires=1000060&rcd=attachment%3B%20filename%3D%22logo.svg%22",
            "https://storage.test/m/3/logo.svg?expires=1000060&rcd=attachment%3B%20filename%3D%22logo.svg%22&g=SiGnAtUrE",
            "https://u@storage.test/m/3/logo.svg?expires=1000060&rcd=attachment%3B%20filename%3D%22logo.svg%22",
            "https://storage.test/m/3/logo.svg?expires=%2B1000060&rcd=attachment%3B%20filename%3D%22logo.svg%22",
            "https://storage.test/m/3/logo.svg?expires=01000060&rcd=attachment%3B%20filename%3D%22logo.svg%22",
            "https://storage.test/m/3/logo.svg?e%78pires=1000060&rcd=attachment%3B%20filename%3D%22logo.svg%22",
        ] {
            assert!(!check(bad).is_empty(), "{bad}");
        }
        assert!(
            !super::temporary_location_problems("s", &rule, None, request, 1_000_000).is_empty()
        );
        let inline = json!({"origin": "https://storage.test", "path": "/m/1/a.png",
            "expiresParam": "expires", "dispositionParam": "rcd", "maxSeconds": 60});
        let check = |location: &str| {
            super::temporary_location_problems("s", &inline, Some(location), request, 1_000_000)
        };
        assert!(check("https://storage.test/m/1/a.png?expires=1000001").is_empty());
        assert!(!check("https://storage.test/m/1/a.png?expires=1000001&rcd=inline").is_empty());
    }

    #[test]
    fn effects_compare_repeater_columns_as_json_d142() {
        let want = [serde_json::json!({"id": 1, "lines": "[{\"qty\":\"2\",\"sku\":\"A-1\"}]"})];
        let want: Vec<&serde_json::Map<String, Value>> =
            want.iter().map(|row| row.as_object().unwrap()).collect();
        let reordered =
            [serde_json::json!({"id": 1, "lines": "[{\"sku\": \"A-1\", \"qty\": \"2\"}]"})];
        assert!(rows_problems("t", &want, &reordered, &["lines"]).is_empty());
        assert_eq!(rows_problems("t", &want, &reordered, &[]).len(), 1);
        let changed = [serde_json::json!({"id": 1, "lines": "[{\"qty\":\"3\",\"sku\":\"A-1\"}]"})];
        assert_eq!(rows_problems("t", &want, &changed, &["lines"]).len(), 1);
        let extra_key = [
            serde_json::json!({"id": 1, "lines": "[{\"discount\":\"1\",\"qty\":\"2\",\"sku\":\"A-1\"}]"}),
        ];
        assert_eq!(rows_problems("t", &want, &extra_key, &["lines"]).len(), 1);
        let scalar = [serde_json::json!({"id": 1, "n": "1.0"})];
        let want_scalar = [serde_json::json!({"id": 1, "n": "1"})];
        let want_scalar: Vec<&serde_json::Map<String, Value>> = want_scalar
            .iter()
            .map(|row| row.as_object().unwrap())
            .collect();
        assert_eq!(rows_problems("t", &want_scalar, &scalar, &["n"]).len(), 1);
    }

    #[test]
    fn effects_match_rows_by_id_on_their_own_columns() {
        let want = [
            serde_json::json!({"id": "n1", "read_at": null}),
            serde_json::json!({"id": 2, "read_at": "t"}),
        ];
        let want: Vec<&serde_json::Map<String, Value>> =
            want.iter().map(|row| row.as_object().unwrap()).collect();
        let got = [
            serde_json::json!({"id": "2", "read_at": "t"}),
            serde_json::json!({"id": "n1", "read_at": null}),
        ];
        assert!(rows_problems("t", &want, &got, &[]).is_empty());
        let stamped = [
            got[0].clone(),
            serde_json::json!({"id": "n1", "read_at": "t"}),
        ];
        assert_eq!(rows_problems("t", &want, &stamped, &[]).len(), 1);
        assert!(!rows_problems("t", &want, &got[..1], &[]).is_empty());
        let extra = [
            got[0].clone(),
            got[1].clone(),
            serde_json::json!({"id": "n9"}),
        ];
        assert!(!rows_problems("t", &want, &extra, &[]).is_empty());
        // Resource cases: unlisted rows must stay as seeded, and no row may appear.
        let seeded = [
            serde_json::json!({"id": "2", "read_at": "t"}),
            serde_json::json!({"id": 7, "read_at": null}),
        ];
        let kept = [
            got[0].clone(),
            serde_json::json!({"id": 7, "read_at": null}),
        ];
        assert!(unlisted_problems("t", &want[..1], &seeded, &kept).is_empty());
        let touched = [serde_json::json!({"id": 7, "read_at": "t"})];
        assert_eq!(unlisted_problems("t", &want, &seeded, &touched).len(), 1);
        let created = [serde_json::json!({"id": 8, "read_at": null})];
        assert_eq!(unlisted_problems("t", &want, &seeded, &created).len(), 1);
    }

    #[test]
    fn a_live_validation_422_carries_no_message() {
        let schema = Some("validation-error.schema.json");
        let body = serde_json::json!({"errors": {"name": ["Name is required."]}});
        let mut actual = body.clone();
        actual["message"] = "Name is required.".into();
        assert!(body_problems(schema, &body, &actual, &[], false).is_empty());
        assert!(!body_problems(schema, &body, &actual, &[], true).is_empty());
        let step = |method: &str, url: &str| serde_json::json!({"method": method, "url": url});
        assert!(strict_message(&step(
            "POST",
            "/_xk/form/items.edit/validate"
        )));
        assert!(strict_message(&step(
            "POST",
            "/_xk/form/items.edit/validate?x=1"
        )));
        assert!(!strict_message(&step(
            "GET",
            "/_xk/form/items.edit/validate"
        )));
        assert!(!strict_message(&step("POST", "/login")));
    }

    #[test]
    fn options_bodies_are_compared_whole() {
        let body = serde_json::json!({"items": [{"value": 1, "label": "A"}, {"value": 2, "label": "B"}], "hasMore": false});
        let schema = Some("options.schema.json");
        let with = |extra: Value| {
            let mut actual = body.clone();
            for (key, value) in extra.as_object().unwrap() {
                actual[key] = value.clone();
            }
            body_problems(schema, &body, &actual, &[], false)
        };
        assert!(with(serde_json::json!({"cursor": null})).is_empty());
        assert!(!with(serde_json::json!({"cursor": "x"})).is_empty());
        assert!(!with(serde_json::json!({"hasMore": true})).is_empty());
        let mut extra_key = body.clone();
        extra_key["items"][0]["description"] = "secret".into();
        assert!(!body_problems(schema, &body, &extra_key, &[], false).is_empty());
        let mut reordered = body.clone();
        reordered["items"].as_array_mut().unwrap().reverse();
        assert!(!body_problems(schema, &body, &reordered, &[], false).is_empty());
        let mut pinned = body.clone();
        pinned["cursor"] = "20".into();
        let mut null_cursor = body.clone();
        null_cursor["cursor"] = Value::Null;
        assert!(!body_problems(schema, &pinned, &null_cursor, &[], false).is_empty());
        // Elsewhere a `null` cursor is a difference.
        assert!(!body_problems(None, &body, &null_cursor, &[], false).is_empty());
    }

    #[test]
    fn a_twin_answer_is_renamed_only_where_it_echoes_the_email() {
        let answer = Answer {
            status: 422,
            location: None,
            body: Ok(json!({
                "errors": {"email": ["nobody@example.net"]},
                "note": "nobody@example.net is unknown",
            })),
            cookies: Vec::new(),
            identifier: Some("nobody@example.net".to_owned()),
        };
        let renamed = answer.renamed("nobody@example.net", "member@example.com");
        assert_eq!(
            renamed.body.unwrap(),
            json!({
                "errors": {"email": ["member@example.com"]},
                "note": "nobody@example.net is unknown",
            })
        );
    }

    #[test]
    fn a_twin_visit_compares_toasts_without_their_ids() {
        let visit = |id: &str| Answer {
            status: 200,
            location: None,
            body: Ok(json!({
                "component": "Xitekit",
                "url": "/forgot-password",
                "props": {"errors": {}, "xk": {"notify": [{"id": id, "type": "success", "message": "Sent."}]}},
            })),
            cookies: Vec::new(),
            identifier: None,
        };
        assert_eq!(visit("a").visit(), visit("b").visit());
        assert_eq!(
            visit("a").visit()["notify"],
            json!([{"type": "success", "message": "Sent."}])
        );
    }

    fn submit(status: u16, body: Value, email: &str) -> Answer {
        Answer {
            status,
            location: None,
            body: Ok(body),
            cookies: vec!["XSRF-TOKEN".to_owned(), "laravel_session".to_owned()],
            identifier: Some(email.to_owned()),
        }
    }

    /// D174: a cookie set (or cleared) for one twin only shows the account.
    #[test]
    fn a_twin_that_sets_other_cookies_shows_the_account_d174() {
        let body = json!({"errors": {"email": ["Nope."]}});
        let known = submit(422, body.clone(), "m@example.com");
        let mut other = submit(422, body.clone(), "n@example.net");
        assert!(twin_problems("u", "k", true, &known, &other).is_empty());
        other.cookies.push("remember_web; cleared".to_owned());
        assert_eq!(twin_problems("u", "k", true, &known, &other).len(), 1);
        other.cookies.pop();
        other.cookies[1] = "laravel_session; cleared".to_owned();
        assert_eq!(twin_problems("u", "k", false, &known, &other).len(), 1);
    }

    /// D174: a past date `Date.parse` reads but RFC 2822 does not (dashes, a wrong weekday)
    /// still clears, so a cleared cookie never passes as set in a twin.
    #[test]
    fn a_loosely_dated_clear_still_clears_d174() {
        let now: Timestamp = "2026-12-04T12:00:00Z".parse().unwrap();
        for expires in [
            "Thu, 01-Jan-1970 00:00:00 GMT",
            "Mon, 01 Jan 1970 00:00:00 GMT",
            "01 Jan 1970 00:00:00 GMT",
        ] {
            let lines = vec![format!("remember_web=abc; Path=/; Expires={expires}")];
            assert_eq!(
                super::twin_cookie_names(&lines, now),
                ["remember_web; cleared"],
                "{expires}"
            );
        }
        let later =
            vec!["remember_web=abc; Path=/; Expires=Fri, 01-Jan-2027 00:00:00 GMT".to_owned()];
        assert_eq!(super::twin_cookie_names(&later, now), ["remember_web"]);
        assert!(cookie_difference("u", "k", &["a".to_owned()], &["a".to_owned()]).is_none());
        assert!(
            cookie_difference("u", "k", &["a; cleared".to_owned()], &["a".to_owned()]).is_some()
        );
    }

    /// D174: a twin visit compares the page head too.
    #[test]
    fn a_twin_visit_compares_the_head_d174() {
        let visit = |title: &str| Answer {
            status: 200,
            location: None,
            body: Ok(json!({"component": "Xitekit", "props": {"xk": {"head": {"title": title}}}})),
            cookies: Vec::new(),
            identifier: Some("m@example.com".to_owned()),
        };
        assert_eq!(visit("Sign in").visit(), visit("Sign in").visit());
        assert_eq!(
            twin_problems("u", "k", false, &visit("Sign in"), &visit("Welcome back")).len(),
            1
        );
    }

    #[test]
    fn a_twin_that_answers_otherwise_shows_the_account() {
        let failed = |email: &str| json!({"errors": {"email": ["Nope."]}, "message": "Nope.", "echo": email});
        let known = submit(422, failed("m@example.com"), "m@example.com");
        assert!(
            twin_problems(
                "u",
                "k",
                true,
                &known,
                &submit(422, failed("n@example.net"), "n@example.net")
            )
            .is_empty()
        );
        for other in [
            submit(429, failed("n@example.net"), "n@example.net"),
            submit(
                422,
                json!({"errors": {"email": ["No such account."]}}),
                "n@example.net",
            ),
            submit(
                422,
                json!({"errors": {"email": ["Nope."], "password": ["x"]}}),
                "n@example.net",
            ),
        ] {
            assert_eq!(
                twin_problems("u", "k", true, &known, &other).len(),
                1,
                "{other:?}"
            );
        }
        let mut moved = submit(422, failed("n@example.net"), "n@example.net");
        moved.location = Some("/elsewhere".to_owned());
        assert_eq!(twin_problems("u", "k", true, &known, &moved).len(), 1);
    }

    #[test]
    fn a_pair_visit_carries_exactly_the_preset_message() {
        let visit = |props: Value| {
            submit(
                200,
                json!({"component": "Xitekit", "props": props}),
                "n@example.net",
            )
        };
        let failed = json!({"errors": {"email": ["Nope."]}});
        let sent = json!({"redirect": "/forgot-password", "message": "Sent."});
        assert!(
            pair_message_problems("v", &visit(json!({"errors": {"email": "Nope."}})), &failed)
                .is_empty()
        );
        for props in [
            json!({"errors": {"email": "Other."}}),
            json!({"errors": {"email": "Nope.", "password": "x"}}),
            json!({"errors": {}}),
        ] {
            assert_eq!(pair_message_problems("v", &visit(props), &failed).len(), 1);
        }
        let toast =
            |kind: &str, message: &str| json!({"id": "t1", "type": kind, "message": message});
        assert!(
            pair_message_problems(
                "v",
                &visit(json!({"xk": {"notify": [toast("success", "Sent.")]}})),
                &sent
            )
            .is_empty()
        );
        for notify in [
            json!([toast("info", "Sent.")]),
            json!([toast("success", "Sent!")]),
            json!([toast("success", "Sent."), toast("success", "Sent.")]),
            json!([]),
        ] {
            assert_eq!(
                pair_message_problems("v", &visit(json!({"xk": {"notify": notify}})), &sent).len(),
                1
            );
        }
    }

    #[test]
    fn a_refused_pair_visit_carries_exactly_its_errors() {
        let visit = |errors: Value| {
            submit(
                200,
                json!({"component": "Xitekit", "props": {"errors": errors}}),
                "n@example.net",
            )
        };
        let refused =
            json!({"errors": {"password": ["New password confirmation does not match."]}});
        let exact = json!({"password": "New password confirmation does not match."});
        assert!(pair_message_problems("v", &visit(exact), &refused).is_empty());
        for errors in [
            json!({"password": "New password confirmation does not match.", "email": "Taken."}),
            json!({"email": "New password confirmation does not match."}),
            json!({}),
        ] {
            assert_eq!(
                pair_message_problems("v", &visit(errors), &refused).len(),
                1
            );
        }
    }

    #[test]
    #[should_panic(expected = "v: the JSON pair names no error")]
    fn a_json_pair_without_errors_names_no_message() {
        let visit = submit(200, json!({"props": {"errors": {}}}), "n@example.net");
        pair_message_problems("v", &visit, &json!({"errors": {}}));
    }

    fn sign_up_steps() -> (Vec<Value>, Vec<Value>) {
        let accepted = json!({"values": {"email": "m@example.com", "name": "N", "password": "p1", "password_confirmation": "p1"}});
        let refused = json!({"values": {"email": "m@example.com", "name": "N", "password": "p1", "password_confirmation": "p2"}});
        let unknown = |body: &Value| {
            let mut body = body.clone();
            body["values"]["email"] = json!("n@example.net");
            body
        };
        let inertia = json!({"X-Inertia": "true"});
        let steps = vec![
            json!({"id": "ok-i", "method": "POST", "url": "/r", "headers": inertia, "body": accepted}),
            json!({"id": "ok-i-u", "sameAs": "ok-i", "method": "POST", "url": "/r", "headers": inertia, "body": unknown(&accepted)}),
            json!({"id": "ok", "method": "POST", "url": "/r", "body": accepted}),
            json!({"id": "ok-u", "sameAs": "ok", "method": "POST", "url": "/r", "body": unknown(&accepted)}),
            json!({"id": "no-i", "method": "POST", "url": "/r", "headers": inertia, "body": refused}),
            json!({"id": "no-i-u", "sameAs": "no-i", "method": "POST", "url": "/r", "headers": inertia, "body": unknown(&refused)}),
            json!({"id": "no", "method": "POST", "url": "/r", "body": refused}),
            json!({"id": "no-u", "sameAs": "no", "method": "POST", "url": "/r", "body": unknown(&refused)}),
        ];
        let expected = vec![
            json!({"id": "ok", "body": {"message": "Sent."}}),
            json!({"id": "no", "body": {"errors": {"password": ["Differs."]}}}),
        ];
        (steps, expected)
    }

    #[test]
    fn a_pair_visit_reads_the_json_pair_that_sends_the_same_values() {
        let (steps, expected) = sign_up_steps();
        assert_eq!(
            preset_answer("c", "v", &steps, &expected, Some(&steps[1]))["message"],
            json!("Sent.")
        );
        assert_eq!(
            preset_answer("c", "v", &steps, &expected, Some(&steps[5]))["errors"]["password"][0],
            json!("Differs.")
        );
    }

    #[test]
    #[should_panic(expected = "v: no JSON pair sends what")]
    fn a_pair_visit_without_its_json_pair_names_no_message() {
        let (mut steps, expected) = sign_up_steps();
        steps.truncate(6);
        let _ = preset_answer("c", "v", &steps, &expected, Some(&steps[5]));
    }

    fn pair_steps(twin: Value) -> Vec<Value> {
        vec![
            json!({"id": "k", "method": "POST", "url": "/_xk/auth/login", "body": {"values": {"email": "m@example.com", "password": "x"}}}),
            twin,
        ]
    }

    #[test]
    fn well_formed_pairs_pass() {
        check_pairs(
            "c",
            &pair_steps(
                json!({"id": "u", "sameAs": "k", "method": "POST", "url": "/_xk/auth/login", "body": {"values": {"email": "n@example.net", "password": "x"}}}),
            ),
            None,
        );
    }

    #[test]
    fn a_device_pair_repeats_its_twin_d172() {
        let login = "/_xk/auth/login".to_owned();
        let same = json!({"id": "u", "sameAs": "k", "method": "POST", "url": "/_xk/auth/login", "body": {"values": {"email": "m@example.com", "password": "x"}}});
        check_pairs("c", &pair_steps(same), Some(&login));
    }

    #[test]
    #[should_panic(expected = "u: the twin does not name another account at /values/email")]
    fn a_device_pair_needs_remember_device_d172() {
        let same = json!({"id": "u", "sameAs": "k", "method": "POST", "url": "/_xk/auth/login", "body": {"values": {"email": "m@example.com", "password": "x"}}});
        check_pairs("c", &pair_steps(same), None);
    }

    #[test]
    #[should_panic(expected = "u: a `deviceOf` step with `sameAs`")]
    fn a_device_pair_presents_its_own_cookie_d172() {
        let login = "/_xk/auth/login".to_owned();
        let same = json!({"id": "u", "sameAs": "k", "deviceOf": "other", "method": "POST", "url": "/_xk/auth/login", "body": {"values": {"email": "m@example.com", "password": "x"}}});
        check_pairs("c", &pair_steps(same), Some(&login));
    }

    #[test]
    #[should_panic(expected = "v: `deviceOf` goes on a login submit")]
    fn device_of_goes_on_a_login_submit_d172() {
        let login = "/_xk/auth/login".to_owned();
        let visit = json!({"id": "v", "deviceOf": "other", "method": "GET", "url": "/dashboard"});
        check_pairs("c", &[visit], Some(&login));
    }

    #[test]
    fn an_account_change_is_read_d172() {
        assert_eq!(
            AccountChange::of(&json!({"change": "password", "password": "p"})),
            AccountChange::Password("p".to_owned())
        );
        assert_eq!(
            AccountChange::of(&json!({"change": "other-sessions"})),
            AccountChange::OtherSessions
        );
    }

    #[test]
    #[should_panic(expected = "is no D172 change")]
    fn an_unknown_account_change_panics_d172() {
        let _ = AccountChange::of(&json!({"change": "other-sessions", "password": "p"}));
    }

    #[test]
    #[should_panic(expected = "u: the twin changes more than the account")]
    fn a_twin_with_another_password_is_malformed() {
        check_pairs(
            "c",
            &pair_steps(
                json!({"id": "u", "sameAs": "k", "method": "POST", "url": "/_xk/auth/login", "body": {"values": {"email": "n@example.net", "password": "y"}}}),
            ),
            None,
        );
    }

    #[test]
    #[should_panic(expected = "u: the twin does not name another account at /values/email")]
    fn a_twin_with_the_known_email_is_malformed() {
        check_pairs(
            "c",
            &pair_steps(
                json!({"id": "u", "sameAs": "k", "method": "POST", "url": "/_xk/auth/login", "body": {"values": {"email": "m@example.com", "password": "x"}}}),
            ),
            None,
        );
    }

    #[test]
    #[should_panic(expected = "u: the twin's headers differ")]
    fn a_twin_without_the_headers_is_malformed() {
        let mut steps = pair_steps(
            json!({"id": "u", "sameAs": "k", "method": "POST", "url": "/_xk/auth/login", "body": {"values": {"email": "n@example.net", "password": "x"}}}),
        );
        steps[0]["headers"] = json!({"X-Inertia": "true"});
        check_pairs("c", &steps, None);
    }

    #[test]
    #[should_panic(expected = "u: a pair step with `at`")]
    fn a_timed_twin_is_malformed() {
        check_pairs(
            "c",
            &pair_steps(
                json!({"id": "u", "sameAs": "k", "at": 5, "method": "POST", "url": "/_xk/auth/login", "body": {"values": {"email": "n@example.net", "password": "x"}}}),
            ),
            None,
        );
    }

    #[test]
    #[should_panic(expected = "u: sameAs names no earlier step")]
    fn a_twin_of_a_later_step_is_malformed() {
        check_pairs(
            "c",
            &[
                json!({"id": "u", "sameAs": "k", "url": "/login"}),
                json!({"id": "k", "url": "/login"}),
            ],
            None,
        );
    }

    #[test]
    #[should_panic(expected = "v: a twin visit follows its twin submit")]
    fn a_twin_visit_out_of_place_is_malformed() {
        let mut steps = pair_steps(
            json!({"id": "u", "sameAs": "k", "method": "POST", "url": "/_xk/auth/login", "body": {"values": {"email": "n@example.net", "password": "x"}}}),
        );
        steps.insert(1, json!({"id": "kv", "method": "GET", "url": "/login"}));
        steps.push(json!({"id": "x", "method": "GET", "url": "/dashboard"}));
        steps.push(json!({"id": "v", "sameAs": "kv", "method": "GET", "url": "/login"}));
        check_pairs("c", &steps, None);
    }

    #[test]
    fn bare_answers_carry_no_payload() {
        assert_eq!(bare_body_problem("a", 403, ""), None);
        assert_eq!(bare_body_problem("a", 403, r#"{"message":"No."}"#), None);
        assert!(bare_body_problem("a", 403, r#"{"setup":{"secret":"X"}}"#).is_some());
        assert!(bare_body_problem("a", 403, r#"{"message":"No.","codes":[]}"#).is_some());
        assert!(bare_body_problem("a", 429, "").is_some());
        assert_eq!(bare_body_problem("a", 429, r#"{"message":"Wait."}"#), None);
        assert!(bare_body_problem("a", 303, "x").is_some());
        assert_eq!(bare_body_problem("a", 302, ""), None);
        for status in [401, 405, 413, 415] {
            assert_eq!(bare_body_problem("a", status, ""), None);
            assert_eq!(bare_body_problem("a", status, r#"{"message":"No."}"#), None);
            assert!(bare_body_problem("a", status, r#"{"message":"No.","id":1}"#).is_some());
            assert!(bare_body_problem("a", status, "<html>").is_some());
        }
    }

    #[test]
    fn a_mailed_link_must_be_on_the_application_origin_d158() {
        let origin = "https://localhost";
        assert_eq!(
            mail_link_local(
                "https://localhost/reset-password/t0k?email=a%40b.c#x",
                origin
            ),
            Ok("/reset-password/t0k?email=a%40b.c".to_owned())
        );
        for link in [
            "https://evil.example/reset-password/t0k",
            "http://localhost/reset-password/t0k",
            "https://localhost.evil.example/reset-password/t0k",
            "https://localhost@evil.example/reset-password/t0k",
            "https://localhost:8443/reset-password/t0k",
            "https://localhost//evil.example/reset-password",
            "https://localhost",
            "/reset-password/t0k",
        ] {
            assert!(
                mail_link_local(link, origin).is_err(),
                "{link} was accepted"
            );
        }
    }

    #[test]
    fn an_echoed_link_is_found_as_json_and_html_write_it_d158() {
        let link = "/reset-password/t0k?email=a%40b.c&x=1";
        assert!(carries(&format!("{{\"url\":\"{link}\"}}"), link));
        assert!(carries(
            "href=\"/reset-password/t0k?email=a%40b.c&amp;x=1\"",
            link
        ));
        assert!(carries(
            "\"/reset-password/t0k?email=a%40b.c\\u0026x=1\"",
            link
        ));
        assert!(!carries("/reset-password/t0k?email=other", link));
    }

    #[test]
    fn a_link_is_also_known_by_its_token_d158() {
        let link = "/reset-password/AbCdEfGhIjKlMnOpQrSt?email=someone%40example.net";
        assert_eq!(
            link_parts(link, "someone@example.net"),
            [link, "AbCdEfGhIjKlMnOpQrSt"]
        );
    }

    #[test]
    fn wire_differences_name_what_differs_d156() {
        let header = |name: &str, value: &str| (name.to_owned(), value.as_bytes().to_vec());
        let base: Wire = (
            404,
            vec![
                header("content-type", "application/json"),
                header("vary", "a"),
            ],
            b"{}".to_vec(),
        );
        assert_eq!(wire_difference(&base, &base), None);
        let mut other = base.clone();
        other.0 = 403;
        assert_eq!(
            wire_difference(&other, &base).as_deref(),
            Some("status 403, its twin 404")
        );
        let mut other = base.clone();
        other.1.push(header("x-reason", "owned"));
        assert_eq!(
            wire_difference(&other, &base).as_deref(),
            Some("header x-reason")
        );
        let mut other = base.clone();
        other.1.push(header("vary", "b"));
        assert_eq!(
            wire_difference(&other, &base).as_deref(),
            Some("header vary")
        );
        // D159 item 1: the order across names is not compared, names are case-insensitive and
        // optional whitespace is trimmed.
        let mut other = base.clone();
        other.1.reverse();
        other.1[0] = header("Vary", " a\t");
        assert_eq!(wire_difference(&other, &base), None);
        let mut other = base.clone();
        other.2 = b"{ }".to_vec();
        assert_eq!(wire_difference(&other, &base).as_deref(), Some("the body"));
    }

    fn with(headers: &[(&str, &str)]) -> Wire {
        (
            404,
            headers
                .iter()
                .map(|(name, value)| ((*name).to_owned(), value.as_bytes().to_vec()))
                .collect(),
            Vec::new(),
        )
    }

    #[test]
    fn fresh_request_ids_of_one_shape_pass_d159() {
        let pair = |this: &[(&str, &str)], twin: &[(&str, &str)]| {
            wire_difference(&with(this), &with(twin))
        };
        let id = "x-request-id";
        assert_eq!(pair(&[(id, "a1b2-c3")], &[(id, "z9y8-x7")]), None);
        assert_eq!(pair(&[], &[]), None);
        assert_eq!(
            pair(
                &[("x-trace-id", "Ab.12:x_y")],
                &[("X-Trace-Id", "Zz.98:q_r")]
            ),
            None
        );
        let fails = |this: &[(&str, &str)], twin: &[(&str, &str)]| {
            assert!(pair(this, twin).is_some(), "{this:?} and {twin:?} passed");
        };
        // An equal value, another prefix or length, a separator moved.
        fails(&[(id, "a1b2-c3")], &[(id, "a1b2-c3")]);
        fails(&[(id, "a1b2-c3")], &[(id, "a1b2c-3")]);
        fails(&[(id, "a1b2-c3")], &[(id, "a1b2-c34")]);
        fails(&[(id, "req-1")], &[(id, "req_2")]);
        // A duplicate line, a header in one answer only, a value too long or outside the set.
        fails(&[(id, "a1"), (id, "b2")], &[(id, "c3"), (id, "d4")]);
        fails(&[(id, "a1")], &[]);
        let long_a = "a".repeat(129);
        let long_b = "b".repeat(129);
        fails(&[(id, &long_a)], &[(id, &long_b)]);
        let max_a = "a".repeat(128);
        let max_b = "b".repeat(128);
        assert_eq!(pair(&[(id, &max_a)], &[(id, &max_b)]), None);
        fails(&[(id, "a/1")], &[(id, "b/2")]);
        fails(&[(id, "")], &[(id, "")]);
        // X-Trace-Id alone in one answer or twice, a byte outside ASCII.
        fails(&[("x-trace-id", "a1")], &[]);
        fails(
            &[("x-trace-id", "a1"), ("x-trace-id", "a2")],
            &[("x-trace-id", "b1"), ("x-trace-id", "b2")],
        );
        assert!(
            wire_difference(
                &(404, vec![(id.to_owned(), b"a\xff1".to_vec())], Vec::new()),
                &(404, vec![(id.to_owned(), b"b\xff2".to_vec())], Vec::new()),
            )
            .is_some()
        );
        // Known limit: alphanumerics inside one shape are free, even a telling prefix.
        assert_eq!(pair(&[(id, "own-abcd")], &[(id, "unk-wxyz")]), None);
        // Other per-request headers stay compared (D159 item 4).
        fails(&[("x-correlation-id", "a1")], &[("x-correlation-id", "b2")]);
        fails(
            &[("server-timing", "db;dur=1")],
            &[("server-timing", "db;dur=2")],
        );
    }

    #[test]
    fn a_request_id_repeated_across_a_case_fails_d159() {
        let one = with(&[("x-request-id", "aaaa")]);
        let other = with(&[("x-request-id", "bbbb")]);
        let again = with(&[("X-Request-Id", "aaaa")]);
        assert!(repeated_request_ids([("a", &one), ("b", &other)]).is_empty());
        assert_eq!(
            repeated_request_ids([("a", &one), ("b", &other), ("c", &again)]),
            ["c: x-request-id repeats the value of a: a request id is fresh"]
        );
    }

    #[test]
    fn csp_nonces_of_one_length_and_place_pass_d159() {
        let csp = "content-security-policy";
        let nonce_a = "'nonce-AAAAAAAAAAAAAAAAAAAAAA=='";
        let nonce_b = "'nonce-bbbbbbbbbbbbbbbbbbbbbb=='";
        let line = |nonce: &str, tail: &str| {
            format!("default-src 'self'; script-src {nonce} 'strict-dynamic'; report-uri {tail}")
        };
        let pair =
            |this: &str, twin: &str| wire_difference(&with(&[(csp, this)]), &with(&[(csp, twin)]));
        assert_eq!(pair(&line(nonce_a, "/r"), &line(nonce_b, "/r")), None);
        assert_eq!(
            wire_difference(
                &with(&[("Content-Security-Policy-Report-Only", &line(nonce_a, "/r"))]),
                &with(&[("content-security-policy-report-only", &line(nonce_b, "/r"))]),
            ),
            None
        );
        // A nonce of another length, a difference inside `report-uri`, a nonce moved.
        assert!(
            pair(
                &line(nonce_a, "/r"),
                &line("'nonce-bbbbbbbbbbbbbbbbbbbbbbbbb'", "/r")
            )
            .is_some()
        );
        assert!(pair(&line(nonce_a, "/r"), &line(nonce_b, "/s")).is_some());
        assert!(
            pair(
                &format!("script-src {nonce_a} 'self'"),
                &format!("script-src 'self' {nonce_b}")
            )
            .is_some()
        );
        // Not a nonce: too short, an unclosed quote, a value outside the set.
        assert!(pair("script-src 'nonce-abc'", "script-src 'nonce-xyz'").is_some());
        assert!(nonce_source(b"'nonce-AAAAAAAAAAAAAAAA").is_none());
        assert!(nonce_source(b"'nonce-AAAAAAAAAAAAAAA!'").is_none());
        assert!(nonce_source(b"'nonce-AAAAAAAAAAAAAAAA==='").is_none());
        assert!(nonce_source(b"'NONCE-AAAAAAAAAAAAAAAA'").is_some());
        // The shape carries no bit: another prefix case or padding of the same length fails.
        let padded = "'nonce-AAAAAAAAAAAAAAAAAAAAAA=='";
        let unpadded = "'nonce-bbbbbbbbbbbbbbbbbbbbbbbb'";
        assert!(pair(&line(padded, "/r"), &line(unpadded, "/r")).is_some());
        assert!(
            pair(
                "script-src 'NONCE-AAAAAAAAAAAAAAAA'",
                "script-src 'nonce-bbbbbbbbbbbbbbbb'"
            )
            .is_some()
        );
        // The nonce alphabet is free inside one shape (the spec allows it).
        assert_eq!(
            pair(
                "script-src 'nonce-AAAAAAAA+AAAAAAA'",
                "script-src 'nonce-bbbbbbbb-bbbbbbb'"
            ),
            None
        );
        // Only in a source list: not as a directive name, nor in `report-uri`.
        assert!(
            pair(
                &format!("report-uri {nonce_a}"),
                &format!("report-uri {nonce_b}")
            )
            .is_some()
        );
        assert!(
            pair(
                &format!("report-uri /r?a=1,{nonce_a}"),
                &format!("report-uri /r?a=1,{nonce_b}")
            )
            .is_some()
        );
        assert!(pair(&format!("{nonce_a} 'self'"), &format!("{nonce_b} 'self'")).is_some());
        assert_eq!(
            pair(
                &format!("default-src 'none', script-src-elem {nonce_a}"),
                &format!("default-src 'none', script-src-elem {nonce_b}")
            ),
            None
        );
        // A whitespace run next to a nonce is compared as sent.
        assert!(
            pair(
                &format!("script-src {nonce_a} 'self'"),
                &format!("script-src  {nonce_b} 'self'")
            )
            .is_some()
        );
        // Report-Only: a nonce of another length fails.
        let report_only = "content-security-policy-report-only";
        assert!(
            wire_difference(
                &with(&[(report_only, &line(nonce_a, "/r"))]),
                &with(&[(
                    report_only,
                    &line("'nonce-bbbbbbbbbbbbbbbbbbbbbbbbb'", "/r")
                )]),
            )
            .is_some()
        );
        // Two lines in order; one more line fails.
        assert!(
            wire_difference(
                &with(&[(csp, "default-src 'none'"), (csp, "img-src 'self'")]),
                &with(&[(csp, "default-src 'none'")]),
            )
            .is_some()
        );
    }

    #[test]
    fn read_twins_pair_reads_of_two_ids_in_notifications_cases_d156() {
        let case = serde_json::json!({"subject": "notifications"});
        let read = |id: &str, of: &str| serde_json::json!({"id": id, "method": "POST", "url": format!("/_xk/notifications/{of}/read")});
        let mut twin = read("unknown", "n9");
        twin["sameAs"] = Value::from("other");
        check_read_twins("c", &case, &[read("other", "n5"), twin.clone()]);
        let refused = |steps: Vec<Value>, case: Value| {
            std::panic::catch_unwind(move || check_read_twins("c", &case, &steps))
                .expect_err("refused")
        };
        let list = serde_json::json!({"id": "other", "method": "GET", "url": "/_xk/notifications"});
        refused(vec![list, twin.clone()], case.clone());
        refused(vec![read("other", "n9"), twin.clone()], case.clone());
        refused(vec![twin.clone(), read("other", "n5")], case.clone());
        refused(
            vec![read("other", "n5"), twin.clone()],
            serde_json::json!({"subject": "table"}),
        );
        let mut late = twin;
        late["at"] = Value::from(5);
        refused(vec![read("other", "n5"), late], case);
    }

    /// D175: a detail twin is an unknown block call against another block of the same record
    /// with the same query.
    #[test]
    fn block_twins_pair_calls_of_two_blocks_of_one_record_d175() {
        let case = serde_json::json!({"subject": "detail"});
        let call = |id: &str, url: &str| json!({"id": id, "method": "GET", "url": url, "headers": {"X-Xitekit": "1"}});
        let mut known = call("known", "/_xk/detail/p/1/activity/notes?cursor=c");
        known["becomes"] = json!("noteless");
        let mut twin = call("twin", "/_xk/detail/p/1/activity/nope?cursor=c");
        twin["sameAs"] = json!("known");
        check_read_twins("c", &case, &[known.clone(), twin.clone()]);
        let mut bare = twin.clone();
        bare["headers"] = json!({});
        let mut second = twin.clone();
        second["id"] = json!("second");
        for steps in [
            vec![known.clone(), bare],
            vec![known.clone(), twin.clone(), second],
        ] {
            let case = case.clone();
            assert!(
                std::panic::catch_unwind(move || check_read_twins("c", &case, &steps)).is_err()
            );
        }
        for url in [
            "/_xk/detail/p/2/activity/nope?cursor=c",
            "/_xk/detail/p/1/activity/nope",
            "/_xk/detail/p/1/activity/notes?cursor=c",
            "/_xk/detail/p/1/activity/?cursor=c",
            "/_xk/detail/p/1/activity-log/nope?cursor=c",
        ] {
            let mut other = twin.clone();
            other["url"] = json!(url);
            let steps = [known.clone(), other];
            let case = case.clone();
            assert!(
                std::panic::catch_unwind(move || check_read_twins("c", &case, &steps)).is_err(),
                "{url}"
            );
        }
    }

    #[test]
    fn setup_codes_follow_the_captured_uri_d155() {
        // RFC 6238 appendix B: the ASCII secret "12345678901234567890" at T = 59.
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        let uri =
            |query: &str| format!("otpauth://totp/Example%20App:a%40b.c?secret={secret}{query}");
        let code = |query: &str, offset| setup_totp_code(&uri(query), Some(secret), 59, offset);
        assert_eq!(code("&issuer=Example%20App", 0).unwrap(), "287082");
        assert_eq!(
            code("&algorithm=SHA1&digits=8&period=30", 0).unwrap(),
            "94287082"
        );
        assert_eq!(
            code("&digits=8", 1).unwrap(),
            setup_totp_code(&uri("&digits=8"), Some(secret), 89, 0).unwrap()
        );
        // RFC 6238 appendix B with the 32- and 64-byte seeds at T = 59.
        let sha256 = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZA";
        assert_eq!(
            setup_totp_code(
                &format!("otpauth://totp/x?secret={sha256}&algorithm=SHA256&digits=8"),
                Some(sha256),
                59,
                0
            )
            .unwrap(),
            "46119246"
        );
        // RFC 6238 appendix B, SHA512 at T = 59; a negative offset is the step before.
        let sha512 = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNA";
        let sha512_uri = format!("otpauth://totp/x?secret={sha512}&algorithm=SHA512&digits=8");
        assert_eq!(
            setup_totp_code(&sha512_uri, Some(sha512), 59, 0).unwrap(),
            "90693936"
        );
        assert_eq!(
            setup_totp_code(&sha512_uri, Some(sha512), 89, -1).unwrap(),
            "90693936"
        );
        // An escaped key is the key; a fragment is no query.
        assert_eq!(
            setup_totp_code(
                &format!("otpauth://totp/x?%73ecret={secret}"),
                Some(secret),
                59,
                0
            )
            .unwrap(),
            "287082"
        );
        assert_eq!(
            setup_totp_code(
                &format!("otpauth://totp/x#?secret={secret}"),
                Some(secret),
                59,
                0
            )
            .unwrap_err(),
            "names no secret"
        );
        for (query, problem) in [
            ("&period=60", "period 60 is not 30"),
            ("&Period=60", "period 60 is not 30"),
            ("&algorithm=MD5", "algorithm MD5 is unknown"),
            ("&algorithm=sha1", "algorithm sha1 is unknown"),
            ("&digits=7", "digits 7 is neither 6 nor 8"),
            ("&secret=AAAA", "names `secret` twice"),
        ] {
            assert_eq!(code(query, 0).unwrap_err(), problem, "{query}");
        }
        assert_eq!(
            setup_totp_code(&uri(""), Some("JBSWY3DPEHPK3PXP"), 59, 0).unwrap_err(),
            "its secret is not /setup/secret of its answer"
        );
        assert_eq!(
            setup_totp_code(&uri(""), None, 59, 0).unwrap_err(),
            "its secret is not /setup/secret of its answer"
        );
        assert_eq!(
            setup_totp_code("otpauth://totp/x?secret=abc1", Some("abc1"), 59, 0).unwrap_err(),
            "its secret is not base32"
        );
        assert_eq!(
            setup_totp_code("otpauth://hotp/x?secret=AAAA", Some("AAAA"), 59, 0).unwrap_err(),
            "is not an otpauth://totp/ URI"
        );
    }

    #[test]
    fn a_setup_code_needs_its_captured_uri_d155() {
        let request = serde_json::json!({"vars": {"uria": "otpauth://totp/x?secret=AAAAAAAA"}});
        let mut placeholders = Placeholders::new("case", &request);
        let step = serde_json::json!({
            "id": "confirm",
            "factor": {"type": "totp", "uri": "uria", "offset": 0},
            "body": {"values": {"code": "TOTP"}}
        });
        assert_eq!(
            placeholders.totp(step.clone(), 59).unwrap_err(),
            "confirm: factor.uri uria was never captured from /setup/otpauthUri"
        );
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        placeholders.captured.insert(
            "uria".to_owned(),
            Value::String(format!("otpauth://totp/x?secret={secret}")),
        );
        assert!(
            placeholders.totp(step.clone(), 59).is_err(),
            "captured elsewhere"
        );
        placeholders
            .setup_secrets
            .insert("uria".to_owned(), Some(secret.to_owned()));
        let sent = placeholders.totp(step.clone(), 59).unwrap();
        assert_eq!(sent["body"]["values"]["code"], "287082");
        let mut no_marker = step.clone();
        no_marker["body"]["values"]["code"] = Value::from("123456");
        assert!(placeholders.totp(no_marker, 59).is_err());
        let wrong = serde_json::json!({"id": "w", "factor": {"type": "wrong"},
            "body": {"values": {"code": "TOTP"}}});
        assert_eq!(placeholders.totp(wrong.clone(), 59).unwrap(), wrong);
        let mut far = step;
        far["factor"]["offset"] = Value::from(2);
        assert!(placeholders.totp(far, 59).is_err());
    }

    #[test]
    fn submitted_secrets_are_collected_from_known_fields() {
        let mut found = Vec::new();
        submitted_secrets(
            &serde_json::json!({"values": {"email": "a@b.c", "password": "Synthetic-1",
                "code": "123456", "recovery_code": "", "remember": false}}),
            &mut found,
        );
        assert_eq!(found, ["Synthetic-1", "123456"]);
    }

    #[test]
    fn a_page_body_is_compared_without_inertia_keys_the_case_leaves_out() {
        let expected = json!({"component": "Xitekit", "props": {"schema": {"kind": "table"}},
            "url": "/items", "version": "", "clearHistory": false});
        let actual = json!({"component": "Xitekit", "props": {"schema": {"kind": "table",
            "actions": [], "filters": [], "selectable": false,
            "buttons": {"global": [], "row": []}}}, "url": "/items", "version": "",
            "clearHistory": true, "encryptHistory": true, "sharedProps": ["errors", "xk"]});
        let problems = body_problems(Some("page.schema.json"), &expected, &actual, &[], false);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0].contains("\"clearHistory\":true"),
            "{problems:?}"
        );
        assert!(!problems[0].contains("sharedProps"), "{problems:?}");
        // A prop held back as deferred is still a missing prop.
        let expected = json!({"component": "Xitekit", "props": {"data": {}}, "url": "/items"});
        let actual = json!({"component": "Xitekit", "props": {}, "url": "/items",
            "deferredProps": {"default": ["data"]}});
        assert_eq!(
            body_problems(Some("page.schema.json"), &expected, &actual, &[], false).len(),
            1
        );
    }

    #[test]
    fn table_defaults_fill_only_what_is_absent() {
        let mut sent = json!({"kind": "table", "columns": [{"name": "id", "sortable": true}],
            "buttons": {"row": [{"key": "archive"}]}});
        table_defaults(&mut sent);
        assert_eq!(
            sent,
            json!({"kind": "table", "actions": [], "filters": [], "selectable": false,
                "buttons": {"global": [], "row": [{"key": "archive"}]},
                "columns": [{"name": "id", "sortable": true, "filterable": false,
                    "searchable": false}]})
        );
        let mut selectable = json!({"selectable": true, "filters": [{"name": "status"}]});
        table_defaults(&mut selectable);
        assert_eq!(selectable["selectable"], true);
        assert_eq!(selectable["filters"], json!([{"name": "status"}]));
    }

    #[test]
    fn only_meta_ignored_is_left_out_of_the_leak_scan() {
        let mut body = json!({"rows": [{"cells": {"name": {"v": "team_id"}}}],
            "meta": {"ignored": [{"param": "filter[team_id]"}], "filters": {"x": "team_id"}},
            "props": {"data": {"meta": {"ignored": [{"param": "filter[team_id]"}]}}}});
        assert!(strip_ignored(&mut body));
        assert_eq!(
            body,
            json!({"rows": [{"cells": {"name": {"v": "team_id"}}}],
                "meta": {"filters": {"x": "team_id"}}, "props": {"data": {"meta": {}}}})
        );
        let mut plain = json!({"ignored": ["kept"], "message": "x"});
        assert!(!strip_ignored(&mut plain));
    }

    fn texts(value: &Value) -> Vec<String> {
        crate::testing::whole_json_texts(&value.to_string(), true).unwrap()
    }

    #[test]
    fn a_formatted_number_leaks_its_digits_but_a_mask_does_not() {
        let needles = ["+12025550143", "AC-001"];
        assert_eq!(
            digit_leak(&texts(&json!({"formatted": "+1 202 555 0143"})), &needles),
            Some("+12025550143")
        );
        assert_eq!(
            digit_leak(
                &texts(&json!({"v": "\u{2022}\u{2022}\u{2022}\u{2022} \u{2022}\u{2022} 0143"})),
                &needles
            ),
            None
        );
        // Digits split over two strings are not one run.
        assert_eq!(
            digit_leak(&texts(&json!(["+1 202 5", "55 0143"])), &needles),
            None
        );
        // An integer carries its digits too.
        assert_eq!(
            digit_leak(&texts(&json!({"phone": 12_025_550_143_u64})), &needles),
            Some("+12025550143")
        );
    }

    #[test]
    fn the_digit_scan_survives_nul_keys_stray_bytes_duplicates_and_html_pages() {
        let needles = ["+12025550143"];
        let leaks = |body: &[u8]| {
            body_texts(&String::from_utf8_lossy(body))
                .and_then(|texts| digit_leak(&texts, &needles))
        };
        // A key with U+0000 and an invalid byte inside a string keep the body JSON.
        assert_eq!(
            leaks(b"{\"a\\u0000b\": \"+1 202 555 0143 \xff\"}"),
            Some("+12025550143")
        );
        assert_eq!(
            leaks(b"{\"\\u0000\": \"+1 202 555 0143\"}"),
            Some("+12025550143")
        );
        // A duplicate key keeps both values.
        assert_eq!(
            leaks(b"{\"v\": \"+1 202 555 0143\", \"v\": \"x\"}"),
            Some("+12025550143")
        );
        // Stray bytes after an object or an array, and the page embedded in HTML.
        assert_eq!(
            leaks(b"{\"v\": \"+1 202 555 0143\"}\xff\xfe"),
            Some("+12025550143")
        );
        assert_eq!(leaks(b"[\"+1 202 555 0143\"]\xff"), Some("+12025550143"));
        assert_eq!(
            leaks(
                b"<div id=\"app\" data-page=\"{&quot;v&quot;:&quot;+1 202 555 0143&quot;}\"></div>"
            ),
            Some("+12025550143")
        );
        // An echo of the client's own input in `meta.ignored` is left out, in HTML too.
        assert_eq!(
            leaks(b"<div data-page=\"{&quot;meta&quot;:{&quot;ignored&quot;:[&quot;+1 202 555 0143&quot;]}}\"></div>"),
            None
        );
        assert_eq!(body_texts("<p>no json</p>"), None);
        // A body broken between tokens is not JSON at all: the caller fails a JSON answer.
        assert_eq!(body_texts("{\"v\": \"+1 202 555 0143\"\u{fffd}}"), None);
    }

    #[test]
    fn only_page_gets_without_headers_are_page_visits() {
        assert!(is_page_visit(
            &json!({"method": "GET", "url": "/dashboard"})
        ));
        assert!(is_page_visit(&json!({"url": "/items/1"})));
        assert!(!is_page_visit(
            &json!({"method": "GET", "url": "/dashboard", "headers": {"X-Xitekit": "1"}})
        ));
        assert!(!is_page_visit(
            &json!({"method": "GET", "url": "/_xk/dashboard/x/widgets/y"})
        ));
        assert!(!is_page_visit(
            &json!({"method": "POST", "url": "/dashboard"})
        ));
    }

    #[test]
    fn a_table_widget_answer_reads_absent_table_lists_as_empty_and_nothing_else() {
        let schema = Some("dashboard.schema.json#/$defs/tableWidgetResponse");
        let expected = json!({"table": {"id": "t", "actions": [], "filters": [],
            "selectable": false, "buttons": {"global": [], "row": []}, "columns": []},
            "data": {"rows": []}});
        let sent = json!({"table": {"id": "t", "columns": []}, "data": {"rows": []}});
        assert!(body_problems(schema, &expected, &sent, &[], false).is_empty());
        let selectable = json!({"table": {"id": "t", "columns": [], "selectable": true},
            "data": {"rows": []}});
        assert_eq!(
            body_problems(schema, &expected, &selectable, &[], false).len(),
            1
        );
        // Other answers are compared as sent.
        assert_eq!(body_problems(None, &expected, &sent, &[], false).len(), 1);
    }
}

//! Auth and profile page presets (§8.6, decision Q1).
//!
//! Each builder returns an ordinary [`Form`] with `kind: "form"`, `mode: "page"`, no model, a
//! `/_xk/auth/*` or `/_xk/profile/*` endpoint and `autocomplete` on every password and email
//! input. The server may add or replace fields afterwards. Endpoints answer 422
//! (`validation-error.schema.json`) or a redirect ([`AuthResponse`]).
//!
//! Covered: [`login`], [`register`], [`forgot`], [`reset`], [`profile_edit`],
//! [`profile_password`], the two-factor challenge [`two_factor`] and settings
//! [`profile_two_factor`] (D76), and the [`LOGOUT`] endpoint (logout is an action, not a form).
//! The verify builder is deferred; its [`FormPreset`] value exists.
//!
//! The fields are the application's to choose (§8.6: "the server may supplement or replace
//! fields"; `form.schema.json#/$defs/presetRules` only asks for `mode: page`, no model, the
//! preset endpoint and `autocomplete` on password and email inputs):
//!
//! - [`profile_edit_with`] and [`register_with`] take the application's own fields in place of
//!   `name` (such as `first_name` and `last_name`), and keep the preset's email (and password)
//!   inputs, endpoint, mode, method and dictionary texts;
//! - [`Form::without_remember`] drops the remember-me checkbox of [`login`];
//! - [`Form::field`] adds fields to any preset, and [`Form::without_field`] removes one.
//!
//! Input names are unique within a form, a field's `<name>_confirmation` input included (D28);
//! on a preset form every rendered field that the dictionaries do not label
//! ([`dictionary_labels`]) carries a `label` (D29); and a password input never carries a value
//! (D20). A form that breaks any of them fails to serialize and to deserialize.
//!
//! Each builder matches its spec fixture (`fixtures/auth/valid/*.json`). `login` and
//! `profile_password` carry English texts; `forgot`, `reset` and `profile_edit` carry no title or
//! submit label, so the renderer takes them from its dictionaries (`auth.<preset>.title`,
//! `auth.<preset>.submit`, decision D15). Set `.title(..)` / `.submit(..)` to send
//! server-localized text instead.
//!
//! An `auth.*` page must render in the `auth` layout: [`Page::form`](crate::Page::form) records
//! it ([`Page::layout`](crate::Page::layout)) and the framework adapter puts it in
//! `xk.layout`.

use serde::{Deserialize, Serialize};

use crate::field::Field;
use crate::form::{Form, FormPreset, SubmitMethod};

/// Login endpoint.
pub const LOGIN: &str = "/_xk/auth/login";
/// Logout endpoint (POST, answers a redirect).
pub const LOGOUT: &str = "/_xk/auth/logout";
/// Forgot-password endpoint.
pub const FORGOT: &str = "/_xk/auth/forgot-password";
/// Reset-password endpoint.
pub const RESET: &str = "/_xk/auth/reset-password";
/// Profile endpoint.
pub const PROFILE: &str = "/_xk/profile";
/// Change-password endpoint.
pub const PROFILE_PASSWORD: &str = "/_xk/profile/password";
/// Registration endpoint.
pub const REGISTER: &str = "/_xk/auth/register";
/// Two-factor challenge endpoint (D76).
pub const TWO_FACTOR: &str = "/_xk/auth/two-factor";
/// Sign-in-by-code endpoint (D109): its own endpoint, never the password one.
pub const LOGIN_CODE: &str = "/_xk/auth/login-code";
/// One-time-code endpoint of the `auth.otp` page (D109).
pub const OTP: &str = "/_xk/auth/code";
/// Name of the account's number input on a phone form (D109).
pub const PHONE: &str = "phone";
/// Name of the one-time-code input of a code page (D109).
pub const CODE: &str = "code";
/// Longest code a code page accepts (D109: at least 6 digits, a reset code SHOULD have 8).
pub const CODE_MAX_LENGTH: u32 = 8;
/// Two-factor settings endpoint (D76): the actions post to `{endpoint}/enable`, `/confirm`,
/// `/recovery-codes` and `/disable`.
pub const PROFILE_TWO_FACTOR: &str = "/_xk/profile/two-factor";
/// Endpoint of the `profile.social` page form (D215); its actions are `{endpoint}/link` and
/// `{endpoint}/unlink`.
pub const PROFILE_SOCIAL: &str = "/_xk/profile/social";
/// Endpoint of the `auth.consent` page form (D241): the decision posts here.
pub const AUTH_CONSENT: &str = "/_xk/auth/consent";
/// Endpoint of the `profile.mcp` page form (D242); its calls are `{endpoint}/tokens`,
/// `{endpoint}/tokens/{id}/level|revoke` and `{endpoint}/connections/{id}/level|revoke`.
pub const PROFILE_MCP: &str = "/_xk/profile/mcp";
/// Endpoint of [`profile_sessions`]; its calls are `POST {endpoint}/{id}/end` and
/// `POST {endpoint}/end-others` (D254).
pub const PROFILE_SESSIONS: &str = "/_xk/profile/sessions";

/// Password confirmation endpoint (D253): `POST` with `{password}`; the `auth.confirm` page
/// posts here too.
pub const CONFIRM_PASSWORD: &str = "/_xk/auth/confirm-password";

/// The code page of a new browser (D256): `POST` with `{code, remember_device?}`, and a plain-JSON
/// `POST` to `{NEW_BROWSER}/resend`.
pub const NEW_BROWSER: &str = "/_xk/auth/browser";

/// Name of the remember-me checkbox of [`login`].
pub const REMEMBER: &str = "remember";

/// Field names the shared dictionaries label on a preset form (`auth.field.<name>`; the table
/// "Field labels" in the spec's `docs/dashboard.md`, D29). Pinned to the spec's dictionaries at
/// `spec.lock`; any other field the application adds needs a `label`.
pub const DICTIONARY_FIELD_NAMES: &[&str] = &[
    "code",
    "email",
    "name",
    "password",
    "phone",
    "recovery_code",
    "remember",
    "remember_device",
];

/// Whether the shared dictionaries label `field` on a preset form, so it may go without
/// `label` (D29; "Field labels" in the spec's `docs/dashboard.md`):
///
/// - a password input with `autocomplete: "new-password"` (`ui.password.new`);
/// - the password input named `current_password` (`ui.password.current`; D51: the single
///   canonical name, `currentPassword` is not a match), which sends `autocomplete:
///   "current-password"` (D112);
/// - any field named in [`DICTIONARY_FIELD_NAMES`] (`auth.field.<name>`).
///
/// The `<name>_confirmation` input of a field with `confirmation: true` is labelled by
/// `ui.password.confirm`; it is not a field of its own. A field this returns `false` for needs a
/// `label` when it is rendered, or the form fails to serialize and to deserialize:
///
/// ```
/// use xitekit_core::{Field, auth};
///
/// assert!(auth::dictionary_labels(&Field::email("email")));
/// assert!(auth::dictionary_labels(&Field::password("pin").autocomplete("new-password")));
/// assert!(!auth::dictionary_labels(&Field::text("first_name")));
/// ```
#[must_use]
pub fn dictionary_labels(field: &Field) -> bool {
    use crate::field::{FieldType, InputType};

    let password =
        field.field_type == FieldType::Text && field.input_type == Some(InputType::Password);
    let autocomplete = field.autocomplete.as_deref();
    (password && autocomplete == Some("new-password"))
        || (password
            && field.name == "current_password"
            && autocomplete == Some("current-password"))
        || DICTIONARY_FIELD_NAMES.contains(&field.name.as_str())
}

/// Successful auth step: where to go next (`auth.schema.json#/$defs/response`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct AuthResponse {
    /// Target.
    pub redirect: crate::LocalHref,
    /// Message for a toast.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl AuthResponse {
    /// Redirect to `href`.
    pub fn redirect(href: impl Into<crate::LocalHref>) -> Self {
        Self {
            redirect: href.into(),
            message: None,
        }
    }

    /// Add a message.
    #[must_use]
    pub fn message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }
}

/// `auth.login`: email, password, remember me, without links. Matches
/// `fixtures/auth/valid/login-without-links.json`; with
/// `.links(AuthLinks::new().forgot("/forgot-password").register("/register"))` it matches
/// `fixtures/auth/valid/login.json`.
#[must_use]
pub fn login() -> Form {
    Form::preset(FormPreset::Login, "auth.login", LOGIN)
        .title("Sign in")
        .field(Field::email("email").autocomplete("username").required())
        .field(
            Field::password("password")
                .autocomplete("current-password")
                .required(),
        )
        .field(Field::checkbox(REMEMBER))
        .submit("Sign in", SubmitMethod::Post)
}

impl Form {
    /// The form without the remember-me checkbox ([`REMEMBER`]) and its value, for an
    /// application whose users cannot be remembered (no remember-token storage):
    ///
    /// ```
    /// use xitekit_core::auth;
    ///
    /// let login = auth::login().without_remember();
    /// let json = serde_json::to_value(&login).unwrap();
    /// assert!(json["fields"].as_array().unwrap().iter().all(|field| field["name"] != "remember"));
    /// assert!(json["values"].get("remember").is_none());
    /// ```
    ///
    /// The form only stops showing the checkbox: the login handler must also stop asking for
    /// a remember cookie (`Auth::attempt(..).remember(false)`), whatever a client posts.
    #[must_use]
    pub fn without_remember(self) -> Self {
        self.without_field(REMEMBER)
    }
}

/// Links of an `auth.*` preset page (`form.schema.json#/$defs/authLinks`): where "Forgot your
/// password?" (`forgot`, label `auth.login.forgot_link`) and "Create an account" (`register`,
/// label `auth.login.register_link`) go.
///
/// A link that is absent is not rendered: that is how a backend switches off registration or
/// password reset, and the client never builds these URLs itself. Each link is a
/// [`NavHref`](crate::NavHref) (D21): a same-origin path or an absolute `https://` URL of an
/// external identity provider, never `http:`, userinfo or `//host`. Only `auth.*` preset forms
/// may carry links, and never an empty `links` object ([`Form::links`] drops an empty one).
///
/// ```
/// use xitekit_core::auth::{self, AuthLinks};
///
/// let login = auth::login().links(AuthLinks::new().forgot("/forgot-password"));
/// let json = serde_json::to_value(&login).unwrap();
/// assert_eq!(json["links"], serde_json::json!({"forgot": "/forgot-password"}));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    deny_unknown_fields,
    try_from = "AuthLinksWire"
)]
#[non_exhaustive]
pub struct AuthLinks {
    /// Forgot-password page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forgot: Option<crate::NavHref>,
    /// Registration page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub register: Option<crate::NavHref>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AuthLinksWire {
    #[serde(default)]
    forgot: Option<crate::NavHref>,
    #[serde(default)]
    register: Option<crate::NavHref>,
}

impl TryFrom<AuthLinksWire> for AuthLinks {
    type Error = &'static str;

    fn try_from(wire: AuthLinksWire) -> Result<Self, Self::Error> {
        let links = Self {
            forgot: wire.forgot,
            register: wire.register,
        };
        if links.is_empty() {
            Err("`links` needs at least one link")
        } else {
            Ok(links)
        }
    }
}

impl AuthLinks {
    /// No links.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Link to the forgot-password page.
    #[must_use]
    pub fn forgot(mut self, href: impl Into<crate::NavHref>) -> Self {
        self.forgot = Some(href.into());
        self
    }

    /// Link to the registration page.
    #[must_use]
    pub fn register(mut self, href: impl Into<crate::NavHref>) -> Self {
        self.register = Some(href.into());
        self
    }

    /// Whether no link is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.forgot.is_none() && self.register.is_none()
    }
}

impl Form {
    /// Links of an `auth.*` preset page; an empty [`AuthLinks`] removes them. Serializing links
    /// on a form without an `auth.*` preset fails.
    #[must_use]
    pub fn links(mut self, links: AuthLinks) -> Self {
        self.links = Some(links).filter(|links| !links.is_empty());
        self
    }
}

/// `auth.forgot`: email to send a reset link to. Matches `fixtures/auth/valid/forgot.json`.
#[must_use]
pub fn forgot() -> Form {
    Form::preset(FormPreset::Forgot, "auth.forgot", FORGOT)
        .field(Field::email("email").autocomplete("email").required())
        .submit_method(SubmitMethod::Post)
}

/// `auth.reset`: new password for the reset `token` (sent back as a hidden field). Matches
/// `fixtures/auth/valid/reset.json`.
#[must_use]
pub fn reset(token: impl Into<String>, email: impl Into<String>) -> Form {
    Form::preset(FormPreset::Reset, "auth.reset", RESET)
        .field(Field::hidden("token"))
        .field(Field::email("email").autocomplete("username").required())
        .field(
            Field::password("password")
                .autocomplete("new-password")
                .confirmation()
                .required(),
        )
        .value("token", token.into())
        .value("email", email.into())
        .value("password_confirmation", "")
        .submit_method(SubmitMethod::Post)
}

/// `profile.edit`: name and email of the logged-in user. Matches
/// `fixtures/auth/valid/profile-edit.json`. [`profile_edit_with`] takes other fields than
/// `name`.
#[must_use]
pub fn profile_edit(name: impl Into<String>, email: impl Into<String>) -> Form {
    profile_edit_with([(name_input(), name.into().into())], email)
}

/// `profile.edit` with the application's own fields, each with its initial value, in place of
/// `name`, followed by the preset's `email` input (`autocomplete: email`, required). The rest
/// is the preset's: endpoint [`PROFILE`], page mode, no model, `POST`, and no title or submit
/// label, so the renderer takes them from its dictionaries.
///
/// ```
/// use serde_json::json;
/// use xitekit_core::{Field, auth};
///
/// let form = auth::profile_edit_with(
///     [
///         (Field::text("first_name").label("First name").autocomplete("given-name").required(), json!("Ada")),
///         (Field::text("last_name").label("Last name").autocomplete("family-name").required(), json!("Example")),
///     ],
///     "ada@example.test",
/// );
/// let json = serde_json::to_value(&form).unwrap();
/// assert_eq!(json["values"], json!({"first_name": "Ada", "last_name": "Example", "email": "ada@example.test"}));
/// assert_eq!(json["fields"][2]["autocomplete"], "email");
/// ```
///
/// Give every field a `label` unless the dictionaries label it (D29, [`dictionary_labels`]: the
/// names in [`DICTIONARY_FIELD_NAMES`] and the `ui.password.*` inputs); a rendered field without
/// one fails to serialize. A field named `email` would be listed twice, and a form whose input
/// names repeat fails to serialize (D28); so does a password input with a value (D20), and an
/// email or password input without `autocomplete` (`presetRules` covers the application's inputs
/// too).
#[must_use]
pub fn profile_edit_with<I>(fields: I, email: impl Into<String>) -> Form
where
    I: IntoIterator<Item = (Field, serde_json::Value)>,
{
    let form = Form::preset(FormPreset::ProfileEdit, "profile.edit", PROFILE);
    with_fields(form, fields)
        .field(Field::email("email").autocomplete("email").required())
        .value("email", email.into())
        .submit_method(SubmitMethod::Post)
}

/// `auth.register`: name, email (the account name, `autocomplete: username`) and a new
/// password with its confirmation. Matches `fixtures/auth/valid/register.json`;
/// [`register_with`] takes other fields than `name`.
#[must_use]
pub fn register() -> Form {
    register_with([(name_input(), serde_json::Value::from(""))])
}

/// `auth.register` with the application's own fields, each with its initial value, in place of
/// `name`, followed by the preset's `email` and `password` inputs (as in [`register`]). The rest
/// is the preset's: endpoint [`REGISTER`], page mode, no model, `POST`, dictionary texts. As
/// for [`profile_edit_with`], label the fields the dictionaries do not (D29), keep the input
/// names unique (D28: the preset's `password` owns `password_confirmation`, so an application
/// field of that name fails), give password inputs no value and email or password inputs an
/// `autocomplete`.
#[must_use]
pub fn register_with<I>(fields: I) -> Form
where
    I: IntoIterator<Item = (Field, serde_json::Value)>,
{
    let form = Form::preset(FormPreset::Register, "auth.register", REGISTER);
    with_fields(form, fields)
        .field(Field::email("email").autocomplete("username").required())
        .field(
            Field::password("password")
                .autocomplete("new-password")
                .confirmation()
                .required(),
        )
        .value("password_confirmation", "")
        .submit_method(SubmitMethod::Post)
}

/// The account's number on a phone form (D109): a `phone` field named [`PHONE`] with
/// `autocomplete: tel`, offering `countries` (ISO 3166-1 alpha-2, the first one preselected).
/// With no countries the field has neither `country` nor `countries` (the renderer's default
/// regions). The server normalizes the submitted number to E.164 before any lookup.
#[must_use]
pub fn phone_input<I>(countries: I) -> Field
where
    I: IntoIterator,
    I::Item: Into<String>,
{
    let countries: Vec<String> = countries.into_iter().map(Into::into).collect();
    let field = Field::phone(PHONE).autocomplete("tel").required();
    match countries.first().cloned() {
        Some(first) => field.country(first).countries(countries),
        None => field,
    }
}

/// `auth.login` by phone and password (D109): the [`phone_input`] in place of `email`, then the
/// password and remember-me inputs of [`login`]. A failure is `auth.failed` under `phone` for
/// every number. With `.without_remember()` it matches `fixtures/auth/valid/login-phone.json`.
#[must_use]
pub fn login_phone(phone: Field) -> Form {
    Form::preset(FormPreset::Login, "auth.login", LOGIN)
        .field(phone)
        .value(PHONE, serde_json::Value::Null)
        .field(
            Field::password("password")
                .autocomplete("current-password")
                .required(),
        )
        .field(Field::checkbox(REMEMBER))
        .submit_method(SubmitMethod::Post)
}

/// The sign-in-by-code form (D109): `auth.login` with only the number, posting to
/// [`LOGIN_CODE`]. Every accepted submit answers `auth.otp.sent` and goes to the [`otp`] page.
/// Matches `fixtures/auth/valid/login-phone-code.json`.
#[must_use]
pub fn login_code(phone: Field) -> Form {
    Form::preset(FormPreset::Login, "auth.login.code", LOGIN_CODE)
        .field(phone)
        .value(PHONE, serde_json::Value::Null)
        .submit_method(SubmitMethod::Post)
}

/// `auth.register` by phone (D109): the application's fields, then the number, and no password
/// (the [`otp_sign_up`] page sets it). Matches `fixtures/auth/valid/register-phone.json` with
/// `[(Field::text("name").autocomplete("name").required(), "".into())]`.
#[must_use]
pub fn register_phone_with<I>(fields: I, phone: Field) -> Form
where
    I: IntoIterator<Item = (Field, serde_json::Value)>,
{
    let form = Form::preset(FormPreset::Register, "auth.register", REGISTER);
    with_fields(form, fields)
        .field(phone)
        .value(PHONE, serde_json::Value::Null)
        .submit_method(SubmitMethod::Post)
}

/// `auth.forgot` by phone (D109): answers like a code request and goes to [`reset_code`].
/// Matches `fixtures/auth/valid/forgot-phone.json`.
#[must_use]
pub fn forgot_phone(phone: Field) -> Form {
    Form::preset(FormPreset::Forgot, "auth.forgot", FORGOT)
        .field(phone)
        .value(PHONE, serde_json::Value::Null)
        .submit_method(SubmitMethod::Post)
}

/// `auth.reset` by code (D109): the one-time `code` and a new password, no identifier (the
/// pending reset lives in the session). Matches `fixtures/auth/valid/reset-phone-code.json`.
#[must_use]
pub fn reset_code() -> Form {
    Form::preset(FormPreset::Reset, "auth.reset", RESET)
        .field(code_input())
        .field(new_password())
        .value(CODE, "")
        .value("password", "")
        .value("password_confirmation", "")
        .submit_method(SubmitMethod::Post)
}

/// `auth.otp`: the code page of a sign-in by code (D109), posting to [`OTP`]. It shows nothing
/// about the number. Matches `fixtures/auth/valid/otp.json`.
#[must_use]
pub fn otp() -> Form {
    Form::preset(FormPreset::Otp, "auth.otp", OTP)
        .field(code_input())
        .value(CODE, "")
        .submit_method(SubmitMethod::Post)
}

/// `auth.otp` of a phone sign-up (D109): the code and the new password, which only the holder
/// of the code sets. Matches `fixtures/auth/valid/otp-sign-up-password.json`.
#[must_use]
pub fn otp_sign_up() -> Form {
    otp()
        .field(new_password())
        .value("password", "")
        .value("password_confirmation", "")
}

fn code_input() -> Field {
    Field::input(crate::field::InputType::Text, CODE)
        .autocomplete("one-time-code")
        .max_length(CODE_MAX_LENGTH)
        .required()
}

fn new_password() -> Field {
    Field::password("password")
        .autocomplete("new-password")
        .confirmation()
        .required()
}

/// The spec's `name` input of `profile.edit` and `auth.register`.
fn name_input() -> Field {
    Field::text("name").autocomplete("name").required()
}

fn with_fields<I>(form: Form, fields: I) -> Form
where
    I: IntoIterator<Item = (Field, serde_json::Value)>,
{
    fields.into_iter().fold(form, |form, (field, value)| {
        let name = field.name.clone();
        form.field(field).value(name, value)
    })
}

/// `profile.password`: current and new password. Matches
/// `fixtures/auth/valid/profile-password.json`.
#[must_use]
pub fn profile_password() -> Form {
    Form::preset(
        FormPreset::ProfilePassword,
        "profile.password",
        PROFILE_PASSWORD,
    )
    .title("Change password")
    .field(password_input("current_password", "current-password").current_password())
    .field(password_input("password", "new-password").confirmation())
    .value("password_confirmation", "")
}

/// `auth.confirm`: the page that asks a signed-in actor for the current password before a
/// protected call (D253 item 6), one required `password` input with `autocomplete:
/// current-password`, posting to [`CONFIRM_PASSWORD`]. Title and submit label come from the
/// renderer's dictionaries (`auth.confirm.*`) unless set. Matches `fixtures/auth/valid/confirm.json`.
///
/// ```
/// let form = xitekit_core::auth::confirm_password();
/// assert_eq!(form.endpoint, xitekit_core::auth::CONFIRM_PASSWORD);
/// ```
#[must_use]
pub fn confirm_password() -> Form {
    Form::preset(FormPreset::Confirm, "auth.confirm", CONFIRM_PASSWORD)
        .field(password_input("password", "current-password").required())
}

/// `auth.browser`: the page that asks for the code mailed to an actor without two-factor who
/// signs in from a browser they have not confirmed (D256). Add the "Trust this device" checkbox
/// with [`Form::remember_device`]. Title, text, submit and "Send a new code" come from the
/// renderer's dictionaries (`auth.browser.*`).
///
/// The page names nothing of the account, the address the mail went to included. Matches
/// `fixtures/auth/valid/browser.json`. Send it only to renderers on a spec release with D256.
///
/// ```
/// let form = xitekit_core::auth::new_browser().remember_device();
/// assert_eq!(form.endpoint, xitekit_core::auth::NEW_BROWSER);
/// ```
#[must_use]
pub fn new_browser() -> Form {
    Form::preset(FormPreset::Browser, "auth.browser", NEW_BROWSER)
        .field(
            Field::input(crate::field::InputType::Text, "code")
                .autocomplete("one-time-code")
                .required()
                .max_length(64),
        )
        .value("code", "")
}

/// The answer of `{NEW_BROWSER}/resend` (`auth.schema.json#/$defs/browserResponse`, D256), always
/// with `Cache-Control: no-store`. It is the same when a limit kept the mail back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "status", rename_all = "lowercase", deny_unknown_fields)]
#[non_exhaustive]
pub enum BrowserResponse {
    /// A new code was sent if one could be.
    Sent {},
}

// The profile-password fixture leaves `trim` out, so this input does too.
fn password_input(name: &str, autocomplete: &str) -> Field {
    Field::input(crate::field::InputType::Password, name).autocomplete(autocomplete)
}

pub use crate::mcp::{
    ConsentLevel, ConsentResponse, ConsentState, LevelDays, MAX_PREFIX_SECRET_CHARS, McpClient,
    McpConnection, McpItemAction, McpLevel, McpLimits, McpMaxLevel, McpPageAction, McpReauth,
    McpResponse, McpState, McpToken, PERSONAL_TOKEN_PREFIX, is_consent_redirect, is_mcp_host,
    is_token_prefix, is_token_secret,
};
pub use crate::sessions::{
    MAX_SIGN_INS, SessionsPageAction, SessionsResponse, SessionsState, SignIn, SignInAction,
    SignInClient, SignInDevice, is_place, is_sign_in_id,
};
pub use crate::social::{
    AuthProvider, MAX_PROVIDERS, SocialAction, SocialProvider, SocialResponse, SocialState,
    SocialStatus, is_display_account, is_provider_id, is_start_href,
};
pub use crate::two_factor::{
    MAX_RECOVERY_CODES, MIN_RECOVERY_CODES, TwoFactorAction, TwoFactorResponse, TwoFactorSetup,
    TwoFactorState, TwoFactorStatus, normalize_recovery_code, recovery_codes_problem,
};

/// Name of the remember-device checkbox of [`two_factor`] (D76 item 5).
pub const REMEMBER_DEVICE: &str = "remember_device";

/// `auth.twofactor`: the sign-in challenge after a correct password (D76 item 2), with a TOTP
/// `code` (`autocomplete: one-time-code`) and a `recovery_code` (`autocomplete: off`); the
/// renderer shows one at a time with a toggle. Drop the recovery input with
/// `.without_field("recovery_code")` for an actor without recovery codes, and add the
/// remember-device checkbox with [`Form::remember_device`] only when the application offers it.
/// Matches `fixtures/auth/valid/twofactor-recovery-remember.json` with the checkbox.
///
/// The page shows nothing about the account (no name, email or avatar), so give it no title
/// that names the actor.
///
/// ```
/// use xitekit_core::auth;
///
/// let json = serde_json::to_value(auth::two_factor()).unwrap();
/// assert_eq!(json["preset"], "auth.twofactor");
/// assert_eq!(json["values"], serde_json::json!({"code": "", "recovery_code": ""}));
/// ```
#[must_use]
pub fn two_factor() -> Form {
    Form::preset(FormPreset::Twofactor, "auth.twofactor", TWO_FACTOR)
        .field(
            Field::input(crate::field::InputType::Text, "code")
                .autocomplete("one-time-code")
                .max_length(16),
        )
        .field(
            Field::input(crate::field::InputType::Text, "recovery_code")
                .autocomplete("off")
                .max_length(64)
                .trim(true),
        )
        .value("code", "")
        .value("recovery_code", "")
}

impl Form {
    /// The remember-device checkbox ([`REMEMBER_DEVICE`]) of the [`two_factor`] challenge,
    /// unchecked. Add it only when the application offers remember-device (D76 item 5): the
    /// server ignores it otherwise, and on a recovery-code submit.
    #[must_use]
    pub fn remember_device(self) -> Self {
        self.field(Field::checkbox(REMEMBER_DEVICE))
            .value(REMEMBER_DEVICE, false)
    }
}

/// `profile.twofactor`: the two-factor settings of the signed-in actor (D76 item 3), with the
/// `current_password` re-authentication input and the actor's `state`. There is no submit:
/// the renderer shows one button per `state.actions` entry, each a plain-JSON call to
/// `{endpoint}/enable|confirm|recovery-codes|disable`. Matches
/// `fixtures/auth/valid/profile-twofactor-disabled.json` with [`TwoFactorState::disabled`].
///
/// Send it only to renderers on spec 0.6.0-alpha.7 or later.
#[must_use]
pub fn profile_two_factor(state: TwoFactorState) -> Form {
    two_factor_settings(state)
        .field(password_input("current_password", "current-password").current_password())
        .value("current_password", "")
}

/// `profile.twofactor` for an actor without a password: re-authentication with a `code` (a
/// TOTP or recovery code) on `disable` and `recovery-codes`. Only while enabled: a disabled
/// form needs a current-password input (no code exists before enrollment), so this one fails
/// to serialize with [`TwoFactorState::disabled`]. Matches
/// `fixtures/auth/valid/profile-twofactor-code-reauth.json`.
#[must_use]
pub fn profile_two_factor_with_code(state: TwoFactorState) -> Form {
    two_factor_settings(state)
        .field(
            Field::input(crate::field::InputType::Text, "code")
                .autocomplete("one-time-code")
                .max_length(16),
        )
        .value("code", "")
}

/// `profile.social`: the signed-in actor's sign-in providers (D215 item 6), with the
/// `current_password` re-authentication input and the actor's `state`. There is no submit:
/// the renderer shows one button per offered action, each a plain-JSON call to
/// `{endpoint}/link` or `{endpoint}/unlink` with `{values, provider}`. Matches
/// `fixtures/auth/valid/profile-social.json`.
///
/// Send it only to renderers on a spec release with D215.
#[must_use]
pub fn profile_social(state: SocialState) -> Form {
    social_settings(state)
        .field(password_input("current_password", "current-password").current_password())
        .value("current_password", "")
}

/// `profile.social` for an actor without a password: re-authentication with a `code` (a TOTP
/// or recovery code). Offer it only to an actor who has two-factor. Matches
/// `fixtures/auth/valid/profile-social-code-reauth.json`.
#[must_use]
pub fn profile_social_with_code(state: SocialState) -> Form {
    social_settings(state)
        .field(
            Field::input(crate::field::InputType::Text, "code")
                .autocomplete("one-time-code")
                .max_length(16),
        )
        .value("code", "")
}

/// `auth.consent`: the page where the signed-in actor approves an AI agent's connection to the
/// application's MCP server (D241). While `state.reauth` names a level, the form carries the
/// re-authentication field `reauth` asks for (`code` or a current-password input); with
/// [`McpReauth::Signin`] it carries none, and the server sends `write` and `full` as not allowed
/// unless the actor's primary sign-in is at most 5 minutes old. There is no submit: approve and
/// deny are plain-JSON calls to `{endpoint}` answered by [`ConsentResponse`]. Matches
/// `fixtures/auth/valid/consent.json` with [`McpReauth::Password`].
///
/// Send it only to renderers on a spec release with D241.
#[must_use]
pub fn consent(mut state: ConsentState, reauth: McpReauth) -> Form {
    // An actor who signs in only through a provider has no field to re-authenticate with: the
    // levels it would guard are not asked again (D241).
    if reauth == McpReauth::Signin {
        state.reauth.clear();
    }
    let needs_field = !state.reauth.is_empty();
    let mut form = Form::preset(FormPreset::AuthConsent, "auth.consent", AUTH_CONSENT);
    form.consent = Some(state);
    if needs_field {
        reauth_field(form, reauth)
    } else {
        form
    }
}

/// `profile.mcp`: the signed-in actor's personal MCP tokens and connected agents (D242), with
/// the re-authentication field `state.reauth` asks for. There is no submit: every action is a
/// plain-JSON call answered by [`McpResponse`]. Matches `fixtures/auth/valid/profile-mcp.json`.
///
/// Send it only to renderers on a spec release with D242.
#[must_use]
pub fn profile_mcp(state: McpState) -> Form {
    let reauth = state.reauth;
    let mut form = Form::preset(FormPreset::ProfileMcp, "profile.mcp", PROFILE_MCP);
    form.mcp = Some(state);
    reauth_field(form, reauth)
}

/// `profile.sessions`: where the signed-in actor is signed in now (D254), with the
/// re-authentication field `state.reauth` asks for. There is no submit: both actions are
/// plain-JSON calls answered by [`SessionsResponse`]. Matches
/// `fixtures/auth/valid/profile-sessions.json`.
///
/// Send it only to renderers on a spec release with D254.
#[must_use]
pub fn profile_sessions(state: SessionsState) -> Form {
    let reauth = state.reauth;
    let mut form = Form::preset(
        FormPreset::ProfileSessions,
        "profile.sessions",
        PROFILE_SESSIONS,
    );
    form.sessions = Some(state);
    reauth_field(form, reauth)
}

fn reauth_field(form: Form, reauth: McpReauth) -> Form {
    match reauth {
        McpReauth::Password => form
            .field(password_input("current_password", "current-password").current_password())
            .value("current_password", ""),
        McpReauth::Code => form
            .field(
                Field::input(crate::field::InputType::Text, "code")
                    .autocomplete("one-time-code")
                    .max_length(16),
            )
            .value("code", ""),
        _ => form,
    }
}

fn social_settings(state: SocialState) -> Form {
    let mut form = Form::preset(FormPreset::ProfileSocial, "profile.social", PROFILE_SOCIAL);
    form.social = Some(state);
    form
}

fn two_factor_settings(state: TwoFactorState) -> Form {
    let mut form = Form::preset(
        FormPreset::ProfileTwoFactor,
        "profile.twofactor",
        PROFILE_TWO_FACTOR,
    );
    form.two_factor = Some(state);
    form
}

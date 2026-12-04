//! Auth and profile page presets (§8.6, decision Q1).
//!
//! Each builder returns an ordinary [`Form`] with `kind: "form"`, `mode: "page"`, no model, a
//! `/_xk/auth/*` or `/_xk/profile/*` endpoint and `autocomplete` on every password and email
//! input. The server may add or replace fields afterwards. Endpoints answer 422
//! (`validation-error.schema.json`) or a redirect ([`AuthResponse`]).
//!
//! Covered: [`login`], [`forgot`], [`reset`], [`profile_edit`], [`profile_password`] and the
//! [`LOGOUT`] endpoint (logout is an action, not a form). Register, verify and two-factor
//! builders are deferred; their [`FormPreset`] values exist.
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
        .field(Field::checkbox("remember"))
        .submit("Sign in", SubmitMethod::Post)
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
/// `fixtures/auth/valid/profile-edit.json`.
#[must_use]
pub fn profile_edit(name: impl Into<String>, email: impl Into<String>) -> Form {
    Form::preset(FormPreset::ProfileEdit, "profile.edit", PROFILE)
        .field(Field::text("name").autocomplete("name").required())
        .field(Field::email("email").autocomplete("email").required())
        .value("name", name.into())
        .value("email", email.into())
        .submit_method(SubmitMethod::Post)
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

// The profile-password fixture leaves `trim` out, so this input does too.
fn password_input(name: &str, autocomplete: &str) -> Field {
    Field::input(crate::field::InputType::Password, name).autocomplete(autocomplete)
}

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
pub struct AuthResponse {
    /// Target.
    pub redirect: String,
    /// Message for a toast.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl AuthResponse {
    /// Redirect to `href`.
    pub fn redirect(href: impl Into<String>) -> Self {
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

/// `auth.login`: email, password, remember me. Matches `fixtures/auth/valid/login.json`.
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

/// `auth.forgot`: email to send a reset link to.
#[must_use]
pub fn forgot() -> Form {
    Form::preset(FormPreset::Forgot, "auth.forgot", FORGOT)
        .title("Forgot your password?")
        .field(Field::email("email").autocomplete("email").required())
        .submit("Send reset link", SubmitMethod::Post)
}

/// `auth.reset`: new password for the reset `token` (sent back as a hidden field).
#[must_use]
pub fn reset(token: impl Into<String>, email: impl Into<String>) -> Form {
    Form::preset(FormPreset::Reset, "auth.reset", RESET)
        .title("Reset password")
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
        .submit("Reset password", SubmitMethod::Post)
}

/// `profile.edit`: name and email of the logged-in user.
#[must_use]
pub fn profile_edit(name: impl Into<String>, email: impl Into<String>) -> Form {
    Form::preset(FormPreset::ProfileEdit, "profile.edit", PROFILE)
        .title("Profile")
        .field(
            Field::text("name")
                .label("Name")
                .autocomplete("name")
                .required(),
        )
        .field(
            Field::email("email")
                .label("Email")
                .autocomplete("email")
                .required(),
        )
        .value("name", name.into())
        .value("email", email.into())
        .submit("Save", SubmitMethod::Put)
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

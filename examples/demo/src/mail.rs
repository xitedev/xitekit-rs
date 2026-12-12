//! The demo's one mail: the link that finishes a sign-up or resets a password (D158). The demo
//! keeps the default `log` mailer, which writes each link, token included, to the log: that is
//! how a local run gets it. An application configures its provider and never logs these links.

use laravel::mail::{Mailable, Message};

/// Why the link was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkPurpose {
    /// It finishes the sign-up of a new email.
    SignUp,
    /// It resets the password of an account.
    Reset,
}

/// A mail with one link, built from the configured `APP_URL`.
pub struct AccountLink {
    pub purpose: LinkPurpose,
    pub url: String,
}

impl Mailable for AccountLink {
    fn build(&self) -> laravel::Result<Message> {
        let (subject, text) = match self.purpose {
            LinkPurpose::SignUp => (
                "Finish creating your account",
                "Open this link to choose your password and finish creating your account:",
            ),
            LinkPurpose::Reset => (
                "Reset your password",
                "Open this link to choose a new password:",
            ),
        };
        Ok(Message::new()
            .subject(subject)
            .text(format!("{text}\n\n{}\n", self.url)))
    }
}

/// The page a mailed link opens (D158): the reset page with the token as one path segment
/// and the email in the query.
pub fn link_page(token: &str, email: &str) -> laravel::Result<String> {
    let segment = xitekit_core::path_segment(token)
        .ok_or_else(|| laravel::Error::msg("a link token is one path segment"))?;
    Ok(format!(
        "/reset-password/{segment}?email={}",
        xitekit_core::encode_uri_component(email)
    ))
}

/// Mail `to` the link to `local` on the application's own URL, never the request's host.
pub async fn send(to: &str, purpose: LinkPurpose, local: &str) -> laravel::Result<()> {
    let url = xitekit_laravel_rust::mail_link(local)?;
    send_url(to, purpose, url).await
}

/// Mail `to` the link `url` as it is. A failed send is logged, not answered: only a new email
/// or an account gets a mail, so an error answer would tell them from the others (D106, D107).
pub async fn send_url(to: &str, purpose: LinkPurpose, url: String) -> laravel::Result<()> {
    if let Err(error) = laravel::mail::to(to)
        .send(AccountLink { purpose, url })
        .await
    {
        tracing::error!(?purpose, %error, "an account link mail could not be sent");
    }
    Ok(())
}

/// Broken link handling for the controls of `access/sign-up-link` (D158).
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MailFault {
    /// Links are built from the request's forwarded host.
    RequestHost,
    /// A later sign-up of the same email leaves the earlier links working.
    EveryLinkLive,
    /// Sign-up links never expire.
    NoExpiry,
    /// A reset request for a pending email mails a link.
    ResetForPending,
    /// The sign-up answer repeats the link.
    EchoLink,
    /// A refused reset for a pending email says to finish signing up (D187).
    PendingResetTold,
    /// An Inertia sign-up sends no link (D222).
    InertiaNoMail,
    /// An Inertia sign-up is sent to the home page (D222).
    InertiaSentHome,
}

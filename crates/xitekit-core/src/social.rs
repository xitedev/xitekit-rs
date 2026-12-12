//! Sign-in through an external identity provider on the wire (D215): the `providers` buttons of
//! an `auth.login` page, the state of a `profile.social` form and the answers of its actions.
//! Re-exported from [`crate::auth`].
//!
//! The identity's subject at the provider, its tokens and its raw claims never travel: the
//! state carries display text only, and every object is closed.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::common::LocalHref;
use crate::serde_util::wire_enum;

/// Most providers on one page.
pub const MAX_PROVIDERS: usize = 8;

/// Longest provider label, in characters.
const MAX_LABEL: usize = 80;
/// Longest `account` display text, in characters.
const MAX_ACCOUNT: usize = 128;

/// One button of an `auth.login` page (`form.schema.json#/$defs/authProvider`): the
/// application's own start endpoint, never the provider's authorization URL. `google` and
/// `telegram` have built-in brand marks in the renderer; other ids use `icon` or a generic mark.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct AuthProvider {
    /// `^[a-z][a-z0-9-]{0,31}$`, unique on the page.
    pub id: String,
    /// The button text and accessible name, plain text.
    pub label: String,
    /// The start endpoint: a `localHref` without a query or fragment, outside `/_xk/`.
    pub href: LocalHref,
    /// A built-in icon for a provider without a brand mark.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

impl AuthProvider {
    /// A button for provider `id` labelled `label` that starts at `href` (for example
    /// `/auth/google/redirect`).
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        href: impl Into<LocalHref>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            href: href.into(),
            icon: None,
        }
    }

    /// A built-in icon, for a provider without a brand mark.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// The schema rules of the button, or `None` when it conforms.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if let Some(problem) = id_problem(&self.id).or_else(|| label_problem(&self.label)) {
            return Some(problem);
        }
        if !is_start_href(self.href.as_str()) {
            return Some(format!(
                "provider `{}`: `href` `{}` is not a same-origin start endpoint without a query \
                 or fragment, outside `/_xk/` (D215)",
                self.id,
                self.href.as_str().escape_debug()
            ));
        }
        if self
            .icon
            .as_deref()
            .is_some_and(|icon| !crate::common::is_icon(icon))
        {
            return Some(format!(
                "provider `{}`: `icon` is not an icon token",
                self.id
            ));
        }
        None
    }
}

/// The rules of an `auth.login` page's `providers` (D215): 1 to 8 buttons with unique ids.
pub(crate) fn providers_problem(providers: &[AuthProvider]) -> Option<String> {
    if providers.is_empty() || providers.len() > MAX_PROVIDERS {
        return Some(format!(
            "`providers` lists 1 to {MAX_PROVIDERS} buttons, not {} (D215)",
            providers.len()
        ));
    }
    providers
        .iter()
        .find_map(AuthProvider::problem)
        .or_else(|| twice(providers.iter().map(|provider| provider.id.as_str())))
}

wire_enum! {
    /// `social.providers[].status`.
    pub enum SocialStatus {
        /// An identity at this provider is linked to the actor.
        Linked = "linked",
        /// None is.
        Unlinked = "unlinked",
    }
}

wire_enum! {
    /// An action the server offers for one provider of a `profile.social` form now.
    pub enum SocialAction {
        /// `POST {endpoint}/link` (only while unlinked).
        Link = "link",
        /// `POST {endpoint}/unlink` (only while linked, and never for the last way to sign in).
        Unlink = "unlink",
    }
}

/// One provider of a `profile.social` form (`form.schema.json#/$defs/socialProvider`).
/// Serializing and reading check [`problem`](Self::problem).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SocialProvider {
    /// The provider id, as on the login page.
    pub id: String,
    /// The provider's name.
    pub label: String,
    /// Whether an identity is linked.
    pub status: SocialStatus,
    /// Display text of the linked identity (a masked email, a name, `@username`): never the
    /// subject at the provider.
    pub account: Option<String>,
    /// When it was linked, a UTC instant.
    pub linked_at: Option<String>,
    /// What the actor may do now.
    pub actions: Vec<SocialAction>,
}

impl SocialProvider {
    /// A linked provider; `unlink` is offered when `may_unlink` (never for the actor's last way
    /// to sign in).
    pub fn linked(id: impl Into<String>, label: impl Into<String>, may_unlink: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            status: SocialStatus::Linked,
            account: None,
            linked_at: None,
            actions: if may_unlink {
                vec![SocialAction::Unlink]
            } else {
                Vec::new()
            },
        }
    }

    /// An unlinked provider; `link` is offered when `may_link` (not for Telegram while the
    /// actor has no two-factor, by default).
    pub fn unlinked(id: impl Into<String>, label: impl Into<String>, may_link: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            status: SocialStatus::Unlinked,
            account: None,
            linked_at: None,
            actions: if may_link {
                vec![SocialAction::Link]
            } else {
                Vec::new()
            },
        }
    }

    /// The linked identity's display text.
    #[must_use]
    pub fn account(mut self, account: impl Into<String>) -> Self {
        self.account = Some(account.into());
        self
    }

    /// When the identity was linked, a UTC instant such as `2026-12-11T10:00:00Z`.
    #[must_use]
    pub fn linked_at(mut self, instant: impl Into<String>) -> Self {
        self.linked_at = Some(instant.into());
        self
    }

    /// Whether `action` is offered now.
    #[must_use]
    pub fn offers(&self, action: SocialAction) -> bool {
        self.actions.contains(&action)
    }

    /// The schema rules of the provider, or `None` when it conforms.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if let Some(problem) = id_problem(&self.id).or_else(|| label_problem(&self.label)) {
            return Some(problem);
        }
        let allowed = match self.status {
            SocialStatus::Linked => SocialAction::Unlink,
            SocialStatus::Unlinked => SocialAction::Link,
        };
        if self.actions.len() > 1 || self.actions.iter().any(|action| *action != allowed) {
            return Some(format!(
                "provider `{}`: a `{}` provider offers at most `{}` (D215)",
                self.id, self.status, allowed
            ));
        }
        if self.status == SocialStatus::Unlinked
            && (self.account.is_some() || self.linked_at.is_some())
        {
            return Some(format!(
                "provider `{}`: an unlinked provider has no `account` or `linkedAt` (D215)",
                self.id
            ));
        }
        if let Some(account) = &self.account
            && !is_display_account(account)
        {
            return Some(format!(
                "provider `{}`: `account` is display text of 1 to {MAX_ACCOUNT} characters, \
                 never the subject id, a URL or a token (D215)",
                self.id
            ));
        }
        if self
            .linked_at
            .as_deref()
            .is_some_and(|instant| !crate::form::is_instant(instant))
        {
            return Some(format!(
                "provider `{}`: `linkedAt` is not a UTC instant",
                self.id
            ));
        }
        None
    }
}

/// The actor's providers on a `profile.social` form (`form.schema.json#/$defs/socialState`).
/// It carries no subject, token or claim. Serializing and reading check
/// [`problem`](Self::problem).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SocialState {
    /// The providers, in order.
    pub providers: Vec<SocialProvider>,
}

impl SocialState {
    /// The state of `providers`.
    pub fn new(providers: impl IntoIterator<Item = SocialProvider>) -> Self {
        Self {
            providers: providers.into_iter().collect(),
        }
    }

    /// The provider `id`, if listed.
    #[must_use]
    pub fn provider(&self, id: &str) -> Option<&SocialProvider> {
        self.providers.iter().find(|provider| provider.id == id)
    }

    /// The schema rules of the state, or `None` when it conforms.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if self.providers.is_empty() || self.providers.len() > MAX_PROVIDERS {
            return Some(format!(
                "`social.providers` lists 1 to {MAX_PROVIDERS} providers, not {} (D215)",
                self.providers.len()
            ));
        }
        self.providers
            .iter()
            .find_map(SocialProvider::problem)
            .or_else(|| twice(self.providers.iter().map(|provider| provider.id.as_str())))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SocialProviderWire {
    id: String,
    label: String,
    status: SocialStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    linked_at: Option<String>,
    actions: Vec<SocialAction>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SocialStateWire {
    providers: Vec<SocialProviderWire>,
}

impl Serialize for SocialState {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        SocialStateWire {
            providers: self
                .providers
                .iter()
                .map(|provider| SocialProviderWire {
                    id: provider.id.clone(),
                    label: provider.label.clone(),
                    status: provider.status,
                    account: provider.account.clone(),
                    linked_at: provider.linked_at.clone(),
                    actions: provider.actions.clone(),
                })
                .collect(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SocialState {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = SocialStateWire::deserialize(deserializer)?;
        let state = Self {
            providers: wire
                .providers
                .into_iter()
                .map(|provider| SocialProvider {
                    id: provider.id,
                    label: provider.label,
                    status: provider.status,
                    account: provider.account,
                    linked_at: provider.linked_at,
                    actions: provider.actions,
                })
                .collect(),
        };
        match state.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(state),
        }
    }
}

/// The answer of a `profile.social` action (`auth.schema.json#/$defs/socialResponse`), always
/// with `Cache-Control: no-store`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SocialResponse {
    /// `link`: the provider's start endpoint, which the renderer opens with a full load.
    Redirect(LocalHref),
    /// `unlink` succeeded; the renderer reloads the page.
    Unlinked,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum SocialResponseWire {
    Redirect { redirect: LocalHref },
    Status { status: UnlinkedTag },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum UnlinkedTag {
    Unlinked,
}

impl Serialize for SocialResponse {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Redirect(href) if !is_start_href(href.as_str()) => {
                Err(serde::ser::Error::custom(
                    "a link answer's `redirect` is a start endpoint without a query or fragment, \
                     outside `/_xk/` (D215)",
                ))
            }
            Self::Redirect(href) => SocialResponseWire::Redirect {
                redirect: href.clone(),
            }
            .serialize(serializer),
            Self::Unlinked => SocialResponseWire::Status {
                status: UnlinkedTag::Unlinked,
            }
            .serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for SocialResponse {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match SocialResponseWire::deserialize(deserializer)? {
            SocialResponseWire::Redirect { redirect } if is_start_href(redirect.as_str()) => {
                Ok(Self::Redirect(redirect))
            }
            SocialResponseWire::Redirect { .. } => Err(serde::de::Error::custom(
                "a link answer's `redirect` is a start endpoint without a query or fragment (D215)",
            )),
            SocialResponseWire::Status { .. } => Ok(Self::Unlinked),
        }
    }
}

/// Whether `id` is a provider id: `^[a-z][a-z0-9-]{0,31}$`.
#[must_use]
pub fn is_provider_id(id: &str) -> bool {
    let mut bytes = id.bytes();
    bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && id.len() <= 32
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether `href` is a start endpoint (D215): a `localHref` without a query or fragment,
/// outside `/_xk/`.
#[must_use]
pub fn is_start_href(href: &str) -> bool {
    crate::common::check_local_href(href).is_ok()
        && !href.contains(['?', '#'])
        && href != "/_xk"
        && !href.starts_with("/_xk/")
}

/// Whether `account` is display text (D215 item 8): 1 to 128 characters, not blank, not
/// digits only (a subject id), no `://` (a URL) and not a dotted token.
#[must_use]
pub fn is_display_account(account: &str) -> bool {
    let token_part = |part: &str| {
        part.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    let parts: Vec<&str> = account.split('.').collect();
    let dotted_token = parts.len() == 3
        && !parts[0].is_empty()
        && !parts[1].is_empty()
        && parts.iter().all(|part| token_part(part));
    let length = account.chars().count();
    (1..=MAX_ACCOUNT).contains(&length)
        && !account.trim().is_empty()
        && !account.bytes().all(|b| b.is_ascii_digit())
        && !account.contains("://")
        && !dotted_token
}

fn id_problem(id: &str) -> Option<String> {
    (!is_provider_id(id)).then(|| {
        format!(
            "provider id `{}` is not `^[a-z][a-z0-9-]{{0,31}}$` (D215)",
            id.escape_debug()
        )
    })
}

fn label_problem(label: &str) -> Option<String> {
    let length = label.chars().count();
    (label.trim().is_empty() || length > MAX_LABEL)
        .then(|| format!("a provider label is 1 to {MAX_LABEL} characters and not blank (D215)"))
}

fn twice<'a>(ids: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut seen: Vec<&str> = Vec::new();
    for id in ids {
        if seen.contains(&id) {
            return Some(format!("provider id `{id}` twice; ids are unique (D215)"));
        }
        seen.push(id);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_are_display_text_only() {
        assert!(is_display_account("s•••@gmail.com"));
        assert!(is_display_account("@someone"));
        assert!(is_display_account("Jane Doe"));
        assert!(is_display_account("j.doe"));
        for refused in [
            "",
            "   ",
            "108234567890123456789",
            "https://t.me/someone",
            "eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiIxIn0.c2ln",
        ] {
            assert!(!is_display_account(refused), "{refused}");
        }
    }

    #[test]
    fn start_endpoints_stay_on_the_app_outside_xk() {
        assert!(is_start_href("/auth/google/redirect"));
        for refused in [
            "/auth/google/redirect?next=/x",
            "/auth/google/redirect#a",
            "/_xk/auth/logout",
            "/_xk",
            "https://accounts.google.com/o/oauth2/v2/auth",
            "//evil.example/start",
        ] {
            assert!(!is_start_href(refused), "{refused}");
        }
    }

    #[test]
    fn actions_follow_the_status() {
        let linked = SocialProvider::linked("google", "Google", true).account("s•••@gmail.com");
        assert_eq!(linked.problem(), None);
        let mut wrong = SocialProvider::unlinked("telegram", "Telegram", true);
        wrong.actions = vec![SocialAction::Unlink];
        assert!(wrong.problem().is_some());
        assert!(
            SocialProvider::unlinked("telegram", "Telegram", true)
                .account("@x")
                .problem()
                .is_some()
        );
        let state = SocialState::new([
            SocialProvider::linked("google", "Google", true),
            SocialProvider::unlinked("google", "Google", true),
        ]);
        assert!(state.problem().is_some_and(|p| p.contains("twice")));
    }

    #[test]
    fn answers_are_one_of_redirect_or_unlinked() {
        let redirect = SocialResponse::Redirect(LocalHref::new("/auth/telegram/redirect"));
        assert_eq!(
            serde_json::to_value(&redirect).unwrap(),
            serde_json::json!({"redirect": "/auth/telegram/redirect"})
        );
        assert_eq!(
            serde_json::to_value(SocialResponse::Unlinked).unwrap(),
            serde_json::json!({"status": "unlinked"})
        );
        assert!(
            serde_json::to_value(SocialResponse::Redirect(LocalHref::new(
                "/auth/telegram/redirect?intent=1"
            )))
            .is_err()
        );
        assert!(
            serde_json::from_value::<SocialResponse>(
                serde_json::json!({"redirect": "/a", "status": "unlinked"})
            )
            .is_err()
        );
    }
}

//! Active sign-ins on the wire (D254): the state of a `profile.sessions` page (where the actor
//! is signed in now) and the answer of its two calls. Re-exported from [`crate::auth`].
//!
//! No session id, no part or hash of one and no user agent string travels in a state: every
//! object is closed, an [`SignIn::id`] is too short for a session id, and a browser or a system
//! is a name, not free text.

use std::net::IpAddr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::common::{LocalHref, check_local_href};
use crate::mcp::McpReauth;
use crate::serde_util::wire_enum;

/// Most sign-ins a `profile.sessions` state lists; the rest is counted in
/// [`SessionsState::more`].
pub const MAX_SIGN_INS: usize = 50;
/// Shortest [`SignIn::id`]: 128 bits as base64url.
pub const MIN_SIGN_IN_ID: usize = 22;
/// Longest [`SignIn::id`]; a 40-character session id does not fit.
pub const MAX_SIGN_IN_ID: usize = 36;

const MAX_PRODUCT: usize = 30;
const MAX_PLACE: usize = 80;

wire_enum! {
    /// The kind of device of a sign-in (D254): picks the icon, never a decision.
    pub enum SignInDevice {
        /// A computer.
        Desktop = "desktop",
        /// A phone.
        Phone = "phone",
        /// A tablet.
        Tablet = "tablet",
        /// Not recognised.
        Unknown = "unknown",
    }
}

wire_enum! {
    /// An action on one sign-in (D254).
    pub enum SignInAction {
        /// End it.
        End = "end",
    }
}

wire_enum! {
    /// An action of the `profile.sessions` page itself (D254).
    pub enum SessionsPageAction {
        /// End every sign-in but this one.
        EndOthers = "end_others",
    }
}

/// The browser of a sign-in, reduced by the server to names it knows
/// (`form.schema.json#/$defs/signInClient`). Take the names from a fixed list, never from a
/// piece of the user agent header.
///
/// Checked as part of the state that holds it; serialized alone, it is not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct SignInClient {
    /// Product name without a version, such as `Chrome`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<String>,
    /// Product name without a version, such as `Windows`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    /// The kind of device.
    pub device: SignInDevice,
}

impl SignInClient {
    /// An unrecognised browser on `device`.
    #[must_use]
    pub fn new(device: SignInDevice) -> Self {
        Self {
            browser: None,
            system: None,
            device,
        }
    }

    /// The browser's product name.
    #[must_use]
    pub fn browser(mut self, browser: impl Into<String>) -> Self {
        self.browser = Some(browser.into());
        self
    }

    /// The system's product name.
    #[must_use]
    pub fn system(mut self, system: impl Into<String>) -> Self {
        self.system = Some(system.into());
        self
    }

    fn problem(&self) -> Option<String> {
        [("browser", &self.browser), ("system", &self.system)]
            .into_iter()
            .find(|(_, name)| name.as_deref().is_some_and(|name| !is_product(name)))
            .map(|(key, _)| {
                format!(
                    "sessions: `client.{key}` is a product name of one to three words and at most \
                     {MAX_PRODUCT} letters (D254)"
                )
            })
    }
}

/// One to three words of ASCII letters.
fn is_product(name: &str) -> bool {
    let words: Vec<&str> = name.split(' ').collect();
    name.len() <= MAX_PRODUCT
        && words.len() <= 3
        && words
            .iter()
            .all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_alphabetic()))
}

/// One place where the actor is signed in now (`form.schema.json#/$defs/signIn`).
///
/// Checked as part of the state that holds it; serialized alone, it is not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct SignIn {
    /// A random name of at least 128 bits made for this list: neither the session id nor a
    /// part or hash of one.
    pub id: String,
    /// Whether this page was loaded with it.
    pub current: bool,
    /// The browser.
    pub client: SignInClient,
    /// The last IP address; leave it out when the server knows only its proxy's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<IpAddr>,
    /// Where that is, as the application words it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// When the actor signed in; absent for a sign-in from before the server kept the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed_in_at: Option<String>,
    /// This browser is remembered and comes back signed in until then (D255); absent when it is
    /// not remembered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remembered_until: Option<String>,
    /// The last request that was the actor's activity (not a background one, D244 item 5).
    pub last_active_at: String,
    /// `end` on every sign-in but the current one.
    pub actions: Vec<SignInAction>,
}

impl SignIn {
    /// Another sign-in of the actor, last active at the UTC instant `last_active_at`; it
    /// offers `end`.
    pub fn new(
        id: impl Into<String>,
        client: SignInClient,
        last_active_at: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            current: false,
            client,
            address: None,
            place: None,
            signed_in_at: None,
            remembered_until: None,
            last_active_at: last_active_at.into(),
            actions: vec![SignInAction::End],
        }
    }

    /// This is the sign-in the page is loaded with: it offers no action.
    #[must_use]
    pub fn current(mut self) -> Self {
        self.current = true;
        self.actions = Vec::new();
        self
    }

    /// The last IP address.
    #[must_use]
    pub fn address(mut self, address: IpAddr) -> Self {
        self.address = Some(address);
        self
    }

    /// Where the address is.
    #[must_use]
    pub fn place(mut self, place: impl Into<String>) -> Self {
        self.place = Some(place.into());
        self
    }

    /// When the actor signed in, a UTC instant.
    #[must_use]
    pub fn signed_in_at(mut self, at: impl Into<String>) -> Self {
        self.signed_in_at = Some(at.into());
        self
    }

    /// The hard end of this remembered browser, a UTC instant (D255).
    #[must_use]
    pub fn remembered_until(mut self, until: impl Into<String>) -> Self {
        self.remembered_until = Some(until.into());
        self
    }

    fn problem(&self) -> Option<String> {
        if !is_sign_in_id(&self.id) {
            return Some(format!(
                "sessions: an item's `id` is {MIN_SIGN_IN_ID} to {MAX_SIGN_IN_ID} base64url \
                 characters (D254)"
            ));
        }
        if let Some(problem) = self.client.problem() {
            return Some(problem);
        }
        if self.place.as_deref().is_some_and(|place| !is_place(place)) {
            return Some(format!(
                "sessions: `place` is 1 to {MAX_PLACE} characters without control or \
                 bidirectional characters (D254)"
            ));
        }
        let instants = [
            self.signed_in_at.as_ref(),
            self.remembered_until.as_ref(),
            Some(&self.last_active_at),
        ];
        if instants
            .into_iter()
            .flatten()
            .any(|at| !crate::form::is_instant(at))
        {
            return Some(
                "sessions: `signedInAt`, `rememberedUntil` and `lastActiveAt` are UTC instants"
                    .into(),
            );
        }
        let expected: &[SignInAction] = if self.current {
            &[]
        } else {
            &[SignInAction::End]
        };
        (self.actions != expected)
            .then(|| "sessions: every sign-in but the current one offers `end` (D254)".into())
    }
}

/// Whether `id` may name a sign-in on the wire.
#[must_use]
pub fn is_sign_in_id(id: &str) -> bool {
    (MIN_SIGN_IN_ID..=MAX_SIGN_IN_ID).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Whether `text` may be a [`SignIn::place`].
#[must_use]
pub fn is_place(text: &str) -> bool {
    text.chars().count() <= MAX_PLACE
        && text.chars().any(|c| !c.is_whitespace())
        && !text.chars().any(|c| {
            matches!(c, '\0'..='\u{1f}' | '\u{7f}' | '\u{200e}' | '\u{200f}'
                | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

/// Where the actor is signed in now, on a `profile.sessions` form
/// (`form.schema.json#/$defs/sessionsState`, D254). Serializing and reading check
/// [`problem`](Self::problem).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SessionsState {
    /// How both actions re-authenticate.
    pub reauth: McpReauth,
    /// At most [`MAX_SIGN_INS`]: the current one first, then the last active first.
    pub items: Vec<SignIn>,
    /// How many sign-ins `items` leaves out.
    pub more: Option<u32>,
    /// The page where the actor manages what these actions do not end: tokens and agents.
    pub access_href: Option<LocalHref>,
    /// Always [`SessionsPageAction::EndOthers`].
    pub actions: Vec<SessionsPageAction>,
}

impl SessionsState {
    /// The state of an actor signed in with `current` and, elsewhere, with `others` (the last
    /// active first). More than [`MAX_SIGN_INS`] are cut and counted.
    #[must_use]
    pub fn new(reauth: McpReauth, current: SignIn, others: Vec<SignIn>) -> Self {
        let mut items = vec![current.current()];
        items.extend(others);
        let left_out = items.len().saturating_sub(MAX_SIGN_INS);
        items.truncate(MAX_SIGN_INS);
        Self {
            reauth,
            items,
            more: (left_out > 0).then(|| u32::try_from(left_out).unwrap_or(u32::MAX)),
            access_href: None,
            actions: vec![SessionsPageAction::EndOthers],
        }
    }

    /// The page where the actor manages tokens and connected agents.
    #[must_use]
    pub fn access_href(mut self, href: impl Into<LocalHref>) -> Self {
        self.access_href = Some(href.into());
        self
    }

    /// The schema rules of the state, or `None` when it conforms.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if self.items.is_empty() || self.items.len() > MAX_SIGN_INS {
            return Some(format!("sessions: 1 to {MAX_SIGN_INS} items (D254)"));
        }
        if let Some(problem) = self.items.iter().find_map(SignIn::problem) {
            return Some(problem);
        }
        if !self.items[0].current || self.items.iter().filter(|item| item.current).count() != 1 {
            return Some("sessions: exactly one item is `current`, the first (D254)".into());
        }
        let mut seen = std::collections::BTreeSet::new();
        if !self.items.iter().all(|item| seen.insert(item.id.as_str())) {
            return Some("sessions: item ids are unique (D254)".into());
        }
        if self.more == Some(0) || (self.more.is_some() && self.items.len() < MAX_SIGN_INS) {
            return Some(format!(
                "sessions: `more` counts what {MAX_SIGN_INS} items leave out (D254)"
            ));
        }
        if self
            .access_href
            .as_ref()
            .is_some_and(|href| check_local_href(href.as_str()).is_err())
        {
            return Some("sessions: `accessHref` is a page of the application (D254)".into());
        }
        (self.actions != [SessionsPageAction::EndOthers])
            .then(|| "sessions: `actions` is always `end_others` (D254)".into())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SessionsStateWire {
    reauth: McpReauth,
    items: Vec<SignIn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    more: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    access_href: Option<LocalHref>,
    actions: Vec<SessionsPageAction>,
}

impl Serialize for SessionsState {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        SessionsStateWire {
            reauth: self.reauth,
            items: self.items.clone(),
            more: self.more,
            access_href: self.access_href.clone(),
            actions: self.actions.clone(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SessionsState {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = SessionsStateWire::deserialize(deserializer)?;
        let state = Self {
            reauth: wire.reauth,
            items: wire.items,
            more: wire.more,
            access_href: wire.access_href,
            actions: wire.actions,
        };
        match state.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(state),
        }
    }
}

/// The answer of both `profile.sessions` calls (`auth.schema.json#/$defs/sessionsResponse`,
/// D254), always with `Cache-Control: no-store`. It does not say how many sign-ins ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "lowercase", deny_unknown_fields)]
#[non_exhaustive]
pub enum SessionsResponse {
    /// The sign-in, or every other one, is over.
    Ended {},
}

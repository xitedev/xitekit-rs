//! The MCP server's pages on the wire (D241, D242): the state of an `auth.consent` page (an AI
//! agent asks to connect), the state of a `profile.mcp` page (the actor's personal tokens and
//! connected agents) and the answers of their calls. Re-exported from [`crate::auth`].
//!
//! No OAuth parameter (`state`, PKCE challenge, full redirect URI, scope) and no token secret
//! travels in a state: every object is closed, a token shows only a short prefix, and a secret
//! appears only in the [`McpResponse`] that created or rotated it.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::common::Key;
use crate::serde_util::wire_enum;

/// The fixed prefix of a personal MCP token (D243 item 3).
pub const PERSONAL_TOKEN_PREFIX: &str = "xkmcp_pat_";
/// Most characters of the secret a [`McpToken::prefix`] shows after [`PERSONAL_TOKEN_PREFIX`].
pub const MAX_PREFIX_SECRET_CHARS: usize = 4;
/// Most tokens or connections a `profile.mcp` state lists.
pub const MAX_ITEMS: usize = 100;
/// Longest lifetime of any level, in days.
pub const MAX_DAYS: u32 = 365;

const MAX_CLIENT_NAME: usize = 100;
const MAX_ACCOUNT: usize = 128;
const MAX_TOKEN_NAME: usize = 80;
const MAX_HOST: usize = 260;
const MAX_MCP_URL: usize = 2048;
const MAX_REDIRECT: usize = 4096;

wire_enum! {
    /// An MCP access level (D241, D243 item 1): `read` reaches read and list tools, `write` also
    /// write tools, `full` also destructive tools. A tool also needs the actor's permission.
    pub enum McpLevel {
        /// `mcp:read`.
        Read = "read",
        /// `mcp:write`.
        Write = "write",
        /// `mcp:full`.
        Full = "full",
    }
}

impl McpLevel {
    /// The three levels, lowest first.
    pub const ALL: [Self; 3] = [Self::Read, Self::Write, Self::Full];

    /// `0` for `read`, `1` for `write`, `2` for `full`.
    #[must_use]
    pub fn rank(self) -> u8 {
        match self {
            Self::Read => 0,
            Self::Write => 1,
            Self::Full => 2,
        }
    }
}

impl PartialOrd for McpLevel {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for McpLevel {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.rank().cmp(&other.rank())
    }
}

wire_enum! {
    /// `mcp.maxLevel` (D242): the highest level the actor may hold now, or `none`.
    pub enum McpMaxLevel {
        /// No MCP access: the page offers only `revoke`.
        None = "none",
        /// At most `read`.
        Read = "read",
        /// At most `write`.
        Write = "write",
        /// Any level.
        Full = "full",
    }
}

impl McpMaxLevel {
    /// The level this cap allows at most, or `None` for `none`.
    #[must_use]
    pub fn level(self) -> Option<McpLevel> {
        match self {
            Self::None => None,
            Self::Read => Some(McpLevel::Read),
            Self::Write => Some(McpLevel::Write),
            Self::Full => Some(McpLevel::Full),
        }
    }
}

impl From<Option<McpLevel>> for McpMaxLevel {
    fn from(level: Option<McpLevel>) -> Self {
        match level {
            None => Self::None,
            Some(McpLevel::Read) => Self::Read,
            Some(McpLevel::Write) => Self::Write,
            Some(McpLevel::Full) => Self::Full,
        }
    }
}

wire_enum! {
    /// `mcp.reauth` (D242): how create and a raise re-authenticate.
    pub enum McpReauth {
        /// A `code` field (an actor with two-factor).
        Code = "code",
        /// A current-password input.
        Password = "password",
        /// A primary sign-in within the last 5 minutes; no field.
        Signin = "signin",
    }
}

wire_enum! {
    /// An action on one token or connection of a `profile.mcp` page (D242).
    pub enum McpItemAction {
        /// Change the level (to any level up to `maxLevel`).
        Level = "level",
        /// End it.
        Revoke = "revoke",
    }
}

wire_enum! {
    /// An action of the `profile.mcp` page itself (D242).
    pub enum McpPageAction {
        /// Create a personal token.
        Create = "create",
    }
}

/// An AI agent (an OAuth client) as the actor sees it (`form.schema.json#/$defs/mcpClient`).
///
/// Checked as part of the state or answer that holds it; serialized alone, it is not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct McpClient {
    /// Display text the server sanitised, self-asserted by the agent.
    pub name: String,
    /// The host of the client metadata document URL, or for a registered client the host of
    /// its redirect URI; never a self-asserted `client_uri`.
    pub client_host: String,
    /// Only as D243 item 4 allows; never with a loopback redirect.
    pub verified: bool,
}

impl McpClient {
    /// A client `name` at `client_host`; unverified until [`verified`](Self::verified).
    pub fn new(name: impl Into<String>, client_host: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            client_host: client_host.into(),
            verified: false,
        }
    }

    /// Marks the client verified (D243 item 4).
    #[must_use]
    pub fn verified(mut self, verified: bool) -> Self {
        self.verified = verified;
        self
    }

    fn problem(&self, at: &str) -> Option<String> {
        if !is_client_name(&self.name) {
            return Some(format!(
                "{at}: `client.name` is 1 to {MAX_CLIENT_NAME} characters without control or \
                 bidirectional characters (D241)"
            ));
        }
        (!is_mcp_host(&self.client_host)).then(|| {
            format!(
                "{at}: `client.clientHost` `{}` is not a lowercase host name or loopback address \
                 (D241)",
                self.client_host.escape_debug()
            )
        })
    }
}

/// One entry of `consent.levels`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ConsentLevel {
    /// The level.
    pub id: McpLevel,
    /// Whether the actor may grant it.
    pub allowed: bool,
}

/// Longest lifetime per level, in days (`grantDays`, `limits.maxDays`).
///
/// Checked as part of the state or answer that holds it; serialized alone, it is not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct LevelDays {
    /// At `read`.
    pub read: u32,
    /// At `write`.
    pub write: u32,
    /// At `full`.
    pub full: u32,
}

impl LevelDays {
    /// Days per level.
    #[must_use]
    pub fn new(read: u32, write: u32, full: u32) -> Self {
        Self { read, write, full }
    }

    /// The days of `level`.
    #[must_use]
    pub fn of(&self, level: McpLevel) -> u32 {
        match level {
            McpLevel::Read => self.read,
            McpLevel::Write => self.write,
            McpLevel::Full => self.full,
        }
    }

    fn problem(&self, at: &str) -> Option<String> {
        [self.read, self.write, self.full]
            .iter()
            .any(|days| !(1..=MAX_DAYS).contains(days))
            .then(|| format!("{at}: every lifetime is 1 to {MAX_DAYS} days"))
    }
}

/// The authorization request an `auth.consent` page asks the actor to approve
/// (`form.schema.json#/$defs/consentState`, D241). Serializing and reading check
/// [`problem`](Self::problem).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ConsentState {
    /// The opaque id of the stored authorization request (at least 128 bits, base64url).
    pub request: String,
    /// The agent.
    pub client: McpClient,
    /// Where the answer goes: a host name, or a loopback address with its port.
    pub redirect_host: String,
    /// Every redirect URI of the client is a loopback address.
    pub loopback_only: bool,
    /// The signed-in actor, as the user menu names it.
    pub account: String,
    /// The three levels in order.
    pub levels: Vec<ConsentLevel>,
    /// The level preselected: an allowed one.
    pub requested: McpLevel,
    /// The levels whose approval needs the form's re-authentication field.
    pub reauth: Vec<McpLevel>,
    /// The longest a connection lasts per level.
    pub grant_days: LevelDays,
}

impl ConsentState {
    /// A consent state for `request` of `client`, answering to `redirect_host`, for the actor
    /// named `account` who may grant up to `max` (`read` always). `requested` is capped to
    /// `max`; `write` and `full` re-authenticate; the grant lifetimes are 180, 90 and 30 days.
    pub fn new(
        request: impl Into<String>,
        client: McpClient,
        redirect_host: impl Into<String>,
        account: impl Into<String>,
        max: McpLevel,
        requested: McpLevel,
    ) -> Self {
        Self {
            request: request.into(),
            client,
            redirect_host: redirect_host.into(),
            loopback_only: false,
            account: account.into(),
            levels: McpLevel::ALL
                .iter()
                .map(|&id| ConsentLevel {
                    id,
                    allowed: id <= max,
                })
                .collect(),
            requested: requested.min(max),
            reauth: McpLevel::ALL
                .into_iter()
                .filter(|&level| level != McpLevel::Read && level <= max)
                .collect(),
            grant_days: LevelDays::new(180, 90, 30),
        }
    }

    /// Marks every redirect URI of the client as loopback.
    #[must_use]
    pub fn loopback_only(mut self, loopback_only: bool) -> Self {
        self.loopback_only = loopback_only;
        self
    }

    /// The levels that re-authenticate (only allowed levels).
    #[must_use]
    pub fn reauth(mut self, levels: impl IntoIterator<Item = McpLevel>) -> Self {
        self.reauth = levels.into_iter().collect();
        self
    }

    /// The grant lifetimes per level.
    #[must_use]
    pub fn grant_days(mut self, days: LevelDays) -> Self {
        self.grant_days = days;
        self
    }

    /// Whether the actor may grant `level`.
    #[must_use]
    pub fn allows(&self, level: McpLevel) -> bool {
        self.levels
            .iter()
            .any(|entry| entry.id == level && entry.allowed)
    }

    /// The schema rules of the state, or `None` when it conforms.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let at = "consent";
        if !is_request_id(&self.request) {
            return Some(format!(
                "{at}: `request` is 22 to 128 base64url characters (D241)"
            ));
        }
        if let Some(problem) = self.client.problem(at) {
            return Some(problem);
        }
        if !is_mcp_host(&self.redirect_host) {
            return Some(format!(
                "{at}: `redirectHost` `{}` is not a lowercase host name or loopback address with \
                 its port (D241)",
                self.redirect_host.escape_debug()
            ));
        }
        if !is_display_text(&self.account, MAX_ACCOUNT) {
            return Some(format!("{at}: `account` is 1 to {MAX_ACCOUNT} characters"));
        }
        let shape = self.levels.len() == 3
            && self
                .levels
                .iter()
                .zip(McpLevel::ALL)
                .all(|(entry, id)| entry.id == id)
            && self.levels[0].allowed;
        if !shape {
            return Some(format!(
                "{at}: `levels` are read, write and full in order, read allowed (D241)"
            ));
        }
        if !self.allows(self.requested) {
            return Some(format!(
                "{at}: `requested` {} is a level the actor may not grant (D241)",
                self.requested
            ));
        }
        if let Some(level) = self
            .reauth
            .iter()
            .find(|&&level| level == McpLevel::Read || !self.allows(level))
        {
            return Some(format!(
                "{at}: `reauth` names {level}, a level the actor may not grant or `read` (D241)"
            ));
        }
        if let Some(problem) = twice(self.reauth.iter().map(|l| l.as_str())) {
            return Some(format!("{at}: `reauth` {problem}"));
        }
        let loopback = is_loopback_host(&self.redirect_host);
        if loopback && self.client.verified {
            return Some(format!(
                "{at}: a loopback redirect is never verified (D241, D243)"
            ));
        }
        if self.loopback_only && !loopback {
            return Some(format!(
                "{at}: `loopbackOnly` with a public redirect host (D241)"
            ));
        }
        self.grant_days.problem(at)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ConsentStateWire {
    request: String,
    client: McpClient,
    redirect_host: String,
    loopback_only: bool,
    account: String,
    levels: Vec<ConsentLevel>,
    requested: McpLevel,
    reauth: Vec<McpLevel>,
    grant_days: LevelDays,
}

impl Serialize for ConsentState {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        ConsentStateWire {
            request: self.request.clone(),
            client: self.client.clone(),
            redirect_host: self.redirect_host.clone(),
            loopback_only: self.loopback_only,
            account: self.account.clone(),
            levels: self.levels.clone(),
            requested: self.requested,
            reauth: self.reauth.clone(),
            grant_days: self.grant_days,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ConsentState {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = ConsentStateWire::deserialize(deserializer)?;
        let state = Self {
            request: wire.request,
            client: wire.client,
            redirect_host: wire.redirect_host,
            loopback_only: wire.loopback_only,
            account: wire.account,
            levels: wire.levels,
            requested: wire.requested,
            reauth: wire.reauth,
            grant_days: wire.grant_days,
        };
        match state.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(state),
        }
    }
}

/// A personal MCP token of the actor (`form.schema.json#/$defs/mcpToken`). The secret is never
/// part of it.
///
/// Checked as part of the state or answer that holds it; serialized alone, it is not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct McpToken {
    /// The token's id.
    pub id: Key,
    /// The actor's name for it.
    pub name: String,
    /// Its level.
    pub level: McpLevel,
    /// [`PERSONAL_TOKEN_PREFIX`] and at most 4 characters of the secret.
    pub prefix: String,
    /// When it was created, a UTC instant.
    pub created_at: String,
    /// When it was last used.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub last_used_at: Option<String>,
    /// When it expires.
    pub expires_at: String,
    /// What the actor may do now.
    pub actions: Vec<McpItemAction>,
}

impl McpToken {
    /// A token offering `level` and `revoke`.
    pub fn new(
        id: impl Into<Key>,
        name: impl Into<String>,
        level: McpLevel,
        prefix: impl Into<String>,
        created_at: impl Into<String>,
        expires_at: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            level,
            prefix: prefix.into(),
            created_at: created_at.into(),
            last_used_at: None,
            expires_at: expires_at.into(),
            actions: vec![McpItemAction::Level, McpItemAction::Revoke],
        }
    }

    /// When it was last used.
    #[must_use]
    pub fn last_used_at(mut self, instant: impl Into<String>) -> Self {
        self.last_used_at = Some(instant.into());
        self
    }

    /// The actions offered now.
    #[must_use]
    pub fn actions(mut self, actions: impl IntoIterator<Item = McpItemAction>) -> Self {
        self.actions = actions.into_iter().collect();
        self
    }

    /// The schema rules of the token, or `None` when it conforms.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let at = format!("token `{}`", key_text(&self.id));
        if !is_display_text(&self.name, MAX_TOKEN_NAME) {
            return Some(format!("{at}: `name` is 1 to {MAX_TOKEN_NAME} characters"));
        }
        if !is_token_prefix(&self.prefix) {
            return Some(format!(
                "{at}: `prefix` is `{PERSONAL_TOKEN_PREFIX}` and at most \
                 {MAX_PREFIX_SECRET_CHARS} characters of the secret (D242)"
            ));
        }
        item_problem(
            &at,
            &self.created_at,
            self.last_used_at.as_deref(),
            &self.expires_at,
            &self.actions,
        )
    }
}

/// An agent the actor connected through OAuth: one grant (`form.schema.json#/$defs/mcpConnection`).
/// No token, code or redirect URI is part of it.
///
/// Checked as part of the state or answer that holds it; serialized alone, it is not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct McpConnection {
    /// The grant's id.
    pub id: Key,
    /// The agent; `verified` recomputed on every load.
    pub client: McpClient,
    /// Its level.
    pub level: McpLevel,
    /// When it was approved.
    pub created_at: String,
    /// When it was last used.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub last_used_at: Option<String>,
    /// When it must be approved again.
    pub expires_at: String,
    /// What the actor may do now.
    pub actions: Vec<McpItemAction>,
}

impl McpConnection {
    /// A connection offering `level` and `revoke`.
    pub fn new(
        id: impl Into<Key>,
        client: McpClient,
        level: McpLevel,
        created_at: impl Into<String>,
        expires_at: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            client,
            level,
            created_at: created_at.into(),
            last_used_at: None,
            expires_at: expires_at.into(),
            actions: vec![McpItemAction::Level, McpItemAction::Revoke],
        }
    }

    /// When it was last used.
    #[must_use]
    pub fn last_used_at(mut self, instant: impl Into<String>) -> Self {
        self.last_used_at = Some(instant.into());
        self
    }

    /// The actions offered now.
    #[must_use]
    pub fn actions(mut self, actions: impl IntoIterator<Item = McpItemAction>) -> Self {
        self.actions = actions.into_iter().collect();
        self
    }

    /// The schema rules of the connection, or `None` when it conforms.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let at = format!("connection `{}`", key_text(&self.id));
        self.client.problem(&at).or_else(|| {
            item_problem(
                &at,
                &self.created_at,
                self.last_used_at.as_deref(),
                &self.expires_at,
                &self.actions,
            )
        })
    }
}

fn item_problem(
    at: &str,
    created_at: &str,
    last_used_at: Option<&str>,
    expires_at: &str,
    actions: &[McpItemAction],
) -> Option<String> {
    let instants = [Some(created_at), last_used_at, Some(expires_at)];
    if instants
        .iter()
        .flatten()
        .any(|instant| !crate::form::is_instant(instant))
    {
        return Some(format!(
            "{at}: `createdAt`, `lastUsedAt` and `expiresAt` are UTC instants"
        ));
    }
    twice(actions.iter().map(|a| a.as_str())).map(|problem| format!("{at}: `actions` {problem}"))
}

/// The actor's token limits (`mcp.limits`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct McpLimits {
    /// How many personal tokens the actor may hold (0 to 100).
    pub tokens: u32,
    /// The longest lifetime of a new token, by level.
    pub max_days: LevelDays,
}

impl McpLimits {
    /// `tokens` at most, living at most `max_days`.
    #[must_use]
    pub fn new(tokens: u32, max_days: LevelDays) -> Self {
        Self { tokens, max_days }
    }
}

impl Default for McpLimits {
    /// 20 tokens, at most 365, 90 and 30 days (D243 item 3).
    fn default() -> Self {
        Self::new(20, LevelDays::new(365, 90, 30))
    }
}

/// The actor's MCP access on a `profile.mcp` form (`form.schema.json#/$defs/mcpState`, D242).
/// Serializing and reading check [`problem`](Self::problem).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct McpState {
    /// The MCP endpoint, absolute `https` without a query or fragment.
    pub mcp_url: String,
    /// The highest level the actor may hold now.
    pub max_level: McpMaxLevel,
    /// How create and a raise re-authenticate.
    pub reauth: McpReauth,
    /// Personal tokens.
    pub tokens: Vec<McpToken>,
    /// Connected agents.
    pub connections: Vec<McpConnection>,
    /// Limits.
    pub limits: McpLimits,
    /// What the page offers now.
    pub actions: Vec<McpPageAction>,
}

impl McpState {
    /// The state for an actor who may hold up to `max_level` and re-authenticates by `reauth`.
    /// `create` is offered while the actor is under the token limit and has MCP access at all;
    /// items above the cap keep `level` (so the actor can lower them), and at `none` items offer
    /// only `revoke`.
    pub fn new(
        mcp_url: impl Into<String>,
        max_level: McpMaxLevel,
        reauth: McpReauth,
        tokens: Vec<McpToken>,
        connections: Vec<McpConnection>,
        limits: McpLimits,
    ) -> Self {
        let mut state = Self {
            mcp_url: mcp_url.into(),
            max_level,
            reauth,
            tokens,
            connections,
            limits,
            actions: Vec::new(),
        };
        if max_level != McpMaxLevel::None
            && u32::try_from(state.tokens.len()).is_ok_and(|n| n < limits.tokens)
        {
            state.actions.push(McpPageAction::Create);
        }
        if max_level == McpMaxLevel::None {
            for token in &mut state.tokens {
                token
                    .actions
                    .retain(|action| *action == McpItemAction::Revoke);
            }
            for connection in &mut state.connections {
                connection
                    .actions
                    .retain(|action| *action == McpItemAction::Revoke);
            }
        }
        state
    }

    /// Whether the page offers `create` now.
    #[must_use]
    pub fn offers_create(&self) -> bool {
        self.actions.contains(&McpPageAction::Create)
    }

    /// The schema rules of the state, or `None` when it conforms.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if !is_mcp_url(&self.mcp_url) {
            return Some(
                "mcp: `mcpUrl` is an absolute https URL without a query or fragment (D242)".into(),
            );
        }
        if self.tokens.len() > MAX_ITEMS || self.connections.len() > MAX_ITEMS {
            return Some(format!(
                "mcp: at most {MAX_ITEMS} tokens and {MAX_ITEMS} connections"
            ));
        }
        if self.limits.tokens > 100 {
            return Some("mcp: `limits.tokens` is 0 to 100".into());
        }
        if let Some(problem) = self
            .limits
            .max_days
            .problem("mcp: `limits.maxDays`")
            .or_else(|| self.tokens.iter().find_map(McpToken::problem))
            .or_else(|| self.connections.iter().find_map(McpConnection::problem))
        {
            return Some(problem);
        }
        if let Some(problem) = twice(self.tokens.iter().map(|t| key_text(&t.id))) {
            return Some(format!("mcp.tokens: {problem}; ids are unique (D242)"));
        }
        if let Some(problem) = twice(self.connections.iter().map(|c| key_text(&c.id))) {
            return Some(format!("mcp.connections: {problem}; ids are unique (D242)"));
        }
        if let Some(problem) = twice(self.actions.iter().map(|a| a.as_str())) {
            return Some(format!("mcp.actions: {problem}"));
        }
        let max = self.max_level.level();
        let items = self
            .tokens
            .iter()
            .map(|t| (&t.id, t.level, &t.actions))
            .chain(
                self.connections
                    .iter()
                    .map(|c| (&c.id, c.level, &c.actions)),
            );
        for (id, level, actions) in items {
            match max {
                None if actions.contains(&McpItemAction::Level) => {
                    return Some(format!(
                        "mcp: `{}` offers level at maxLevel none; only revoke (D242)",
                        key_text(id)
                    ));
                }
                Some(max) if level > max && !actions.contains(&McpItemAction::Level) => {
                    return Some(format!(
                        "mcp: `{}` is above maxLevel without the level action; the actor can \
                         always lower it (D242)",
                        key_text(id)
                    ));
                }
                _ => {}
            }
        }
        if self.offers_create() {
            if max.is_none() {
                return Some("mcp.actions offers create at maxLevel none (D242)".into());
            }
            if u32::try_from(self.tokens.len()).map_or(true, |n| n >= self.limits.tokens) {
                return Some("mcp.actions offers create at the token limit (D242)".into());
            }
        }
        None
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct McpStateWire {
    mcp_url: String,
    max_level: McpMaxLevel,
    reauth: McpReauth,
    tokens: Vec<McpToken>,
    connections: Vec<McpConnection>,
    limits: McpLimits,
    actions: Vec<McpPageAction>,
}

impl Serialize for McpState {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        McpStateWire {
            mcp_url: self.mcp_url.clone(),
            max_level: self.max_level,
            reauth: self.reauth,
            tokens: self.tokens.clone(),
            connections: self.connections.clone(),
            limits: self.limits,
            actions: self.actions.clone(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for McpState {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = McpStateWire::deserialize(deserializer)?;
        let state = Self {
            mcp_url: wire.mcp_url,
            max_level: wire.max_level,
            reauth: wire.reauth,
            tokens: wire.tokens,
            connections: wire.connections,
            limits: wire.limits,
            actions: wire.actions,
        };
        match state.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(state),
        }
    }
}

/// The answer of an `auth.consent` decision (`auth.schema.json#/$defs/consentResponse`, D241),
/// always with `Cache-Control: no-store` and `Referrer-Policy: no-referrer`: the agent's
/// redirect URI with the OAuth answer in its query.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ConsentResponse {
    /// `https` on a host name with the default port, or `http` on a loopback address; no
    /// fragment or userinfo.
    pub redirect: String,
}

impl ConsentResponse {
    /// The answer redirecting to `redirect`, or `None` when it is not a URL D241 allows.
    #[must_use]
    pub fn new(redirect: impl Into<String>) -> Option<Self> {
        let redirect = redirect.into();
        is_consent_redirect(&redirect).then_some(Self { redirect })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConsentResponseWire {
    redirect: String,
}

impl Serialize for ConsentResponse {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if !is_consent_redirect(&self.redirect) {
            return Err(serde::ser::Error::custom(
                "a consent answer's `redirect` is https on a host name or http on a loopback \
                 address, without a fragment or userinfo (D241)",
            ));
        }
        ConsentResponseWire {
            redirect: self.redirect.clone(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ConsentResponse {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = ConsentResponseWire::deserialize(deserializer)?;
        Self::new(wire.redirect).ok_or_else(|| {
            serde::de::Error::custom(
                "a consent answer's `redirect` is https on a host name or http on a loopback \
                 address (D241)",
            )
        })
    }
}

/// The answer of a `profile.mcp` action (`auth.schema.json#/$defs/mcpResponse`, D242), always
/// with `Cache-Control: no-store`.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum McpResponse {
    /// A created token, or one whose level was raised: its secret, shown once.
    Secret {
        /// The token.
        token: McpToken,
        /// The secret, starting with the token's prefix.
        secret: String,
    },
    /// A token whose level was lowered (the secret stays).
    Token(McpToken),
    /// A connection whose level changed.
    Connection(McpConnection),
    /// A revoked token or connection.
    Revoked,
}

impl std::fmt::Debug for McpResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Secret { token, .. } => f
                .debug_struct("Secret")
                .field("token", token)
                .field("secret", &"[redacted]")
                .finish(),
            Self::Token(token) => f.debug_tuple("Token").field(token).finish(),
            Self::Connection(connection) => f.debug_tuple("Connection").field(connection).finish(),
            Self::Revoked => f.write_str("Revoked"),
        }
    }
}

impl McpResponse {
    fn problem(&self) -> Option<String> {
        match self {
            Self::Secret { token, secret } => token.problem().or_else(|| {
                (!is_token_secret(secret) || !secret.starts_with(&token.prefix)).then(|| {
                    format!(
                        "mcpResponse: `secret` is `{PERSONAL_TOKEN_PREFIX}` and 43 to 118 \
                         base64url characters, starting with its token's prefix (D242)"
                    )
                })
            }),
            Self::Token(token) => token.problem(),
            Self::Connection(connection) => connection.problem(),
            Self::Revoked => None,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum McpResponseWire {
    Secret { token: McpToken, secret: String },
    Token { token: McpToken },
    Connection { connection: McpConnection },
    Status { status: RevokedTag },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum RevokedTag {
    Revoked,
}

impl Serialize for McpResponse {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        match self.clone() {
            Self::Secret { token, secret } => McpResponseWire::Secret { token, secret },
            Self::Token(token) => McpResponseWire::Token { token },
            Self::Connection(connection) => McpResponseWire::Connection { connection },
            Self::Revoked => McpResponseWire::Status {
                status: RevokedTag::Revoked,
            },
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for McpResponse {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let answer = match McpResponseWire::deserialize(deserializer)? {
            McpResponseWire::Secret { token, secret } => Self::Secret { token, secret },
            McpResponseWire::Token { token } => Self::Token(token),
            McpResponseWire::Connection { connection } => Self::Connection(connection),
            McpResponseWire::Status { .. } => Self::Revoked,
        };
        match answer.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(answer),
        }
    }
}

fn key_text(key: &Key) -> String {
    match key {
        Key::Int(int) => int.to_string(),
        Key::Str(text) => text.clone(),
    }
}

fn twice<T: AsRef<str>>(items: impl IntoIterator<Item = T>) -> Option<String> {
    let mut seen = std::collections::BTreeSet::new();
    items
        .into_iter()
        .find(|item| !seen.insert(item.as_ref().to_owned()))
        .map(|item| format!("{:?} twice", item.as_ref()))
}

fn is_base64url(text: &str) -> bool {
    text.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn is_request_id(id: &str) -> bool {
    (22..=128).contains(&id.len()) && is_base64url(id)
}

/// Whether `prefix` is a token prefix D242 allows: [`PERSONAL_TOKEN_PREFIX`] and at most
/// [`MAX_PREFIX_SECRET_CHARS`] base64url characters.
#[must_use]
pub fn is_token_prefix(prefix: &str) -> bool {
    prefix
        .strip_prefix(PERSONAL_TOKEN_PREFIX)
        .is_some_and(|rest| rest.len() <= MAX_PREFIX_SECRET_CHARS && is_base64url(rest))
}

/// Whether `secret` has the shape of a personal token: [`PERSONAL_TOKEN_PREFIX`] and 43 to 118
/// base64url characters (at least 256 bits).
#[must_use]
pub fn is_token_secret(secret: &str) -> bool {
    secret
        .strip_prefix(PERSONAL_TOKEN_PREFIX)
        .is_some_and(|rest| (43..=118).contains(&rest.len()) && is_base64url(rest))
}

/// JavaScript's `\s`: Unicode white space and U+FEFF, which `char::is_whitespace` leaves out.
fn is_js_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

fn is_display_text(text: &str, max: usize) -> bool {
    text.chars().any(|c| !is_js_space(c)) && text.chars().count() <= max
}

fn is_client_name(name: &str) -> bool {
    is_display_text(name, MAX_CLIENT_NAME)
        && !name.chars().any(|c| {
            c.is_control()
                // Line and paragraph separators too: stricter than the schema, whose `(?=.*\S)`
                // cannot look past them.
                || matches!(c, '\u{200e}' | '\u{200f}' | '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

fn is_loopback_host(host: &str) -> bool {
    let (name, port) = split_port(host);
    matches!(name, "localhost" | "127.0.0.1" | "[::1]") && port.is_none_or(is_port)
}

fn split_port(host: &str) -> (&str, Option<&str>) {
    if let Some(rest) = host.strip_prefix("[::1]") {
        return match rest.strip_prefix(':') {
            Some(port) => ("[::1]", Some(port)),
            None if rest.is_empty() => ("[::1]", None),
            None => (host, None),
        };
    }
    match host.rsplit_once(':') {
        Some((name, port)) => (name, Some(port)),
        None => (host, None),
    }
}

fn is_port(port: &str) -> bool {
    (1..=5).contains(&port.len())
        && port.bytes().all(|b| b.is_ascii_digit())
        && port.parse::<u16>().is_ok_and(|port| port >= 1)
}

/// Special-use and private top-level names (RFC 6761, RFC 6762, RFC 8375, RFC 9476): never a
/// public host, whatever resolves them.
const RESERVED_TLDS: [&str; 10] = [
    "localhost",
    "local",
    "internal",
    "test",
    "invalid",
    "example",
    "onion",
    "lan",
    "home",
    "alt",
];

/// Whether `host` is a host D241 shows: a lowercase host name in A-labels with at least two
/// labels, or a loopback address with an optional port (a port only for loopback).
#[must_use]
pub fn is_mcp_host(host: &str) -> bool {
    if host.len() > MAX_HOST {
        return false;
    }
    if is_loopback_host(host) {
        return true;
    }
    let labels: Vec<&str> = host.split('.').collect();
    let Some((tld, rest)) = labels.split_last() else {
        return false;
    };
    let label_ok = |label: &str| {
        let bytes = label.as_bytes();
        (1..=63).contains(&bytes.len())
            && bytes
                .iter()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
            && bytes[0] != b'-'
            && bytes[bytes.len() - 1] != b'-'
    };
    !rest.is_empty()
        && rest.iter().all(|label| label_ok(label))
        && tld.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && tld.len() <= 63
        && tld
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_mcp_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    url.len() <= MAX_MCP_URL
        && !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && port.is_none_or(is_port)
        && !path.contains(['?', '#'])
        && !path.chars().any(is_js_space)
}

/// Whether `redirect` is an answer D241 allows: `https://` on a lowercase host name without a
/// port, or `http://` on `127.0.0.1`, `localhost` or `[::1]` with an optional port, then
/// nothing or a path or query without whitespace, control characters or a fragment.
#[must_use]
pub fn is_consent_redirect(redirect: &str) -> bool {
    if redirect.len() > MAX_REDIRECT {
        return false;
    }
    let (authority, tail) = if let Some(rest) = redirect.strip_prefix("https://") {
        let end = rest.find(['/', '?']).unwrap_or(rest.len());
        let host = &rest[..end];
        // Stricter than the schema: a public host name (D243 item 4), never an IP address or a
        // special-use name.
        let tld = host.rsplit('.').next().unwrap_or_default();
        if !is_mcp_host(host)
            || is_loopback_host(host)
            || RESERVED_TLDS.contains(&tld)
            || host.ends_with(".home.arpa")
        {
            return false;
        }
        (host, &rest[end..])
    } else if let Some(rest) = redirect.strip_prefix("http://") {
        let end = rest.find(['/', '?']).unwrap_or(rest.len());
        let host = &rest[..end];
        if !is_loopback_host(host) {
            return false;
        }
        (host, &rest[end..])
    } else {
        return false;
    };
    !authority.is_empty()
        && !tail
            .chars()
            .any(|c| c == '#' || is_js_space(c) || c.is_control())
}

/// An optional field that is absent or a string, never `null`.
fn present<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    <String as serde::Deserialize>::deserialize(deserializer).map(Some)
}

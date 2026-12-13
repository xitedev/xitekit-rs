//! The MCP server of an application (D241–D243, feature `mcp`): the application writes its
//! tools ([`xitekit_mcp::Tool`]) and the hooks of [`McpApp`]; this module authenticates the
//! bearer token, caps the level, filters tools by the actor's permissions, runs each call in the
//! laravel-rust request task with the write guards, budgets and the audit, and serves rmcp's
//! stateless Streamable HTTP.
//!
//! Wiring, in the application:
//!
//! 1. a migration that calls [`schema::migrate`];
//! 2. `app.instance(McpServer::new(MyMcp::default()))`, and thin handlers for `POST /mcp`
//!    (and `GET`/`DELETE`, which answer `405`) calling [`McpServer::handle`], outside the `web`
//!    group (no session, no CSRF), with a body limit;
//! 3. for OAuth, thin handlers outside the `web` group for `POST /oauth/token`
//!    ([`McpServer::oauth_token`]), `POST /oauth/revoke` ([`McpServer::oauth_revoke`]) and the
//!    well-known documents ([`McpServer::authorization_server_metadata`],
//!    [`McpServer::protected_resource_metadata`]); queue slow notifications ([`McpApp::notify`]
//!    runs before the token answer);
//!    For the consent (D241), in the web group behind the sign-in and two-factor middleware:
//!    `GET /oauth/authorize` ([`McpServer::authorize`]), `GET` [`McpApp::consent_url`]
//!    ([`McpServer::consent_page`]) and `POST /_xk/auth/consent`
//!    ([`McpServer::consent_decision`]);
//! 4. [`tokens::revoke_all`] on a password change or reset, a reset of the second factor, and
//!    when the actor is blocked or deleted (D243 item 7);
//! 5. [`tokens::prune`] in the hourly schedule.
//!
//! The profile's token handlers pass the actor's cap to [`tokens::create`] and
//! [`tokens::change_level`], which refuse a level above it.

#![allow(clippy::result_large_err)] // `ToolError` is cold-path, as in `xitekit-mcp`.

use std::collections::HashSet;
use std::future::Future;

use laravel::auth::Authenticatable;
use laravel::http::Request;
use laravel::time::Timestamp;
use serde_json::Value;
use xitekit_core::auth::{LevelDays, McpLimits};
use xitekit_mcp::Registry;

pub mod clients;
mod consent;
pub mod console;
pub mod grants;
pub mod guards;
mod oauth;
mod profile;
pub mod schema;
mod server;
pub mod tokens;

pub use guards::LaravelGuards;
pub use profile::McpEvent;
pub use server::McpServer;
/// The tool kit, so an application needs only this crate.
pub use xitekit_mcp;
pub use xitekit_mcp::{
    McpLevel, McpMaxLevel, Mode, NoArgs, Principal, Tool, ToolError, ToolErrorCode,
};

/// What the server says about itself in `initialize`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct McpInfo {
    /// The server name.
    pub name: String,
    /// The server version.
    pub version: String,
    /// Instructions for the agent: where to start, how ids and links work.
    pub instructions: Option<String>,
}

impl McpInfo {
    /// The server `name` at `version`.
    pub fn new(name: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
            instructions: None,
        }
    }

    /// With `instructions` for the agent.
    #[must_use]
    pub fn instructions(mut self, instructions: impl Into<String>) -> Self {
        self.instructions = Some(instructions.into());
        self
    }
}

/// Calls per minute by kind, and calls running at once (D243 item 8). Each principal (grant or
/// personal token) has the budget; an actor has twice it across all their principals.
/// Open-world calls count as destructive. A budget of 0 counts as 1: a kind is turned off by
/// leaving its tools out, not by a budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Budget {
    /// Read calls per minute.
    pub reads: u32,
    /// Write calls per minute.
    pub writes: u32,
    /// Destructive and open-world calls per minute.
    pub destructive: u32,
    /// Calls of one principal running at once, per process.
    pub concurrency: u32,
    /// Requests of one principal per minute, any method (`initialize`, `tools/list`, ...).
    pub requests: u32,
    /// The largest request body, in bytes.
    pub max_body: usize,
}

impl Default for Budget {
    /// 120 reads, 30 writes and 10 destructive calls a minute, 4 at once, 300 requests a
    /// minute, 1 MiB bodies.
    fn default() -> Self {
        Self {
            reads: 120,
            writes: 30,
            destructive: 10,
            concurrency: 4,
            requests: 300,
            max_body: 1024 * 1024,
        }
    }
}

impl Budget {
    /// With `reads`, `writes` and `destructive` calls per minute.
    #[must_use]
    pub fn per_minute(mut self, reads: u32, writes: u32, destructive: u32) -> Self {
        self.reads = reads;
        self.writes = writes;
        self.destructive = destructive;
        self
    }

    /// With `requests` requests a minute.
    #[must_use]
    pub fn requests(mut self, requests: u32) -> Self {
        self.requests = requests;
        self
    }

    /// With `concurrency` calls at once.
    #[must_use]
    pub fn concurrency(mut self, concurrency: u32) -> Self {
        self.concurrency = concurrency;
        self
    }

    /// With bodies up to `bytes`.
    #[must_use]
    pub fn max_body(mut self, bytes: usize) -> Self {
        self.max_body = bytes;
        self
    }
}

/// One audited tool call (D243 item 10).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct AuditEntry {
    /// The tool, or `unknown` for a name the call does not reach.
    pub tool: String,
    /// The grant or personal token, and the actor.
    pub principal: Principal,
    /// The request id: the client's `X-Request-Id` when the framework keeps it, else a random
    /// one; for correlation only.
    pub request_id: String,
    /// The arguments, redacted ([`xitekit_mcp::redact::redact`]).
    pub args: Value,
    /// `ok`, `denied`, `invalid` or `error`.
    pub outcome: &'static str,
    /// The error code of a failed call.
    pub error_code: Option<ToolErrorCode>,
    /// How long the call ran.
    pub duration_ms: u64,
    /// The stored answer or error of an earlier call with the same idempotency key.
    pub replayed: bool,
    /// A dry run.
    pub dry_run: bool,
    /// Rate-limited calls of this principal in the minute that this entry stands for (one
    /// entry per principal and minute, so a flood cannot fill the log).
    pub throttled: bool,
}

/// One OAuth security event (brief §5.4 step 4, §5.5): `mcp.oauth.authorized`, `.denied`,
/// `.connected` (first code exchange), `.connection_ended` (`code_replay`, `refresh_reuse`),
/// `.connection_level`, `.connection_revoked`. Never a token, code, `state` or redirect URI.
/// Grants ended by [`tokens::revoke_all`] or a cap of `none` are not entries here: the
/// application audits the password, two-factor or permission change that caused it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct OAuthAudit {
    /// What happened.
    pub action: &'static str,
    /// The actor.
    pub owner: tokens::Owner,
    /// The OAuth client id.
    pub client_id: String,
    /// The grant, once there is one.
    pub grant_id: Option<i64>,
    /// The level approved or set.
    pub level: Option<McpLevel>,
    /// Why a connection ended.
    pub reason: Option<&'static str>,
}

impl OAuthAudit {
    pub(crate) fn new(action: &'static str, owner: &tokens::Owner, client_id: &str) -> Self {
        Self {
            action,
            owner: owner.clone(),
            client_id: client_id.to_owned(),
            grant_id: None,
            level: None,
            reason: None,
        }
    }

    pub(crate) fn grant(mut self, id: i64) -> Self {
        self.grant_id = Some(id);
        self
    }

    pub(crate) fn reason(mut self, reason: &'static str) -> Self {
        self.reason = Some(reason);
        self
    }

    pub(crate) fn level(mut self, level: McpLevel) -> Self {
        self.level = Some(level);
        self
    }
}

/// The hooks an application gives its MCP server.
pub trait McpApp: Send + Sync + 'static {
    /// The actor.
    type User: Authenticatable;
    /// What a tool runs with: the actor, a database handle.
    type Ctx: Clone + Send + Sync + 'static;
    /// The application's name for its user model, stored with every token (`admin`).
    const USER_TYPE: &'static str;

    /// The application's tools.
    fn registry(&self) -> &Registry<Self::Ctx>;

    /// The server's name, version and instructions.
    fn info(&self) -> McpInfo;

    /// The actor with `id` (as [`tokens::Owner`] stores it) when it may use MCP now: active,
    /// not blocked, not deleted. No default: a forgotten check would let blocked actors in.
    /// A `None` only refuses the request; blocking or deleting an actor must also call
    /// [`tokens::revoke_all`], or the tokens work again once the actor is let back in.
    fn user(&self, id: &str) -> impl Future<Output = laravel::Result<Option<Self::User>>> + Send;

    /// The highest level the actor may hold now (D243 item 2); `None` ends every MCP access.
    fn max_level(
        &self,
        user: &Self::User,
    ) -> impl Future<Output = laravel::Result<McpMaxLevel>> + Send;

    /// The permissions the actor holds now, as the tools name them.
    fn permissions(
        &self,
        user: &Self::User,
    ) -> impl Future<Output = laravel::Result<HashSet<String>>> + Send;

    /// The context a tool of `user` runs with.
    fn context(&self, user: &Self::User, principal: &Principal, request_id: &str) -> Self::Ctx;

    /// Records `entry` (default: a `tracing` event). An error fails the call as `internal`.
    fn audit(
        &self,
        user: &Self::User,
        entry: &AuditEntry,
    ) -> impl Future<Output = laravel::Result<()>> + Send {
        let _ = user;
        tracing::info!(
            target: "xitekit::mcp",
            tool = %entry.tool,
            principal = %entry.principal.key(),
            request_id = %entry.request_id,
            outcome = entry.outcome,
            error_code = ?entry.error_code,
            duration_ms = entry.duration_ms,
            replayed = entry.replayed,
            dry_run = entry.dry_run,
            throttled = entry.throttled,
            args = %entry.args,
            "MCP tool call"
        );
        async { Ok(()) }
    }

    /// The MCP endpoint agents connect to: absolute `https`, no query or fragment, from
    /// configuration (never from `Host`).
    fn mcp_url(&self) -> String;

    /// The authorization server's issuer (RFC 8414): absolute `https`, no trailing slash, from
    /// configuration; canonicalised once, at boot. Default: [`mcp_url`](Self::mcp_url) without its last `/mcp` segment,
    /// else its origin.
    fn issuer(&self) -> String {
        let url = self.mcp_url();
        let url = url.trim_end_matches('/');
        if let Some(base) = url.strip_suffix("/mcp")
            && base.matches('/').count() >= 2
            && !base.ends_with('/')
        {
            return base.to_owned();
        }
        url::Url::parse(url)
            .map(|url| url.origin().ascii_serialization())
            .unwrap_or_default()
    }

    /// OAuth grant ceilings by level (default [`grants::default_ceiling_days`]: 180, 90, 30).
    fn grant_days(&self) -> LevelDays {
        grants::default_ceiling_days()
    }

    /// OAuth refresh token lives by level (default [`grants::default_refresh_days`]: 30, 30,
    /// 7), sliding, never past the grant's ceiling.
    fn refresh_days(&self) -> LevelDays {
        grants::default_refresh_days()
    }

    /// The signed-in actor as the user menu names it, shown on the consent page (`account`,
    /// D241): 1 to 255 characters.
    fn account(&self, user: &Self::User) -> String;

    /// The consent page's own URL, where the authorization endpoint sends the browser once it
    /// stored the request (D241 item 1). Default `/oauth/authorize/consent`.
    fn consent_url(&self) -> String {
        "/oauth/authorize/consent".to_owned()
    }

    /// The hosts of client metadata document URLs the operator trusts: such a client is shown
    /// verified when its redirect is `https` (never loopback, D243 item 4). Default none: every
    /// client is shown unverified.
    fn trusted_client_hosts(&self) -> Vec<String> {
        Vec::new()
    }

    /// The addresses of `host`, for fetching a client metadata document. Default: the system
    /// resolver. Every address must be public unicast or the fetch is refused, whatever this
    /// returns; a test or an application with its own resolver overrides it.
    fn resolve(
        &self,
        host: &str,
    ) -> impl Future<Output = std::io::Result<Vec<std::net::IpAddr>>> + Send {
        clients::system_resolve(host.to_owned())
    }

    /// Whether the session of `request` is impersonated: the profile page and its calls answer
    /// `403` then (D243 item 7). No default: an application that impersonates must say so.
    fn impersonated(&self, request: &Request) -> bool;

    /// When the actor of `request` last signed in with a primary method: an actor with neither
    /// password nor two-factor re-authenticates by a sign-in within 5 minutes. Default `None`:
    /// such an actor cannot create or raise tokens.
    fn signed_in_at(&self, request: &Request) -> Option<Timestamp> {
        let _ = request;
        None
    }

    /// Token limits (default 20 tokens, at most 365, 90 and 30 days, D243 item 3).
    fn limits(&self) -> McpLimits {
        McpLimits::default()
    }

    /// Tells the actor about `event` (a created or raised token). Default: a `tracing` event.
    /// An error is logged; the action stands.
    fn notify(
        &self,
        user: &Self::User,
        event: &McpEvent,
    ) -> impl Future<Output = laravel::Result<()>> + Send {
        let _ = user;
        tracing::info!(target: "xitekit::mcp", event = ?event, "MCP token event");
        async { Ok(()) }
    }

    /// Records an OAuth security event (default: a `tracing` event). An error is logged; the
    /// action stands.
    fn oauth_audit(&self, entry: &OAuthAudit) -> impl Future<Output = laravel::Result<()>> + Send {
        tracing::info!(
            target: "xitekit::mcp",
            action = entry.action,
            owner = %format!("{}:{}", entry.owner.user_type, entry.owner.user_id),
            client = %entry.client_id,
            grant = ?entry.grant_id,
            level = ?entry.level,
            reason = ?entry.reason,
            "MCP OAuth event"
        );
        async { Ok(()) }
    }

    /// The `https` redirect hosts agents may use, when the application restricts them (brief
    /// §5.3); default `None`: any public host. Entries are lowercase ASCII host names (punycode
    /// for IDN), without port or trailing dot; `Some(vec![])` allows loopback redirects only,
    /// which stay allowed always. A redirect elsewhere is the error page at authorization and
    /// is refused at the consent page and decision. Grants already issued keep working until
    /// they end; revoke them to apply a narrowed list at once.
    fn redirect_hosts(&self) -> Option<Vec<String>> {
        None
    }

    /// The call budget (default [`Budget::default`]).
    fn budget(&self) -> Budget {
        Budget::default()
    }
}

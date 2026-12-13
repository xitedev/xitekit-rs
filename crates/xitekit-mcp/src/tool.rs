//! Tools: typed arguments, a kind that sets the level a call needs, the permission of the
//! matching screen, and the write guards (D243 items 2 and 9).
//!
//! - A **read** tool needs `mcp:read` and never writes.
//! - A **write** tool needs `mcp:write`. It takes `dry_run` (answer what would change, write
//!   nothing) and `idempotency_key` (16 to 64 visible ASCII characters: the same call replays
//!   its stored answer, the same key with other arguments is a `conflict`).
//! - A **destructive** tool needs `mcp:full`; an apply also needs `confirm: true` and a
//!   `reason` of 10 to 500 characters for the audit log.
//! - A **two-step** tool is destructive, and an apply also needs the `confirm_token` its dry run
//!   answered: sealed, single use, 15 minutes, bound to the [`Principal`], the tool, the
//!   arguments and the preview. An apply previews again and refuses when the preview changed.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::BoxFuture;
use crate::error::{ToolError, ToolErrorCode};
use crate::level::McpLevel;
use crate::redact::canonical_sha256;

/// Whether a write tool writes or only answers what it would write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Answer `{before, after, blockers, warnings}`; write nothing.
    DryRun,
    /// Write.
    Apply,
}

/// What a tool is, and so the level a call needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ToolKind {
    /// Reads only.
    Read,
    /// Writes; `dry_run` and `idempotency_key`.
    Write,
    /// Deletes or cannot be undone; also `confirm` and `reason`.
    Destructive,
    /// Destructive, and also the dry run's `confirm_token`.
    TwoStep,
}

impl ToolKind {
    /// The level a call needs.
    #[must_use]
    pub fn level(self) -> McpLevel {
        match self {
            Self::Read => McpLevel::Read,
            Self::Write => McpLevel::Write,
            Self::Destructive | Self::TwoStep => McpLevel::Full,
        }
    }

    fn common_args(self) -> &'static [&'static str] {
        match self {
            Self::Read => &[],
            Self::Write => &["dry_run", "idempotency_key"],
            Self::Destructive => &["dry_run", "idempotency_key", "confirm", "reason"],
            Self::TwoStep => &[
                "dry_run",
                "idempotency_key",
                "confirm",
                "reason",
                "confirm_token",
            ],
        }
    }
}

/// The MCP annotations of a tool, derived from its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Annotations {
    /// Reads only.
    pub read_only_hint: bool,
    /// May delete or overwrite.
    pub destructive_hint: bool,
    /// The same call twice has the effect of one; only read tools say so (a write is
    /// idempotent only under an `idempotency_key`).
    pub idempotent_hint: bool,
    /// Calls a service outside the application.
    pub open_world_hint: bool,
}

/// Who calls: an OAuth grant or a personal token, and the actor behind it. Its
/// [`key`](Self::key) binds idempotency keys, confirm tokens, cursors and budgets, so a
/// revoked grant's leftovers reach nothing and two tokens of one actor never share them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Principal {
    /// A grant or a personal token.
    pub kind: PrincipalKind,
    /// The grant's or the personal token's id.
    pub id: String,
    /// The actor's id.
    pub actor: String,
}

/// What a [`Principal`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PrincipalKind {
    /// An OAuth grant; all its access and refresh tokens share it.
    Grant,
    /// A personal token.
    Personal,
}

impl Principal {
    /// The principal of an OAuth grant.
    pub fn grant(id: impl Into<String>, actor: impl Into<String>) -> Self {
        Self {
            kind: PrincipalKind::Grant,
            id: id.into(),
            actor: actor.into(),
        }
    }

    /// The principal of a personal token.
    pub fn personal(id: impl Into<String>, actor: impl Into<String>) -> Self {
        Self {
            kind: PrincipalKind::Personal,
            id: id.into(),
            actor: actor.into(),
        }
    }

    /// `grant:<id length>:<id>:<actor>` or `pat:…`: the grant or token and the actor, so a
    /// reused id of another actor never shares what this one bound.
    #[must_use]
    pub fn key(&self) -> String {
        let kind = match self.kind {
            PrincipalKind::Grant => "grant",
            PrincipalKind::Personal => "pat",
        };
        format!("{kind}:{}:{}:{}", self.id.len(), self.id, self.actor)
    }
}

/// The claims a confirm token seals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ConfirmClaims {
    /// Always [`CONFIRM_KIND`]: no other sealed value passes as a confirm token.
    pub kind: String,
    /// [`Principal::key`].
    pub principal: String,
    /// The tool's name.
    pub tool: String,
    /// The canonical SHA-256 of the tool's own arguments.
    pub args_sha256: String,
    /// The canonical SHA-256 of the dry run's answer.
    pub preview_sha256: String,
    /// Unix seconds.
    pub expires_at: i64,
    /// Spent once.
    pub nonce: String,
}

/// [`ConfirmClaims::kind`].
pub const CONFIRM_KIND: &str = "xkmcp-confirm";
/// How long a confirm token holds.
pub const CONFIRM_TTL_SECONDS: i64 = 15 * 60;
/// The shortest `reason` of a destructive apply, in characters after trimming.
pub const MIN_REASON_CHARS: usize = 10;
/// The longest `reason`.
pub const MAX_REASON_CHARS: usize = 500;

/// What [`Guards::reserve`] found for an idempotency key.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Reserved {
    /// Reserved for this call: run the tool.
    Fresh,
    /// The stored answer of the same call: replay it.
    Replay(Value),
    /// The stored error of the same call, which may have written before it failed: replay it.
    ReplayError(ToolError),
    /// The key is reserved by a call still running.
    Running,
    /// The key was used with other arguments or by another tool.
    Mismatch,
}

/// How a reserved call ended, for [`Guards::settle`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Settle<'a> {
    /// It answered: store the answer for replay.
    Answer(&'a Value),
    /// It failed in a way that may follow a write (`upstream_error`, `internal`): store the
    /// error for replay, so a retry with the key never writes twice.
    Failed(&'a ToolError),
    /// It failed before writing: free the key.
    Free,
}

/// What the application's framework provides to the write guards: durable, shared storage
/// (idempotency keys, spent confirm tokens), authenticated encryption and the clock.
///
/// A tool keeps the rule [`Settle`] relies on: it answers `invalid`, `forbidden`, `not_found`,
/// `blocked`, `conflict` or `rate_limited` only before it writes. A two-step tool's apply checks
/// its rules again inside its own transaction: the preview it is compared against is a moment
/// earlier.
pub trait Guards: Send + Sync {
    /// Reserves `key` of `principal` for `tool` with `args_sha256`, atomically. Keys live at
    /// least 24 hours. A reservation never settled (the call was dropped, panicked, or its
    /// settle failed after a write) answers [`Reserved::Running`] for the key's whole life and
    /// is never reserved anew: its outcome is unknown, and a fresh run could write twice. Store a keyed digest of `args_sha256` (an HMAC with the
    /// application key) if the store may be read by others: low-entropy arguments are guessable
    /// from a bare SHA-256.
    fn reserve<'a>(
        &'a self,
        principal: &'a str,
        key: &'a str,
        tool: &'a str,
        args_sha256: &'a str,
    ) -> BoxFuture<'a, Result<Reserved, ToolError>>;

    /// Settles the reserved call as `outcome` says.
    fn settle<'a>(
        &'a self,
        principal: &'a str,
        key: &'a str,
        outcome: Settle<'a>,
    ) -> BoxFuture<'a, Result<(), ToolError>>;

    /// Encrypts and authenticates `claims` into an opaque string.
    ///
    /// # Errors
    ///
    /// An internal error when sealing fails.
    fn seal(&self, claims: &ConfirmClaims) -> Result<String, ToolError>;

    /// The claims of a sealed string, or `None` when it is forged or not one.
    fn open(&self, sealed: &str) -> Option<ConfirmClaims>;

    /// Marks `nonce` spent, atomically: `true` the first time only. Keep the mark at least until
    /// `expires_at` plus a minute, so clock skew between nodes never replays a spent token.
    fn spend_once<'a>(
        &'a self,
        nonce: &'a str,
        expires_at: i64,
    ) -> BoxFuture<'a, Result<bool, ToolError>>;

    /// Unix seconds now.
    fn now(&self) -> i64;
}

/// A tool's answer, and whether it is the stored answer of an earlier call.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Ran {
    /// The answer.
    pub value: Value,
    /// Replayed by its idempotency key.
    pub replayed: bool,
}

type Run<C> = dyn Fn(C, Value, Mode) -> BoxFuture<'static, Result<Value, ToolError>> + Send + Sync;

/// A tool of an application, called with the application's context `C` (the actor, a database
/// handle; cloned once for a two-step tool's preview). Build it with [`Tool::read`], [`Tool::write`], [`Tool::destructive`] or
/// [`Tool::two_step`], and put it in a [`Registry`](crate::Registry).
pub struct Tool<C> {
    name: &'static str,
    description: &'static str,
    kind: ToolKind,
    permission: Option<&'static str>,
    open_world: bool,
    account_security: bool,
    /// The tool's own arguments named like a guard argument: the registry refuses the tool.
    clashes: Vec<String>,
    schema: Map<String, Value>,
    run: Arc<Run<C>>,
}

impl<C> std::fmt::Debug for Tool<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tool")
            .field("name", &self.name)
            .field("kind", &self.kind)
            .field("permission", &self.permission)
            .finish_non_exhaustive()
    }
}

impl<C> Tool<C> {
    /// Marks the tool as calling a service outside the application.
    #[must_use]
    pub fn open_world(mut self) -> Self {
        self.open_world = true;
        self
    }

    /// Marks the tool as account security (D243 item 9): it creates or raises MCP tokens or
    /// grants, or changes the actor's password, second factor, sign-in links or roles.
    /// [`Registry::new`](crate::Registry::new) refuses it; only
    /// [`Registry::allowing`](crate::Registry::allowing) takes it, by name, as a two-step tool.
    #[must_use]
    pub fn account_security(mut self) -> Self {
        self.account_security = true;
        self
    }

    /// Whether the tool is account security.
    #[must_use]
    pub fn is_account_security(&self) -> bool {
        self.account_security
    }

    pub(crate) fn clashes(&self) -> &[String] {
        &self.clashes
    }

    /// The tool's name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The tool's description.
    #[must_use]
    pub fn description(&self) -> &'static str {
        self.description
    }

    /// The tool's kind.
    #[must_use]
    pub fn kind(&self) -> ToolKind {
        self.kind
    }

    /// The permission a call needs; `None` only for [`Tool::whoami`].
    #[must_use]
    pub fn permission(&self) -> Option<&'static str> {
        self.permission
    }

    /// The JSON Schema of the arguments, the write guards' included.
    #[must_use]
    pub fn input_schema(&self) -> &Map<String, Value> {
        &self.schema
    }

    /// The tool's MCP annotations.
    #[must_use]
    pub fn annotations(&self) -> Annotations {
        Annotations {
            read_only_hint: self.kind == ToolKind::Read,
            destructive_hint: matches!(self.kind, ToolKind::Destructive | ToolKind::TwoStep),
            idempotent_hint: self.kind == ToolKind::Read,
            open_world_hint: self.open_world,
        }
    }
}

impl<C: Clone + Send + 'static> Tool<C> {
    /// A read tool behind `permission`: the permission the matching screen needs.
    pub fn read<A, F, Fut, O>(
        name: &'static str,
        permission: &'static str,
        description: &'static str,
        run: F,
    ) -> Self
    where
        A: DeserializeOwned + JsonSchema + Send + 'static,
        F: Fn(C, A) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<O, ToolError>> + Send + 'static,
        O: Serialize,
    {
        Self::build(
            name,
            Some(permission),
            description,
            ToolKind::Read,
            move |ctx, args, _| run(ctx, args),
        )
    }

    /// A write tool behind `permission`. `run` gets [`Mode::DryRun`] or [`Mode::Apply`].
    pub fn write<A, F, Fut, O>(
        name: &'static str,
        permission: &'static str,
        description: &'static str,
        run: F,
    ) -> Self
    where
        A: DeserializeOwned + JsonSchema + Send + 'static,
        F: Fn(C, A, Mode) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<O, ToolError>> + Send + 'static,
        O: Serialize,
    {
        Self::build(name, Some(permission), description, ToolKind::Write, run)
    }

    /// A destructive tool behind `permission`.
    pub fn destructive<A, F, Fut, O>(
        name: &'static str,
        permission: &'static str,
        description: &'static str,
        run: F,
    ) -> Self
    where
        A: DeserializeOwned + JsonSchema + Send + 'static,
        F: Fn(C, A, Mode) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<O, ToolError>> + Send + 'static,
        O: Serialize,
    {
        Self::build(
            name,
            Some(permission),
            description,
            ToolKind::Destructive,
            run,
        )
    }

    /// A two-step destructive tool behind `permission`. Its dry run answers a preview with
    /// `blockers` (an empty or absent array gets a `confirm_token`).
    pub fn two_step<A, F, Fut, O>(
        name: &'static str,
        permission: &'static str,
        description: &'static str,
        run: F,
    ) -> Self
    where
        A: DeserializeOwned + JsonSchema + Send + 'static,
        F: Fn(C, A, Mode) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<O, ToolError>> + Send + 'static,
        O: Serialize,
    {
        Self::build(name, Some(permission), description, ToolKind::TwoStep, run)
    }

    /// The one read tool any valid token reaches without a permission: who the actor is.
    pub fn whoami<F, Fut, O>(name: &'static str, description: &'static str, run: F) -> Self
    where
        F: Fn(C) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<O, ToolError>> + Send + 'static,
        O: Serialize,
    {
        Self::build(
            name,
            None,
            description,
            ToolKind::Read,
            move |ctx, _: NoArgs, _| run(ctx),
        )
    }

    fn build<A, F, Fut, O>(
        name: &'static str,
        permission: Option<&'static str>,
        description: &'static str,
        kind: ToolKind,
        run: F,
    ) -> Self
    where
        A: DeserializeOwned + JsonSchema + Send + 'static,
        F: Fn(C, A, Mode) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<O, ToolError>> + Send + 'static,
        O: Serialize,
    {
        let run = Arc::new(run);
        let mut schema = schema_of::<A>();
        let clashes = schema
            .get("properties")
            .and_then(Value::as_object)
            .map(|properties| {
                properties
                    .keys()
                    .filter(|key| kind.common_args().contains(&key.as_str()))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        extend_schema(&mut schema, kind);
        Self {
            name,
            description,
            kind,
            permission,
            open_world: false,
            account_security: false,
            clashes,
            schema,
            run: Arc::new(move |ctx, args, mode| {
                let parsed = parse::<A>(args);
                let run = Arc::clone(&run);
                Box::pin(async move {
                    let answer = run(ctx, parsed?, mode).await?;
                    serde_json::to_value(answer).map_err(|_| ToolError::internal())
                })
            }),
        }
    }

    /// Calls the tool for `principal`, with its guards; [`Registry::call`](crate::Registry::call)
    /// decides first.
    pub(crate) async fn call(
        &self,
        ctx: C,
        principal: &Principal,
        guards: &dyn Guards,
        args: Value,
    ) -> Result<Ran, ToolError> {
        let args = match args {
            Value::Null => Value::Object(Map::new()),
            Value::Object(map) => Value::Object(map),
            _ => return Err(ToolError::invalid("arguments", "Send an object.")),
        };
        if self.kind == ToolKind::Read {
            return Ok(Ran {
                value: (self.run)(ctx, args, Mode::Apply).await?,
                replayed: false,
            });
        }
        let (common, own) = split(args, self.kind.common_args());
        let common: WriteArgs = parse(common)?;
        let mode = if common.dry_run {
            Mode::DryRun
        } else {
            Mode::Apply
        };
        if let Some(key) = &common.idempotency_key {
            check_key(key)?;
        }
        if mode == Mode::Apply && self.kind != ToolKind::Write {
            common.confirmed(self.kind)?;
        }
        let principal = principal.key();
        let args_sha256 = canonical_sha256(&own);
        let key = common.idempotency_key.filter(|_| mode == Mode::Apply);
        if let Some(key) = &key {
            match guards
                .reserve(&principal, key, self.name, &args_sha256)
                .await?
            {
                Reserved::Fresh => {}
                Reserved::Replay(value) => {
                    return Ok(Ran {
                        value,
                        replayed: true,
                    });
                }
                Reserved::ReplayError(error) => return Err(error),
                Reserved::Running => {
                    return Err(ToolError::new(
                        ToolErrorCode::Conflict,
                        "A call with this idempotency key is still running; retry later.",
                    ));
                }
                Reserved::Mismatch => {
                    return Err(ToolError::new(
                        ToolErrorCode::Conflict,
                        "This idempotency key was used with other arguments.",
                    ));
                }
            }
        }
        // Whether the final run started: a failure before it (the two-step preview, spending the
        // token) wrote nothing, so it frees the key whatever its code.
        let reached = AtomicBool::new(false);
        let result = async {
            if self.kind == ToolKind::TwoStep {
                // Both steps preview: the token binds what the dry run showed, and an apply runs
                // only while the preview is still the same. A token that cannot be this call's
                // is refused before the preview costs anything.
                let confirm = Confirm {
                    guards,
                    principal: &principal,
                    tool: self.name,
                    args_sha256: &args_sha256,
                };
                let claims = match mode {
                    Mode::DryRun => None,
                    Mode::Apply => {
                        Some(confirm.open(common.confirm_token.as_deref().unwrap_or_default())?)
                    }
                };
                let preview = (self.run)(ctx.clone(), own.clone(), Mode::DryRun).await?;
                match claims {
                    None => return confirm.mint(preview),
                    Some(claims) => confirm.spend(&claims, &preview).await?,
                }
            }
            reached.store(true, Ordering::SeqCst);
            (self.run)(ctx, own, mode).await
        }
        .await;
        if let Some(key) = &key {
            let outcome = match &result {
                Ok(value) => Settle::Answer(value),
                Err(error) if reached.load(Ordering::SeqCst) && may_follow_a_write(error) => {
                    Settle::Failed(error)
                }
                Err(_) => Settle::Free,
            };
            let settled = guards.settle(&principal, key, outcome).await;
            // A write that happened answers as such; the key stays unsettled (never fresh again).
            if settled.is_err() && result.is_err() {
                settled?;
            }
        }

        Ok(Ran {
            value: result?,
            replayed: false,
        })
    }
}

/// No arguments.
#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoArgs {}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteArgs {
    #[serde(default)]
    dry_run: bool,
    idempotency_key: Option<String>,
    #[serde(default)]
    confirm: bool,
    reason: Option<String>,
    confirm_token: Option<String>,
}

impl WriteArgs {
    fn confirmed(&self, kind: ToolKind) -> Result<(), ToolError> {
        let raw = self.reason.as_deref().unwrap_or_default();
        let reason = raw.trim().chars().count();
        if raw.chars().count() > MAX_REASON_CHARS {
            return Err(ToolError::invalid(
                "reason",
                format!("Keep the reason to {MAX_REASON_CHARS} characters."),
            ));
        }
        if !self.confirm || reason < MIN_REASON_CHARS {
            return Err(ToolError::new(
                ToolErrorCode::ConfirmRequired,
                format!(
                    "Send confirm: true and a reason of at least {MIN_REASON_CHARS} characters."
                ),
            ));
        }
        if kind == ToolKind::TwoStep && self.confirm_token.is_none() {
            return Err(ToolError::new(
                ToolErrorCode::ConfirmRequired,
                "Call with dry_run: true first, then send its confirm_token with the same arguments.",
            ));
        }

        Ok(())
    }
}

/// An idempotency key: 16 to 64 visible ASCII characters.
fn check_key(key: &str) -> Result<(), ToolError> {
    if !(16..=64).contains(&key.len()) || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(ToolError::invalid(
            "idempotency_key",
            "Use 16 to 64 visible ASCII characters.",
        ));
    }

    Ok(())
}

struct Confirm<'a> {
    guards: &'a dyn Guards,
    principal: &'a str,
    tool: &'a str,
    args_sha256: &'a str,
}

impl Confirm<'_> {
    /// The dry run's answer with a confirm token, unless it has blockers.
    fn mint(&self, preview: Value) -> Result<Value, ToolError> {
        // Only no blockers, `null` or `[]` is unblocked: any other shape gets no token.
        let blocked = match preview.get("blockers") {
            None | Some(Value::Null) => false,
            Some(Value::Array(blockers)) => !blockers.is_empty(),
            Some(_) => true,
        };
        let Value::Object(mut answer) = preview else {
            return Err(ToolError::internal());
        };
        if !blocked {
            let claims = ConfirmClaims {
                kind: CONFIRM_KIND.to_owned(),
                principal: self.principal.to_owned(),
                tool: self.tool.to_owned(),
                args_sha256: self.args_sha256.to_owned(),
                preview_sha256: canonical_sha256(&Value::Object(answer.clone())),
                expires_at: self.guards.now() + CONFIRM_TTL_SECONDS,
                nonce: nonce()?,
            };
            answer.insert(
                "confirm_token".into(),
                Value::String(self.guards.seal(&claims)?),
            );
            answer.insert(
                "confirm_expires_in_seconds".into(),
                Value::from(CONFIRM_TTL_SECONDS),
            );
        }

        Ok(Value::Object(answer))
    }

    /// The claims of a confirm token for this call, still valid.
    fn open(&self, sealed: &str) -> Result<ConfirmClaims, ToolError> {
        let claims = self.guards.open(sealed).ok_or_else(confirm_invalid)?;
        if claims.kind != CONFIRM_KIND
            || claims.principal != self.principal
            || claims.tool != self.tool
            || claims.args_sha256 != self.args_sha256
            || claims.expires_at <= self.guards.now()
        {
            return Err(confirm_invalid());
        }
        Ok(claims)
    }

    /// Spends the token of `claims` against a preview made now.
    async fn spend(&self, claims: &ConfirmClaims, preview: &Value) -> Result<(), ToolError> {
        if !self
            .guards
            .spend_once(&claims.nonce, claims.expires_at)
            .await?
        {
            return Err(confirm_invalid());
        }
        // Spent all the same: the caller confirms a new dry run.
        if claims.preview_sha256 != canonical_sha256(preview) {
            return Err(ToolError::new(
                ToolErrorCode::Conflict,
                "The records changed since the dry run: run it again and confirm its new token.",
            ));
        }

        Ok(())
    }
}

fn confirm_invalid() -> ToolError {
    ToolError::new(
        ToolErrorCode::ConfirmInvalid,
        "The confirm token is invalid, expired or used.",
    )
}

/// Errors a tool may answer after it wrote: kept for replay rather than freeing the key.
fn may_follow_a_write(error: &ToolError) -> bool {
    matches!(
        error.code,
        ToolErrorCode::UpstreamError | ToolErrorCode::Internal
    )
}

fn nonce() -> Result<String, ToolError> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| ToolError::internal())?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// `args` split into the guards' arguments and the tool's own.
fn split(args: Value, common: &[&str]) -> (Value, Value) {
    let Value::Object(map) = args else {
        return (json!({}), args);
    };
    let (guards, own): (Map<_, _>, Map<_, _>) = map
        .into_iter()
        .partition(|(key, _)| common.contains(&key.as_str()));
    (Value::Object(guards), Value::Object(own))
}

fn parse<A: DeserializeOwned>(args: Value) -> Result<A, ToolError> {
    // serde's messages quote the value and unknown key names, which may be secrets: none of
    // it goes back.
    serde_json::from_value(args).map_err(|_| {
        ToolError::invalid(
            "arguments",
            "The arguments do not match the tool's input schema.",
        )
    })
}

/// The JSON Schema of `A` as an MCP input schema: an object, without `$schema` and `title`.
fn schema_of<A: JsonSchema>() -> Map<String, Value> {
    let schema = schemars::generate::SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<A>();
    let mut map = match schema.to_value() {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    map.remove("$schema");
    map.remove("title");
    map.entry("type").or_insert_with(|| json!("object"));
    map.entry("properties").or_insert_with(|| json!({}));
    map
}

fn extend_schema(schema: &mut Map<String, Value>, kind: ToolKind) {
    let Some(Value::Object(properties)) = schema.get_mut("properties") else {
        return;
    };
    if kind == ToolKind::Read {
        return;
    }
    properties.insert(
        "dry_run".into(),
        json!({
            "type": "boolean",
            "description": "Check the call and answer what would change, without writing.",
        }),
    );
    properties.insert(
        "idempotency_key".into(),
        json!({
            "type": "string",
            "minLength": 16,
            "maxLength": 64,
            "pattern": "^[!-~]+$",
            "description": "Replays the stored answer of the same call within 24 hours.",
        }),
    );
    if kind == ToolKind::Write {
        return;
    }
    properties.insert(
        "confirm".into(),
        json!({ "type": "boolean", "description": "Must be true to apply." }),
    );
    properties.insert(
        "reason".into(),
        json!({
            "type": "string",
            "minLength": MIN_REASON_CHARS,
            "maxLength": MAX_REASON_CHARS,
            "description": "Why, for the audit log; needed to apply.",
        }),
    );
    if kind == ToolKind::TwoStep {
        properties.insert(
            "confirm_token".into(),
            json!({
                "type": "string",
                "description": "The confirm_token the dry run with the same arguments answered; needed to apply.",
            }),
        );
    }
}

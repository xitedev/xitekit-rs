//! The `/mcp` endpoint: bearer authentication, the step-up answer, and rmcp's stateless
//! Streamable HTTP service with JSON answers.
//!
//! rmcp runs its handler in a task of its own, outside the framework's request context, where
//! the database, cache and config helpers cannot be used. So the handler only lists tools; a
//! tool call goes back, through an [`Executor`] in the request extensions, to the laravel-rust
//! request task, which runs it in its context while it drives rmcp's answer. The call therefore
//! stays under the framework's middleware, transactions and test harness.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use laravel::http::{StatusCode, header};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool as RmcpTool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use xitekit_mcp::{
    Caller, Decision, McpLevel, McpMaxLevel, Principal, Refusal, Tool, ToolError, ToolErrorCode,
    ToolKind, redact, scope_of,
};

use super::guards::LaravelGuards;
use super::tokens::{self, StoredToken};
use super::{AuditEntry, McpApp};

type Job = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Runs work in the laravel-rust request task that serves the MCP request.
#[derive(Clone)]
struct Executor(mpsc::UnboundedSender<Job>);

impl Executor {
    async fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> Option<T> {
        let (answer, answered) = oneshot::channel();
        self.0
            .send(Box::pin(async move {
                let _ = answer.send(work.await);
            }))
            .ok()?;
        answered.await.ok()
    }
}

/// Who calls, as authenticated for one request.
struct Session<U> {
    user: U,
    principal: Principal,
    token: McpLevel,
    cap: McpMaxLevel,
    permissions: HashSet<String>,
    request_id: String,
}

impl<U> Session<U> {
    fn permitted(&self, permission: &str) -> bool {
        self.permissions.contains(permission)
    }

    fn caller<'a>(
        &'a self,
        permitted: &'a (dyn Fn(&str) -> bool + Sync),
        guards: &'a LaravelGuards,
    ) -> Caller<'a> {
        Caller {
            principal: &self.principal,
            token: self.token,
            cap: self.cap,
            permitted,
            guards,
        }
    }
}

/// The MCP server of an application: put it in the container
/// (`app.instance(McpServer::new(app))`) and call [`handle`](Self::handle) from a thin handler.
pub struct McpServer<A: McpApp> {
    app: Arc<A>,
    origins: Vec<String>,
    resource_metadata: Option<String>,
    service: StreamableHttpService<Handler<A>, NeverSessionManager>,
}

impl<A: McpApp> std::fmt::Debug for McpServer<A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpServer")
            .field("tools", self.app.registry())
            .field("origins", &self.origins)
            .field("resource_metadata", &self.resource_metadata)
            .finish_non_exhaustive()
    }
}

/// Failed authentications from one address per minute before `/mcp` answers `429` without
/// looking the token up.
const FAILED_AUTH_PER_MINUTE: u32 = 30;
/// The audited arguments of one call, serialized; larger ones are kept as size and digest.
const AUDIT_ARGS_BYTES: usize = 16 * 1024;

impl<A: McpApp> McpServer<A> {
    /// The server of `app`; browsers are refused until [`allowed_origins`](Self::allowed_origins)
    /// names them (an agent sends no `Origin`).
    pub fn new(app: A) -> Self {
        let app = Arc::new(app);
        Self {
            service: service(&app, &[]),
            app,
            origins: Vec::new(),
            resource_metadata: None,
        }
    }

    /// Accepts requests whose `Origin` is one of `origins` (scheme, host and port); any other
    /// `Origin` answers `403` (DNS rebinding).
    #[must_use]
    pub fn allowed_origins(mut self, origins: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.origins = origins
            .into_iter()
            .map(|origin| origin.into().trim().to_owned())
            .filter(|origin| !origin.is_empty())
            .collect();
        self.service = service(&self.app, &self.origins);
        self
    }

    /// The URL of the protected resource metadata (RFC 9728), named in every `401` and `403`
    /// challenge so an agent can find the authorization server and start a sign-in. Set it
    /// once the application serves OAuth (RS-152); personal tokens work without it.
    #[must_use]
    pub fn resource_metadata(mut self, url: impl Into<String>) -> Self {
        self.resource_metadata = Some(url.into());
        self
    }

    /// The application.
    pub fn app(&self) -> &A {
        &self.app
    }

    /// `GET /mcp/health`: the server is mounted. Says nothing else.
    pub fn health() -> Json<Value> {
        Json(json!({ "status": "ok" }))
    }

    /// Serves one MCP request: `401` without a live token of an actor who may use MCP now,
    /// `429` over the request budget or after many failed authentications from the address,
    /// `413` over the body budget, `403 insufficient_scope` for a permitted tool above the
    /// token's level, otherwise rmcp's answer.
    ///
    /// # Errors
    ///
    /// A database error while authenticating.
    pub async fn handle(&self, request: Request) -> laravel::Result<Response> {
        let failures = format!("xkmcp:auth-failed:{}", request.ip());
        let failure_limit = Limit::per_minute(FAILED_AUTH_PER_MINUTE);
        if let Ok(Err(throttled)) = rate_limit::check(&failures, failure_limit).await {
            return Ok(too_many(throttled.retry_after().as_secs().max(1)));
        }
        let Some(session) = self.authenticate(&request).await? else {
            if request.bearer_token().is_some() {
                tracing::warn!(target: "xitekit::mcp", ip = %request.ip(), "MCP bearer token refused");
                if let Err(cause) = rate_limit::hit(&failures, failure_limit).await {
                    tracing::error!(error = %cause, "MCP rate limiter failed");
                }
            }
            return Ok(self.unauthorized(request.bearer_token().is_some()));
        };
        let requests = format!("xkmcp:budget:{}:requests", session.principal.key());
        let budget = self.app.budget();
        match rate_limit::attempt(&requests, Limit::per_minute(budget.requests.max(1))).await? {
            Ok(_) => {}
            Err(throttled) => return Ok(too_many(throttled.retry_after().as_secs().max(1))),
        }
        let session = Arc::new(session);
        let (mut parts, body) = request.into_http().into_parts();
        let body = match Limited::new(body, budget.max_body).collect().await {
            Ok(body) => body.to_bytes(),
            Err(error) if error.is::<LengthLimitError>() => return Ok(too_large()),
            Err(_) => return Ok(bad_request()),
        };
        if let Some((name, args, level)) = self.step_up(&session, &body) {
            refuse_step_up(&*self.app, &session, &name, &args).await;
            return Ok(self.insufficient_scope(level));
        }

        let (jobs, mut pending) = mpsc::unbounded_channel::<Job>();
        parts.extensions.insert(Executor(jobs));
        parts.extensions.insert(Arc::clone(&session));
        let http = http::Request::from_parts(parts, Full::new(body));
        let answer = self.service.handle(http);
        tokio::pin!(answer);
        loop {
            tokio::select! {
                response = &mut answer => return Ok(response.into_response()),
                Some(job) = pending.recv() => job.await,
            }
        }
    }

    async fn authenticate(&self, request: &Request) -> laravel::Result<Option<Session<A::User>>> {
        let Some(presented) = request.bearer_token() else {
            return Ok(None);
        };
        let Some(token) = tokens::authenticate(presented).await? else {
            return Ok(None);
        };
        if token.user_type != A::USER_TYPE {
            return Ok(None);
        }
        let (Some(level), Some(principal)) = (token.level(), principal(&token)) else {
            return Ok(None);
        };
        let Some(user) = self.app.user(&token.user_id).await? else {
            return Ok(None);
        };
        let cap = self.app.max_level(&user).await?;
        if cap.level().is_none() {
            // A cap of `none` ends every grant and token at its first refused call (D243
            // item 6): restoring the cap later does not bring them back.
            tokens::revoke_all(&token.owner()).await?;
            return Ok(None);
        }
        let permissions = self.app.permissions(&user).await?;
        tokens::touch(
            &token,
            &request.ip().to_string(),
            request.header(header::USER_AGENT),
        )
        .await?;
        // The framework keeps a client's `X-Request-Id` only when it is safely shaped; it is a
        // correlation id, never trusted for anything else.
        let request_id = request
            .id()
            .filter(|id| !id.is_empty())
            .map_or_else(|| laravel::str::random(26), str::to_owned);

        Ok(Some(Session {
            user,
            principal,
            token: level,
            cap,
            permissions,
            request_id,
        }))
    }

    /// The tool, its arguments and the level a `tools/call` in `body` needs above the token's,
    /// for a tool the actor may call: the HTTP answer must say so before rmcp answers `200`.
    fn step_up(
        &self,
        session: &Session<A::User>,
        body: &[u8],
    ) -> Option<(String, Value, McpLevel)> {
        let message: Value = serde_json::from_slice(body).ok()?;
        if message.get("method")?.as_str()? != "tools/call" {
            return None;
        }
        let params = message.get("params")?;
        let name = params.get("name")?.as_str()?;
        let permitted = |permission: &str| session.permitted(permission);
        let caller = session.caller(&permitted, &LaravelGuards);
        match self.app.registry().decide(&caller, name) {
            Decision::StepUp(level) => Some((
                name.to_owned(),
                params.get("arguments").cloned().unwrap_or(Value::Null),
                level,
            )),
            _ => None,
        }
    }

    fn challenge(&self, error: Option<&str>, scope: Option<&str>) -> Option<header::HeaderValue> {
        let mut parts = Vec::new();
        if let Some(error) = error {
            parts.push(format!("error=\"{error}\""));
        }
        if let Some(scope) = scope {
            parts.push(format!("scope=\"{scope}\""));
        }
        if let Some(url) = &self.resource_metadata {
            parts.push(format!("resource_metadata=\"{url}\""));
        }
        let value = if parts.is_empty() {
            "Bearer".to_owned()
        } else {
            format!("Bearer {}", parts.join(", "))
        };
        header::HeaderValue::from_str(&value).ok()
    }

    fn unauthorized(&self, presented: bool) -> Response {
        let body = Json(json!({
            "error": "unauthorized",
            "message": "A valid MCP bearer token is required.",
        }));
        let mut response = (StatusCode::UNAUTHORIZED, body).into_response();
        let error = presented.then_some("invalid_token");
        if let Some(value) = self.challenge(error, None) {
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, value);
        }
        response
    }

    fn insufficient_scope(&self, level: McpLevel) -> Response {
        let scope = scope_of(level);
        let body = Json(json!({
            "error": "insufficient_scope",
            "message": format!("This tool needs the {scope} scope."),
            "scope": scope,
        }));
        let mut response = (StatusCode::FORBIDDEN, body).into_response();
        if let Some(value) = self.challenge(Some("insufficient_scope"), Some(&scope)) {
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, value);
        }
        response
    }
}

fn service<A: McpApp>(
    app: &Arc<A>,
    origins: &[String],
) -> StreamableHttpService<Handler<A>, NeverSessionManager> {
    let handler = Handler {
        app: Arc::clone(app),
    };
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_sse_keep_alive(None)
        // The application binds the route to its host and checks `Host` itself; rmcp's own
        // allowlist knows only loopback names.
        .disable_allowed_hosts()
        .with_allowed_origins(origins.to_vec())
        .enforce_origin_validation();
    StreamableHttpService::new(
        move || Ok(handler.clone()),
        Arc::new(NeverSessionManager::default()),
        config,
    )
}

/// A `tools/call` refused by the step-up answer: audited as denied and charged to the read
/// budget, so probing above the level is visible and bounded.
async fn refuse_step_up<A: McpApp>(app: &A, session: &Session<A::User>, name: &str, args: &Value) {
    let started = Instant::now();
    let charged = throttle(app, session, ToolKind::Read, false).await;
    let entry = audit_entry(
        session,
        name,
        args,
        started,
        "denied",
        Some(ToolErrorCode::Forbidden),
        false,
        matches!(&charged, Err(error) if error.code == ToolErrorCode::RateLimited),
    );
    if let Err(cause) = app.audit(&session.user, &entry).await {
        tracing::error!(error = %cause, "MCP call audit failed");
    }
}

fn principal(token: &StoredToken) -> Option<Principal> {
    match token.kind.as_str() {
        "personal" => Some(Principal::personal(token.id.to_string(), &token.user_id)),
        "access" => Some(Principal::grant(
            token.grant_id?.to_string(),
            &token.user_id,
        )),
        _ => None,
    }
}

fn too_many(retry_after: u64) -> Response {
    let body = Json(json!({
        "error": "rate_limited",
        "message": "Too many requests.",
        "retry_after": retry_after,
    }));
    let mut response = (StatusCode::TOO_MANY_REQUESTS, body).into_response();
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, header::HeaderValue::from(retry_after));
    response
}

fn bad_request() -> Response {
    let body = Json(json!({
        "error": "bad_request",
        "message": "The request body could not be read.",
    }));
    (StatusCode::BAD_REQUEST, body).into_response()
}

fn too_large() -> Response {
    let body = Json(json!({
        "error": "payload_too_large",
        "message": "The request body is too large.",
    }));
    (StatusCode::PAYLOAD_TOO_LARGE, body).into_response()
}

/// The audit entry of one call; arguments redacted, and over [`AUDIT_ARGS_BYTES`] kept only as
/// their size and digest.
#[allow(clippy::too_many_arguments)]
fn audit_entry<U>(
    session: &Session<U>,
    tool: &str,
    args: &Value,
    started: Instant,
    outcome: &'static str,
    error_code: Option<ToolErrorCode>,
    replayed: bool,
    throttled: bool,
) -> AuditEntry {
    let redacted = redact::redact(args);
    let size = redacted.to_string().len();
    let args = if size > AUDIT_ARGS_BYTES {
        json!({ "bytes": size, "sha256": redact::canonical_sha256(args) })
    } else {
        redacted
    };
    AuditEntry {
        tool: tool.to_owned(),
        principal: session.principal.clone(),
        request_id: session.request_id.clone(),
        dry_run: args_dry_run(&args),
        args,
        outcome,
        error_code,
        duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        replayed,
        throttled,
    }
}

fn args_dry_run(args: &Value) -> bool {
    args.get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

struct Handler<A: McpApp> {
    app: Arc<A>,
}

impl<A: McpApp> Clone for Handler<A> {
    fn clone(&self) -> Self {
        Self {
            app: Arc::clone(&self.app),
        }
    }
}

type Found<U> = (Arc<Session<U>>, Option<Executor>);

fn session<U: Send + Sync + 'static>(context: &RequestContext<RoleServer>) -> Option<Found<U>> {
    let parts = context.extensions.get::<http::request::Parts>()?;
    let session = parts.extensions.get::<Arc<Session<U>>>()?.clone();
    Some((session, parts.extensions.get::<Executor>().cloned()))
}

fn describe<C>(tool: &Tool<C>) -> RmcpTool {
    let hints = tool.annotations();
    let annotations = ToolAnnotations::new()
        .read_only(hints.read_only_hint)
        .destructive(hints.destructive_hint)
        .idempotent(hints.idempotent_hint)
        .open_world(hints.open_world_hint);
    RmcpTool::new(
        tool.name(),
        tool.description(),
        Arc::new(tool.input_schema().clone()),
    )
    .with_annotations(annotations)
}

fn error_result(error: &ToolError) -> CallToolResult {
    CallToolResult::structured_error(json!({ "error": error.to_value() }))
}

impl<A: McpApp> ServerHandler for Handler<A> {
    fn get_info(&self) -> ServerConfig {
        let info = self.app.info();
        let config = ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(info.name, info.version));
        match info.instructions {
            Some(instructions) => config.with_instructions(instructions),
            None => config,
        }
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let Some((session, _)) = session::<A::User>(&context) else {
            return Ok(ListToolsResult::with_all_items(Vec::new()));
        };
        let permitted = |permission: &str| session.permitted(permission);
        let caller = session.caller(&permitted, &LaravelGuards);
        let tools = self.app.registry().listed(&caller).map(describe).collect();
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let Some((session, Some(executor))) = session::<A::User>(&context) else {
            return Ok(error_result(&ToolError::internal()).into());
        };
        let name = request.name.to_string();
        let args = Value::Object(request.arguments.unwrap_or_default());
        let app = Arc::clone(&self.app);
        let result = executor
            .run(async move { call(&*app, &session, name, args).await })
            .await
            .unwrap_or_else(|| Err(ToolError::internal()));

        Ok(match result {
            Ok(value) => CallToolResult::structured(value),
            Err(error) => error_result(&error),
        }
        .into())
    }
}

struct Called {
    value: Result<Value, ToolError>,
    replayed: bool,
}

/// One tool call, in the request task: budgets, the slot, the tool with its guards, the audit.
async fn call<A: McpApp>(
    app: &A,
    session: &Session<A::User>,
    name: String,
    args: Value,
) -> Result<Value, ToolError> {
    let started = Instant::now();
    let permitted = |permission: &str| session.permitted(permission);
    let guards = LaravelGuards;
    let caller = session.caller(&permitted, &guards);
    let reached = match app.registry().decide(&caller, &name) {
        Decision::Run(tool) => Some((tool.kind(), tool.annotations().open_world_hint)),
        _ => None,
    };
    let (kind, open_world) = reached.unwrap_or((ToolKind::Read, false));
    let tool = if reached.is_some() {
        name.as_str()
    } else {
        "unknown"
    };
    let entry = |outcome, error_code, replayed, throttled| {
        audit_entry(
            session, tool, &args, started, outcome, error_code, replayed, throttled,
        )
    };

    if let Err(error) = throttle(app, session, kind, open_world).await {
        let throttled = error.code == ToolErrorCode::RateLimited;
        if !throttled || first_throttled_this_minute(&session.principal).await {
            let record = entry("error", Some(error.code), false, throttled);
            if let Err(cause) = app.audit(&session.user, &record).await {
                tracing::error!(error = %cause, "MCP call audit failed");
            }
        }
        return Err(error);
    }

    let called = match slot(&session.principal.key(), app.budget().concurrency) {
        Err(error) => Called {
            value: Err(error),
            replayed: false,
        },
        Ok(_slot) => {
            let ctx = app.context(&session.user, &session.principal, &session.request_id);
            match app.registry().call(&caller, &name, ctx, args.clone()).await {
                Ok(ran) => Called {
                    value: Ok(ran.value),
                    replayed: ran.replayed,
                },
                Err(Refusal::StepUp(level)) => Called {
                    value: Err(ToolError::new(
                        ToolErrorCode::Forbidden,
                        format!("This tool needs the {} scope.", scope_of(level)),
                    )),
                    replayed: false,
                },
                Err(Refusal::Error(error)) => Called {
                    value: Err(error),
                    replayed: false,
                },
                Err(_) => Called {
                    value: Err(ToolError::internal()),
                    replayed: false,
                },
            }
        }
    };
    let error_code = called.value.as_ref().err().map(|error| error.code);
    let record = entry(outcome(error_code), error_code, called.replayed, false);
    if let Err(cause) = app.audit(&session.user, &record).await {
        tracing::error!(error = %cause, "MCP call audit failed");
        return Err(ToolError::internal());
    }
    called.value
}

fn outcome(code: Option<ToolErrorCode>) -> &'static str {
    match code {
        None => "ok",
        Some(ToolErrorCode::Forbidden) => "denied",
        Some(
            ToolErrorCode::Invalid | ToolErrorCode::ConfirmRequired | ToolErrorCode::ConfirmInvalid,
        ) => "invalid",
        Some(_) => "error",
    }
}

/// Counts one call against the principal's budget and the actor's (twice the principal's,
/// across all their grants and tokens).
async fn throttle<A: McpApp>(
    app: &A,
    session: &Session<A::User>,
    kind: ToolKind,
    open_world: bool,
) -> Result<(), ToolError> {
    let budget = app.budget();
    let (name, per_minute) = match kind {
        ToolKind::Read if !open_world => ("read", budget.reads),
        ToolKind::Write if !open_world => ("write", budget.writes),
        _ => ("destructive", budget.destructive),
    };
    // Checked together, then counted together: a call one bucket refuses spends neither.
    let keys = [
        (
            format!(
                "xkmcp:budget:actor:{}:{}:{name}",
                A::USER_TYPE,
                session.principal.actor
            ),
            Limit::per_minute(per_minute.saturating_mul(2).max(1)),
        ),
        (
            format!("xkmcp:budget:{}:{name}", session.principal.key()),
            Limit::per_minute(per_minute.max(1)),
        ),
    ];
    let failed = |cause: laravel::Error| {
        tracing::error!(error = %cause, "MCP rate limiter failed");
        ToolError::internal()
    };
    for (key, limit) in &keys {
        if let Err(throttled) = rate_limit::check(key, *limit).await.map_err(failed)? {
            return Err(ToolError::rate_limited(
                throttled.retry_after().as_secs().max(1),
            ));
        }
    }
    for (key, limit) in &keys {
        rate_limit::hit(key, *limit).await.map_err(failed)?;
    }
    Ok(())
}

/// Whether this is the principal's first throttled call this minute: a flood writes one audit
/// entry a minute (marked `throttled`), never one per call. A failing cache writes none.
async fn first_throttled_this_minute(principal: &Principal) -> bool {
    let minute = laravel::time::Timestamp::from(laravel::now()).as_second() / 60;
    let key = format!("xkmcp:throttled:{}:{minute}", principal.key());
    match laravel::cache::add(&key, true, laravel::time::ToSpan::seconds(70)).await {
        Ok(first) => first,
        Err(cause) => {
            tracing::error!(error = %cause, "MCP throttle audit marker failed");
            false
        }
    }
}

static RUNNING: Mutex<Option<HashMap<String, u32>>> = Mutex::new(None);

/// A running call of a principal; dropping it frees the slot.
struct Slot(String);

fn slot(key: &str, cap: u32) -> Result<Slot, ToolError> {
    let mut running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
    let count = running
        .get_or_insert_with(HashMap::new)
        .entry(key.to_owned())
        .or_default();
    if *count >= cap.max(1) {
        return Err(ToolError::rate_limited(1));
    }
    *count += 1;
    Ok(Slot(key.to_owned()))
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(running) = running.as_mut()
            && let Some(count) = running.get_mut(&self.0)
        {
            *count = count.saturating_sub(1);
            if *count == 0 {
                running.remove(&self.0);
            }
        }
    }
}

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

use http_body_util::{BodyExt, Full, Limited};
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
}

impl<A: McpApp> std::fmt::Debug for McpServer<A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpServer")
            .field("tools", self.app.registry())
            .field("origins", &self.origins)
            .finish_non_exhaustive()
    }
}

impl<A: McpApp> McpServer<A> {
    /// The server of `app`; browsers are refused until [`allowed_origins`](Self::allowed_origins)
    /// names them (an agent sends no `Origin`).
    pub fn new(app: A) -> Self {
        Self {
            app: Arc::new(app),
            origins: Vec::new(),
        }
    }

    /// Accepts requests whose `Origin` is one of `origins`; any other `Origin` answers `403`
    /// (DNS rebinding).
    #[must_use]
    pub fn allowed_origins(mut self, origins: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.origins = origins
            .into_iter()
            .map(|origin| origin.into().trim().to_owned())
            .filter(|origin| !origin.is_empty())
            .collect();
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
    /// `413` over the body budget, `403 insufficient_scope` for a permitted tool above the
    /// token's level, otherwise rmcp's answer.
    ///
    /// # Errors
    ///
    /// A database error while authenticating.
    pub async fn handle(&self, request: Request) -> laravel::Result<Response> {
        let Some(session) = self.authenticate(&request).await? else {
            return Ok(unauthorized(request.bearer_token().is_some()));
        };
        let session = Arc::new(session);
        let (mut parts, body) = request.into_http().into_parts();
        let body = match Limited::new(body, self.app.budget().max_body)
            .collect()
            .await
        {
            Ok(body) => body.to_bytes(),
            Err(_) => return Ok(too_large()),
        };
        if let Some(level) = self.step_up(&session, &body) {
            return Ok(insufficient_scope(level));
        }

        let (jobs, mut pending) = mpsc::unbounded_channel::<Job>();
        parts.extensions.insert(Executor(jobs));
        parts.extensions.insert(Arc::clone(&session));
        let http = http::Request::from_parts(parts, Full::new(body));
        let handler = Handler {
            app: Arc::clone(&self.app),
        };
        let service = StreamableHttpService::new(
            move || Ok(handler.clone()),
            Arc::new(NeverSessionManager::default()),
            self.config(),
        );
        let answer = service.handle(http);
        tokio::pin!(answer);
        loop {
            tokio::select! {
                response = &mut answer => return Ok(response.into_response()),
                Some(job) = pending.recv() => job.await,
            }
        }
    }

    fn config(&self) -> StreamableHttpServerConfig {
        StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_sse_keep_alive(None)
            // The application binds the route to its host and checks `Host` itself; rmcp's own
            // allowlist knows only loopback names.
            .disable_allowed_hosts()
            .with_allowed_origins(self.origins.clone())
            .enforce_origin_validation()
    }

    async fn authenticate(&self, request: &Request) -> laravel::Result<Option<Session<A::User>>> {
        let Some(presented) = request.bearer_token() else {
            return Ok(None);
        };
        let ip = request.ip().to_string();
        let user_agent = request.header(header::USER_AGENT);
        let Some(token) = tokens::authenticate(presented, &ip, user_agent).await? else {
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
            return Ok(None);
        }
        let permissions = self.app.permissions(&user).await?;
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

    /// The level a `tools/call` in `body` needs above the token's, for a tool the actor may
    /// call: the HTTP answer must say so before rmcp answers `200`.
    fn step_up(&self, session: &Session<A::User>, body: &[u8]) -> Option<McpLevel> {
        let message: Value = serde_json::from_slice(body).ok()?;
        if message.get("method")?.as_str()? != "tools/call" {
            return None;
        }
        let name = message.get("params")?.get("name")?.as_str()?;
        let permitted = |permission: &str| session.permitted(permission);
        let caller = session.caller(&permitted, &LaravelGuards);
        match self.app.registry().decide(&caller, name) {
            Decision::StepUp(level) => Some(level),
            _ => None,
        }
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

fn unauthorized(presented: bool) -> Response {
    let challenge = if presented {
        "Bearer error=\"invalid_token\""
    } else {
        "Bearer"
    };
    let body = Json(json!({
        "error": "unauthorized",
        "message": "A valid MCP bearer token is required.",
    }));
    let mut response = (StatusCode::UNAUTHORIZED, body).into_response();
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        header::HeaderValue::from_static(challenge),
    );
    response
}

fn too_large() -> Response {
    let body = Json(json!({
        "error": "payload_too_large",
        "message": "The request body is too large.",
    }));
    (StatusCode::PAYLOAD_TOO_LARGE, body).into_response()
}

fn insufficient_scope(level: McpLevel) -> Response {
    let scope = scope_of(level);
    let body = Json(json!({
        "error": "insufficient_scope",
        "message": format!("This tool needs the {scope} scope."),
        "scope": scope,
    }));
    let mut response = (StatusCode::FORBIDDEN, body).into_response();
    let challenge = format!("Bearer error=\"insufficient_scope\", scope=\"{scope}\"");
    if let Ok(value) = header::HeaderValue::from_str(&challenge) {
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, value);
    }
    response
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
    let entry = |outcome, error_code, replayed, throttled| AuditEntry {
        tool: tool.to_owned(),
        principal: session.principal.clone(),
        request_id: session.request_id.clone(),
        args: redact::redact(&args),
        outcome,
        error_code,
        duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        replayed,
        dry_run: args
            .get("dry_run")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        throttled,
    };

    if let Err(error) = throttle(app, session, kind, open_world).await {
        let first = first_throttled_this_minute(&session.principal).await;
        if first {
            let throttled = entry("error", Some(error.code), false, true);
            if let Err(cause) = app.audit(&session.user, &throttled).await {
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
    let keys = [
        (
            format!("xkmcp:budget:{}:{name}", session.principal.key()),
            per_minute,
        ),
        (
            format!(
                "xkmcp:budget:actor:{}:{}:{name}",
                A::USER_TYPE,
                session.principal.actor
            ),
            per_minute.saturating_mul(2),
        ),
    ];
    for (key, per_minute) in keys {
        match rate_limit::attempt(&key, Limit::per_minute(per_minute.max(1))).await {
            Ok(Ok(_)) => {}
            Ok(Err(throttled)) => {
                return Err(ToolError::rate_limited(
                    throttled.retry_after().as_secs().max(1),
                ));
            }
            Err(cause) => {
                tracing::error!(error = %cause, "MCP rate limiter failed");
                return Err(ToolError::internal());
            }
        }
    }
    Ok(())
}

/// Whether this is the principal's first throttled call this minute, so a flood writes one
/// audit entry a minute.
async fn first_throttled_this_minute(principal: &Principal) -> bool {
    let minute = laravel::time::Timestamp::from(laravel::now()).as_second() / 60;
    let key = format!("xkmcp:throttled:{}:{minute}", principal.key());
    laravel::cache::add(&key, true, laravel::time::ToSpan::seconds(70))
        .await
        .unwrap_or(true)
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

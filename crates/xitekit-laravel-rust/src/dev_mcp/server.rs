//! `xitekit:mcp`: rmcp over stdio. rmcp runs its handler in tasks of its own, outside the
//! command's application context, so every listing and call goes back through a channel to the
//! command task, which runs them one at a time in its context (as the production server's
//! executor does).

use std::sync::{Arc, LazyLock};

use laravel::Application;
use laravel::console::{Commands, clap};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::{Map, Value, json};
use tokio::sync::{mpsc, oneshot};

use super::run::{self, Refused};
use super::{DevMcpApp, DevPage, TOOLS_JSON, docs, doctor, is_open, redact, route_allowed};

/// Adds `xitekit:mcp` to `commands`.
pub fn register(commands: &mut Commands) {
    commands.add::<DevServer>();
}

/// Serve the xitekit development MCP server over stdio (D248). Runs only with
/// `XITEKIT_DEV_MCP=true` in the process environment and `APP_ENV` `local` or `testing`.
#[derive(Debug, clap::Parser)]
#[command(name = "xitekit:mcp")]
pub struct DevServer {}

#[laravel::console::command]
impl DevServer {
    async fn handle(self, application: &Application) -> laravel::Result<u8> {
        if !is_open() {
            // stdout carries the protocol; the refusal goes to stderr.
            eprintln!("{}", spec().closed);
            return Ok(1);
        }
        let app = laravel::container::resolve::<dyn DevMcpApp>().await?;
        let app: &dyn DevMcpApp = &*app;
        let (jobs, mut pending) = mpsc::unbounded_channel::<Job>();
        let handler = Handler { jobs };
        let running = match handler.serve(rmcp::transport::io::stdio()).await {
            Ok(running) => running,
            Err(_) => return Ok(1),
        };
        let waiting = running.waiting();
        tokio::pin!(waiting);
        loop {
            tokio::select! {
                _ = &mut waiting => return Ok(0),
                Some(job) = pending.recv() => {
                    let answer = match job.work {
                        Work::List => Answer::Tools(if is_open() { tools() } else { Vec::new() }),
                        Work::Call(name, args) => Answer::Call(call(app, application, &name, args).await),
                    };
                    let _ = job.answer.send(answer);
                }
            }
        }
    }
}

enum Work {
    List,
    Call(String, Map<String, Value>),
}

enum Answer {
    Tools(Vec<Tool>),
    Call(Result<Value, String>),
}

struct Job {
    work: Work,
    answer: oneshot::Sender<Answer>,
}

#[derive(Clone)]
struct Handler {
    jobs: mpsc::UnboundedSender<Job>,
}

impl Handler {
    async fn ask(&self, work: Work) -> Option<Answer> {
        let (answer, answered) = oneshot::channel();
        self.jobs.send(Job { work, answer }).ok()?;
        answered.await.ok()
    }
}

struct Spec {
    closed: String,
    instructions: String,
    tools: Vec<Value>,
}

fn spec() -> &'static Spec {
    static SPEC: LazyLock<Spec> = LazyLock::new(|| {
        let value: Value = serde_json::from_str(TOOLS_JSON).expect("tools.json is JSON");
        Spec {
            closed: value["closed"].as_str().unwrap_or_default().to_owned(),
            instructions: value["instructions"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            tools: value["tools"].as_array().cloned().unwrap_or_default(),
        }
    });
    &SPEC
}

fn object(value: &Value) -> Arc<Map<String, Value>> {
    Arc::new(value.as_object().cloned().unwrap_or_default())
}

fn tools() -> Vec<Tool> {
    spec()
        .tools
        .iter()
        .map(|tool| {
            let hints = &tool["annotations"];
            let flag = |name: &str| hints[name].as_bool().unwrap_or(false);
            Tool::new(
                tool["name"].as_str().unwrap_or_default().to_owned(),
                tool["description"].as_str().unwrap_or_default().to_owned(),
                object(&tool["inputSchema"]),
            )
            .with_title(tool["title"].as_str().unwrap_or_default())
            .with_raw_output_schema(object(&tool["outputSchema"]))
            .with_annotations(
                ToolAnnotations::new()
                    .read_only(flag("readOnlyHint"))
                    .destructive(flag("destructiveHint"))
                    .idempotent(flag("idempotentHint"))
                    .open_world(flag("openWorldHint")),
            )
        })
        .collect()
}

impl ServerHandler for Handler {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "xitekit-dev",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(spec().instructions.clone())
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tools = match self.ask(Work::List).await {
            Some(Answer::Tools(tools)) => tools,
            _ => Vec::new(),
        };
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let work = Work::Call(
            request.name.to_string(),
            request.arguments.unwrap_or_default(),
        );
        let result = match self.ask(work).await {
            Some(Answer::Call(result)) => result,
            _ => Err("The development server stopped.".to_owned()),
        };
        Ok(match result {
            Ok(value) => CallToolResult::structured(value),
            Err(message) => CallToolResult::error(vec![ContentBlock::text(message)]),
        }
        .into())
    }
}

type Called = Result<Value, String>;

fn refused(text: &str) -> Called {
    Err(text.to_owned())
}

/// The arguments of one call, checked against the tool's input schema.
struct Args(Map<String, Value>);

impl Args {
    fn check(self, allowed: &[&str]) -> Result<Self, String> {
        match self.0.keys().find(|key| !allowed.contains(&key.as_str())) {
            Some(key) => Err(format!("Unknown argument `{}`.", truncate(key, 50))),
            None => Ok(self),
        }
    }

    fn text(&self, name: &str, min: usize, max: usize) -> Result<Option<String>, String> {
        match self.0.get(name) {
            None => Ok(None),
            Some(Value::String(text)) if (min..=max).contains(&text.chars().count()) => {
                Ok(Some(text.clone()))
            }
            Some(_) => Err(format!(
                "`{name}` must be a string of {min} to {max} characters."
            )),
        }
    }

    fn user(&self) -> Result<Option<String>, String> {
        match self.0.get("as") {
            None => Ok(None),
            Some(Value::String(key)) if key.chars().count() <= 200 => Ok(Some(key.clone())),
            Some(Value::Number(key)) if key.is_i64() || key.is_u64() => Ok(Some(key.to_string())),
            Some(_) => Err(
                "`as` must be a user key: a string of at most 200 characters or an integer."
                    .to_owned(),
            ),
        }
    }
}

fn truncate(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// The size an answer may have.
const MAX_ANSWER_BYTES: usize = 1024 * 1024;

/// The tool names `tools/list` answers now: all of them while both locks are open, none
/// otherwise (D248 item 1).
#[must_use]
pub fn listed_tools() -> Vec<String> {
    if !is_open() {
        return Vec::new();
    }
    spec()
        .tools
        .iter()
        .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
        .collect()
}

async fn call(
    app: &dyn DevMcpApp,
    application: &Application,
    name: &str,
    args: Map<String, Value>,
) -> Called {
    if !is_open() {
        return Err(spec().closed.clone());
    }
    tool(app, application, name, args).await
}

/// A call with lock (a) taken as open, for an application's tests (`testing::dev_mcp_call`):
/// lock (b), the environment, still holds.
#[cfg(feature = "testing")]
pub(crate) async fn call_unlocked(application: &Application, name: &str, args: Value) -> Called {
    if !super::environment_open() {
        return Err(spec().closed.clone());
    }
    let app = laravel::container::resolve::<dyn DevMcpApp>()
        .await
        .map_err(|_| "No DevMcpApp is registered.".to_owned())?;
    let Value::Object(args) = args else {
        return Err("Arguments are an object.".to_owned());
    };
    tool(&*app, application, name, args).await
}

async fn tool(
    app: &dyn DevMcpApp,
    application: &Application,
    name: &str,
    args: Map<String, Value>,
) -> Called {
    let args = Args(args);
    let answer = match name {
        "search-docs" => search(application, args.check(&["query", "area"])?),
        "read-doc" => read(application, args.check(&["page", "section"])?),
        "list-pages" => {
            args.check(&[])?;
            Ok(
                json!({ "pages": pages(app, application).iter().take(2000).map(DevPage::to_json).collect::<Vec<_>>() }),
            )
        }
        "describe-page" => describe(app, application, args.check(&["route", "as"])?).await,
        "page-schema" => page_schema(app, application, args.check(&["route", "as"])?).await,
        "doctor" => {
            let args = args.check(&["route", "as"])?;
            let route = args.text("route", 0, 2048)?;
            let user = args.user()?;
            let as_value = args.0.get("as").cloned();
            Ok(doctor::report(
                app,
                application,
                route.as_deref(),
                user.as_deref(),
                as_value,
            )
            .await)
        }
        _ => refused("Unknown tool."),
    }?;
    if answer.to_string().len() > MAX_ANSWER_BYTES {
        return refused("The answer is larger than 1 MiB; ask for less.");
    }
    Ok(answer)
}

fn renderer_docs(application: &Application) -> Option<docs::DocsIndex> {
    doctor::renderer(application).and_then(|renderer| renderer.docs)
}

fn search(application: &Application, args: Args) -> Called {
    let query = args.text("query", 1, 200)?.unwrap_or_default();
    let area = args.text("area", 0, 200)?;
    let renderer = renderer_docs(application);
    let indexes = docs::indexes(renderer.as_ref());
    Ok(docs::search(
        &indexes,
        &query,
        area.as_deref().filter(|area| !area.is_empty()),
    ))
}

fn read(application: &Application, args: Args) -> Called {
    let page = args.text("page", 1, 200)?.unwrap_or_default();
    let section = match args.0.get("section") {
        None => None,
        Some(value) => Some(
            value
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or("`section` must be an integer of 0 or more.")?,
        ),
    };
    let renderer = renderer_docs(application);
    let indexes = docs::indexes(renderer.as_ref());
    let found = indexes
        .iter()
        .flat_map(|index| &index.pages)
        .find(|candidate| candidate.page == page)
        .ok_or("No such page; find pages with `search-docs`.")?;
    docs::read(found, section).ok_or_else(|| "No such section in this page.".to_owned())
}

pub(super) fn pages(app: &dyn DevMcpApp, application: &Application) -> Vec<DevPage> {
    app.pages(application.routes())
}

struct PageCall {
    route: String,
    user: String,
    actor: Value,
}

fn page_call(
    app: &dyn DevMcpApp,
    application: &Application,
    args: &Args,
) -> Result<PageCall, String> {
    let route = args.text("route", 1, 2048)?.ok_or("`route` is required.")?;
    let user = args.user()?.ok_or("`as` is required.")?;
    if !route_allowed(&route, &pages(app, application)) {
        return Err(
            "The route is not a page `list-pages` lists or a GET endpoint under /_xk/.".to_owned(),
        );
    }
    Ok(PageCall {
        route,
        user,
        actor: args.0.get("as").cloned().unwrap_or(Value::Null),
    })
}

pub(super) fn refusal(refused: Refused) -> String {
    match refused {
        Refused::UnknownUser => "No user has this key.".to_owned(),
        Refused::Stores => "The page tools need the default cache store `memory` or `discard` and the session \
             driver `memory` or `cookie`, so that a run keeps nothing (set CACHE_STORE and SESSION_DRIVER \
             for the server)."
            .to_owned(),
        Refused::Writable(name) => format!(
            "The page tools run only on read-only database connections, and connection `{}` accepts \
             writes; give the server a read-only DATABASE_URL (docs/guide/coding-agents.md).",
            truncate(&name, 100)
        ),
        Refused::TooLarge => "The page answered more than 1 MiB.".to_owned(),
        Refused::Failed => "The page could not run.".to_owned(),
    }
}

async fn describe(app: &dyn DevMcpApp, application: &Application, args: Args) -> Called {
    let call = page_call(app, application, &args)?;
    let ran = run::run(app, application, &call.route, &call.user)
        .await
        .map_err(refusal)?;
    let mut answer = json!({
        "route": call.route,
        "actor": call.actor,
        "status": ran.status,
        "elements": [],
    });
    if let Some(kind) = ran
        .schema
        .as_ref()
        .and_then(|schema| schema.get("kind"))
        .cloned()
    {
        answer["kind"] = kind;
    }
    if ran.schema.is_some() {
        let elements: Vec<Value> = ran
            .elements
            .unwrap_or_default()
            .iter()
            .take(5000)
            .filter_map(|element| serde_json::to_value(element).ok())
            .map(|mut element| {
                for field in ["path", "name"] {
                    if let Some(text) = element[field].as_str() {
                        element[field] =
                            json!(truncate(text, if field == "path" { 500 } else { 200 }));
                    }
                }
                element
            })
            .collect();
        answer["elements"] = json!(elements);
    }
    Ok(answer)
}

async fn page_schema(app: &dyn DevMcpApp, application: &Application, args: Args) -> Called {
    let call = page_call(app, application, &args)?;
    let ran = run::run(app, application, &call.route, &call.user)
        .await
        .map_err(refusal)?;
    let mut answer = json!({ "route": call.route, "actor": call.actor, "status": ran.status });
    if let Some(schema) = &ran.schema {
        answer["schema"] = redact::schema(schema);
        if let Some(component) = ran.component {
            answer["component"] = json!(component);
        }
        if let Some(shared) = &ran.shared {
            answer["shared"] = redact::schema(shared);
        }
    }
    Ok(answer)
}

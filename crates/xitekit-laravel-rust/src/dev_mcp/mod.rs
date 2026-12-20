//! The development MCP server for coding agents (D248, feature `dev-mcp`): the console command
//! `xitekit:mcp` serves `search-docs`, `read-doc`, `list-pages`, `describe-page`, `page-schema`
//! and `doctor` over stdio.
//!
//! It answers only while both locks are open, read when the command starts and on every call:
//! the process environment has `XITEKIT_DEV_MCP=true` (the agent's MCP server entry sets it; a
//! `.env` file does not), and the application's environment is `local` or `testing`. It adds no
//! route and shares nothing with the production MCP server (`mcp`). The page tools run the real
//! GET handler as a user of the application, in-process, inside database transactions that roll
//! back, with mail, queue, notifications, broadcasts, processes and the HTTP client faked; their
//! answers keep only the structure the spec's allowlist names. `docs/guide/coding-agents.md`
//! shows the setup.
//!
//! ```ignore
//! // An application implements DevMcpApp and registers it with its commands:
//! app.with_services(|services| { services.instance_as::<dyn DevMcpApp>(Arc::new(MyPages)); })
//!     .with_commands(|commands, _| xitekit_laravel_rust::dev_mcp::register(commands));
//! ```

mod docs;
mod doctor;
mod redact;
mod run;
mod server;

use std::future::Future;
use std::pin::Pin;

use laravel::config::app::Environment;
use laravel::routing::{RouteHandler, RouteInfo, RouteTable};
use laravel::testing::TestRequest;
use serde_json::{Value, json};

pub use docs::{
    DocsIndex, DocsPage, READ_LIMIT, Section, build as build_docs, page as docs_page,
    read as read_doc, search as search_docs,
};
pub use redact::schema as redact_payload;
#[cfg(feature = "testing")]
pub(crate) use server::call_unlocked;
pub use server::{DevServer, listed_tools, register};

pub(crate) use run::capture;

/// The variable of the run-time lock (D248 item 1).
pub const ENABLE_VARIABLE: &str = "XITEKIT_DEV_MCP";

/// The tool list of the spec (`fixtures/dev-mcp/valid/xitekit.json`), each tool with its
/// resolved `outputSchema`.
pub(crate) const TOOLS_JSON: &str = include_str!("data/tools.json");

/// The boxed future [`DevMcpApp::act_as`] returns.
pub type ActAs<'a> =
    Pin<Box<dyn Future<Output = laravel::Result<Option<TestRequest>>> + Send + 'a>>;

/// What an application tells the development server. Register it with
/// `services.instance_as::<dyn DevMcpApp>(..)`.
pub trait DevMcpApp: Send + Sync + 'static {
    /// The pages `list-pages` lists, usually [`DevPage::of`] per page handler.
    fn pages(&self, routes: &RouteTable) -> Vec<DevPage>;

    /// `request` sent as the user `key` (`request.acting_as(&user)`), or `None` when no user has
    /// that key. Look the key up exactly as the application's user store does.
    fn act_as<'a>(&'a self, key: &'a str, request: TestRequest) -> ActAs<'a>;
}

/// The kind of a listed page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PageKind {
    /// A table page.
    Table,
    /// A form page.
    Form,
    /// A detail page.
    Detail,
    /// A dashboard.
    Dashboard,
    /// An auth or profile page.
    Auth,
    /// Any other page.
    Custom,
}

impl PageKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Table => "table",
            Self::Form => "form",
            Self::Detail => "detail",
            Self::Dashboard => "dashboard",
            Self::Auth => "auth",
            Self::Custom => "custom",
        }
    }
}

/// One page `list-pages` lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevPage {
    route: String,
    kind: PageKind,
    name: String,
    menu: Vec<String>,
    ability: Option<String>,
}

impl DevPage {
    /// A page at the route template `route`, named by its handler path.
    #[must_use]
    pub fn new(route: impl Into<String>, kind: PageKind) -> Self {
        let route = route.into();
        Self {
            name: route.clone(),
            route,
            kind,
            menu: Vec::new(),
            ability: None,
        }
    }

    /// One page per `GET` route of `handler`.
    pub fn of<H, T>(routes: &RouteTable, handler: H, kind: PageKind) -> Vec<Self>
    where
        H: RouteHandler<T>,
    {
        routes
            .handled_by(handler)
            .filter(|route| is_get(route))
            .map(|route| Self::new(route.uri.clone(), kind).named(route.handler.clone()))
            .collect()
    }

    /// The name `list-pages` shows (the handler path by default).
    #[must_use]
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// The menu entry that opens the page: its groups outermost first, then its title.
    #[must_use]
    pub fn menu<I: IntoIterator<Item = S>, S: Into<String>>(mut self, path: I) -> Self {
        self.menu = path.into_iter().map(Into::into).collect();
        self
    }

    /// The ability the page checks before it opens.
    #[must_use]
    pub fn ability(mut self, ability: impl Into<String>) -> Self {
        self.ability = Some(ability.into());
        self
    }

    fn to_json(&self) -> Value {
        let mut page = json!({
            "route": self.route,
            "kind": self.kind.as_str(),
            "name": cut(&self.name, 200),
        });
        if !self.menu.is_empty() {
            page["menu"] = json!(
                self.menu
                    .iter()
                    .take(10)
                    .map(|title| cut(title, 200))
                    .collect::<Vec<_>>()
            );
        }
        if let Some(ability) = &self.ability {
            page["ability"] = json!(cut(ability, 200));
        }
        page
    }
}

fn is_get(route: &RouteInfo) -> bool {
    route
        .methods
        .iter()
        .any(|method| method == "GET" || method == "ANY")
}

fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// Whether both locks are open now.
#[must_use]
pub fn is_open() -> bool {
    enabled(std::env::var(ENABLE_VARIABLE).ok().as_deref()) && environment_open()
}

/// Lock (a): exactly `true`.
fn enabled(value: Option<&str>) -> bool {
    value == Some("true")
}

/// Lock (b): the application's environment is exactly `local` or `testing`.
pub(crate) fn environment_open() -> bool {
    matches!(
        laravel::config().app.env,
        Environment::Local | Environment::Testing
    )
}

/// Whether `path` (without query or fragment) is a concrete path of one of `templates`.
fn matches_template(path: &str, template: &str) -> bool {
    let wanted: Vec<&str> = template.trim_end_matches('/').split('/').collect();
    let given: Vec<&str> = path.trim_end_matches('/').split('/').collect();
    wanted.len() == given.len()
        && wanted.iter().zip(&given).all(|(want, got)| {
            if want.starts_with('{') && want.ends_with('}') {
                !got.is_empty()
            } else {
                want == got
            }
        })
}

/// The protocol prefix of the adapter's GET endpoints.
const PROTOCOL_PREFIX: &str = "/_xk/";

/// Whether `route` may run: a local href that is a concrete path of a listed page, or under the
/// protocol prefix (D248 item 2).
fn route_allowed(route: &str, pages: &[DevPage]) -> bool {
    if xitekit_core::LocalHref::parse(route).is_err() {
        return false;
    }
    let path = route.split(['?', '#']).next().unwrap_or_default();
    if path.contains("/../") || path.ends_with("/..") || path.contains("/./") {
        return false;
    }
    path.starts_with(PROTOCOL_PREFIX)
        || pages.iter().any(|page| matches_template(path, &page.route))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_run_time_lock_opens_on_true_only() {
        assert!(enabled(Some("true")));
        for closed in [
            None,
            Some(""),
            Some("1"),
            Some("TRUE"),
            Some("yes"),
            Some("true "),
        ] {
            assert!(!enabled(closed), "{closed:?}");
        }
    }

    #[test]
    fn templates_match_concrete_paths_only() {
        assert!(matches_template("/items/12", "/items/{item}"));
        assert!(matches_template("/items", "/items"));
        assert!(!matches_template("/items/12/edit", "/items/{item}"));
        assert!(!matches_template("/items/", "/items/{item}"));
        assert!(!matches_template("/other/12", "/items/{item}"));
    }

    #[test]
    fn only_listed_routes_and_protocol_endpoints_run() {
        let pages = vec![DevPage::new("/items/{item}", PageKind::Detail)];
        assert!(route_allowed("/items/3", &pages));
        assert!(route_allowed("/items/3?tab=a", &pages));
        assert!(route_allowed("/_xk/table/items?page=2", &pages));
        assert!(!route_allowed("/admin", &pages));
        assert!(!route_allowed("https://example.test/items/3", &pages));
        assert!(!route_allowed("//example.test/items/3", &pages));
        assert!(!route_allowed("/_xk/../logout", &pages));
        assert!(!route_allowed("items/3", &pages));
        for tricked in [
            "/_xk/%2e%2e/logout",
            "/_xk/%2E%2E/logout",
            "/_xk/a%2fb",
            "/_xk\\..\\logout",
            "/_xk//x",
            "/items/3/../../logout",
            "/items/%2e%2e",
            "/\\example.test/items/3",
        ] {
            assert!(!route_allowed(tricked, &pages), "{tricked}");
        }
    }
}

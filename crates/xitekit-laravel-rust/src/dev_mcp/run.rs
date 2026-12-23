//! One page run as a user (D248 item 4): a GET in-process on read-only database connections,
//! with the outbound subsystems faked, and the page the handler rendered.
//!
//! laravel-rust 0.5 starts every request in a context of its own, outside any transaction of
//! the caller (`Context::new` in its kernel), so a transaction the server opens cannot hold the
//! handler's writes. The server therefore runs pages only while every connection the
//! application uses is read-only for its process (a probe per call), and only with cache and
//! session stores that keep nothing outside the process; any other call is refused.

use std::cell::RefCell;

use laravel::Application;
use laravel::config::cache::StoreConfig;
use laravel::config::database::ConnectionConfig;
use laravel::config::session::Driver;
use laravel::db::Connection;
use laravel::testing::{MakesHttpRequests, TestResponse};
use serde_json::Value;
use xitekit_core::{Element, PageSchema};

use super::DevMcpApp;

tokio::task_local! {
    static CAPTURED: RefCell<Option<Vec<Element>>>;
}

/// Called by `render`: the elements of the page a development run renders. Outside a run it
/// does nothing.
pub(crate) fn capture(schema: &PageSchema) {
    let _ = CAPTURED.try_with(|slot| {
        *slot.borrow_mut() = Some(xitekit_core::describe(schema));
    });
}

/// The largest answer a page tool reads.
pub(crate) const MAX_ANSWER: usize = 1024 * 1024;

/// Why a run did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refused {
    /// No user has the key.
    UnknownUser,
    /// The cache or session store keeps state outside the process.
    Stores,
    /// A database connection accepts writes.
    Writable(String),
    /// The answer is larger than [`MAX_ANSWER`].
    TooLarge,
    /// The run failed before an answer.
    Failed,
}

/// What the user's request answered.
#[derive(Debug, Default)]
pub(crate) struct Ran {
    pub status: u16,
    pub component: Option<String>,
    /// The Xitekit payload, only when it reads as one.
    pub schema: Option<Value>,
    /// An Inertia page's `props.xk`.
    pub shared: Option<Value>,
    /// The elements of the rendered page; for a JSON payload, its received elements.
    pub elements: Option<Vec<Element>>,
    /// A `Content-Security-Policy` whose scripts are neither inline nor `eval` nor any origin.
    pub csp_strict: bool,
}

fn strict_csp(policy: Option<&str>) -> bool {
    let Some(policy) = policy else {
        return false;
    };
    let directive = |name: &str| {
        policy
            .split(';')
            .map(str::trim)
            .find(|directive| directive.split_whitespace().next() == Some(name))
            .map(str::to_owned)
    };
    let Some(scripts) = directive("script-src").or_else(|| directive("default-src")) else {
        return false;
    };
    !scripts.split_whitespace().skip(1).any(|source| {
        matches!(
            source,
            "'unsafe-inline'" | "'unsafe-eval'" | "*" | "http:" | "https:" | "data:"
        )
    })
}

/// Stores whose writes stay in this process.
fn stores_contained(application: &Application) -> bool {
    let config = application.config();
    let cache = config.cache.stores.get(&config.cache.default);
    let cache_ok = matches!(cache, Some(StoreConfig::Memory | StoreConfig::Discard));
    let session_ok = matches!(config.session.driver, Driver::Memory | Driver::Cookie);
    cache_ok && session_ok
}

/// Whether the connection refuses writes from this process.
async fn read_only(connection: &Connection) -> bool {
    match connection.driver_name() {
        "PostgreSQL" => connection
            .query("SELECT current_setting('transaction_read_only')")
            .scalar::<String>()
            .await
            .is_ok_and(|value| value.as_deref() == Some("on")),
        "MySQL" => connection
            .query("SELECT @@session.transaction_read_only")
            .scalar::<i64>()
            .await
            .is_ok_and(|value| value == Some(1)),
        "MariaDB" => connection
            .query("SELECT @@session.tx_read_only")
            .scalar::<i64>()
            .await
            .is_ok_and(|value| value == Some(1)),
        // Setting `user_version` to its own value is a write; in a transaction that rolls back it
        // changes nothing on a writable database and fails on a read-only one.
        "SQLite" => {
            let refused = connection
                .transaction(async |tx| -> laravel::Result<bool> {
                    let version = tx
                        .query("PRAGMA user_version")
                        .scalar::<i64>()
                        .await?
                        .unwrap_or(0);
                    let wrote = tx
                        .query(laravel::db::AssertSqlSafe(format!(
                            "PRAGMA user_version = {version}"
                        )))
                        .statement()
                        .await;
                    match wrote {
                        Err(_) => Ok(true),
                        Ok(_) => Err(laravel::Error::msg(PROBE_ROLLBACK)),
                    }
                })
                .await;
            matches!(refused, Ok(true))
        }
        _ => false,
    }
}

const PROBE_ROLLBACK: &str = "xitekit dev MCP: writable probe rolled back";

/// Whether every physical connection of `config`'s pool starts read-only for MySQL or MariaDB:
/// their read-only setting belongs to one session, so the probe of one pooled session proves
/// nothing for the others unless each starts read-only or the pool holds one session.
fn every_session_read_only(config: &ConnectionConfig) -> bool {
    config.max_connections == 1
        || config.init_sql.iter().any(|sql| {
            let words: Vec<String> = sql
                .as_str()
                .split_whitespace()
                .map(str::to_ascii_lowercase)
                .collect();
            words.join(" ").contains("transaction read only")
        })
}

/// The first configured connection, by name, that may accept writes; `None` when all are
/// read-only. Every connection the application configures is checked, not only the ones its
/// pages are known to use.
async fn writable(application: &Application) -> Option<String> {
    let database = &application.config().database;
    for (name, config) in &database.connections {
        // A split connection writes to an endpoint the probe's read never reaches.
        if config.write.is_some() || config.read.is_some() {
            return Some(name.clone());
        }
        let Ok(connection) = laravel::db::connection(name) else {
            return Some(name.clone());
        };
        let per_session = matches!(connection.driver_name(), "MySQL" | "MariaDB");
        if per_session && !every_session_read_only(config) {
            return Some(name.clone());
        }
        if !read_only(&connection).await {
            return Some(name.clone());
        }
    }
    None
}

pub(crate) async fn run(
    app: &dyn DevMcpApp,
    application: &Application,
    route: &str,
    key: &str,
) -> Result<Ran, Refused> {
    if !stores_contained(application) {
        return Err(Refused::Stores);
    }
    let _mail = laravel::mail::fake();
    let _queue = laravel::queue::fake();
    let _notifications = laravel::notification::fake();
    let _broadcasts = laravel::broadcast::fake();
    let _processes = laravel::process::fake();
    let _http = laravel::http::client::fake().prevent_stray_requests();

    if let Some(name) = writable(application).await {
        return Err(Refused::Writable(name));
    }
    let mut request = application.get(route);
    if route.starts_with(super::PROTOCOL_PREFIX) {
        // As the renderer sends its plain-JSON calls (D24).
        request = request
            .header("x-xitekit", "1")
            .header("accept", "application/json");
    }
    let Some(request) = app
        .act_as(key, request)
        .await
        .map_err(|_| Refused::Failed)?
    else {
        return Err(Refused::UnknownUser);
    };
    let (response, captured) = CAPTURED
        .scope(RefCell::new(None), async {
            let response = request.await;
            let captured = CAPTURED.with(|slot| slot.borrow_mut().take());
            (response, captured)
        })
        .await;
    read(&response, captured)
}

/// The page or payload the answer holds, when it reads as a Xitekit one.
fn read(response: &TestResponse, captured: Option<Vec<Element>>) -> Result<Ran, Refused> {
    let status = response.status().as_u16();
    let mut ran = Ran {
        status,
        csp_strict: strict_csp(response.header("content-security-policy")),
        ..Ran::default()
    };
    if response.bytes().len() > MAX_ANSWER {
        return Err(Refused::TooLarge);
    }
    if status != 200 {
        return Ok(ran);
    }
    let text = response.text();
    let json = response
        .header("content-type")
        .is_some_and(|kind| kind.starts_with("application/json"));
    if json {
        let Ok(body) = serde_json::from_str::<Value>(&text) else {
            return Ok(ran);
        };
        let kind = body.get("kind").and_then(Value::as_str);
        if matches!(kind, Some("table" | "form" | "dashboard" | "detail"))
            && let Ok(schema) = serde_json::from_value::<PageSchema>(body.clone())
        {
            ran.elements = Some(captured.unwrap_or_else(|| xitekit_core::describe(&schema)));
            ran.schema = Some(body);
        }
        return Ok(ran);
    }
    let Some(page) = inertia_page(&text) else {
        return Ok(ran);
    };
    if page.get("component").and_then(Value::as_str) != Some(xitekit_core::XITEKIT_COMPONENT) {
        return Ok(ran);
    }
    let Some(schema) = page.pointer("/props/schema") else {
        return Ok(ran);
    };
    if serde_json::from_value::<PageSchema>(schema.clone()).is_err() {
        return Ok(ran);
    }
    ran.component = Some(xitekit_core::XITEKIT_COMPONENT.to_owned());
    ran.schema = Some(schema.clone());
    ran.shared = page
        .pointer("/props/xk")
        .filter(|xk| xk.is_object())
        .cloned();
    ran.elements = captured;
    Ok(ran)
}

/// The page of an Inertia root document: the JSON of `<script data-page=.. type="application/json">`.
fn inertia_page(html: &str) -> Option<Value> {
    let start = html.rfind("<script data-page=\"app\"")?;
    let rest = &html[start..];
    let open = rest.find('>')?;
    let rest = &rest[open + 1..];
    let end = rest.find("</script>")?;
    serde_json::from_str(&rest[..end]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_page_of_a_root_document() {
        let html = r#"<html><body><script data-page="app" type="application/json">{"component":"Xitekit","props":{}}</script><div id="app"></div></body></html>"#;
        assert_eq!(inertia_page(html).unwrap()["component"], "Xitekit");
        assert!(inertia_page("<html></html>").is_none());
    }

    #[test]
    fn a_strict_policy_runs_no_inline_script() {
        assert!(strict_csp(Some(
            "default-src 'self'; script-src 'self' 'nonce-a'"
        )));
        assert!(strict_csp(Some("default-src 'self'")));
        assert!(!strict_csp(Some(
            "default-src 'self'; script-src 'self' 'unsafe-inline'"
        )));
        assert!(!strict_csp(Some("img-src *")));
        assert!(!strict_csp(None));
    }
}

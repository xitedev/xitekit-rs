//! The development MCP server (D248) on the demo: the locks, the tools as each user, a GET
//! that writes on the read-only connection the server needs, and the marker test of item 6 (b): a value written into every text
//! column of the demo data never appears in any answer.

use laravel::Application;
use laravel::http::Json;
use laravel::testing::{MakesConsoleRequests, MakesHttpRequests};
use serde_json::{Value, json};
use xitekit_laravel_rust::testing::dev_mcp_call;

const ADMIN: i64 = 1;
const VIEWER: i64 = 2;
const MARKER: &str = "zq7Marker4Kx";

/// The demo migrated on a writable connection, and the same database for the development
/// server: read-only, cookie sessions and a memory cache, in `env`.
struct Demo {
    writable: Application,
    dev: Application,
    url: String,
    read_only_url: String,
}

fn read_only_url(url: &str) -> Option<String> {
    if url.starts_with("sqlite:") {
        return Some(url.replace("mode=rwc", "mode=ro"));
    }
    if url.starts_with("postgres") {
        let joiner = if url.contains('?') { '&' } else { '?' };
        return Some(format!(
            "{url}{joiner}options=-c%20default_transaction_read_only%3Don"
        ));
    }
    None
}

fn configured(url: &str, env: &str) -> Application {
    configured_with(url, env, &[])
}

/// As [`configured`], with `extra` environment set last.
fn configured_with(url: &str, env: &str, extra: &[(&str, &str)]) -> Application {
    let options = crate::DemoOptions {
        mcp: true,
        ..crate::DemoOptions::default()
    };
    let builder = crate::app_with(Some(options))
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env(
            "DB_CONNECTION",
            if url.starts_with("sqlite:") {
                "sqlite"
            } else if url.starts_with("postgres") {
                "postgres"
            } else {
                "mysql"
            },
        )
        .with_env("DATABASE_URL", url)
        .with_env("APP_ENV", env)
        .with_env("CACHE_STORE", "memory")
        .with_env("SESSION_DRIVER", "cookie");
    extra
        .iter()
        .fold(builder, |builder, (name, value)| {
            builder.with_env(*name, *value)
        })
        .create()
}

/// `None` on an engine whose URL cannot make a connection read-only (MySQL).
async fn demo(directory: &std::path::Path, env: &str) -> Option<Demo> {
    let database = xitekit_laravel_rust::testing::TestDatabase::create(directory).await;
    let read_only = read_only_url(database.url())?;
    let writable = configured(database.url(), "testing");
    writable
        .command("migrate --no-interaction --force")
        .await
        .assert_successful();
    Some(Demo {
        writable,
        dev: configured(&read_only, env),
        url: database.url().to_owned(),
        read_only_url: read_only,
    })
}

async fn call(app: &Application, tool: &str, arguments: Value) -> Result<Value, String> {
    let application = app.clone();
    let tool = tool.to_owned();
    app.scope(async move || dev_mcp_call(&application, &tool, arguments).await)
        .await
}

/// Each answer follows the tool's `outputSchema` (the spec's `dev-mcp.schema.json` def).
fn assert_output(tool: &str, answer: &Value) {
    let list: Value = serde_json::from_str(include_str!(
        "../../../crates/xitekit-laravel-rust/src/dev_mcp/data/tools.json"
    ))
    .unwrap();
    let schema = list["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == tool)
        .unwrap()["outputSchema"]
        .clone();
    let validator = jsonschema::validator_for(&schema).unwrap();
    let errors: Vec<String> = validator
        .iter_errors(answer)
        .map(|error| error.to_string())
        .collect();
    assert!(errors.is_empty(), "{tool}: {errors:?}\n{answer}");
}

async fn ok(app: &Application, tool: &str, arguments: Value) -> Value {
    let answer = call(app, tool, arguments)
        .await
        .unwrap_or_else(|error| panic!("{tool}: {error}"));
    assert_output(tool, &answer);
    answer
}

/// A GET that writes a row; the development server's run rolls it back.
pub async fn probe() -> laravel::Result<Json<Value>> {
    laravel::db::default_connection()?
        .query("INSERT INTO brands (name, country) VALUES ('Probe', 'Nowhere')")
        .statement()
        .await?;
    Ok(Json(json!({ "written": true })))
}

async fn count(app: &Application, table: &str) -> i64 {
    let sql = format!("SELECT COUNT(*) AS n FROM {table}");
    app.scope(async move || {
        laravel::db::default_connection()
            .unwrap()
            .query(laravel::db::AssertSqlSafe(sql))
            .scalar::<i64>()
            .await
            .unwrap()
            .unwrap()
    })
    .await
}

#[laravel::test]
async fn the_locks_close_the_server() {
    let directory = tempfile::TempDir::new().unwrap();
    let Some(demo) = demo(directory.path(), "testing").await else {
        return;
    };
    let app = demo.dev.clone();
    // Lock (a) is the process environment, which tests leave unset: no tool is listed and the
    // command refuses to serve.
    assert!(
        std::env::var("XITEKIT_DEV_MCP").is_err(),
        "run the tests without XITEKIT_DEV_MCP"
    );
    assert!(
        app.scope(async || xitekit_laravel_rust::dev_mcp::listed_tools())
            .await
            .is_empty()
    );
    app.command("xitekit:mcp").await.assert_exit_code(1);
    // No route of the application serves it.
    assert!(
        app.routes()
            .iter()
            .all(
                |route| !route.handler.contains("dev_mcp") && !route.uri.contains("dev-mcp")
                    || route.uri == "/_xk/dev-mcp-probe"
            )
    );

    // Lock (b): with the run-time lock taken as open, any environment but local and testing
    // still answers the closed text and runs nothing.
    for env in ["production", "staging", "preview"] {
        let directory = tempfile::TempDir::new().unwrap();
        let Some(closed) = self::demo(directory.path(), env).await else {
            return;
        };
        let closed = closed.dev;
        let error = call(&closed, "list-pages", json!({})).await.unwrap_err();
        assert!(error.contains("`local` or `testing`"), "{env}: {error}");
        let before = count(&closed, "brands").await;
        let error = call(
            &closed,
            "page-schema",
            json!({"route": "/_xk/dev-mcp-probe", "as": ADMIN}),
        )
        .await
        .unwrap_err();
        assert!(error.contains("`local` or `testing`"), "{env}: {error}");
        assert_eq!(count(&closed, "brands").await, before);
    }
}

#[laravel::test]
async fn pages_are_listed_and_described_per_user() {
    let directory = tempfile::TempDir::new().unwrap();
    let Some(demo) = demo(directory.path(), "testing").await else {
        return;
    };
    let app = demo.dev.clone();
    let listed = ok(&app, "list-pages", json!({})).await;
    let routes: Vec<&str> = listed["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|page| page["route"].as_str().unwrap())
        .collect();
    assert!(
        routes.contains(&"/dashboard") && routes.contains(&"/admin/items/{id}"),
        "{routes:?}"
    );

    // The price trend widget is gated: the admin receives it, the viewer only learns its
    // path, name and ability.
    let widget = |answer: &Value| {
        answer["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|element| {
                element["kind"] == "widget" && element["ability"] == crate::pages::MANAGE_ITEMS
            })
            .cloned()
            .unwrap()
    };
    let admin = ok(
        &app,
        "describe-page",
        json!({"route": "/dashboard", "as": ADMIN}),
    )
    .await;
    assert_eq!(admin["status"], 200);
    assert_eq!(admin["kind"], "dashboard");
    assert_eq!(widget(&admin)["seen"], true);
    let viewer = ok(
        &app,
        "describe-page",
        json!({"route": "/dashboard", "as": VIEWER.to_string()}),
    )
    .await;
    let hidden = widget(&viewer);
    assert_eq!(hidden["seen"], false);
    assert!(hidden.get("flags").is_none(), "{hidden}");

    // The policy decides: the viewer's items page is a 403 with no elements.
    let refused = ok(
        &app,
        "describe-page",
        json!({"route": "/admin/items", "as": VIEWER}),
    )
    .await;
    assert_eq!(refused["status"], 403);
    assert_eq!(refused["elements"], json!([]));
    let refused = ok(
        &app,
        "page-schema",
        json!({"route": "/admin/items", "as": VIEWER}),
    )
    .await;
    assert_eq!(refused["status"], 403);
    assert!(refused.get("schema").is_none());
}

#[laravel::test]
async fn page_schema_is_the_redacted_payload() {
    let directory = tempfile::TempDir::new().unwrap();
    let Some(demo) = demo(directory.path(), "testing").await else {
        return;
    };
    let app = demo.dev.clone();
    let answer = ok(
        &app,
        "page-schema",
        json!({"route": "/admin/categories/3/edit", "as": ADMIN}),
    )
    .await;
    assert_eq!(answer["status"], 200);
    assert_eq!(answer["component"], "Xitekit");

    // The same request as a browser visit: page-schema is devSchema of its `props.schema`.
    let user = app
        .scope(async || {
            use laravel::auth::UserProvider;
            crate::users::DemoUsers::default()
                .find(&ADMIN)
                .await
                .unwrap()
                .unwrap()
        })
        .await;
    let response = app.get("/admin/categories/3/edit").acting_as(&user).await;
    let text = response.text();
    let start =
        text.find("type=\"application/json\">").unwrap() + "type=\"application/json\">".len();
    let end = start + text[start..].find("</script>").unwrap();
    let page: Value = serde_json::from_str(&text[start..end]).unwrap();
    assert_eq!(
        answer["schema"],
        xitekit_laravel_rust::dev_mcp::redact_payload(&page["props"]["schema"])
    );
    assert_eq!(
        answer["shared"],
        xitekit_laravel_rust::dev_mcp::redact_payload(&page["props"]["xk"])
    );
    let sent = answer.to_string();
    assert!(!sent.contains("Sedans"), "{sent}");
    assert!(!sent.contains("admin@example.test"), "{sent}");
}

#[laravel::test]
async fn a_run_writes_nothing_and_refuses_what_it_may_not_run() {
    let directory = tempfile::TempDir::new().unwrap();
    let Some(demo) = demo(directory.path(), "testing").await else {
        return;
    };
    let app = demo.dev.clone();
    let before = count(&app, "brands").await;
    // The handler's write fails on the read-only connection: a 500 and nothing written.
    let answer = ok(
        &app,
        "page-schema",
        json!({"route": "/_xk/dev-mcp-probe", "as": ADMIN}),
    )
    .await;
    assert_eq!(answer["status"], 500);
    assert!(answer.get("schema").is_none(), "{answer}");
    assert_eq!(count(&app, "brands").await, before);

    // On a connection that accepts writes, the page tools run nothing.
    let error = call(
        &demo.writable,
        "page-schema",
        json!({"route": "/_xk/dev-mcp-probe", "as": ADMIN}),
    )
    .await
    .unwrap_err();
    assert!(error.contains("read-only"), "{error}");
    assert_eq!(count(&app, "brands").await, before);

    for (arguments, expected) in [
        (
            json!({"route": "/admin/items", "as": 999}),
            "No user has this key.",
        ),
        (
            json!({"route": "/login-anything", "as": ADMIN}),
            "not a page",
        ),
        (
            json!({"route": "https://example.test/dashboard", "as": ADMIN}),
            "not a page",
        ),
        (
            json!({"route": "//example.test/dashboard", "as": ADMIN}),
            "not a page",
        ),
        (json!({"route": "/dashboard"}), "`as` is required"),
        (
            json!({"route": "/dashboard", "as": ADMIN, "method": "POST"}),
            "Unknown argument",
        ),
    ] {
        let error = call(&app, "page-schema", arguments.clone())
            .await
            .unwrap_err();
        assert!(error.contains(expected), "{arguments}: {error}");
    }
    assert_eq!(count(&app, "brands").await, before);
}

/// The runs refuse what could keep or write anything: a store outside the process, a split
/// connection whose writer the probe never reaches, and doctor says so instead of a clean report.
#[laravel::test]
async fn runs_refuse_stores_and_connections_they_cannot_contain() {
    let directory = tempfile::TempDir::new().unwrap();
    let Some(demo) = demo(directory.path(), "testing").await else {
        return;
    };
    let before = count(&demo.dev, "brands").await;
    let page = json!({"route": "/_xk/dev-mcp-probe", "as": ADMIN});
    for extra in [
        [("SESSION_DRIVER", "file")],
        [("CACHE_STORE", "database")],
        [("DB_WRITE_URL", demo.url.as_str())],
        [("DB_READ_HOSTS", demo.read_only_url.as_str())],
    ] {
        let app = configured_with(&demo.read_only_url, "testing", &extra);
        let expected = if extra[0].0.starts_with("DB_") {
            "read-only"
        } else {
            "cache store"
        };
        for tool in ["describe-page", "page-schema"] {
            let error = call(&app, tool, page.clone()).await.unwrap_err();
            assert!(error.contains(expected), "{extra:?} {tool}: {error}");
        }
        let error = call(&app, "doctor", json!({"as": ADMIN}))
            .await
            .unwrap_err();
        assert!(error.contains(expected), "{extra:?} doctor: {error}");
    }
    let error = call(&demo.dev, "doctor", json!({"route": "/nowhere"}))
        .await
        .unwrap_err();
    assert!(error.contains("No listed page"), "{error}");
    assert_eq!(count(&demo.dev, "brands").await, before);
}

#[laravel::test]
async fn docs_are_searched_and_read() {
    let directory = tempfile::TempDir::new().unwrap();
    let Some(demo) = demo(directory.path(), "testing").await else {
        return;
    };
    let app = demo.dev.clone();
    let found = ok(&app, "search-docs", json!({"query": "export maxRows"})).await;
    let first = &found["matches"][0];
    assert!(
        first["page"].as_str().unwrap().starts_with("spec/")
            || first["page"].as_str().unwrap().starts_with("backend/")
    );
    let read = ok(
        &app,
        "read-doc",
        json!({"page": first["page"], "section": first["section"]}),
    )
    .await;
    assert!(read["markdown"].as_str().unwrap().starts_with('#'));
    let backend = ok(
        &app,
        "search-docs",
        json!({"query": "coding agents", "area": "backend"}),
    )
    .await;
    assert!(
        backend["matches"]
            .as_array()
            .unwrap()
            .iter()
            .all(|hit| hit["page"].as_str().unwrap().starts_with("backend/"))
    );
    let error = call(&app, "read-doc", json!({"page": "../../etc/passwd"}))
        .await
        .unwrap_err();
    assert!(error.contains("No such page"), "{error}");
}

#[laravel::test]
async fn doctor_reports_with_stable_codes() {
    let directory = tempfile::TempDir::new().unwrap();
    let Some(demo) = demo(directory.path(), "testing").await else {
        return;
    };
    let app = demo.dev.clone();
    let report = ok(&app, "doctor", json!({})).await;
    let codes: Vec<&str> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["code"].as_str().unwrap())
        .collect();
    assert!(
        codes.contains(&"renderer.missing") || codes.contains(&"spec.version-mismatch"),
        "{codes:?}"
    );
    let report = ok(&app, "doctor", json!({"as": ADMIN})).await;
    for finding in report["findings"].as_array().unwrap() {
        assert_eq!(finding["actor"], ADMIN);
        assert_ne!(finding["code"], "page.failed", "{finding}");
    }
}

/// D248 item 6 (b): a marker in every text column of the demo data never leaves.
#[laravel::test]
async fn no_answer_holds_a_record_value() {
    let directory = tempfile::TempDir::new().unwrap();
    let Some(demo) = demo(directory.path(), "testing").await else {
        return;
    };
    let app = demo.dev.clone();
    demo.writable
        .scope(async || {
            let connection = laravel::db::default_connection().unwrap();
            for sql in [
                format!(
                    "UPDATE brands SET name = name || '{MARKER}', country = country || '{MARKER}'"
                ),
                format!("UPDATE models SET name = name || '{MARKER}', code = code || '{MARKER}'"),
                format!("UPDATE categories SET name = name || '{MARKER}'"),
            ] {
                connection
                    .query(laravel::db::AssertSqlSafe(sql))
                    .statement()
                    .await
                    .unwrap();
            }
        })
        .await;
    let mut answers = Vec::new();
    answers.push(ok(&app, "list-pages", json!({})).await);
    answers.push(ok(&app, "search-docs", json!({"query": MARKER})).await);
    for user in [ADMIN, VIEWER] {
        for route in [
            "/dashboard",
            "/admin/items",
            "/admin/items/1",
            "/admin/items/new",
            "/admin/catalog",
            "/admin/categories/3/edit",
            "/profile",
            "/_xk/form/admin.category/3?key=3",
            "/_xk/form/admin.catalog/options/brand_id",
        ] {
            for tool in ["describe-page", "page-schema"] {
                if let Ok(answer) = call(&app, tool, json!({"route": route, "as": user})).await {
                    assert_output(tool, &answer);
                    answers.push(answer);
                }
            }
        }
        answers.push(ok(&app, "doctor", json!({"as": user})).await);
    }
    for answer in &answers {
        assert!(!answer.to_string().contains(MARKER), "{answer}");
    }
    let payloads = answers
        .iter()
        .filter(|answer| answer.get("schema").is_some())
        .count();
    assert!(
        payloads >= 6,
        "only {payloads} page-schema answers carried a payload"
    );
    // The marker is in the data the pages read, so the check means something.
    let user = app
        .scope(async || {
            use laravel::auth::UserProvider;
            crate::users::DemoUsers::default()
                .find(&ADMIN)
                .await
                .unwrap()
                .unwrap()
        })
        .await;
    let page = app.get("/admin/categories/3/edit").acting_as(&user).await;
    assert!(page.text().contains(MARKER));
}

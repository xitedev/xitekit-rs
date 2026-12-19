//! D245 and D246 denials the spec cases cannot pin (a case runs one tenant per actor and one
//! table): the table's own ability beside the export ability, a view bound to its tenant and to
//! its table, the selection read again at export time after an access change, and a hidden
//! column's key never reaching the view store. On the test database (SQLite, or
//! `XK_TEST_DATABASE_URL`).

use laravel::Application;
use laravel::db;
use laravel::http::{Request, Response, StatusCode};
use laravel::routing::{Params, Router};
use laravel::testing::{MakesConsoleRequests, MakesHttpRequests, TestResponse};
use serde_json::{Value, json};
use tempfile::TempDir;
use xitekit_core::{
    Cell, Column, ExportFormat, Filter, Key, Row, SelectedRows, SelectionRequest, Table, TableData,
    TableExport, TableViews,
};
use xitekit_laravel_rust::testing::TestDatabase;
use xitekit_laravel_rust::views::{DbViews, ViewOwner, views_answer};

laravel::db::migrations!(fn migrations = "tests/views_migrations");

/// id, team, name, internal code.
const ROWS: &[(i64, i64, &str, &str)] = &[
    (1, 10, "Alpha Widget", "AC-001"),
    (2, 10, "Beta Gadget", "AC-002"),
    (3, 20, "Gamma Tool", "AC-003"),
];

/// The caller as the test headers name it: abilities, team (the row scope) and tenant.
struct Caller {
    user: String,
    tenant: String,
    team: i64,
    abilities: Vec<String>,
}

impl Caller {
    fn of(request: &Request) -> Self {
        Self {
            user: request.header("X-Test-User").unwrap_or("1").to_owned(),
            tenant: request.header("X-Test-Tenant").unwrap_or("a").to_owned(),
            team: request
                .header("X-Test-Team")
                .and_then(|team| team.parse().ok())
                .unwrap_or(10),
            abilities: request
                .header("X-Test-Abilities")
                .unwrap_or_default()
                .split(',')
                .filter(|ability| !ability.is_empty())
                .map(str::to_owned)
                .collect(),
        }
    }

    fn can(&self, ability: &str) -> bool {
        self.abilities.iter().any(|held| held == ability)
    }

    fn owner(&self) -> ViewOwner {
        ViewOwner::new("user", &self.user).tenant(&self.tenant)
    }
}

/// A table with views (`items` and `orders` alike), a hidden column and its filter, and an
/// export behind `items.export`, authorized for `caller`.
fn table(id: &str, caller: &Caller) -> Table {
    Table::new(id)
        .endpoint(format!("/_xk/table/{id}"))
        .column(Column::text("name").title("Name").filterable())
        .column(
            Column::text("internal_code")
                .title("Internal code")
                .filterable()
                .can("items.internal.view"),
        )
        .filter(Filter::text("name"))
        .filter(Filter::text("internal_code").can("items.internal.view"))
        .export(TableExport::new([ExportFormat::Csv]).can("items.export"))
        .views(TableViews::new().max(5))
        .selectable()
        .authorize(caller.abilities.as_slice())
}

fn selection() -> &'static std::sync::Mutex<SelectedRows> {
    static SELECTED: std::sync::OnceLock<std::sync::Mutex<SelectedRows>> =
        std::sync::OnceLock::new();
    SELECTED.get_or_init(Default::default)
}

async fn views(request: &mut Request, id: &str, view: Option<&str>) -> laravel::Result<Response> {
    let caller = Caller::of(request);
    if !["items", "orders"].contains(&id) {
        return Ok(xitekit_laravel_rust::bare_refusal(StatusCode::NOT_FOUND));
    }
    let table = table(id, &caller);
    views_answer(request, &table, &caller.owner(), &DbViews, view).await
}

fn routes(route: &mut Router) {
    route.get(
        "/_xk/table/{table}/views",
        async |Params(id): Params<String>, mut request: Request| {
            views(&mut request, &id, None).await
        },
    );
    route.post(
        "/_xk/table/{table}/views",
        async |Params(id): Params<String>, mut request: Request| {
            views(&mut request, &id, None).await
        },
    );
    for method in ["GET", "PUT", "DELETE"] {
        let handler = async |Params((id, view)): Params<(String, String)>, mut request: Request| {
            views(&mut request, &id, Some(&view)).await
        };
        match method {
            "GET" => route.get("/_xk/table/{table}/views/{view}", handler),
            "PUT" => route.put("/_xk/table/{table}/views/{view}", handler),
            _ => route.delete("/_xk/table/{table}/views/{view}", handler),
        };
    }
    route.post(
        "/_xk/table/items/select",
        async |request: Request| -> laravel::Result<StatusCode> {
            // The keys the test selected while the caller still reached them.
            let keys: Vec<Key> = request
                .header("X-Test-Select")
                .unwrap_or_default()
                .split(',')
                .filter_map(|key| key.parse::<i64>().ok())
                .map(Key::from)
                .collect();
            selection()
                .lock()
                .unwrap()
                .apply(&SelectionRequest::Add(keys));
            Ok(StatusCode::NO_CONTENT)
        },
    );
    route.get(
        "/_xk/table/items/export",
        async |request: Request| -> laravel::Result<Response> {
            let caller = Caller::of(&request);
            // The table's own ability comes first: the export ability never implies it.
            if !caller.can("items.view") {
                return Err(xitekit_laravel_rust::forbidden());
            }
            let table = table("items", &caller);
            let export =
                xitekit_laravel_rust::export_request(&request, &table, &caller.user).await?;
            let selected = selection().lock().unwrap().clone();
            // Every selected key is read again through the scope as it is now.
            let listed: Vec<_> = ROWS
                .iter()
                .filter(|row| row.1 == caller.team)
                .filter(|row| !export.selection || selected.is_selected(&Key::from(row.0)))
                .collect();
            export.check_count(&table, listed.len() as u64)?;
            let rows = listed
                .iter()
                .map(|row| {
                    Row::new(row.0)
                        .cell("name", Cell::new(row.2))
                        .cell("internal_code", Cell::new(row.3))
                })
                .collect();
            let mut file = export.file(&table)?;
            file.push(&TableData::new(
                rows,
                export.query.meta(listed.len() as u64),
            ))
            .map_err(|error| laravel::Error::new(500, error))?;
            Ok(export.answer(file))
        },
    );
}

struct Harness {
    app: Application,
    _directory: TempDir,
}

async fn harness() -> Harness {
    let directory = TempDir::new().unwrap();
    let app = TestDatabase::create(directory.path())
        .await
        .configure(
            Application::configure()
                .for_testing(directory.path())
                .with_routing(|routing, _| {
                    routing.api(routes);
                })
                .with_migrations(migrations()),
        )
        .create();
    app.command("migrate --no-interaction")
        .await
        .assert_successful();
    Harness {
        app,
        _directory: directory,
    }
}

impl Harness {
    async fn call(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> TestResponse {
        let url = format!("/api{url}");
        let mut request = match method {
            "POST" => self.app.post(&url),
            "PUT" => self.app.put(&url),
            "DELETE" => self.app.delete(&url),
            _ => self.app.get(&url),
        }
        .header("Accept", "application/json")
        .header("X-Xitekit", "1");
        for (name, value) in headers {
            request = request.header(name, *value);
        }
        match body {
            Some(body) => request.json(body).await,
            None => request.await,
        }
    }

    async fn save(&self, table: &str, headers: &[(&str, &str)], state: Value) -> TestResponse {
        self.call(
            "POST",
            &format!("/_xk/table/{table}/views"),
            headers,
            Some(json!({"name": "Mine", "state": state})),
        )
        .await
    }
}

const ALICE_A: &[(&str, &str)] = &[("X-Test-User", "1"), ("X-Test-Tenant", "a")];

#[laravel::test]
async fn a_view_is_bound_to_its_user_tenant_and_table() {
    let h = harness().await;
    let created = h
        .save("items", ALICE_A, json!([["filter[name]", "Alpha"]]))
        .await;
    created.assert_status(201);
    let id = created.json()["view"]["id"].as_str().unwrap().to_owned();
    let own = format!("/_xk/table/items/views/{id}");
    h.call("GET", &own, ALICE_A, None).await.assert_status(200);

    let other_tenant: &[(&str, &str)] = &[("X-Test-User", "1"), ("X-Test-Tenant", "b")];
    let colleague: &[(&str, &str)] = &[("X-Test-User", "2"), ("X-Test-Tenant", "a")];
    let other_table = format!("/_xk/table/orders/views/{id}");
    let unknown = "/_xk/table/items/views/0123456789abcdef0123456789abcdef";
    let refusals = [
        ("GET", own.as_str(), other_tenant),
        ("PUT", own.as_str(), other_tenant),
        ("DELETE", own.as_str(), other_tenant),
        ("GET", own.as_str(), colleague),
        ("PUT", own.as_str(), colleague),
        ("DELETE", own.as_str(), colleague),
        ("GET", other_table.as_str(), ALICE_A),
        ("PUT", other_table.as_str(), ALICE_A),
        ("DELETE", other_table.as_str(), ALICE_A),
        ("GET", unknown, ALICE_A),
    ];
    for (method, url, headers) in refusals {
        let body = (method == "PUT").then(|| json!({"name": "Taken over"}));
        let response = h.call(method, url, headers, body).await;
        response.assert_status(404);
        assert_eq!(response.text(), "", "{method} {url}: one bare 404");
        assert_eq!(response.header("cache-control"), Some("no-store"));
    }
    // Nothing of the view reached another tenant's or table's list, and it is unchanged.
    for (url, headers) in [
        ("/_xk/table/items/views", other_tenant),
        ("/_xk/table/items/views", colleague),
        ("/_xk/table/orders/views", ALICE_A),
    ] {
        let list = h.call("GET", url, headers, None).await;
        list.assert_status(200);
        assert_eq!(list.json(), json!({"items": []}), "{url}");
    }
    let still = h.call("GET", &own, ALICE_A, None).await;
    assert_eq!(still.json()["name"], "Mine");
    // The same name is free in another tenant and on another table.
    h.save("items", other_tenant, json!([]))
        .await
        .assert_status(201);
    h.save("orders", ALICE_A, json!([]))
        .await
        .assert_status(201);
    h.save("items", ALICE_A, json!([])).await.assert_status(422);
}

#[laravel::test]
async fn a_hidden_column_key_never_reaches_the_store() {
    let h = harness().await;
    let saved = h
        .save(
            "items",
            ALICE_A,
            json!([
                ["filter[internal_code]", "AC"],
                ["sort", "internal_code,name"],
                ["filter[name]", "Al"]
            ]),
        )
        .await;
    saved.assert_status(201);
    let body = saved.json();
    assert_eq!(body["view"]["state"], json!([["filter[name]", "Al"]]));
    // `meta.ignored` echoes what the client sent (Q13); the view itself holds none of it.
    assert!(!body["view"].to_string().contains("internal_code"));
    let stored: Vec<String> = h
        .app
        .scope(async || {
            db::query!("SELECT state FROM xitekit_table_views")
                .select()
                .await?
                .iter()
                .map(|row| row.try_get::<String>("state"))
                .collect::<laravel::Result<Vec<_>>>()
        })
        .await
        .unwrap();
    assert_eq!(stored, [r#"[["filter[name]","Al"]]"#]);
    // A holder of the ability keeps it, and loses it again from every answer once revoked.
    let holder: &[(&str, &str)] = &[
        ("X-Test-User", "3"),
        ("X-Test-Tenant", "a"),
        ("X-Test-Abilities", "items.internal.view"),
    ];
    let kept = h
        .save("items", holder, json!([["filter[internal_code]", "AC"]]))
        .await;
    kept.assert_status(201);
    let id = kept.json()["view"]["id"].as_str().unwrap().to_owned();
    let revoked: &[(&str, &str)] = &[("X-Test-User", "3"), ("X-Test-Tenant", "a")];
    let view = h
        .call(
            "GET",
            &format!("/_xk/table/items/views/{id}"),
            revoked,
            None,
        )
        .await;
    assert_eq!(view.json()["state"], json!([]));
    assert!(!view.text().contains("internal_code"));
}

#[laravel::test]
async fn views_refuse_without_the_header_and_on_a_table_without_views() {
    let h = harness().await;
    let response = h
        .app
        .get("/api/_xk/table/items/views")
        .header("Accept", "application/json")
        .await;
    response.assert_status(400);
    assert_eq!(response.header("cache-control"), Some("no-store"));
    h.call("GET", "/_xk/table/plain/views", ALICE_A, None)
        .await
        .assert_status(404);
}

const VIEWER: &str = "items.view";
const EXPORTER: &str = "items.view,items.export";

#[laravel::test]
async fn the_export_needs_both_the_table_and_the_export_ability() {
    let h = harness().await;
    for (abilities, status) in [
        ("items.export", 403),
        (VIEWER, 403),
        ("", 403),
        (EXPORTER, 200),
    ] {
        let response = h
            .call(
                "GET",
                "/_xk/table/items/export?format=csv",
                &[("X-Test-Abilities", abilities)],
                None,
            )
            .await;
        response.assert_status(status);
        if abilities.contains(VIEWER) {
            assert_eq!(
                response.header("cache-control"),
                Some("no-store"),
                "{abilities}"
            );
        }
        if status == 403 {
            assert!(!response.text().contains("Alpha"), "{abilities}");
        }
    }
}

#[laravel::test]
async fn the_selection_is_read_again_through_the_scope_at_export_time() {
    let h = harness().await;
    h.call(
        "POST",
        "/_xk/table/items/select",
        &[("X-Test-Select", "1,2")],
        None,
    )
    .await
    .assert_status(204);
    let before = csv(&h, "10", "items.view,items.export,items.internal.view").await;
    before.assert_status(200);
    assert_eq!(
        before.text(),
        "\u{feff}Name,Internal code\r\nAlpha Widget,AC-001\r\nBeta Gadget,AC-002\r\n"
    );
    // Moved to another team: the rows selected before are out of scope, so none is exported.
    let moved = csv(&h, "20", "items.view,items.export,items.internal.view").await;
    moved.assert_status(200);
    assert_eq!(moved.text(), "\u{feff}Name,Internal code\r\n");
    // The hidden column is gone with the ability, from the header row and every cell.
    let narrowed = csv(&h, "10", EXPORTER).await;
    narrowed.assert_status(200);
    assert_eq!(
        narrowed.text(),
        "\u{feff}Name\r\nAlpha Widget\r\nBeta Gadget\r\n"
    );
    // And without the export ability the same selection is a 403, not a file.
    csv(&h, "10", VIEWER).await.assert_status(403);
}

async fn csv(h: &Harness, team: &str, abilities: &str) -> TestResponse {
    h.call(
        "GET",
        "/_xk/table/items/export?format=csv&selection=1",
        &[("X-Test-Team", team), ("X-Test-Abilities", abilities)],
        None,
    )
    .await
}

#[laravel::test]
async fn the_export_limit_is_per_actor_and_its_refusal_is_not_stored() {
    let h = harness().await;
    let headers = [("X-Test-User", "throttled"), ("X-Test-Abilities", EXPORTER)];
    for _ in 0..10 {
        h.call("GET", "/_xk/table/items/export?format=csv", &headers, None)
            .await
            .assert_status(200);
    }
    let refused = h
        .call("GET", "/_xk/table/items/export?format=csv", &headers, None)
        .await;
    refused.assert_status(429);
    assert_eq!(refused.header("cache-control"), Some("no-store"));
    assert!(refused.header("retry-after").is_some());
    assert!(!refused.text().contains("Alpha"));
}

#[laravel::test]
async fn a_selection_other_than_one_is_refused() {
    let h = harness().await;
    for query in ["selection=0", "selection=true", "selection=1&selection=1"] {
        h.call(
            "GET",
            &format!("/_xk/table/items/export?format=csv&{query}"),
            &[("X-Test-Abilities", EXPORTER)],
            None,
        )
        .await
        .assert_status(400);
    }
}

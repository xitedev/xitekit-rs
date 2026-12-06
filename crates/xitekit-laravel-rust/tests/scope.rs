//! XIT-158: two actors with disjoint data. For every helper that takes a key from the client,
//! actor A asks for B's record: the answer equals the answer for a key that does not exist,
//! byte for byte, and nothing of B's record (a unique marker) appears in the body or headers.

#![cfg(feature = "testing")]

use std::collections::BTreeMap;
use std::sync::Mutex;

use laravel::Application;
use laravel::http::{Json, Request, StatusCode};
use laravel::routing::{Params, Router};
use laravel::testing::{MakesHttpRequests, TestResponse};
use serde_json::{Value, json};
use xitekit_core::{
    Column, Command, CommandKind, CommandResponse, CommandScope, Field, Form, Key, Mask, Phone,
    RevealResponse, RunId, RunProgress, RunStarted, SelectedRows, Selection, Table, Toast,
    ToastType, ValidateResponse,
};
use xitekit_laravel_rust::Answer;
use xitekit_laravel_rust::testing::{assert_no_leak, assert_same_answer};

/// A record: id, team, name, number, phone.
struct Invoice {
    id: i64,
    team: i64,
    name: &'static str,
    number: &'static str,
    phone: &'static str,
}

const INVOICES: &[Invoice] = &[
    Invoice {
        id: 1,
        team: 1,
        name: "Alpha invoice",
        number: "A-0001",
        phone: "+380501110001",
    },
    Invoice {
        id: 3,
        team: 1,
        name: "Alpha second",
        number: "A-0003",
        phone: "+380501110003",
    },
    Invoice {
        id: 2,
        team: 2,
        name: "Bravo secret invoice",
        number: "B-0002",
        phone: "+380502220002",
    },
];

/// Everything of B's record that must never reach actor A.
const B_MARKERS: &[&str] = &["Bravo secret invoice", "B-0002", "+380502220002"];

/// The key of B's record, and a key that names no record.
const B_KEY: i64 = 2;
const UNKNOWN_KEY: i64 = 999;

/// The actor's scope: the invoices of its team (`X-Actor: a` is team 1, `b` team 2).
struct TeamInvoices {
    team: i64,
}

impl TeamInvoices {
    fn of(request: &Request) -> Self {
        let team = match request.header("X-Actor") {
            Some("b") => 2,
            _ => 1,
        };
        Self { team }
    }
}

impl xitekit_core::Scope for TeamInvoices {
    type Record = &'static Invoice;
    type Error = laravel::Error;

    async fn reach(&self, key: &Key) -> laravel::Result<Option<&'static Invoice>> {
        let Key::Int(id) = key else { return Ok(None) };
        Ok(INVOICES
            .iter()
            .find(|invoice| invoice.id == id.get() && invoice.team == self.team))
    }

    /// One "query" in table order, as `WHERE id IN (..) AND team = ?` answers: not the order
    /// of `keys`, misses left out.
    async fn reach_many(&self, keys: &[Key]) -> laravel::Result<Vec<(Key, &'static Invoice)>> {
        assert!(!keys.is_empty(), "never asked for nothing");
        Ok(INVOICES
            .iter()
            .filter(|invoice| invoice.team == self.team)
            .filter_map(|invoice| {
                let key = Key::from(invoice.id);
                keys.contains(&key).then_some((key, invoice))
            })
            .collect())
    }
}

fn table() -> Table {
    Table::new("invoices")
        .endpoint("/_xk/table/invoices")
        .column(Column::text("name"))
        .column(Column::text("phone").masked(Mask::phone(4)).revealable())
        .selectable()
        .sortable_rows()
        .command(Command::row_action("archive", "Archive"))
        .command(Command::new(
            "close",
            CommandScope::Bulk,
            CommandKind::Action,
        ))
}

fn form() -> Form {
    Form::new("invoices", "/_xk/form/invoices")
        .field(Field::text("name"))
        .field(Field::text("number"))
}

/// A scope that reaches every record whatever the key, to show that keys breaking the key
/// rule never get to a scope.
struct Everything;

impl xitekit_core::Scope for Everything {
    type Record = &'static Invoice;
    type Error = laravel::Error;

    async fn reach(&self, _key: &Key) -> laravel::Result<Option<&'static Invoice>> {
        Ok(INVOICES.first())
    }
}

/// A scope whose database is down; its error text must not reach the client.
struct Broken;

const SCOPE_ERROR: &str = "connection to tenant-db-7 refused";

impl xitekit_core::Scope for Broken {
    type Record = ();
    type Error = laravel::Error;

    async fn reach(&self, _key: &Key) -> laravel::Result<Option<()>> {
        Err(laravel::Error::msg(SCOPE_ERROR))
    }
}

/// Stored selections by team, as the run reads them.
static SELECTIONS: Mutex<BTreeMap<i64, SelectedRows>> = Mutex::new(BTreeMap::new());

fn routes(route: &mut Router) {
    route.get(
        "/invoices/{id}",
        async |request: Request| -> laravel::Result<Json<Value>> {
            let invoice =
                xitekit_laravel_rust::reach_param(&request, "id", &TeamInvoices::of(&request))
                    .await?;
            Ok(Json(
                json!({"name": invoice.name, "number": invoice.number}),
            ))
        },
    );
    route.get(
        "/everything/{id}",
        async |request: Request| -> laravel::Result<Json<Value>> {
            let invoice = xitekit_laravel_rust::reach_param(&request, "id", &Everything).await?;
            Ok(Json(json!({"name": invoice.name})))
        },
    );
    route.get(
        "/broken/{id}",
        async |request: Request| -> laravel::Result<Json<Value>> {
            let _ = xitekit_laravel_rust::reach_param(&request, "id", &Broken).await?;
            Ok(Json(json!({})))
        },
    );
    route.post(
        "/_xk/table/broken/buttons/{key}",
        async |Params(key): Params<String>, mut request: Request| -> Result<Answer, Answer> {
            let table = table();
            let button = xitekit_laravel_rust::button_request(
                &mut request,
                &table,
                &key,
                "/invoices",
                &Broken,
            )
            .await?;
            Ok(button.answer(CommandResponse::new()))
        },
    );
    route.post(
        "/_xk/invoices/{id}/buttons/{key}",
        async |Params((_, key)): Params<(String, String)>,
               mut request: Request|
               -> Result<Answer, Answer> {
            let invoice =
                xitekit_laravel_rust::reach_param(&request, "id", &TeamInvoices::of(&request))
                    .await?;
            let page = format!("/invoices/{}", invoice.id);
            let detail =
                xitekit_core::Detail::new("invoice", invoice.name, "/_xk/invoices", invoice.id)
                    .button(
                        Command::new("close", CommandScope::Global, CommandKind::Action)
                            .title("Close"),
                    );
            let button =
                xitekit_laravel_rust::detail_button_request(&mut request, &detail, &key, &page)
                    .await?;
            let toast = Toast::new(
                "closed",
                ToastType::Success,
                format!("Closed {}.", invoice.name),
            );
            Ok(button.answer(CommandResponse::new().toast(toast)))
        },
    );
    route.put(
        "/_xk/form/invoices/{id}",
        async |request: Request| -> laravel::Result<Json<Value>> {
            let invoice =
                xitekit_laravel_rust::reach_param(&request, "id", &TeamInvoices::of(&request))
                    .await?;
            Ok(Json(
                json!({"status": "updated", "model": {"key": invoice.id, "label": invoice.name}}),
            ))
        },
    );
    route.get(
        "/_xk/form/invoices",
        async |request: Request| -> laravel::Result<Answer> {
            let load =
                xitekit_laravel_rust::form_load(&request, &TeamInvoices::of(&request)).await?;
            let mut form = form();
            if let Some(invoice) = load.record() {
                form.values.insert("name".into(), invoice.name.into());
                form.values.insert("number".into(), invoice.number.into());
            }
            Ok(xitekit_laravel_rust::form_answer(&form))
        },
    );
    route.post(
        "/_xk/form/invoices/validate",
        async |mut request: Request| -> laravel::Result<Json<ValidateResponse>> {
            let scope = TeamInvoices::of(&request);
            let live = xitekit_laravel_rust::validate_request(&mut request, &scope).await?;
            let mut errors = xitekit_core::ValidationError::new();
            if let Some(invoice) = live.record() {
                errors = errors.error("name", format!("Was {}.", invoice.name));
            }
            Ok(Json(ValidateResponse::for_field(
                &live.request().field,
                &errors,
            )))
        },
    );
    route.post(
        "/_xk/table/invoices/buttons/{key}",
        async |Params(key): Params<String>, mut request: Request| -> Result<Answer, Answer> {
            let scope = TeamInvoices::of(&request);
            let table = table();
            let button = xitekit_laravel_rust::button_request(
                &mut request,
                &table,
                &key,
                "/invoices",
                &scope,
            )
            .await?;
            let name = button.row().map_or("none", |invoice| invoice.name);
            let toast = Toast::new("archived", ToastType::Success, format!("Archived {name}."));
            Ok(button.answer(CommandResponse::new().toast(toast)))
        },
    );
    route.post(
        "/_xk/table/invoices/reveal",
        async |mut request: Request| -> laravel::Result<Json<RevealResponse>> {
            let scope = TeamInvoices::of(&request);
            let reveal =
                xitekit_laravel_rust::reveal_request(&mut request, &table(), &scope).await?;
            let phone = Phone {
                number: reveal.row().phone.into(),
                country: "UA".into(),
            };
            reveal
                .answer(
                    1,
                    "invoices",
                    "2026-12-06T12:00:00Z",
                    phone,
                    async |_entry| Ok::<(), std::io::Error>(()),
                )
                .await
        },
    );
    route.post(
        "/_xk/table/invoices/reorder",
        async |mut request: Request| -> laravel::Result<StatusCode> {
            let scope = TeamInvoices::of(&request);
            let reorder =
                xitekit_laravel_rust::reorder_request(&mut request, &table(), &scope).await?;
            assert!(reorder.rows().iter().all(|row| row.team == scope.team));
            Ok(StatusCode::NO_CONTENT)
        },
    );
    route.post(
        "/_xk/table/invoices/selection",
        async |mut request: Request| -> laravel::Result<Json<Selection>> {
            let scope = TeamInvoices::of(&request);
            let select =
                xitekit_laravel_rust::selection_request(&mut request, &table(), &scope).await?;
            let mut store = SELECTIONS.lock().unwrap();
            let rows = store.entry(scope.team).or_default();
            *rows = SelectedRows::default();
            rows.apply(&select);
            Ok(Json(rows.selection(rows.keys.len() as u64)))
        },
    );
    route.post(
        "/_xk/table/invoices/actions/{key}",
        async |Params(key): Params<String>,
               mut request: Request|
               -> laravel::Result<Json<RunStarted>> {
            let scope = TeamInvoices::of(&request);
            let table = table();
            let _ = xitekit_laravel_rust::run_request(&mut request, &table, &key).await?;
            let stored = SELECTIONS
                .lock()
                .unwrap()
                .get(&scope.team)
                .cloned()
                .unwrap_or_default();
            let every: Vec<Key> = INVOICES
                .iter()
                .map(|invoice| Key::from(invoice.id))
                .collect();
            let rows = xitekit_laravel_rust::reach_selected(&scope, &stored, &every).await?;
            let total = rows.len() as u64;
            Ok(Json(RunStarted::finished(
                RunId::new("run-1").unwrap(),
                RunProgress::new(total, total, 0, true),
            )))
        },
    );
}

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        // As in production: a debug build would show error text on purpose.
        .with_envs([("APP_DEBUG", "false")])
        .with_routing(|routing, _| {
            routing.api(routes);
        })
        .create()
}

/// The two answers to compare, for one request built around a key: B's key and an unknown
/// one, both asked by actor A.
async fn denied_and_unknown<F, Fut>(ask: F) -> (TestResponse, TestResponse)
where
    F: Fn(i64) -> Fut,
    Fut: std::future::IntoFuture<Output = TestResponse>,
{
    (ask(B_KEY).await, ask(UNKNOWN_KEY).await)
}

#[track_caller]
fn assert_denied_as_unknown(denied: &TestResponse, unknown: &TestResponse, status: u16) {
    denied.assert_status(status);
    assert_same_answer(denied, unknown);
    assert_no_leak(denied, B_MARKERS);
}

#[laravel::test]
async fn route_keys_reach_only_the_actors_records() {
    let app = app();
    let get = |id: i64| {
        app.get(format!("/api/invoices/{id}"))
            .header("Accept", "application/json")
            .header("X-Actor", "a")
    };
    get(1).await.assert_status(200).assert_see("Alpha invoice");
    let (denied, unknown) = denied_and_unknown(get).await;
    assert_denied_as_unknown(&denied, &unknown, 404);
    // B reaches its own record: the 404 above is the scope, not a missing row.
    app.get("/api/invoices/2")
        .header("Accept", "application/json")
        .header("X-Actor", "b")
        .await
        .assert_status(200)
        .assert_see("Bravo secret invoice");
    // A string key naming B's row is not B's row either.
    let string_key = app
        .get("/api/invoices/2%20")
        .header("Accept", "application/json")
        .header("X-Actor", "a")
        .await;
    assert_same_answer(&string_key, &unknown);
    // Inertia visits and document loads get the same 404 for both.
    for (name, value) in [("X-Inertia", "true"), ("Accept", "text/html")] {
        let ask = |id: i64| {
            app.get(format!("/api/invoices/{id}"))
                .header(name, value)
                .header("X-Actor", "a")
        };
        let (denied, unknown) = denied_and_unknown(ask).await;
        assert_denied_as_unknown(&denied, &unknown, 404);
    }
    // A key that breaks the key rule never reaches a scope, even one that reaches everything.
    let everything = |path: &str| {
        app.get(format!("/api/everything/{path}"))
            .header("Accept", "application/json")
    };
    everything("1").await.assert_status(200);
    let broken = everything("%2E%2E").await;
    broken.assert_status(404);
    assert_same_answer(&broken, &unknown);

    let put = |id: i64| {
        app.put(format!("/api/_xk/form/invoices/{id}"))
            .header("Accept", "application/json")
            .header("X-Actor", "a")
            .json(json!({"values": {"name": "Renamed"}}))
    };
    put(1).await.assert_status(200);
    let (denied, unknown) = denied_and_unknown(put).await;
    assert_denied_as_unknown(&denied, &unknown, 404);
}

#[laravel::test]
async fn a_scope_error_is_a_server_error_without_its_text() {
    let app = app();
    let response = app
        .get("/api/broken/1")
        .header("Accept", "application/json")
        .await;
    response.assert_status(500);
    assert_no_leak(&response, &[SCOPE_ERROR, "tenant-db-7"]);
    let response = app
        .post("/api/_xk/table/broken/buttons/archive")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .json(json!({"rowKey": 1}))
        .await;
    response.assert_status(500);
    assert_no_leak(&response, &[SCOPE_ERROR, "tenant-db-7"]);
}

#[laravel::test]
async fn detail_buttons_reach_only_the_actors_records() {
    let app = app();
    let button = |id: i64| {
        app.post(format!("/api/_xk/invoices/{id}/buttons/close"))
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", "a")
            .json(json!({}))
    };
    button(1)
        .await
        .assert_status(200)
        .assert_see("Alpha invoice");
    let (denied, unknown) = denied_and_unknown(button).await;
    assert_denied_as_unknown(&denied, &unknown, 404);
}

#[laravel::test]
async fn modal_loads_and_live_validation_reach_only_the_actors_records() {
    let app = app();
    let load = |id: i64| {
        app.get(format!("/api/_xk/form/invoices?key={id}"))
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", "a")
    };
    load(1).await.assert_status(200).assert_see("A-0001");
    let (denied, unknown) = denied_and_unknown(load).await;
    assert_denied_as_unknown(&denied, &unknown, 404);

    let validate = |id: i64| {
        app.post("/api/_xk/form/invoices/validate")
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", "a")
            .json(json!({"values": {"name": "x"}, "field": "name", "key": id}))
    };
    validate(1)
        .await
        .assert_status(200)
        .assert_see("Alpha invoice");
    let (denied, unknown) = denied_and_unknown(validate).await;
    assert_denied_as_unknown(&denied, &unknown, 404);
}

#[laravel::test]
async fn row_buttons_and_reveals_reach_only_the_actors_rows() {
    let app = app();
    for client in ["json", "inertia"] {
        let button = |id: i64| {
            let request = app
                .post("/api/_xk/table/invoices/buttons/archive")
                .header("Accept", "application/json")
                .header("X-Actor", "a")
                .json(json!({"rowKey": id}));
            if client == "json" {
                request.header("X-Xitekit", "1")
            } else {
                request.header("X-Inertia", "true")
            }
        };
        let own = button(1).await;
        assert!(own.status().is_success() || own.status() == 303, "{client}");
        let (denied, unknown) = denied_and_unknown(button).await;
        assert_denied_as_unknown(&denied, &unknown, 404);
    }

    let reveal = |id: i64| {
        app.post("/api/_xk/table/invoices/reveal")
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", "a")
            .json(json!({"key": id, "column": "phone"}))
    };
    reveal(1)
        .await
        .assert_status(200)
        .assert_see("+380501110001");
    let (denied, unknown) = denied_and_unknown(reveal).await;
    assert_denied_as_unknown(&denied, &unknown, 404);
}

#[laravel::test]
async fn reorders_answer_404_for_the_whole_call() {
    let app = app();
    let reorder = |body: Value| {
        app.post("/api/_xk/table/invoices/reorder")
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", "a")
            .json(body)
    };
    reorder(json!({"op": "order", "keys": [3, 1]}))
        .await
        .assert_status(204);
    let (denied, unknown) =
        denied_and_unknown(|id| reorder(json!({"op": "order", "keys": [1, id]}))).await;
    assert_denied_as_unknown(&denied, &unknown, 404);
    let (denied, unknown) = denied_and_unknown(|id| reorder(json!({"op": "up", "key": id}))).await;
    assert_denied_as_unknown(&denied, &unknown, 404);
}

#[laravel::test]
async fn selections_drop_and_runs_skip_out_of_scope_rows() {
    let app = app();
    let select = |id: i64| {
        app.post("/api/_xk/table/invoices/selection")
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", "a")
            .json(json!({"op": "add", "keys": [1, id]}))
    };
    let (denied, unknown) = denied_and_unknown(select).await;
    denied
        .assert_status(200)
        .assert_exact_json(json!({"count": 1, "showSelected": false}));
    assert_same_answer(&denied, &unknown);
    assert_no_leak(&denied, B_MARKERS);

    // A selection by a string key that only looks like B's row adds nothing either.
    let by_string = app
        .post("/api/_xk/table/invoices/selection")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .header("X-Actor", "a")
        .json(json!({"op": "add", "keys": [1, "2"]}))
        .await;
    assert_same_answer(&by_string, &unknown);

    // A stored selection that names a row the actor no longer reaches (moved to B's team, or
    // forged into the store): the run leaves it out, never counts it as failed.
    let run = async |stored: i64| {
        let mut rows = SelectedRows::default();
        rows.keys = vec![Key::from(1), Key::from(stored)];
        SELECTIONS.lock().unwrap().insert(1, rows);
        app.post("/api/_xk/table/invoices/actions/close")
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", "a")
            .json(json!({"fields": {}}))
            .await
    };
    let denied = run(B_KEY).await;
    let unknown = run(UNKNOWN_KEY).await;
    denied.assert_status(200);
    assert_eq!(
        denied.json()["progress"]["failed"],
        json!(0),
        "{}",
        denied.text()
    );
    assert_eq!(
        denied.json()["progress"]["total"],
        json!(1),
        "{}",
        denied.text()
    );
    assert_same_answer(&denied, &unknown);
    assert_no_leak(&denied, B_MARKERS);
}

#[laravel::test]
async fn a_select_all_run_takes_the_actors_rows_minus_the_ones_taken_out() {
    let app = app();
    let run = async |taken_out: Vec<Key>| {
        let mut rows = SelectedRows::default();
        rows.all = true;
        rows.keys = taken_out;
        SELECTIONS.lock().unwrap().insert(1, rows);
        app.post("/api/_xk/table/invoices/actions/close")
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", "a")
            .json(json!({"fields": {}}))
            .await
    };
    let all = run(vec![]).await;
    all.assert_status(200);
    assert_eq!(all.json()["progress"]["total"], json!(2), "{}", all.text());
    let one_out = run(vec![Key::from(3)]).await;
    assert_eq!(
        one_out.json()["progress"]["total"],
        json!(1),
        "{}",
        one_out.text()
    );
    // Taking out B's row changes nothing: it was never in A's run.
    let b_out = run(vec![Key::from(B_KEY)]).await;
    assert_same_answer(&b_out, &all);
}

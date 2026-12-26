//! Selection, bulk runs and reveal against laravel-rust itself: the spec's
//! `access/locked-selection` and `access/reveal-audit` cases, served as an application would,
//! and the checks the helpers do before the handler (D24 header, targets, bodies).

#[path = "../../xitekit-core/tests/support/mod.rs"]
mod support;

use std::collections::BTreeMap;
use std::sync::Mutex;

use laravel::Application;
use laravel::http::{Json, Request};
use laravel::routing::{Params, Router};
use laravel::testing::MakesHttpRequests;
use serde_json::{Value, json};
use xitekit_core::{
    AuditEntry, Column, Command, CommandKind, CommandScope, Key, Mask, Phone, RevealResponse,
    RunId, RunProgress, RunStarted, SelectedRows, Selection, Table,
};

fn fixture(rel: &str) -> Value {
    support::read_json(&support::spec_dir().join("fixtures/access").join(rel))
}

/// A seeded row: id, team, phone (number, region).
type Seeded = (i64, i64, Option<(&'static str, &'static str)>);

/// The synthetic rows of the access cases' `seed.sql`.
const ROWS: &[Seeded] = &[
    (1, 10, Some(("+380501234567", "UA"))),
    (2, 10, Some(("+12025550143", "US"))),
    (3, 20, Some(("+12025550188", "US"))),
    (4, 20, Some(("+12025550199", "US"))),
    (5, 10, None),
    (6, 30, Some(("+12025550111", "US"))),
];

struct Actor {
    id: i64,
    team: i64,
    abilities: Vec<String>,
}

impl Actor {
    fn of(request: &Request, case: &str) -> Self {
        let actors = fixture(&format!("{case}/actor.json"));
        let actor = &actors[request.header("X-Test-Actor").unwrap_or_default()];
        Self {
            id: actor["id"].as_i64().expect("id"),
            team: actor["attributes"]["team_id"].as_i64().expect("team_id"),
            abilities: actor["abilities"]
                .as_array()
                .expect("abilities")
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
        }
    }

    fn can(&self, ability: &str) -> bool {
        self.abilities.iter().any(|held| held == ability)
    }

    /// The case's scope: the actor's team, or every row with `items.view_any`.
    fn sees(&self, key: &Key) -> Option<&'static Seeded> {
        let Key::Int(id) = key else { return None };
        ROWS.iter()
            .find(|row| row.0 == id.get())
            .filter(|row| self.can("items.view_any") || row.1 == self.team)
    }

    fn scoped(&self) -> u64 {
        ROWS.iter()
            .filter(|row| self.sees(&Key::from(row.0)).is_some())
            .count() as u64
    }
}

impl xitekit_core::Scope for Actor {
    type Record = &'static Seeded;
    type Error = laravel::Error;

    async fn reach(&self, key: &Key) -> laravel::Result<Option<&'static Seeded>> {
        Ok(self.sees(key))
    }
}

/// Stored selections by (table id, actor), the run's archived rows, the audit log.
static SELECTIONS: Mutex<BTreeMap<(String, i64), SelectedRows>> = Mutex::new(BTreeMap::new());
static ARCHIVED: Mutex<Vec<(i64, i64)>> = Mutex::new(Vec::new());
static AUDIT: Mutex<Vec<AuditEntry>> = Mutex::new(Vec::new());

/// The items table as declared for the resource: selectable, the bulk `archive` action and a
/// revealable phone whatever the actor may do (the handlers answer 403).
fn items() -> Table {
    Table::new("items")
        .endpoint("/_xk/table/items")
        .column(Column::text("name"))
        .column(Column::text("phone").masked(Mask::phone(4)).revealable())
        .selectable()
        .command(
            Command::new("archive", CommandScope::Bulk, CommandKind::Action)
                .icon("i-lucide-circle"),
        )
}

fn routes(route: &mut Router) {
    route.post(
        "/_xk/table/items/selection",
        async |mut request: Request| -> laravel::Result<Json<Selection>> {
            let actor = Actor::of(&request, "locked-selection");
            let select =
                xitekit_laravel_rust::selection_request(&mut request, &items(), &actor).await?;
            let mut store = SELECTIONS.lock().unwrap();
            let rows = store.entry(("items".into(), actor.id)).or_default();
            rows.apply(&select);
            Ok(Json(rows.selection(actor.scoped())))
        },
    );
    route.post(
        "/_xk/table/items/actions/{key}",
        async |Params(key): Params<String>,
               mut request: Request|
               -> laravel::Result<Json<RunStarted>> {
            let actor = Actor::of(&request, "locked-selection");
            let table = items();
            let (_action, _run) =
                xitekit_laravel_rust::run_request(&mut request, &table, &key).await?;
            if !actor.can("items.archive") {
                return Err(xitekit_laravel_rust::forbidden());
            }
            let rows = SELECTIONS
                .lock()
                .unwrap()
                .get(&("items".into(), actor.id))
                .cloned()
                .unwrap_or_default();
            // Only the stored selection, each row through the scope again.
            let chosen: Vec<i64> = ROWS
                .iter()
                .filter(|row| {
                    let key = Key::from(row.0);
                    rows.is_selected(&key) && actor.sees(&key).is_some()
                })
                .map(|row| row.0)
                .collect();
            ARCHIVED
                .lock()
                .unwrap()
                .extend(chosen.iter().map(|id| (actor.id, *id)));
            let total = chosen.len() as u64;
            Ok(Json(RunStarted::finished(
                RunId::new("run-1").unwrap(),
                RunProgress::new(total, total, 0, true),
            )))
        },
    );
    route.get(
        "/_xk/table/items/actions/runs/{run}",
        async |Params(run): Params<String>,
               request: Request|
               -> laravel::Result<Json<RunProgress>> {
            let id = xitekit_laravel_rust::run_id(&request, &items(), &run)?;
            if id.as_str() != "run-1" {
                return Err(xitekit_laravel_rust::not_found());
            }
            Ok(Json(RunProgress::new(1, 1, 0, true)))
        },
    );
    route.post(
        "/_xk/table/items/reveal",
        async |mut request: Request| -> laravel::Result<Json<RevealResponse>> {
            let actor = Actor::of(&request, "reveal-audit");
            let reveal =
                xitekit_laravel_rust::reveal_request(&mut request, &items(), &actor).await?;
            let row = *reveal.row().record();
            if !actor.can("items.phone.reveal") {
                return Err(xitekit_laravel_rust::forbidden());
            }
            let value = row
                .2
                .map_or(xitekit_core::RevealValue::Null, |(number, country)| {
                    Phone {
                        number: number.into(),
                        country: Some(country.into()),
                    }
                    .into()
                });
            let audit = request
                .header("X-Test-Audit")
                .unwrap_or_default()
                .to_owned();
            reveal
                .answer(
                    actor.id,
                    "items",
                    "2026-12-04T12:00:00Z",
                    value,
                    async |entry| {
                        if audit == "down" {
                            return Err("audit log unavailable");
                        }
                        AUDIT.lock().unwrap().push(entry);
                        Ok(())
                    },
                )
                .await
        },
    );
    // Tables without the targets.
    route.post(
        "/_xk/table/plain/selection",
        async |mut request: Request| -> laravel::Result<Json<Selection>> {
            let table = Table::new("plain").column(Column::text("name"));
            xitekit_laravel_rust::selection_request(&mut request, &table, &xitekit_core::NoRecords)
                .await?;
            Ok(Json(SelectedRows::default().selection(0)))
        },
    );
    route.get(
        "/_xk/table/plain/actions/runs/{run}",
        async |Params(run): Params<String>,
               request: Request|
               -> laravel::Result<Json<RunProgress>> {
            let table = Table::new("plain").column(Column::text("name"));
            xitekit_laravel_rust::run_id(&request, &table, &run)?;
            Ok(Json(RunProgress::default()))
        },
    );
}

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_routing(|routing, _| {
            routing.api(routes);
        })
        .create()
}

/// Replay a case's steps for each actor and compare with its expected protocol.
async fn replay(app: &Application, case: &str) {
    let steps = fixture(&format!("{case}/request.json"))["steps"].clone();
    for actor in ["admin", "manager", "readonly"] {
        let expected = fixture(&format!("{case}/expected.{actor}.protocol.json"));
        for (step, want) in steps
            .as_array()
            .unwrap()
            .iter()
            .zip(expected["steps"].as_array().unwrap())
        {
            assert_eq!(step["id"], want["id"]);
            let url = format!("/api{}", step["url"].as_str().unwrap());
            let response = app
                .post(&url)
                .header("Accept", "application/json")
                .header("X-Xitekit", "1")
                .header("X-Test-Actor", actor)
                .json(step["body"].clone())
                .await;
            let status = want["status"].as_u64().unwrap() as u16;
            response.assert_status(status);
            let text = response.text();
            for leak in fixture(&format!("{case}/case.json"))["leaks"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|leak| leak["actors"].as_array().unwrap().contains(&json!(actor)))
                .flat_map(|leak| leak["values"].as_array().unwrap().clone())
            {
                assert!(
                    !text.contains(leak.as_str().unwrap()),
                    "{actor} {}: {text}",
                    step["id"]
                );
            }
            if let Some(body) = want.get("body") {
                let mut got = response.json();
                for ignored in want["ignore"].as_array().into_iter().flatten() {
                    let pointer = ignored.as_str().unwrap();
                    *got.pointer_mut(pointer).unwrap() = body.pointer(pointer).unwrap().clone();
                }
                assert_eq!(&got, body, "{case} {actor} {}", step["id"]);
            }
        }
    }
}

#[laravel::test]
async fn locked_selection_case_is_served() {
    let app = app();
    replay(&app, "locked-selection").await;
    // Only the stored selection (item 1) is archived, never the forged 3 and 6; the readonly
    // actor archives nothing.
    let archived = ARCHIVED.lock().unwrap().clone();
    assert_eq!(archived, [(1, 1), (2, 1)]);
}

#[laravel::test]
async fn reveal_audit_case_is_served() {
    let app = app();
    replay(&app, "reveal-audit").await;
    let audit: Vec<Value> = AUDIT
        .lock()
        .unwrap()
        .iter()
        .map(|entry| serde_json::to_value(entry).unwrap())
        .collect();
    let mut expected: Vec<Value> = ["admin", "manager", "readonly"]
        .iter()
        .flat_map(|actor| {
            fixture(&format!("reveal-audit/expected.{actor}.protocol.json"))["effects"]["audit"]
                .as_array()
                .unwrap()
                .clone()
        })
        .collect();
    for entry in &audit {
        support::assert_valid("common", Some("auditEntry"), entry);
    }
    expected.sort_by_key(ToString::to_string);
    let mut audit = audit;
    audit.sort_by_key(ToString::to_string);
    assert_eq!(audit, expected);

    // An audit log that cannot be written: 500, and the value never goes out.
    let before = AUDIT.lock().unwrap().len();
    let down = app
        .post("/api/_xk/table/items/reveal")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .header("X-Test-Actor", "admin")
        .header("X-Test-Audit", "down")
        .json(json!({"key": 1, "column": "phone"}))
        .await;
    down.assert_status(500);
    assert!(!down.text().contains("+380501234567"), "{}", down.text());
    assert_eq!(AUDIT.lock().unwrap().len(), before);
}

/// The helpers' own checks, before any handler logic: the header (400, D24), the target
/// (404), the body (400 `{message}`), hostile bodies never panic and are never echoed.
#[laravel::test]
async fn protocol_helpers_check_header_target_and_body() {
    let app = app();
    let post = |url: &str, body: Value, header: Option<&str>| {
        let mut request = app
            .post(format!("/api{url}"))
            .header("Accept", "application/json")
            .header("X-Test-Actor", "admin")
            .json(body);
        if let Some(header) = header {
            request = request.header("X-Xitekit", header);
        }
        request
    };
    let targets = [
        ("/_xk/table/items/selection", json!({"op": "clear"})),
        ("/_xk/table/items/actions/archive", json!({"fields": {}})),
        (
            "/_xk/table/items/reveal",
            json!({"key": 1, "column": "phone"}),
        ),
        ("/_xk/table/plain/selection", json!({"op": "clear"})),
    ];
    for (url, body) in &targets {
        for header in [None, Some("0"), Some("true"), Some("")] {
            post(url, body.clone(), header)
                .await
                .assert_status(400)
                .assert_exact_json(json!({"message": "Bad Request"}));
        }
    }
    for url in [
        "/api/_xk/table/items/actions/runs/run-1",
        "/api/_xk/table/plain/actions/runs/run-1",
    ] {
        app.get(url)
            .header("Accept", "application/json")
            .await
            .assert_status(400);
    }

    // No target: 404 `{message}`.
    for (url, body) in [
        ("/_xk/table/plain/selection", json!({"op": "clear"})),
        ("/_xk/table/items/actions/purge", json!({"fields": {}})),
        (
            "/_xk/table/items/reveal",
            json!({"key": 1, "column": "name"}),
        ),
        (
            "/_xk/table/items/reveal",
            json!({"key": 1, "column": "secret"}),
        ),
    ] {
        post(url, body, Some("1"))
            .await
            .assert_status(404)
            .assert_exact_json(json!({"message": "Not Found"}));
    }
    for url in [
        "/api/_xk/table/plain/actions/runs/run-1",
        "/api/_xk/table/items/actions/runs/run.1",
        "/api/_xk/table/items/actions/runs/run-2",
    ] {
        app.get(url)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .await
            .assert_status(404);
    }
    app.get("/api/_xk/table/items/actions/runs/run-1")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .await
        .assert_ok()
        .assert_exact_json(json!({"done": 1, "total": 1, "failed": 0, "finished": true}));

    // Not the request: 400 `{message}`, nothing echoed.
    let marker = "hostile-marker-4471";
    for (url, body) in [
        ("/_xk/table/items/selection", json!({"op": "add"})),
        (
            "/_xk/table/items/selection",
            json!({"op": "add", "keys": [marker, "a/b"]}),
        ),
        ("/_xk/table/items/selection", json!({"op": marker})),
        ("/_xk/table/items/selection", json!([marker])),
        (
            "/_xk/table/items/selection",
            json!({"op": "add", "keys": [1e300]}),
        ),
        ("/_xk/table/items/actions/archive", json!({"keys": [3, 6]})),
        (
            "/_xk/table/items/actions/archive",
            json!({"fields": marker}),
        ),
        ("/_xk/table/items/actions/archive", json!(marker)),
        (
            "/_xk/table/items/reveal",
            json!({"key": 1, "column": "phone", "x": marker}),
        ),
        (
            "/_xk/table/items/reveal",
            json!({"key": "..", "column": "phone"}),
        ),
        (
            "/_xk/table/items/reveal",
            json!({"key": 1, "column": marker.replace('-', ".")}),
        ),
        (
            "/_xk/table/items/reveal",
            json!({"key": [1], "column": "phone"}),
        ),
    ] {
        let response = post(url, body.clone(), Some("1")).await;
        response.assert_status(400);
        assert!(!response.text().contains(marker), "{url} {body}");
        assert!(!response.text().contains("+380"), "{url} {body}");
    }
    let raw = app
        .post("/api/_xk/table/items/reveal")
        .header("Accept", "application/json")
        .header("Content-Type", "application/json")
        .header("X-Xitekit", "1")
        .header("X-Test-Actor", "admin")
        .body("{\"key\": 1, \"column\": ")
        .await;
    raw.assert_status(400);
}

/// D75 item 4, D104: the inbox answer is `no-store` exactly, and a page whose badges were not
/// limited to the menu is never sent.
#[test]
fn the_notifications_answer_is_never_stored() {
    use xitekit_core::{Badge, Menu, MenuItem, Notification, NotificationsPage};

    let menu = Menu::new().item(MenuItem::new("orders", "Orders", "/orders"));
    let page = NotificationsPage::new(
        vec![Notification::new("n1", "Hello", "2026-12-04T10:00:00Z")],
        1,
    )
    .menu_badge("orders", Some(Badge::new("2")))
    .for_menu(&menu);
    let response = xitekit_laravel_rust::notifications_answer(&page).unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["cache-control"], "no-store");

    let unlimited = NotificationsPage::new(Vec::new(), 0).menu_badge("orders", None);
    let error = xitekit_laravel_rust::notifications_answer(&unlimited).unwrap_err();
    assert_eq!(error.status(), 500);
}

/// D132: a run id is 32 lowercase hex characters (128 bits from the CSPRNG; randomness itself
/// is not testable here), and ids do not repeat.
#[test]
fn new_run_ids_are_32_hex_characters_and_distinct() {
    let ids: std::collections::HashSet<String> = (0..64)
        .map(|_| {
            xitekit_laravel_rust::new_run_id()
                .unwrap()
                .as_str()
                .to_owned()
        })
        .collect();
    assert_eq!(ids.len(), 64);
    for id in &ids {
        assert_eq!(id.len(), 32);
        assert!(
            id.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
    }
}

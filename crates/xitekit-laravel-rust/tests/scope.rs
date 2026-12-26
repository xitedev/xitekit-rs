//! XIT-158: two actors with disjoint data. For every helper that takes a key from the client,
//! actor A asks for B's record: the answer equals the answer for a key that does not exist,
//! byte for byte, and nothing of B's record (a unique marker) appears in the body or headers.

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
        .sort("position", ["position"])
        .sortable_rows_by("position")
        .command(Command::row_action("archive", "Archive").icon("i-lucide-circle"))
        .command(
            Command::new("close", CommandScope::Bulk, CommandKind::Action).icon("i-lucide-circle"),
        )
}

/// D95: every call of a keyless create form re-authorizes the owner in its endpoint (404),
/// then the create ability (403).
async fn notes_owner(request: &Request) -> laravel::Result<&'static Invoice> {
    let scope = TeamInvoices::of(request);
    let owner = xitekit_laravel_rust::reach_param(request, "invoice", &scope).await?;
    if request.header("X-Actor") == Some("r") {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    Ok(*owner.record())
}

fn form() -> Form {
    Form::new("invoices", "/_xk/form/invoices")
        .field(Field::text("name"))
        .field(Field::text("number"))
        .field(Field::async_select("brand_id", "brand_id"))
}

/// Brands: id, team, name.
const BRANDS: &[(i64, i64, &str)] = &[(10, 1, "Acme"), (20, 2, "Bravo secret brand")];

/// The brands an actor may pick: its team's.
struct TeamBrands {
    team: i64,
}

impl xitekit_core::OptionsScope for TeamBrands {
    type Error = laravel::Error;

    async fn options(
        &self,
        query: &xitekit_core::OptionsRequest,
    ) -> laravel::Result<xitekit_core::OptionsResponse> {
        let term = query.search.as_deref().unwrap_or_default().to_lowercase();
        Ok(xitekit_core::OptionsResponse::last(
            BRANDS
                .iter()
                .filter(|brand| brand.1 == self.team && brand.2.to_lowercase().contains(&term))
                .map(|brand| xitekit_core::SelectOption::new(brand.0, brand.2)),
        ))
    }

    async fn labels(&self, values: &[Value]) -> laravel::Result<Vec<xitekit_core::SelectOption>> {
        Ok(BRANDS
            .iter()
            .filter(|brand| brand.1 == self.team && values.contains(&Value::from(brand.0)))
            .map(|brand| xitekit_core::SelectOption::new(brand.0, brand.2))
            .collect())
    }
}

const B_BRAND: i64 = 20;
const B_BRAND_NAME: &str = "Bravo secret brand";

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
                            .icon("i-lucide-circle")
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
            let scope = TeamInvoices::of(&request);
            let load = xitekit_laravel_rust::form_load(&request, &scope).await?;
            let mut form = form();
            if let Some(invoice) = load.record() {
                form.values.insert("name".into(), invoice.name.into());
                form.values.insert("number".into(), invoice.number.into());
            }
            // A filled brand id is client input: its label comes only through the options scope.
            let brand = match load.fill_for(&form).get("brand_id") {
                Some(xitekit_core::FillValue::One(id)) => id
                    .parse::<i64>()
                    .map_or_else(|_| Value::from(id.as_str()), Value::from),
                _ => Value::Null,
            };
            let labels =
                xitekit_laravel_rust::selected(&TeamBrands { team: scope.team }, &brand).await?;
            form.values.insert("brand_id".into(), brand);
            let fields = std::mem::take(&mut form.fields);
            form.fields = fields
                .into_iter()
                .map(|field| {
                    if field.name == "brand_id" {
                        field.selected(labels.clone())
                    } else {
                        field
                    }
                })
                .collect();
            Ok(xitekit_laravel_rust::form_answer(&form))
        },
    );
    route.get(
        "/_xk/form/invoices/options/{name}",
        async |Params(name): Params<String>,
               request: Request|
               -> laravel::Result<Json<xitekit_core::OptionsResponse>> {
            let scope = TeamInvoices::of(&request);
            // D94: the record first (404), then the ability (403), then the field (404).
            let options = xitekit_laravel_rust::field_options_request(&request, &scope).await?;
            if request.header("X-Actor") == Some("r") {
                return Err(laravel::abort_with(403, "Forbidden"));
            }
            let form = form();
            options.field(&form, &name)?;
            xitekit_laravel_rust::options_answer(&TeamBrands { team: scope.team }, options.query())
                .await
        },
    );
    // A create-only form and a table filter: both ignore `key` (D94 items 1 and 5).
    route.get(
        "/_xk/form/new-invoices/options/{name}",
        async |Params(name): Params<String>,
               request: Request|
               -> laravel::Result<Json<xitekit_core::OptionsResponse>> {
            let team = TeamInvoices::of(&request).team;
            let form = form();
            let (_field, query) = xitekit_laravel_rust::field_options(&request, &form, &name)?;
            assert!(query.key.is_none() && !query.key_refused());
            xitekit_laravel_rust::options_answer(&TeamBrands { team }, &query).await
        },
    );
    route.get(
        "/_xk/table/invoices/options/{name}",
        async |Params(name): Params<String>,
               request: Request|
               -> laravel::Result<Json<xitekit_core::OptionsResponse>> {
            let team = TeamInvoices::of(&request).team;
            let table = table().filter(xitekit_core::Filter::async_select("brand_id", "brand_id"));
            let (_filter, query) = xitekit_laravel_rust::filter_options(&request, &table, &name)?;
            assert!(query.key.is_none() && !query.key_refused());
            xitekit_laravel_rust::options_answer(&TeamBrands { team }, &query).await
        },
    );
    route.post(
        "/_xk/form/new-invoices/resolve",
        async |mut request: Request| -> laravel::Result<Json<xitekit_core::ResolveResponse>> {
            let resolve = xitekit_laravel_rust::resolve_create_request(&mut request).await?;
            assert!(resolve.key.is_none());
            Ok(Json(xitekit_core::ResolveResponse::empty()))
        },
    );
    // D95: a create-only form under an owner named in the endpoint, opened keyless from the
    // owner's detail page: owner through the scope (404), then the create ability (403), then
    // the load without a record (any `key` is 404).
    route.post(
        "/_xk/form/invoice-notes/{invoice}",
        async |request: Request| -> laravel::Result<StatusCode> {
            notes_owner(&request).await?;
            Ok(StatusCode::CREATED)
        },
    );
    route.get(
        "/_xk/form/invoice-notes/{invoice}/options/{name}",
        async |Params((_invoice, name)): Params<(String, String)>,
               request: Request|
               -> laravel::Result<Json<xitekit_core::OptionsResponse>> {
            let owner = notes_owner(&request).await?;
            let form = Form::new("invoice-notes", "/_xk/form/invoice-notes")
                .field(Field::async_select("brand_id", "brand_id"));
            let (_field, query) = xitekit_laravel_rust::field_options(&request, &form, &name)?;
            xitekit_laravel_rust::options_answer(&TeamBrands { team: owner.team }, &query).await
        },
    );
    route.get(
        "/_xk/form/invoice-notes/{invoice}",
        async |request: Request| -> laravel::Result<Answer> {
            let scope = TeamInvoices::of(&request);
            let owner = xitekit_laravel_rust::reach_param(&request, "invoice", &scope).await?;
            if request.header("X-Actor") == Some("r") {
                return Err(laravel::abort_with(403, "Forbidden"));
            }
            let _ = xitekit_laravel_rust::form_load(&request, &xitekit_core::NoRecords).await?;
            let form = Form::new(
                "invoice-notes",
                format!("/_xk/form/invoice-notes/{}", owner.record().id),
            )
            .field(Field::text("note"));
            Ok(xitekit_laravel_rust::form_answer(&form))
        },
    );
    route.post(
        "/_xk/form/invoices/resolve",
        async |mut request: Request| -> laravel::Result<Json<xitekit_core::ResolveResponse>> {
            let scope = TeamInvoices::of(&request);
            let resolve = xitekit_laravel_rust::resolve_request(&mut request, &scope).await?;
            if request.header("X-Actor") == Some("r") {
                return Err(laravel::abort_with(403, "Forbidden"));
            }
            let form = form();
            if resolve.request().changed_field(&form).is_none() {
                return Ok(Json(xitekit_core::ResolveResponse::empty()));
            }
            let mut values = serde_json::Map::new();
            if let Some(invoice) = resolve.record() {
                values.insert("number".into(), json!(invoice.number));
            }
            Ok(Json(xitekit_core::ResolveResponse::for_form(
                &form,
                [],
                values,
            )))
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
            // A uniqueness rule is an oracle unless it is scoped: the number is unique within
            // the actor's team, so B's numbers are free for A, and the message quotes nothing.
            let number = live.request().values.get("number").and_then(Value::as_str);
            let taken = INVOICES.iter().any(|invoice| {
                invoice.team == scope.team
                    && Some(invoice.number) == number
                    && live.record().is_none_or(|own| own.id != invoice.id)
            });
            if live.request().field == "number" && taken {
                errors = errors.error("number", "This number is already used.");
            }
            Ok(Json(ValidateResponse::for_field(
                &live.request().field,
                &errors,
            )))
        },
    );
    route.post(
        "/_xk/form/invoices/generate/{name}",
        async |Params(name): Params<String>,
               mut request: Request|
               -> laravel::Result<laravel::http::Response> {
            let scope = TeamInvoices::of(&request);
            let generation = xitekit_laravel_rust::generate_request(&mut request, &scope).await?;
            let form = form()
                .field(Field::text("slug").generator("slug").max_length(40))
                .field(Field::password("pin").generator("pin"));
            if name == "pin" {
                let field = generation
                    .request()
                    .target(&form, &name)
                    .ok_or_else(xitekit_laravel_rust::not_found)?;
                return xitekit_laravel_rust::generate_answer(field, "Pin-4821");
            }
            let Some(field) = generation.request().target(&form, &name) else {
                return Err(xitekit_laravel_rust::not_found());
            };
            let stored = generation
                .record()
                .map_or_else(serde_json::Map::new, |invoice| {
                    [("name".to_owned(), json!(invoice.name))]
                        .into_iter()
                        .collect()
                });
            let values = generation.request().values_for_generator(&form, &stored);
            let name = values
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            xitekit_laravel_rust::generate_answer(field, name.to_lowercase().replace(' ', "-"))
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
                country: Some("UA".into()),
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
    for (path, sort) in [
        ("/_xk/table/invoices-descending/reorder", Some("-position")),
        ("/_xk/table/invoices-tiebreak/reorder", Some("position,id")),
        ("/_xk/table/invoices-by-name/reorder", Some("name")),
        ("/_xk/table/invoices-unsorted/reorder", None),
    ] {
        route.post(
            path,
            async move |mut request: Request| -> laravel::Result<StatusCode> {
                let scope = TeamInvoices::of(&request);
                let mut table = table();
                table.sort = None;
                if let Some(sort) = sort {
                    table = table.sort(sort, ["position", "id", "name"]);
                }
                let _ = xitekit_laravel_rust::reorder_request(&mut request, &table, &scope).await?;
                Ok(StatusCode::NO_CONTENT)
            },
        );
    }
    route.post(
        "/_xk/table/invoices-hidden-order/reorder",
        async |mut request: Request| -> laravel::Result<StatusCode> {
            // The order column hidden from this actor: the endpoint still reads the table as
            // declared, so the handler's own ability check (403) or 204 decides (D52).
            let scope = TeamInvoices::of(&request);
            let table = table().column(Column::text("position").visible_if(false));
            let _ = xitekit_laravel_rust::reorder_request(&mut request, &table, &scope).await?;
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
async fn resolves_and_field_options_reach_only_the_actors_record_d94() {
    let app = app();
    let resolve = |key: Value| {
        app.post("/api/_xk/form/invoices/resolve")
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", "a")
            .json(json!({"values": {"name": "x"}, "changed": "name", "key": key}))
    };
    resolve(json!(1))
        .await
        .assert_status(200)
        .assert_exact_json(json!({"fields": [], "values": {"number": "A-0001"}}));
    let (denied, unknown) = denied_and_unknown(|id| resolve(json!(id))).await;
    assert_denied_as_unknown(&denied, &unknown, 404);
    for bad in [
        json!(null),
        json!(".."),
        json!({"id": 1}),
        json!(9_007_199_254_740_992_u64),
    ] {
        let malformed = resolve(bad).await;
        assert_denied_as_unknown(&malformed, &unknown, 404);
    }
    app.post("/api/_xk/form/invoices/resolve")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .header("X-Actor", "a")
        .json(json!({"values": {}, "changed": "name"}))
        .await
        .assert_status(200)
        .assert_exact_json(json!({"fields": [], "values": {}}));

    let options = |query: String| {
        app.get(format!("/api/_xk/form/invoices/options/brand_id?{query}"))
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", "a")
    };
    options("search=&key=1".into())
        .await
        .assert_status(200)
        .assert_see("Acme");
    options(String::new()).await.assert_status(200);
    let (denied, unknown) = denied_and_unknown(|id| options(format!("key={id}"))).await;
    assert_denied_as_unknown(&denied, &unknown, 404);
    let unknown = options(format!("key={UNKNOWN_KEY}")).await;
    let too_long = format!("key={}", "a".repeat(192));
    for bad in [
        "key=",
        "key=.",
        "key=..",
        "key=a%2Fb",
        "key=a%5Cb",
        "key=1&key=1",
        "key[]=1",
        "key[0]=1",
        &too_long,
    ] {
        let malformed = options(bad.into()).await;
        assert_denied_as_unknown(&malformed, &unknown, 404);
    }
    // The field is checked after the record (and the ability), so an unknown field of a
    // reached record is 404, and of another team's record the same 404.
    options("key=1".into()).await.assert_status(200);
    app.get("/api/_xk/form/invoices/options/nope?key=1")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .header("X-Actor", "a")
        .await
        .assert_status(404);

    // Without the ability: 403 after the record, for a known and an unknown field alike, so
    // field names cannot be enumerated; a record of another team is still 404.
    let as_reader = |path: String| {
        app.get(path)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", "r")
    };
    as_reader("/api/_xk/form/invoices/options/brand_id?key=1".into())
        .await
        .assert_status(403);
    as_reader("/api/_xk/form/invoices/options/nope?key=1".into())
        .await
        .assert_status(403);
    as_reader(format!("/api/_xk/form/invoices/options/nope?key={B_KEY}"))
        .await
        .assert_status(404);
    app.post("/api/_xk/form/invoices/resolve")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .header("X-Actor", "r")
        .json(json!({"values": {}, "changed": "name", "key": 1}))
        .await
        .assert_status(403);

    // A create-only form and a filter ignore `key`, valid, malformed or another team's.
    for query in ["key=..", "key=1&key=2", "key=2", "key[]=1"] {
        for path in [
            "/api/_xk/form/new-invoices/options/brand_id",
            "/api/_xk/table/invoices/options/brand_id",
        ] {
            app.get(format!("{path}?{query}"))
                .header("Accept", "application/json")
                .header("X-Xitekit", "1")
                .header("X-Actor", "a")
                .await
                .assert_status(200)
                .assert_see("Acme");
        }
    }
    for key in [json!(".."), json!(null), json!(B_KEY)] {
        app.post("/api/_xk/form/new-invoices/resolve")
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", "a")
            .json(json!({"values": {}, "changed": "name", "key": key}))
            .await
            .assert_status(200);
    }
}
#[laravel::test]
async fn keyless_create_forms_reach_their_owner_and_load_no_record_d95() {
    let app = app();
    let load = |path: String, actor: &'static str| {
        app.get(path)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", actor)
    };
    load("/api/_xk/form/invoice-notes/1".into(), "a")
        .await
        .assert_status(200)
        .assert_see("invoice-notes");
    let (denied, unknown) =
        denied_and_unknown(|id| load(format!("/api/_xk/form/invoice-notes/{id}"), "a")).await;
    assert_denied_as_unknown(&denied, &unknown, 404);
    load("/api/_xk/form/invoice-notes/1".into(), "r")
        .await
        .assert_status(403);
    // A stray key never opens a record: the endpoint is create-only.
    load("/api/_xk/form/invoice-notes/1?key=1".into(), "a")
        .await
        .assert_status(404);

    // The save and the options re-authorize the owner on every call.
    let save = |id: i64, actor: &'static str| {
        app.post(format!("/api/_xk/form/invoice-notes/{id}"))
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", actor)
            .json(json!({"values": {"note": "x"}}))
    };
    save(1, "a").await.assert_status(201);
    save(1, "r").await.assert_status(403);
    let (denied, unknown) = denied_and_unknown(|id| save(id, "a")).await;
    assert_denied_as_unknown(&denied, &unknown, 404);
    load("/api/_xk/form/invoice-notes/1/options/brand_id".into(), "a")
        .await
        .assert_status(200)
        .assert_see("Acme");
    load("/api/_xk/form/invoice-notes/1/options/brand_id".into(), "r")
        .await
        .assert_status(403);
    let (denied, unknown) = denied_and_unknown(|id| {
        load(
            format!("/api/_xk/form/invoice-notes/{id}/options/brand_id"),
            "a",
        )
    })
    .await;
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
async fn reorders_answer_404_unless_the_default_sort_is_the_order_column_d93() {
    let app = app();
    let reorder = |name: &str| {
        app.post(format!("/api/_xk/table/invoices-{name}/reorder"))
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", "a")
            .json(json!({"op": "order", "keys": [3, 1]}))
    };
    for name in ["descending", "tiebreak", "by-name", "unsorted"] {
        reorder(name).await.assert_status(404);
    }
    reorder("hidden-order").await.assert_status(204);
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

#[laravel::test]
async fn options_and_labels_come_only_from_the_actors_options_scope() {
    let app = app();
    let options = |search: &str| {
        app.get(format!(
            "/api/_xk/form/invoices/options/brand_id?search={search}"
        ))
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .header("X-Actor", "a")
    };
    options("ac").await.assert_status(200).assert_see("Acme");
    let denied = options("bravo").await;
    let unknown = options("nothing").await;
    denied.assert_exact_json(json!({"items": [], "hasMore": false, "cursor": null}));
    assert_same_answer(&denied, &unknown);
    assert_no_leak(&denied, &[B_BRAND_NAME]);

    // A modal load filled with B's brand id shows no label, as for an id that names nothing.
    let load = |brand: i64| {
        app.get(format!("/api/_xk/form/invoices?fill[brand_id]={brand}"))
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", "a")
    };
    load(10).await.assert_status(200).assert_see("Acme");
    let denied = load(B_BRAND).await;
    denied.assert_status(200);
    assert_no_leak(&denied, &[B_BRAND_NAME]);
    let unknown = load(99).await;
    // Only `fields` (the labels) is compared: `values` echoes the client's own fill.
    assert_eq!(
        denied.json()["fields"],
        unknown.json()["fields"],
        "B's brand labels like an unknown one"
    );
    // B sees its own label: the absence above is the scope.
    app.get(format!("/api/_xk/form/invoices?fill[brand_id]={B_BRAND}"))
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .header("X-Actor", "b")
        .await
        .assert_see(B_BRAND_NAME);
}

#[laravel::test]
async fn a_uniqueness_rule_scoped_to_the_team_is_no_oracle() {
    let app = app();
    let validate = |number: &str| {
        app.post("/api/_xk/form/invoices/validate")
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", "a")
            .json(json!({"values": {"number": number}, "field": "number"}))
    };
    validate("A-0003")
        .await
        .assert_status(200)
        .assert_see("This number is already used.");
    let other_team = validate("B-0002").await;
    let free = validate("Z-9999").await;
    assert_same_answer(&other_team, &free);
    assert_no_leak(&other_team, B_MARKERS);
}

#[laravel::test]
async fn generators_reach_only_the_actors_records() {
    let app = app();
    let generate = |id: i64| {
        app.post("/api/_xk/form/invoices/generate/slug")
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", "a")
            .json(json!({"values": {"name": "Alpha invoice"}, "key": id}))
    };
    let own = generate(1).await;
    own.assert_status(200);
    assert_eq!(own.json(), json!({"value": "alpha-invoice"}));
    assert_eq!(own.header("cache-control"), Some("no-store"));
    let (denied, unknown) = denied_and_unknown(generate).await;
    assert_denied_as_unknown(&denied, &unknown, 404);
}

#[laravel::test]
async fn generate_calls_outside_the_contract_are_refused() {
    let app = app();
    let call = |name: &str, body: Value| {
        app.post(format!("/api/_xk/form/invoices/generate/{name}"))
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", "a")
            .json(body)
    };
    call("slug", json!({"values": {"name": "New one"}}))
        .await
        .assert_status(200)
        .assert_see("new-one");
    // A field without a generator, or that the form does not have, is an unknown generator.
    call("name", json!({"values": {}})).await.assert_status(404);
    call("nope", json!({"values": {}})).await.assert_status(404);
    // A key that is not a key is an unknown record; another body shape is a 400.
    call("slug", json!({"values": {}, "key": {"id": 1}}))
        .await
        .assert_status(404);
    let malformed = call("slug", json!({"values": {}, "field": "slug"})).await;
    malformed.assert_status(400);
    assert_no_leak(&malformed, &["slug"]);
    app.post("/api/_xk/form/invoices/generate/slug")
        .header("Accept", "application/json")
        .header("X-Actor", "a")
        .json(json!({"values": {}}))
        .await
        .assert_status(400);
}

#[laravel::test]
async fn generated_values_are_not_stored_and_must_fit() {
    let app = app();
    let call = |name: &str, body: Value| {
        app.post(format!("/api/_xk/form/invoices/generate/{name}"))
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", "a")
            .json(body)
    };
    let pin = call("pin", json!({"values": {}})).await;
    pin.assert_status(200);
    assert_eq!(pin.header("cache-control"), Some("no-store"));
    // A slug over the field's maxLength (40) is the generator's bug: nothing is sent.
    let long = call("slug", json!({"values": {"name": "x".repeat(41)}})).await;
    long.assert_status(500);
    assert_no_leak(&long, &["xxxxxxxxxx"]);
}

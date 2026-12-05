//! Spec 0.3.0-alpha.2 (D39, D40, D48, D50, D51, D52) against laravel-rust 0.2 itself: row and
//! global action calls and their answers per client, table queries per client class, rate
//! limits on plain-JSON calls, named error bags, and the spec's `access/reorder-invalid` and
//! `access/rate-limited-submit` cases.

#[path = "../../xitekit-core/tests/support/mod.rs"]
mod support;

use laravel::Application;
use laravel::http::{Request, StatusCode};
use laravel::inertia::{self, Props, RootPage};
use laravel::routing::{Params, Router};
use laravel::testing::{MakesHttpRequests, TestRequest};
use laravel::view::Html;
use serde_json::{Value, json};
use xitekit_core::{
    Column, Command, CommandKind, CommandResponse, CommandScope, Filter, Form, Layout, Page,
    SharedProps, Table, TableData, TableQuery, auth,
};
use xitekit_laravel_rust::{Answer, FormValues, PageForm, Refusal};

/// The asset version of this app, which has no build (D30).
const ASSET_VERSION: &str = "";

/// A synthetic password that must never come back.
const SUBMITTED: &str = "Synthetic-Old-4821";

const ITEMS: &str = "/items";

fn fixture(rel: &str) -> Value {
    support::read_json(&support::spec_dir().join("fixtures").join(rel))
}

struct Shares;

impl inertia::Middleware for Shares {
    async fn share(&self, _request: &Request) -> laravel::Result<Props> {
        let mut shared = SharedProps::guest("en");
        shared.layout = Some(Layout::app());
        Ok(xitekit_laravel_rust::share(&shared))
    }

    fn root_view(&self, page: &RootPage<'_>) -> laravel::Result<Html> {
        Ok(Html::raw(page.body().into_string()))
    }
}

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_errors(|errors, _| {
            xitekit_laravel_rust::page_form_errors(errors);
            xitekit_laravel_rust::table_query_errors(errors);
            xitekit_laravel_rust::command_errors(errors);
            xitekit_laravel_rust::json_call_errors(errors);
        })
        .with_middleware(|middleware, _| {
            middleware.replace(xitekit_laravel_rust::trim_strings());
            middleware.append(xitekit_laravel_rust::IgnoreErrorBag);
            middleware.web(|web| {
                web.append(xitekit_laravel_rust::DropHeadProp::default());
                web.append(inertia::middleware(Shares));
            });
        })
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create()
}

fn inertia(request: TestRequest) -> TestRequest {
    request
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", ASSET_VERSION)
        .header("X-Requested-With", "XMLHttpRequest")
}

fn plain_json(request: TestRequest) -> TestRequest {
    request
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
}

/// A table with a row and a global `archive` (D39: one key in two scopes), a row-only
/// `publish`, and global commands that refuse.
fn items() -> Table {
    let global = |key: &str| Command::new(key, CommandScope::Global, CommandKind::Action);
    Table::new("items")
        .title("Items")
        .endpoint("/_xk/table/items")
        .column(Column::text("name").title("Name"))
        .filter(Filter::date_range("updatedAt").title("Updated"))
        .command(Command::row_action("archive", "Archive"))
        .command(global("archive").title("Archive all"))
        .command(Command::row_action("publish", "Publish"))
        .command(global("mark-paid").title("Mark paid"))
        .command(global("busy").title("Busy"))
        .command(global("slow").title("Slow"))
        .command(global("locked").title("Locked"))
}

async fn button(Params(key): Params<String>, mut request: Request) -> laravel::Result<Answer> {
    let table = items();
    let call = xitekit_laravel_rust::button_request(&mut request, &table, &key, ITEMS).await?;
    let refuse = |refusal| {
        Err(xitekit_laravel_rust::command_refusal(
            &request, &key, refusal, ITEMS,
        ))
    };
    match key.as_str() {
        "mark-paid" => refuse(Refusal::Invalid(
            "Only open invoices can be marked as paid.".into(),
        )),
        "busy" => refuse(Refusal::Conflict("Someone else is editing.".into())),
        "slow" => refuse(Refusal::TooManyAttempts {
            message: "Too Many Attempts.".into(),
            retry_after: 30,
        }),
        "locked" => refuse(Refusal::Forbidden),
        _ if call.row_key == Some(9.into()) => refuse(Refusal::NotFound),
        _ => {
            let scope = match call.target {
                xitekit_core::ButtonTarget::Row(_) => "row",
                _ => "global",
            };
            let answer = CommandResponse::new()
                .redirect(format!("/done/{scope}/{}", call.target.command().key));
            let answer = if key == "publish" {
                CommandResponse::new()
            } else {
                answer
            };
            Ok(xitekit_laravel_rust::command_answer(
                &request, answer, ITEMS,
            ))
        }
    }
}

async fn items_page(request: Request) -> laravel::Result<inertia::Page> {
    let table = items();
    let query = xitekit_laravel_rust::table_query(&request, &table)?;
    let page = Page::table(table, TableData::new(Vec::new(), query.meta(0))).filter_errors(&query);
    Ok(xitekit_laravel_rust::render(page))
}

#[laravel::input]
#[validate(anyone)]
struct ChangePassword {
    #[validate(required)]
    current_password: String,
    #[validate(required)]
    password: String,
}

/// `access/rate-limited-submit`: one attempt a minute (one synthetic key for the actor), then
/// the validation.
async fn change_password(mut request: Request) -> laravel::Result<laravel::http::Redirect> {
    use laravel::rate_limit::{self, Limit};
    rate_limit::attempt("rate-limited-submit:member", Limit::per_minute(1)).await??;
    request.load_input().await?;
    let input: ChangePassword = request.validate().await?;
    let _ = (input.current_password, input.password);
    Ok(laravel::http::Redirect::to("/profile/password"))
}

fn password_form() -> Form {
    auth::profile_password()
}

fn routes(route: &mut Router) {
    route.get(ITEMS, items_page);
    route.post("/_xk/table/items/buttons/{key}", button);
    route.post(
        "/_xk/table/items/widget",
        async |request: Request| -> laravel::Result<StatusCode> {
            use laravel::rate_limit::{self, Limit};
            let _ = request;
            rate_limit::attempt("widget-call", Limit::per_minute(1)).await??;
            Ok(StatusCode::NO_CONTENT)
        },
    );
    route.get("/profile/password", async || {
        xitekit_laravel_rust::render(Page::form(password_form()))
    });
    route
        .middleware(FormValues)
        .middleware(
            PageForm::new("/profile/password")
                .on_throttle("current_password", xitekit_laravel_rust::throttle_message),
        )
        .group(|route| {
            route.post("/_xk/profile/password", change_password);
        });
}

/// D39: `buttons/{key}` resolves by the body; D40: a JSON client gets `buttonResponse`, 422,
/// 409, 429 or `{message}` 403 / 404, never a redirect.
#[laravel::test]
async fn button_calls_route_by_body_and_answer_json_clients_d39_d40() {
    let app = app();
    let post = |key: &str, body: Value| {
        plain_json(app.post(format!("/_xk/table/items/buttons/{key}"))).json(body)
    };

    let row = post(
        "archive",
        json!({"rowKey": 1, "return": "/items?page=2", "x": 1}),
    )
    .await;
    row.assert_ok()
        .assert_exact_json(json!({"redirect": "/done/row/archive"}));
    support::assert_valid("command", Some("buttonResponse"), &row.json());
    post("archive", json!({}))
        .await
        .assert_ok()
        .assert_exact_json(json!({"redirect": "/done/global/archive"}));
    // A `rowKey` for a key with only a global command is ignored.
    post("mark-paid", json!({"rowKey": 1}))
        .await
        .assert_status(422)
        .assert_exact_json(fixture("validation-error/valid/command-key.json"));
    // Only a row command has the key and no `rowKey`: 422 `rowKey`.
    let missing = post("publish", json!({})).await;
    missing.assert_status(422);
    assert_eq!(
        missing.json()["errors"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        ["rowKey"]
    );
    post("publish", json!({"rowKey": "../x"}))
        .await
        .assert_status(422);
    post("publish", json!([1])).await.assert_status(422);
    post("publish", json!({"rowKey": 2}))
        .await
        .assert_ok()
        .assert_exact_json(json!({}));
    for (key, body) in [
        ("nope", json!({})),
        ("nope", json!({"rowKey": 1})),
        ("archive", json!({"rowKey": 9})),
    ] {
        post(key, body)
            .await
            .assert_status(404)
            .assert_exact_json(json!({"message": "Not Found"}));
    }
    let busy = post("busy", json!({})).await;
    busy.assert_status(409)
        .assert_exact_json(json!({"message": "Someone else is editing."}));
    let slow = post("slow", json!({})).await;
    slow.assert_status(429);
    assert_eq!(slow.header("retry-after"), Some("30"));
    support::assert_valid("common", Some("errorBody"), &slow.json());
    post("locked", json!({})).await.assert_status(403);
    // A document request is the 400 of D24.
    app.post("/_xk/table/items/buttons/archive")
        .json(json!({}))
        .await
        .assert_status(400);
}

/// D40: an Inertia visit gets 303 to the table page (the body's `return` when it is that page,
/// never another path or the `Referer`), a refusal the user must read the same 303 with the
/// message in the next visit's `props.errors` under the command key, and 403 / 404 as plain
/// JSON.
#[laravel::test]
async fn button_calls_answer_inertia_visits_d40() {
    let app = app();
    let post = |key: &str, body: Value| {
        inertia(app.post(format!("/_xk/table/items/buttons/{key}")))
            .header("Referer", "https://evil.example/")
            .json(body)
    };
    // The handler's own `redirect` wins.
    let done = post("archive", json!({"rowKey": 1, "return": "/items?page=2"})).await;
    done.assert_status(303);
    assert_eq!(done.header("location"), Some("/done/row/archive"));
    for (body, location) in [
        (
            json!({"rowKey": 1, "return": "/items?page=2&sort=-name"}),
            "/items?page=2&sort=-name",
        ),
        (json!({"rowKey": 1, "return": "/admin/users"}), "/items"),
        (
            json!({"rowKey": 1, "return": "https://evil.example/items"}),
            "/items",
        ),
        (
            json!({"rowKey": 1, "return": "//evil.example/items"}),
            "/items",
        ),
        (json!({"rowKey": 1}), "/items"),
    ] {
        let answer = post("publish", body.clone()).await;
        answer.assert_status(303);
        assert_eq!(answer.header("location"), Some(location), "{body}");
    }
    // A refusal: 303 back, no `Retry-After`, the message under the command key.
    for (key, message) in [
        ("mark-paid", "Only open invoices can be marked as paid."),
        ("busy", "Someone else is editing."),
        ("slow", "Too Many Attempts."),
    ] {
        let refused = post(key, json!({"return": "/items?page=3"})).await;
        refused.assert_status(303);
        assert_eq!(refused.header("location"), Some("/items?page=3"), "{key}");
        assert!(refused.header("retry-after").is_none(), "{key}");
        // A client asking for a named error bag still gets `errors` flat (D51).
        let next = inertia(app.get("/items?page=3"))
            .header("X-Inertia-Error-Bag", "actions")
            .with_cookies_from(&refused)
            .await;
        next.assert_ok();
        let page = next.json();
        support::assert_valid("page", None, &page);
        assert_eq!(page["props"]["errors"], json!({key: message}), "{key}");
    }
    let missing = post("publish", json!({"return": "/items"})).await;
    missing.assert_status(303);
    let next = inertia(app.get("/items"))
        .with_cookies_from(&missing)
        .await
        .json();
    assert_eq!(
        next["props"]["errors"],
        json!({"publish": "The row is missing or invalid."})
    );
    // 403 and 404: plain JSON, never a page or a redirect.
    for (key, body, status) in [
        ("locked", json!({}), 403),
        ("nope", json!({}), 404),
        ("archive", json!({"rowKey": 9}), 404),
    ] {
        let answer = post(key, body).await;
        answer.assert_status(status);
        assert!(answer.header("location").is_none());
        support::assert_valid("common", Some("errorBody"), &answer.json());
    }
}

/// D48: a bad filter on an Inertia visit, full or partial, or a document request renders the
/// page with `props.errors`; a plain-JSON client gets the 422 of S9.
#[laravel::test]
async fn table_queries_answer_by_client_class_d48() {
    let app = app();
    let url = "/items?filter[updatedAt][from]=2026-13-45";
    let full = inertia(app.get(url)).await;
    full.assert_ok();
    let page = full.json();
    support::assert_valid("page", None, &page);
    assert_eq!(
        page["props"]["errors"],
        json!({"filter.updatedAt.from": "Updated: invalid value."})
    );
    assert_eq!(page["props"]["data"]["meta"]["filters"], json!({}));
    let partial = inertia(app.get(url))
        .header("X-Inertia-Partial-Component", "Xitekit")
        .header("X-Inertia-Partial-Data", "data")
        .await;
    partial.assert_ok();
    let partial = partial.json();
    let expected = fixture("page/valid/partial-data-with-filter-errors.json");
    assert_eq!(
        partial["props"]["errors"],
        json!({"filter.updatedAt.from": "Updated: invalid value."})
    );
    let keys = |page: &Value| {
        page["props"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(keys(&partial), keys(&expected));
    app.get(url).await.assert_ok();
    plain_json(app.get(url))
        .await
        .assert_status(422)
        .assert_exact_json(
            json!({"errors": {"filter.updatedAt.from": ["Updated: invalid value."]}}),
        );
    // The next visit has no errors: nothing was flashed.
    let clean = inertia(app.get("/items")).await.json();
    assert_eq!(clean["props"]["errors"], json!({}));
    // The same rule the core parser follows.
    let query = TableQuery::parse_visit(&items(), "filter[updatedAt][from]=2026-13-45");
    assert!(query.filters.is_empty());
}

/// D50: a rate-limited plain-JSON call is 429 with `Retry-After` and `{message}`, whatever its
/// `Accept`.
#[laravel::test]
async fn rate_limited_json_calls_answer_429_d50() {
    let app = app();
    let call = || {
        app.post("/_xk/table/items/widget")
            .header("X-Xitekit", "1")
            .json(json!({}))
    };
    call().await.assert_status(204);
    let limited = call().await;
    limited.assert_status(429);
    let retry: u64 = limited.header("retry-after").unwrap().parse().unwrap();
    assert!((1..=60).contains(&retry), "{retry}");
    limited.assert_exact_json(json!({"message": "Too Many Attempts."}));
}

/// `access/rate-limited-submit` (D26, D47, D50): `profile.password` throttled under
/// `current_password`; the Inertia submit gets 303 without `Retry-After`, the next visit the
/// message under the declared key; the JSON client 429 with `Retry-After: 60`.
#[laravel::test]
async fn rate_limited_submit_case() {
    let app = app();
    let steps = fixture("access/rate-limited-submit/request.json")["steps"].clone();
    let expected =
        fixture("access/rate-limited-submit/expected.member.protocol.json")["steps"].clone();
    let mut last: Option<laravel::testing::TestResponse> = None;
    for (step, answer) in steps
        .as_array()
        .unwrap()
        .iter()
        .zip(expected.as_array().unwrap())
    {
        let id = step["id"].as_str().unwrap();
        assert_eq!(answer["id"], id);
        let url = step["url"].as_str().unwrap();
        let mut request = match step["method"].as_str().unwrap() {
            "GET" => app.get(url),
            _ => app.post(url).json(step["body"].clone()),
        };
        let headers = step["headers"].as_object().unwrap();
        if headers.contains_key("X-Inertia") {
            request = inertia(request);
        }
        for (name, value) in headers {
            if name != "X-Inertia" {
                request = request.header(name.as_str(), value.as_str().unwrap());
            }
        }
        if let Some(previous) = &last {
            request = request.with_cookies_from(previous);
        }
        let response = request.await;
        let status = u16::try_from(answer["status"].as_u64().unwrap()).unwrap();
        assert_eq!(response.status().as_u16(), status, "{id}");
        if let Some(location) = answer["location"].as_str() {
            assert_eq!(response.header("location"), Some(location), "{id}");
        }
        for (name, value) in answer["headers"].as_object().into_iter().flatten() {
            assert_eq!(
                response.header(name.as_str()),
                value.as_str(),
                "{id} {name}"
            );
        }
        assert!(!response.text().contains(SUBMITTED), "{id}");
        if status == 200 {
            let page = response.json();
            support::assert_valid("page", None, &page);
            let keys = |errors: &Value| {
                errors
                    .as_object()
                    .unwrap()
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                keys(&page["props"]["errors"]),
                keys(&answer["body"]["props"]["errors"]),
                "{id}"
            );
        }
        last = Some(response);
    }
}

/// D52 with the spec's `access/reorder-invalid`: a broken body is 400 `{message}` before the
/// table, the scope and the ability; `[1, "1"]` is one of them.
#[laravel::test]
async fn reorder_invalid_case_d52() {
    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_routing(|routing, _| {
            routing.api(|route| {
                route.post(
                    "/_xk/table/items/reorder",
                    async |mut request: Request| -> laravel::Result<StatusCode> {
                        let case = |name: &str| fixture(&format!("access/reorder-invalid/{name}"));
                        let actors = case("actor.json");
                        let actor = &actors[request.header("X-Test-Actor").unwrap_or_default()];
                        let abilities: Vec<&str> = actor["abilities"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .filter_map(Value::as_str)
                            .collect();
                        let table = Table::new("items").endpoint("/_xk/table/items").column(Column::text("name")).sortable_rows();
                        let reorder = xitekit_laravel_rust::reorder_request(&mut request, &table).await?;
                        // Items 1, 2 and 5 are team 10's, the actors' team.
                        let in_scope = |key: &xitekit_core::Key| matches!(key, xitekit_core::Key::Int(id) if [1, 2, 5].contains(&id.get()));
                        if !reorder.keys().iter().all(in_scope) {
                            return Err(xitekit_laravel_rust::not_found());
                        }
                        if !abilities.contains(&"items.reorder") {
                            return Err(xitekit_laravel_rust::forbidden());
                        }
                        Ok(StatusCode::NO_CONTENT)
                    },
                );
                route.post(
                    "/_xk/table/fixed/reorder",
                    async |mut request: Request| -> laravel::Result<StatusCode> {
                        let table = Table::new("fixed").endpoint("/_xk/table/fixed").column(Column::text("name"));
                        xitekit_laravel_rust::reorder_request(&mut request, &table).await?;
                        Ok(StatusCode::NO_CONTENT)
                    },
                );
            });
        })
        .create();
    let steps = fixture("access/reorder-invalid/request.json")["steps"].clone();
    for actor in ["admin", "manager", "readonly"] {
        let expected = fixture(&format!(
            "access/reorder-invalid/expected.{actor}.protocol.json"
        ))["steps"]
            .clone();
        for (step, answer) in steps
            .as_array()
            .unwrap()
            .iter()
            .zip(expected.as_array().unwrap())
        {
            let id = step["id"].as_str().unwrap();
            let mut request = app
                .post(format!("/api{}", step["url"].as_str().unwrap()))
                .header("X-Test-Actor", actor)
                .json(step["body"].clone());
            match step["headers"].as_object() {
                Some(headers) => {
                    for (name, value) in headers {
                        request = request.header(name.as_str(), value.as_str().unwrap());
                    }
                }
                None => request = plain_json(request),
            }
            let response = request.await;
            let status = u16::try_from(answer["status"].as_u64().unwrap()).unwrap();
            assert_eq!(response.status().as_u16(), status, "{actor} {id}");
            if status == 400 && answer["body"].is_object() {
                support::assert_valid("common", Some("errorBody"), &response.json());
            }
        }
    }
    // The body is read before the table's `sortableRows`: a broken body is 400 there too, a
    // good one 404.
    let post = |body: Value| plain_json(app.post("/api/_xk/table/fixed/reorder")).json(body);
    post(json!({"op": "sideways", "key": 1}))
        .await
        .assert_status(400);
    post(json!({"op": "up", "key": 1})).await.assert_status(404);
}

/// D51: `current_password` of the preset carries `autocomplete: current-password`.
#[test]
fn current_password_autocomplete_d51() {
    let form = serde_json::to_value(password_form()).unwrap();
    let field = form["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field["name"] == "current_password")
        .unwrap();
    assert_eq!(field["autocomplete"], "current-password");
}

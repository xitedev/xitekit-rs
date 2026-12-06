//! Spec 0.3.0-alpha.2 (D26, D30, D33, D34, D50, D52) against laravel-rust 0.2 itself: requests go
//! through the framework's middleware, routing and error handling, and the tests act as
//! Inertia clients (`X-Inertia-Version` on every Inertia `GET`, D30; this app has no build, so
//! its version is `""`).

#[path = "../../xitekit-core/tests/support/mod.rs"]
mod support;

use laravel::Application;
use laravel::http::{Json, Request, StatusCode};
use laravel::inertia::{self, Props, RootPage};
use laravel::routing::Router;
use laravel::testing::{MakesHttpRequests, TestRequest};
use laravel::validation::Valid;
use laravel::view::Html;
use serde_json::{Value, json};
use xitekit_core::{
    Column, Field, Layout, Page, ReorderRequest, Row, SharedProps, Table, TableData, TableMeta,
    ValidationError, auth,
};
use xitekit_laravel_rust::{FormValues, PageForm};

/// The asset version of this app, which has no build (D30).
const ASSET_VERSION: &str = "";

/// A synthetic password that must never come back.
const SUBMITTED: &str = "Synthetic-Pass-7302";

fn fixture(rel: &str) -> Value {
    support::read_json(&support::spec_dir().join("fixtures").join(rel))
}

/// Guest shared props in the shape of the spec's auth page fixtures.
struct Shares;

impl inertia::Middleware for Shares {
    async fn share(&self, _request: &Request) -> laravel::Result<Props> {
        let mut shared = SharedProps::guest("en");
        shared.layout = Some(Layout::guest().show_locale_switcher(true));
        Ok(xitekit_laravel_rust::share(&shared))
    }

    fn root_view(&self, page: &RootPage<'_>) -> laravel::Result<Html> {
        Ok(Html::raw(page.body().into_string()))
    }
}

fn app(routes: fn(&mut Router)) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_errors(|errors, _| {
            xitekit_laravel_rust::page_form_errors(errors);
            xitekit_laravel_rust::json_call_errors(errors);
        })
        .with_middleware(|middleware, _| {
            middleware.replace(xitekit_laravel_rust::trim_strings());
            middleware.web(|web| {
                web.append(xitekit_laravel_rust::DropHeadProp::default());
                web.append(inertia::middleware(Shares));
            });
        })
        .with_routing(move |routing, _| {
            routing.web(routes);
        })
        .create()
}

/// An Inertia `GET` (or any visit) as the client sends it (D30).
fn inertia(request: TestRequest) -> TestRequest {
    request
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", ASSET_VERSION)
        .header("X-Requested-With", "XMLHttpRequest")
}

/// A partial reload of `props` (`only: [...]`).
fn partial(request: TestRequest, props: &str) -> TestRequest {
    inertia(request)
        .header("X-Inertia-Partial-Component", "Xitekit")
        .header("X-Inertia-Partial-Data", props)
}

fn items() -> Table {
    let none: &[&str] = &[];
    Table::new("items")
        .endpoint("/_xk/table/items")
        .column(Column::text("name").title("Name"))
        .column(Column::text("cost").can("items.cost"))
        .authorize(none)
}

fn rows() -> TableData {
    TableData::new(
        vec![
            Row::new(1)
                .cell("name", xitekit_core::Cell::new("Alpha"))
                .cell("cost", xitekit_core::Cell::new("SECRET")),
        ],
        TableMeta::paginate(1, 25, 1),
    )
}

#[laravel::input]
#[validate(anyone)]
struct Login {
    #[validate(required, email)]
    email: String,
    #[validate(required)]
    password: String,
}

/// One submit a minute per email (synthetic key): the second answers `TooManyAttempts`.
async fn submit_throttled(Valid(login): Valid<Login>) -> laravel::Result<laravel::http::Redirect> {
    use laravel::rate_limit::{self, Limit};
    let _ = login.password;
    rate_limit::attempt(&format!("d26-login:{}", login.email), Limit::per_minute(1)).await??;
    Ok(laravel::http::Redirect::to("/dashboard"))
}

async fn submit_invalid() -> laravel::Result<Json<Value>> {
    Err(xitekit_laravel_rust::invalid(
        &ValidationError::new().error("name", "The name is wrong."),
    ))
}

fn routes(route: &mut Router) {
    route.get("/login", async || {
        let links = auth::AuthLinks::new()
            .forgot("/forgot-password")
            .register("/register");
        xitekit_laravel_rust::render(Page::form(auth::login().links(links)))
    });
    route.get("/items", async || {
        xitekit_laravel_rust::render(Page::table(items(), rows()))
    });
    route.get("/flagged", async || {
        let page = Page::table(items(), rows())
            .errors([("filter.status".to_owned(), "Pick a status.".to_owned())].into());
        xitekit_laravel_rust::render(page)
    });
    route.get("/contact", async || {
        // An error under a field that is not sent (gated off) never reaches the client.
        let form = xitekit_core::Form::new("contact", "/_xk/form/contact")
            .field(Field::text("name").label("Name"))
            .field(Field::text("secret").label("Secret").visible_if(false));
        let page = Page::form(form).errors(
            [
                ("name".to_owned(), "The name is wrong.".to_owned()),
                ("secret".to_owned(), "SECRET".to_owned()),
            ]
            .into(),
        );
        xitekit_laravel_rust::render(page)
    });
    route
        .middleware(FormValues)
        .middleware(PageForm::new("/login"))
        .group(|route| {
            route.post(auth::LOGIN, submit_throttled);
        });
    route
        .middleware(FormValues)
        .middleware(PageForm::new("/items"))
        .group(|route| {
            route.post("/_xk/form/items", submit_invalid);
        });
}

/// D26, D27: the visit after a throttled Inertia login has the shape of
/// `page/valid/auth-login-throttled.json`: one message under `email`, the password empty, no
/// password anywhere; only the message text, the version and the kept email (this adapter
/// flashes no input) differ. The 303 carries no `Retry-After`; a JSON client gets 429 with it.
#[laravel::test]
async fn throttled_login_answers_follow_d26() {
    let app = app(routes);
    let body = json!({"values": {"email": "user@example.test", "password": SUBMITTED}});
    let submit = || inertia(app.post(auth::LOGIN)).json(body.clone());
    submit().await.assert_status(303);
    let throttled = submit().await;
    throttled.assert_status(303);
    assert_eq!(throttled.header("location"), Some("/login"));
    assert!(throttled.header("retry-after").is_none());
    assert!(!throttled.text().contains(SUBMITTED));

    let shown = inertia(app.get("/login"))
        .with_cookies_from(&throttled)
        .await;
    shown.assert_ok();
    assert!(!shown.text().contains(SUBMITTED));
    let mut page = shown.json();
    support::assert_valid("page", None, &page);
    let errors = page["props"]["errors"].as_object().unwrap();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(
        errors["email"],
        xitekit_laravel_rust::throttle_message(60),
        "the default message"
    );
    let mut expected = fixture("page/valid/auth-login-throttled.json");
    expected["props"]["errors"]["email"] = errors["email"].clone();
    expected["props"]["schema"]["values"]["email"] = json!("");
    expected["version"] = json!(ASSET_VERSION);
    // laravel-rust lists the shared prop names in the envelope (a protocol key the page schema
    // allows); the props themselves are compared whole.
    page.as_object_mut().unwrap().remove("sharedProps");
    // Every xitekit page is encrypted in the browser history (XIT-154).
    expected["encryptHistory"] = json!(true);
    assert_eq!(page, expected);

    // A JSON client: 429, `Retry-After` whole seconds, exactly `{message}`.
    let json_client = || {
        app.post(auth::LOGIN)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .json(json!({"values": {"email": "json@example.test", "password": SUBMITTED}}))
    };
    json_client().await.assert_ok();
    let limited = json_client().await;
    limited.assert_status(429);
    let retry: u64 = limited.header("retry-after").unwrap().parse().unwrap();
    assert!((1..=60).contains(&retry), "{retry}");
    let body = limited.json();
    assert_eq!(body.as_object().unwrap().len(), 1, "{body}");
    support::assert_valid("common", Some("errorBody"), &body);
    assert!(!limited.text().contains(SUBMITTED));
}

/// D33: every Inertia answer of a xitekit page carries `errors`, partial reloads included:
/// `{}` without errors, the page's own bag, or the bag of a failed submit, never left out and
/// never replaced by `{}`. The partial answer has the shape of
/// `page/valid/partial-data-with-errors.json`.
#[laravel::test]
async fn every_inertia_answer_carries_errors_d33() {
    let app = app(routes);
    let keys = |page: &Value| -> std::collections::BTreeSet<String> {
        page["props"].as_object().unwrap().keys().cloned().collect()
    };
    let set = |names: &[&str]| -> std::collections::BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    };

    let full = inertia(app.get("/items")).await;
    full.assert_ok();
    let full = full.json();
    support::assert_valid("page", None, &full);
    assert_eq!(full["props"]["errors"], json!({}));

    // `only: ["data"]`: `data` and `errors`, `{}`.
    let reload = partial(app.get("/items"), "data").await;
    reload.assert_ok();
    let reload = reload.json();
    let expected = fixture("page/valid/partial-data-with-errors.json");
    assert_eq!(keys(&reload), keys(&expected));
    assert_eq!(reload["props"]["errors"], json!({}));
    assert!(!reload.to_string().contains("SECRET"));
    support::assert_valid("page", None, &reload);
    support::assert_valid("page", Some("partialProps"), &reload["props"]);
    let props: xitekit_core::PartialProps =
        serde_json::from_value(reload["props"].clone()).unwrap();
    assert!(props.errors().is_empty());

    // `only: ["errors"]`: the bag alone.
    let reload = partial(app.get("/items"), "errors").await.json();
    assert_eq!(keys(&reload), set(&["errors"]));

    // A page with its own bag keeps it on a partial reload of `data` (an always-prop too).
    let full = inertia(app.get("/flagged")).await.json();
    assert_eq!(
        full["props"]["errors"],
        json!({"filter.status": "Pick a status."})
    );
    let reload = partial(app.get("/flagged"), "data").await.json();
    assert_eq!(keys(&reload), set(&["data", "errors"]));
    assert_eq!(
        reload["props"]["errors"],
        json!({"filter.status": "Pick a status."})
    );
    support::assert_valid("page", None, &reload);

    // Hidden = absent: the bag as sent leaves out the keys of fields that are not sent, on a
    // full visit and on a partial reload of the bag.
    for answer in [
        inertia(app.get("/contact")).await.json(),
        partial(app.get("/contact"), "errors").await.json(),
    ] {
        assert_eq!(
            answer["props"]["errors"],
            json!({"name": "The name is wrong."})
        );
        assert!(!answer.to_string().contains("SECRET"), "{answer}");
    }

    // The bag of a failed submit (303, D20) arrives in the next visit, a partial reload too.
    let failed = inertia(app.post("/_xk/form/items"))
        .json(json!({"values": {"name": "x"}}))
        .await;
    failed.assert_status(303);
    let reload = partial(app.get("/items"), "data")
        .with_cookies_from(&failed)
        .await
        .json();
    assert_eq!(
        reload["props"]["errors"],
        json!({"name": "The name is wrong."})
    );
    support::assert_valid("page", None, &reload);
}

/// A scope of the keys `in_scope` accepts.
struct Within<F>(F);

impl<F: Fn(&xitekit_core::Key) -> bool + Sync> xitekit_core::Scope for Within<F> {
    type Record = ();
    type Error = laravel::Error;

    async fn reach(&self, key: &xitekit_core::Key) -> laravel::Result<Option<()>> {
        Ok((self.0)(key).then_some(()))
    }
}

fn reorder_routes(route: &mut Router) {
    route.post(
        "/_xk/table/items/reorder",
        async |mut request: Request| -> laravel::Result<StatusCode> {
            let table = Table::new("items")
                .endpoint("/_xk/table/items")
                .column(Column::text("name"))
                .sort("position", ["position"])
                .sortable_rows_by("position");
            // The application's part (S9): the scope (404 in the helper), then ability (403),
            // then 204.
            let scope = Within(|key: &xitekit_core::Key| {
                matches!(key, xitekit_core::Key::Int(int) if (1..=4).contains(&int.get()))
            });
            let reorder =
                xitekit_laravel_rust::reorder_request(&mut request, &table, &scope).await?;
            let reorder = reorder.request();
            if matches!(reorder, ReorderRequest::Order(_)) && reorder.keys().contains(&4.into()) {
                return Err(xitekit_laravel_rust::forbidden());
            }
            Ok(StatusCode::NO_CONTENT)
        },
    );
    route.post(
        "/_xk/table/fixed/reorder",
        async |mut request: Request| -> laravel::Result<StatusCode> {
            let table = Table::new("fixed")
                .endpoint("/_xk/table/fixed")
                .column(Column::text("name"));
            let _ = xitekit_laravel_rust::reorder_request(
                &mut request,
                &table,
                &xitekit_core::NoRecords,
            )
            .await?;
            Ok(StatusCode::NO_CONTENT)
        },
    );
}

/// The spec's `access/reorder-policy` and `access/reorder-invalid` cases (the `X-Test-Case`
/// header) as an application would serve them: the table is the
/// one declared for the resource (`sortableRows` whatever the actor may do), the actor comes
/// from the test's `X-Test-Actor` header, the scope and the ability from the case's
/// `input.json` and `actor.json`, the rows' teams from its `seed.sql`.
fn reorder_policy_routes(route: &mut Router) {
    route.post(
        "/_xk/table/items/reorder",
        async |mut request: Request| -> laravel::Result<StatusCode> {
            let dir = request
                .header("X-Test-Case")
                .unwrap_or("access/reorder-policy")
                .to_owned();
            let case = |name: &str| fixture(&format!("{dir}/{name}"));
            let (input, actors) = (case("input.json"), case("actor.json"));
            let actor = &actors[request.header("X-Test-Actor").unwrap_or_default()];
            let abilities: Vec<&str> = actor["abilities"]
                .as_array()
                .expect("abilities")
                .iter()
                .filter_map(Value::as_str)
                .collect();
            // The case's table declares its order column as the default sort (D93).
            let order = input["table"]["sort"]["default"]
                .as_str()
                .expect("sort.default");
            let table = Table::new("items")
                .endpoint("/_xk/table/items")
                .column(Column::text("name"))
                .sort(order, [order])
                .sortable_rows_by("position");
            // 1. The actor scope (404 for the whole call, in the helper).
            let bypass = input["scope"]["bypass"].as_str().expect("bypass");
            let team = actor["attributes"]["team_id"].as_i64().expect("team_id");
            let seed = std::fs::read_to_string(
                support::spec_dir().join(format!("fixtures/{dir}/seed.sql")),
            )
            .expect("seed.sql");
            let team_of = |id: i64| {
                seed.lines()
                    .filter_map(|line| line.strip_prefix("INSERT INTO items "))
                    .filter_map(|line| line.split_once("VALUES ("))
                    .map(|(_, values)| values.split(", ").collect::<Vec<_>>())
                    .find(|values| values[0] == id.to_string())
                    .map(|values| values[1].parse::<i64>().expect("team_id"))
            };
            let in_scope = |key: &xitekit_core::Key| match key {
                xitekit_core::Key::Int(id) => team_of(id.get())
                    .is_some_and(|row_team| abilities.contains(&bypass) || row_team == team),
                _ => false,
            };
            let _ = xitekit_laravel_rust::reorder_request(&mut request, &table, &Within(in_scope))
                .await?;
            // 2. The reorder ability (403).
            let ability = input["table"]["reorder"]["ability"]
                .as_str()
                .expect("ability");
            if !abilities.contains(&ability) {
                return Err(xitekit_laravel_rust::forbidden());
            }
            // 3. Move the rows (not modelled here), 204.
            Ok(StatusCode::NO_CONTENT)
        },
    );
}

fn api_app(routes: fn(&mut Router)) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_routing(move |routing, _| {
            routing.api(routes);
        })
        .create()
}

/// D34: `reorder_request` reads the body in the spec's order (header 400, no `sortableRows`
/// 404, a body that is not a `reorderRequest` 400), and the handler then answers scope 404,
/// ability 403, success 204. Hostile keys never reach the handler.
#[laravel::test]
async fn reorder_requests_are_read_in_the_spec_order_d34() {
    let app = api_app(reorder_routes);
    let post = |url: &str, body: Value| {
        app.post(url)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .json(body)
    };
    let url = "/api/_xk/table/items/reorder";

    // D24: the header first, whatever the body and the table.
    for url in [url, "/api/_xk/table/fixed/reorder"] {
        for header in [None, Some("0"), Some("true"), Some("")] {
            let mut request = app
                .post(url)
                .header("Accept", "application/json")
                .json(json!({"op": "up", "key": 1}));
            if let Some(header) = header {
                request = request.header("X-Xitekit", header);
            }
            request.await.assert_status(400);
        }
    }
    // A table without `sortableRows` has no reorder target, checked after the body (D52).
    post(
        "/api/_xk/table/fixed/reorder",
        json!({"op": "up", "key": 1}),
    )
    .await
    .assert_status(404)
    .assert_exact_json(json!({"message": "Not Found"}));
    post(
        "/api/_xk/table/fixed/reorder",
        json!({"op": "sideways", "key": 1}),
    )
    .await
    .assert_status(400)
    .assert_exact_json(json!({"message": "The reorder request is invalid."}));

    // The spec's own requests (`access/reorder-policy`), and the S9 order behind them.
    post(url, json!({"op": "down", "key": 1}))
        .await
        .assert_status(204);
    post(url, json!({"op": "up", "key": 2}))
        .await
        .assert_status(204);
    post(url, json!({"op": "order", "keys": [3, 2, 1]}))
        .await
        .assert_status(204);
    post(url, json!({"op": "order", "keys": [3, 9, 1]}))
        .await
        .assert_status(404);
    post(url, json!({"op": "order", "keys": [3, 4, 1]}))
        .await
        .assert_status(403);

    // Not a reorder request: 400 `{message}`, nothing reaches the handler.
    let long = "k".repeat(192);
    let many: Vec<Value> = (0..=xitekit_core::MAX_REORDER_KEYS)
        .map(|i| json!(i))
        .collect();
    for hostile in [
        json!({"op": "move", "key": 1, "after": 3}),
        json!({"op": "order", "keys": [5]}),
        json!({"op": "up", "key": 2, "keys": [1, 2]}),
        json!({"op": "order", "keys": [1, 1]}),
        json!({"op": "order", "keys": [1, "1"]}),
        json!({"op": "order", "keys": many}),
        json!({"op": "up", "key": "../1"}),
        json!({"op": "up", "key": "a\\b"}),
        json!({"op": "up", "key": ".."}),
        json!({"op": "up", "key": long}),
        json!({"op": "up", "key": 9_007_199_254_740_992_i64}),
        json!({"op": "up", "key": null}),
        json!([1, 2]),
    ] {
        let response = post(url, hostile.clone()).await;
        response.assert_status(400);
        let body = response.json();
        support::assert_valid("common", Some("errorBody"), &body);
        assert!(!body.to_string().contains(".."), "{hostile}: {body}");
    }
    // Numbers a JSON builder cannot write, sent as raw bodies: the same 400 `{message}`, never
    // the framework's 422 validation body (`1e400` does not fit its input layer).
    for raw in [
        r#"{"op":"up","key":1e400}"#,
        r#"{"op":"up","key":-1e400}"#,
        r#"{"op":"order","keys":[1,1e400]}"#,
        r#"{"op":"up","key":1.0}"#,
        r#"{"op":"up","key":1.5}"#,
        r#"{"op":"up","key":18446744073709551616}"#,
    ] {
        let response = app
            .post(url)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("Content-Type", "application/json")
            .body(raw)
            .await;
        response.assert_status(400);
        let body = response.json();
        assert_eq!(
            body,
            json!({"message": "The reorder request is invalid."}),
            "{raw}"
        );
        support::assert_valid("common", Some("errorBody"), &body);
    }
    // A body that is not JSON.
    app.post(url)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .header("Content-Type", "application/json")
        .body("{\"op\": ")
        .await
        .assert_status(400);
}

/// D34 and D52 with the spec's `access/reorder-policy` and `access/reorder-invalid`: every
/// actor's steps answer the statuses (and the `{message}` shape of a 400) of its
/// `expected.<actor>.protocol.json`. The `readonly` actor (no reorder ability) gets 403 on
/// in-scope keys, so `reorder_request` must not answer 404 for a table that is sortable for the
/// resource; a forged key outside the scope is still 404 before the ability; a broken body is
/// 400 before both.
#[laravel::test]
async fn reorder_statuses_follow_the_spec_cases_d34_d52() {
    let app = api_app(reorder_policy_routes);
    for dir in ["access/reorder-policy", "access/reorder-invalid"] {
        let steps = fixture(&format!("{dir}/request.json"))["steps"].clone();
        let case = fixture(&format!("{dir}/case.json"));
        let actors = case["actors"].as_array().expect("actors");
        assert_eq!(actors.len(), 3);
        for actor in actors {
            let actor = actor.as_str().expect("actor");
            let expected =
                fixture(&format!("{dir}/expected.{actor}.protocol.json"))["steps"].clone();
            for (step, expected) in steps
                .as_array()
                .unwrap()
                .iter()
                .zip(expected.as_array().unwrap())
            {
                assert_eq!(step["id"], expected["id"]);
                assert_eq!(step["method"], "POST");
                let status = u16::try_from(expected["status"].as_u64().unwrap()).unwrap();
                let mut request = app
                    .post(format!("/api{}", step["url"].as_str().unwrap()))
                    .header("Accept", "application/json")
                    .header("X-Test-Actor", actor)
                    .header("X-Test-Case", dir);
                // A step that lists its own headers sends only those (`no-header`).
                if step.get("headers").is_none() {
                    request = request.header("X-Xitekit", "1");
                }
                let response = request.json(step["body"].clone()).await;
                let id = &step["id"];
                assert_eq!(response.status().as_u16(), status, "{dir} {actor} {id}");
                if status == 400 && expected.get("body").is_some() {
                    let body = response.json();
                    assert_eq!(
                        body.as_object().map(|body| body.keys().collect::<Vec<_>>()),
                        Some(vec![&"message".to_owned()]),
                        "{dir} {actor} {id}"
                    );
                    assert!(!body.to_string().contains(".."), "{body}");
                }
            }
        }
    }
}

/// `profile.password` of `access/rate-limited-submit`: one submit a minute (`maxAttempts: 1`,
/// `decaySeconds: 60`), counted before the input is read, so a failed submit counts too.
async fn change_password(request: Request) -> laravel::Result<Json<Value>> {
    use laravel::rate_limit::{self, Limit};
    let _ = request;
    rate_limit::attempt("profile.password:3", Limit::per_minute(1)).await??;
    Err(xitekit_laravel_rust::invalid(
        &ValidationError::new().error("password", "New password is required."),
    ))
}

fn password_routes(route: &mut Router) {
    route.get("/profile/password", async || {
        // The case's form: the preset with its own labels and rules (`input.json`).
        let password = |name: &str, autocomplete: &str, label: &str| {
            Field::input(xitekit_core::InputType::Password, name)
                .autocomplete(autocomplete)
                .label(label)
                .required()
                .trim(false)
        };
        let form = xitekit_core::Form::preset(
            xitekit_core::FormPreset::ProfilePassword,
            "profile.password",
            "/_xk/profile/password",
        )
        .title("Change password")
        .field(
            password("current_password", "current-password", "Current password").current_password(),
        )
        .field(password("password", "new-password", "New password").confirmation())
        .value("password_confirmation", "");
        xitekit_laravel_rust::render(Page::form(form))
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
    route.get(
        "/_xk/widget/limited",
        async || -> laravel::Result<Json<Value>> {
            use laravel::rate_limit::{self, Limit};
            rate_limit::attempt("widget.limited", Limit::per_minute(1)).await??;
            Ok(Json(json!({"data": []})))
        },
    );
}

/// D26, D27, D47, D50 with the spec's `access/rate-limited-submit`: the steps of
/// `request.json` answer the statuses, `Location`, `Retry-After` and `props.errors` of
/// `expected.member.protocol.json`; the JSON client gets exactly `{message}`, and the submitted
/// password never comes back.
#[laravel::test]
async fn rate_limited_submits_follow_the_spec_case_d50() {
    let dir = "access/rate-limited-submit";
    let app = app(password_routes);
    let steps = fixture(&format!("{dir}/request.json"))["steps"].clone();
    let expected = fixture(&format!("{dir}/expected.member.protocol.json"))["steps"].clone();
    let leak = "Synthetic-Old-4821";
    let mut cookies = None;
    for (step, expected) in steps
        .as_array()
        .unwrap()
        .iter()
        .zip(expected.as_array().unwrap())
    {
        let id = &step["id"];
        assert_eq!(id, &expected["id"]);
        let url = step["url"].as_str().unwrap();
        let mut request = if step["method"] == "GET" {
            app.get(url)
        } else {
            app.post(url)
        };
        let headers = step["headers"].as_object().unwrap();
        if headers.contains_key("X-Inertia") {
            request = inertia(request);
        }
        for (name, value) in headers {
            request = request.header(name.as_str(), value.as_str().unwrap());
        }
        if let Some(previous) = &cookies {
            request = request.with_cookies_from(previous);
        }
        if let Some(body) = step.get("body") {
            request = request.json(body.clone());
        }
        let response = request.await;
        assert_eq!(
            Value::from(response.status().as_u16()),
            expected["status"],
            "{id}"
        );
        assert!(!response.text().contains(leak), "{id}");
        if let Some(location) = expected.get("location") {
            assert_eq!(response.header("location"), location.as_str(), "{id}");
        }
        for (name, value) in expected
            .get("headers")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            assert_eq!(response.header(name), value.as_str(), "{id} {name}");
        }
        if let Some(body) = expected.get("body") {
            let page = response.json();
            support::assert_valid("page", None, &page);
            let errors = &page["props"]["errors"];
            let want = &body["props"]["errors"];
            assert_eq!(
                errors.as_object().unwrap().keys().collect::<Vec<_>>(),
                want.as_object().unwrap().keys().collect::<Vec<_>>(),
                "{id}"
            );
            if id != "after-throttled" {
                assert_eq!(errors, want, "{id}");
            }
            assert_eq!(page["props"]["schema"], body["props"]["schema"], "{id}");
        }
        if expected["status"] == 429 {
            let body = response.json();
            assert_eq!(body, json!({"message": "Too Many Attempts."}));
        }
        cookies = Some(response);
    }
}

/// D50: a plain-JSON call (`X-Xitekit: 1`) over a rate limit outside any page form gets `429`
/// with `Retry-After` and exactly `{message}`, even without `Accept: application/json`.
#[laravel::test]
async fn throttled_json_calls_answer_429_with_a_message_d50() {
    let app = app(password_routes);
    let call = || app.get("/_xk/widget/limited").header("X-Xitekit", "1");
    call().await.assert_ok();
    let limited = call().await;
    limited.assert_status(429);
    assert_eq!(limited.header("retry-after"), Some("60"));
    assert_eq!(limited.json(), json!({"message": "Too Many Attempts."}));
}

/// D70: a live validation with the record it belongs to. The handler loads the record in the
/// actor's scope (404), checks the ability (403), validates only what the save writes, and
/// lets record-aware rules (a unique SKU that ignores the record itself) see the stored values
/// of fields the actor cannot change.
fn validate_routes(route: &mut Router) {
    route.post(
        "/_xk/form/signup/validate",
        async |mut request: Request| -> laravel::Result<Json<xitekit_core::ValidateResponse>> {
            let live = xitekit_laravel_rust::validate_create_request(&mut request).await?;
            assert!(live.key.is_none());
            Ok(Json(xitekit_core::ValidateResponse::valid()))
        },
    );
    route.post(
        "/_xk/form/products/validate",
        async |mut request: Request| -> laravel::Result<Json<xitekit_core::ValidateResponse>> {
            use xitekit_core::{Field, Form, ValidateResponse, ValidationError};
            // Records: 1 (sku A-1, in scope), 2 (sku B-2, in scope, not editable), 3 (other team).
            let scope = Within(|key: &xitekit_core::Key| *key == 1.into() || *key == 2.into());
            let live = xitekit_laravel_rust::validate_request(&mut request, &scope).await?;
            let form = Form::new("products", "/_xk/form/products")
                .field(Field::text("sku"))
                .field(Field::text("owner").readonly_unless(false));
            let stored = match live.record().map(xitekit_core::Reached::key) {
                None => json!({"owner": "me"}),
                Some(key) if *key == 1.into() => json!({"sku": "A-1", "owner": "me"}),
                Some(_) => return Err(xitekit_laravel_rust::forbidden()),
            };
            let live = live.request();
            let Some(field) = live.target(&form) else {
                return Ok(Json(ValidateResponse::valid()));
            };
            let values = live.values_for_rules(&form, stored.as_object().expect("object"));
            let mut errors = ValidationError::new();
            let sku = values.get("sku").and_then(Value::as_str);
            let own_sku = stored.get("sku").and_then(Value::as_str);
            if field.name == "sku" && matches!(sku, Some("A-1" | "B-2")) && sku != own_sku {
                errors = errors.error("sku", "The SKU is taken.");
            }
            if values.get("owner") != Some(&json!("me")) {
                errors = errors.error("owner", "Must be me.");
            }
            Ok(Json(ValidateResponse::for_field(&live.field, &errors)))
        },
    );
}

#[laravel::test]
async fn live_validation_resolves_its_record_d70() {
    let app = api_app(validate_routes);
    let url = "/api/_xk/form/products/validate";
    let post = |body: Value| {
        app.post(url)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .json(body)
    };

    app.post(url)
        .header("Accept", "application/json")
        .json(json!({"values": {}, "field": "sku"}))
        .await
        .assert_status(400);
    post(json!({"values": {}, "field": "sku", "extra": true}))
        .await
        .assert_status(400)
        .assert_exact_json(json!({"message": "The validation request is invalid."}));
    for key in [
        json!({"id": 1}),
        json!(null),
        json!(".."),
        json!(""),
        json!(9_007_199_254_740_992_u64),
    ] {
        post(json!({"values": {}, "field": "sku", "key": key}))
            .await
            .assert_status(404);
    }
    post(json!({"values": {"sku": "A-1"}, "field": "sku", "key": 3}))
        .await
        .assert_status(404);
    post(json!({"values": {"sku": "A-1"}, "field": "sku", "key": 2}))
        .await
        .assert_status(403);

    // The record's own SKU is not taken; without the record it is.
    post(json!({"values": {"sku": "A-1", "owner": "x"}, "field": "sku", "key": 1}))
        .await
        .assert_status(200)
        .assert_exact_json(json!({"errors": {}}));
    post(json!({"values": {"sku": "A-1", "owner": "x"}, "field": "sku"}))
        .await
        .assert_status(200)
        .assert_exact_json(json!({"errors": {"sku": ["The SKU is taken."]}}));
    // A create-only form ignores any key, a broken one included (D70 item 4).
    for key in [json!(".."), json!(12)] {
        app.post("/api/_xk/form/signup/validate")
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .json(json!({"values": {}, "field": "email", "key": key}))
            .await
            .assert_status(200)
            .assert_exact_json(json!({"errors": {}}));
    }
    // A read-only field runs no rule, whatever is sent for it.
    post(json!({"values": {"owner": "x"}, "field": "owner", "key": 1}))
        .await
        .assert_status(200)
        .assert_exact_json(json!({"errors": {}}));
}

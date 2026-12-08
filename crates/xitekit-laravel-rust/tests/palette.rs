//! D79 palette search: the request gate, sealed cursors bound to the actor, module and term,
//! and the `no-store` answer.

#![cfg(feature = "testing")]

use laravel::Application;
use laravel::http::Request;
use laravel::routing::Router;
use laravel::testing::{MakesHttpRequests, TestRequest, TestResponse};
use serde_json::{Value, json};
use xitekit_core::{PaletteModule, PaletteResponse, PaletteResult, PaletteSettings};
use xitekit_laravel_rust::testing::{assert_no_leak, assert_same_answer};
use xitekit_laravel_rust::{palette_answer, palette_request};

/// Orders: id, team, number.
const ORDERS: &[(u32, u32, &str)] = &[
    (1, 1, "Alpha 1"),
    (2, 1, "Alpha 2"),
    (3, 1, "Alpha 3"),
    (4, 2, "Alpha bravo secret"),
    (5, 1, "Beta 5"),
];
const PAGE: usize = 2;

fn actor(request: &Request) -> &str {
    request.header("X-Actor").unwrap_or("a")
}

fn team(actor: &str) -> u32 {
    if actor == "b" { 2 } else { 1 }
}

fn routes(route: &mut Router) {
    route.get(
        "/_xk/palette",
        async |request: Request| -> laravel::Result<laravel::http::Response> {
            let actor = actor(&request).to_owned();
            let settings = PaletteSettings::search();
            let Some(search) = palette_request(&request, &actor, &settings)? else {
                return palette_answer(&PaletteResponse::empty());
            };
            let mut answer = PaletteResponse::empty();
            if let Some(cursor) = search.wants("orders") {
                let from: usize = match cursor {
                    Some(cursor) => cursor.parse().map_err(|_| laravel::Error::msg("cursor"))?,
                    None => 0,
                };
                let hits: Vec<_> = ORDERS
                    .iter()
                    .filter(|(_, owner, number)| {
                        *owner == team(&actor)
                            && number.to_lowercase().contains(&search.q().to_lowercase())
                    })
                    .collect();
                let items = hits.iter().skip(from).take(PAGE).map(|(id, _, number)| {
                    PaletteResult::link(format!("o{id}"), *number, format!("/orders/{id}"))
                });
                let mut module = PaletteModule::new("orders", "Orders", items);
                if from + PAGE < hits.len() {
                    module = search.next_page(module, (from + PAGE).to_string())?;
                }
                answer = answer.module(module);
            }
            if search.wants("pages").is_some() {
                answer = answer.module(PaletteModule::new(
                    "pages",
                    "Pages",
                    ["Dashboard", "Alpha settings"]
                        .into_iter()
                        .filter(|title| title.to_lowercase().contains(&search.q().to_lowercase()))
                        .map(|title| {
                            PaletteResult::link(title.to_lowercase().replace(' ', "-"), title, "/")
                        }),
                ));
            }
            search.answer(answer)
        },
    );
    route.post(
        "/signin",
        async |request: Request| -> laravel::Result<&'static str> {
            xitekit_laravel_rust::revoke_locked_states(&request)?;
            Ok("ok")
        },
    );
    route.get(
        "/_xk/palette-raw",
        async |request: Request| -> laravel::Result<laravel::http::Response> {
            let Some(search) = palette_request(&request, "a", &PaletteSettings::search())? else {
                return palette_answer(&PaletteResponse::empty());
            };
            let module = PaletteModule::new(
                "orders",
                "Orders",
                [PaletteResult::link("o1", "Order 1", "/orders/1")],
            )
            .cursor("20");
            search.answer(PaletteResponse::empty().module(module))
        },
    );
    // A handler that ignores `wants`: `answer` keeps only the asked module on a next page.
    route.get(
        "/_xk/palette-greedy",
        async |request: Request| -> laravel::Result<laravel::http::Response> {
            let Some(search) = palette_request(&request, "a", &PaletteSettings::search())? else {
                return palette_answer(&PaletteResponse::empty());
            };
            let module = |id: &str| {
                PaletteModule::new(id, "M", [PaletteResult::link("r1", "Result", "/r/1")])
            };
            let orders = search.next_page(module("orders"), "2")?;
            search.answer(
                PaletteResponse::empty()
                    .module(orders)
                    .module(module("pages")),
            )
        },
    );
    route.get(
        "/_xk/palette-bad",
        async |request: Request| -> laravel::Result<laravel::http::Response> {
            let module =
                PaletteModule::new("orders", "M", [PaletteResult::link("r1", "R", "/r/1")]);
            if request
                .uri()
                .query()
                .is_some_and(|query| query.contains("mode=empty"))
            {
                let search = palette_request(&request, "a", &PaletteSettings::search())?
                    .ok_or_else(|| laravel::Error::msg("no search"))?;
                let module = search.next_page(module, "")?;
                return search.answer(PaletteResponse::empty().module(module));
            }
            palette_answer(&PaletteResponse::empty().module(module.cursor("abc")))
        },
    );
    route.get(
        "/_xk/palette-off",
        async |request: Request| -> laravel::Result<laravel::http::Response> {
            match palette_request(&request, "a", &PaletteSettings::off())? {
                None => palette_answer(&PaletteResponse::empty()),
                Some(_) => Err(laravel::Error::msg("search is off")),
            }
        },
    );
}

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("APP_DEBUG", "false")])
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create()
}

/// A signed-in session: sign-in mints the per-login secret cursors are bound to.
async fn signed_in(app: &Application) -> TestResponse {
    let response = app.post("/signin").await;
    response.assert_ok();
    response
}

fn search(app: &Application, query: &str) -> TestRequest {
    app.get(format!("/_xk/palette?{query}"))
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
}

fn ids(answer: &Value, module: &str) -> Vec<String> {
    answer["modules"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|found| found["id"] == module)
        .flat_map(|found| found["items"].as_array().unwrap())
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect()
}

fn cursor(answer: &Value) -> String {
    answer["modules"][0]["cursor"].as_str().unwrap().to_owned()
}

#[laravel::test]
async fn a_search_pages_one_module_with_a_sealed_cursor() {
    let app = app();
    let session = signed_in(&app).await;
    let first = search(&app, "q=alpha").with_cookies_from(&session).await;
    first.assert_ok();
    assert_eq!(first.header("cache-control"), Some("no-store"));
    let answer = first.json();
    assert_eq!(ids(&answer, "orders"), ["o1", "o2"]);
    assert_eq!(ids(&answer, "pages"), ["alpha-settings"]);
    let sealed = cursor(&answer);
    // Nonce, the sealed issue time and offset (D161), and the tag: the offset is not in it in
    // clear.
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(&sealed)
        .unwrap();
    assert_eq!(bytes.len(), 12 + 8 + 1 + 16);
    assert_ne!(bytes[12 + 8], b'2', "{sealed}");

    let next = search(&app, &format!("q=alpha&module=orders&cursor={sealed}"))
        .with_cookies_from(&session)
        .await;
    next.assert_ok();
    let next = next.json();
    // The next page carries only the asked module, from where the cursor left off.
    assert_eq!(next["modules"].as_array().unwrap().len(), 1);
    assert_eq!(ids(&next, "orders"), ["o3"]);
    assert!(next["modules"][0].get("cursor").is_none());
}

async fn empty(response: TestResponse) {
    response.assert_ok();
    assert_eq!(response.json(), json!({"modules": []}));
}

#[laravel::test]
async fn a_cursor_opens_only_for_its_actor_module_term_and_session() {
    let app = app();
    let session = signed_in(&app).await;
    let first = search(&app, "q=alpha").with_cookies_from(&session).await;
    let sealed = cursor(&first.json());
    let page = |query: String| search(&app, &query).with_cookies_from(&session);

    // Another term, another module, another actor, another login session, a changed cursor.
    empty(page(format!("q=alph&module=orders&cursor={sealed}")).await).await;
    empty(page(format!("q=alpha&module=pages&cursor={sealed}")).await).await;
    let other_actor = page(format!("q=alpha&module=orders&cursor={sealed}"))
        .header("X-Actor", "b")
        .await;
    assert_no_leak(&other_actor, &["bravo"]);
    empty(other_actor).await;
    empty(search(&app, &format!("q=alpha&module=orders&cursor={sealed}")).await).await;
    // A new sign-in in the same session replaces the secret: old cursors die.
    let again = app.post("/signin").with_cookies_from(&session).await;
    empty(
        search(&app, &format!("q=alpha&module=orders&cursor={sealed}"))
            .with_cookies_from(&again)
            .await,
    )
    .await;
    let mut forged = sealed.clone().into_bytes();
    forged[20] = if forged[20] == b'A' { b'B' } else { b'A' };
    let forged = String::from_utf8(forged).unwrap();
    let forged = page(format!("q=alpha&module=orders&cursor={forged}")).await;
    let junk = page("q=alpha&module=orders&cursor=Mg".to_owned()).await;
    assert_same_answer(&forged, &junk);
    empty(forged).await;
}

#[laravel::test]
async fn requests_outside_the_contract_answer_no_modules() {
    let app = app();
    for query in [
        "",
        "q=",
        "q=a",
        "q=%20%20",
        "q=al%07pha",
        "q=alpha&module=orders",
        "q=alpha&cursor=abc",
    ] {
        empty(search(&app, query).await).await;
    }
    let long = format!("q={}", "a".repeat(201));
    empty(search(&app, &long).await).await;
}

#[laravel::test]
async fn the_palette_is_a_plain_json_call() {
    let app = app();
    app.get("/_xk/palette?q=alpha")
        .header("Accept", "application/json")
        .await
        .assert_status(400);
    search(&app, "q=alpha")
        .header("X-Inertia", "true")
        .await
        .assert_status(400);
}

#[laravel::test]
async fn results_stay_inside_the_actors_scope() {
    let app = app();
    let a = search(&app, "q=bravo").header("X-Actor", "a").await;
    assert_no_leak(&a, &["Alpha bravo secret"]);
    empty(a).await;
    let b = search(&app, "q=bravo").header("X-Actor", "b").await;
    assert_eq!(ids(&b.json(), "orders"), ["o4"]);
}

#[laravel::test]
async fn a_session_without_the_login_secret_gets_no_cursor() {
    let app = app();
    let first = search(&app, "q=alpha").await;
    first.assert_ok();
    let answer = first.json();
    assert_eq!(ids(&answer, "orders"), ["o1", "o2"]);
    assert!(answer["modules"][0].get("cursor").is_none());
}

#[laravel::test]
async fn a_raw_cursor_never_leaves_and_search_off_answers_nothing() {
    let app = app();
    let session = signed_in(&app).await;
    let raw = app
        .get("/_xk/palette-raw?q=alpha")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .with_cookies_from(&session)
        .await;
    raw.assert_status(500);
    assert_no_leak(&raw, &["Order 1", "\"20\""]);
    empty(
        app.get("/_xk/palette-off?q=alpha")
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .await,
    )
    .await;
}

#[laravel::test]
async fn a_next_page_answer_keeps_only_the_asked_module() {
    let app = app();
    let session = signed_in(&app).await;
    let get = |query: String| {
        app.get(format!("/_xk/palette-greedy?{query}"))
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .with_cookies_from(&session)
    };
    let first = get("q=alpha".into()).await.json();
    assert_eq!(first["modules"].as_array().unwrap().len(), 2);
    let sealed = cursor(&first);
    let next = get(format!("q=alpha&module=orders&cursor={sealed}"))
        .await
        .json();
    let modules: Vec<_> = next["modules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].clone())
        .collect();
    assert_eq!(modules, [json!("orders")]);
}

#[laravel::test]
async fn unsealed_and_empty_cursors_are_server_errors() {
    let app = app();
    let session = signed_in(&app).await;
    let call = |query: &str| {
        app.get(format!("/_xk/palette-bad?{query}"))
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .with_cookies_from(&session)
    };
    let raw = call("raw").await;
    raw.assert_status(500);
    assert_no_leak(&raw, &["abc"]);
    call("q=alpha&mode=empty").await.assert_status(500);
}

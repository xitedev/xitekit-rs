//! D99 activity "load more": the embedded first page, the sealed cursor bound to actor, login
//! session, record and block, filtering before the page is cut, and the lenient `no-store`
//! answer.

#![cfg(feature = "testing")]

use laravel::Application;
use laravel::http::{IntoResponse, Json, Request};
use laravel::routing::Router;
use laravel::testing::{MakesHttpRequests, TestRequest, TestResponse};
use serde_json::{Value, json};
use xitekit_core::{ActivityBlock, ActivityEntry, Detail, Page};
use xitekit_laravel_rust::testing::{assert_no_leak, assert_same_answer};
use xitekit_laravel_rust::{ActivityPaging, activity_page_request, activity_paging};

/// Items: id and team.
const ITEMS: &[(u32, u32)] = &[(1, 1), (2, 2), (3, 1)];
const PAGE: usize = 2;
const BLOCKS: &[&str] = &["history", "notes"];

fn actor(request: &Request) -> String {
    request.header("X-Actor").unwrap_or("a").to_owned()
}

/// Actors "a" and "a2" are team 1, "b" team 2; "r" is team 1 without the page ability.
fn team(actor: &str) -> u32 {
    if actor == "b" { 2 } else { 1 }
}

fn param(request: &Request, name: &str) -> String {
    request
        .current_route()
        .and_then(|route| {
            route
                .params()
                .iter()
                .find(|(param, _)| param == name)
                .map(|(_, value)| value.clone())
        })
        .unwrap_or_default()
}

/// Entries 10 (newest) to 1 of `item`'s `block`; entry 7 is hidden from everyone and entry 5
/// needs `history.secret`, which no actor holds. Keyset values are zero-padded ids.
fn entries(
    item: u32,
    block: &str,
    after: Option<String>,
    limit: usize,
) -> Vec<(String, ActivityEntry)> {
    let after: u32 = after.map_or(u32::MAX, |after| after.parse().unwrap());
    (1..=10u32)
        .rev()
        .filter(|id| *id < after)
        .take(limit)
        .map(|id| {
            let text = if id == 7 || id == 5 {
                format!("secret {block} {id} of item {item}")
            } else {
                format!("{block} {id} of item {item}")
            };
            let entry = ActivityEntry::new(format!("2026-12-01T09:00:{id:02}Z"), text)
                .visible_if(id != 7)
                .can(if id == 5 {
                    "history.secret"
                } else {
                    "history.view"
                })
                .authorize(&["history.view"][..]);
            (format!("{id:04}"), entry)
        })
        .collect()
}

/// The record through the actor's scope (404 outside it) and the block (404 unknown).
fn paging(request: &Request) -> laravel::Result<(u32, ActivityPaging)> {
    let actor = actor(request);
    if actor == "r" {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let item: u32 = param(request, "item")
        .parse()
        .map_err(|_| xitekit_laravel_rust::not_found())?;
    if !ITEMS.contains(&(item, team(&actor))) {
        return Err(xitekit_laravel_rust::not_found());
    }
    let block = param(request, "block");
    if !BLOCKS.contains(&block.as_str()) {
        return Err(xitekit_laravel_rust::not_found());
    }
    let url = format!("/_xk/items/{item}/activity/{block}");
    let paging = activity_paging(request, &actor, &item.to_string(), &block, &url)?.page_size(PAGE);
    Ok((item, paging))
}

fn routes(route: &mut Router) {
    route.get(
        "/items/{item}",
        async |request: Request| -> laravel::Result<laravel::http::Response> {
            let actor = actor(&request);
            let item: u32 = param(&request, "item").parse().unwrap();
            let mut detail = Detail::new("items.show", "Item", format!("/_xk/items/{item}"), item);
            for block in BLOCKS {
                let url = format!("/_xk/items/{item}/activity/{block}");
                let paging = activity_paging(&request, &actor, &item.to_string(), block, &url)?
                    .page_size(PAGE);
                let filled = paging
                    .block(ActivityBlock::new(*block), |after, limit| async move {
                        Ok(entries(item, block, after, limit))
                    })
                    .await?;
                detail = detail.block(filled);
            }
            let page = serde_json::to_value(Page::detail(detail.authorize(&["items.view"][..])))
                .map_err(|error| laravel::Error::new(500, error))?;
            Ok(Json(page).into_response())
        },
    );
    route.get(
        "/_xk/items/{item}/activity/{block}",
        async |request: Request| -> laravel::Result<laravel::http::Response> {
            let cursor = activity_page_request(&request)?;
            let (item, paging) = paging(&request)?;
            let block = param(&request, "block");
            paging
                .answer(&cursor, |after, limit| {
                    let block = block.clone();
                    async move { Ok(entries(item, &block, after, limit)) }
                })
                .await
        },
    );
    route.post(
        "/signin",
        async |request: Request| -> laravel::Result<&'static str> {
            xitekit_laravel_rust::revoke_locked_states(&request)?;
            Ok("ok")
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

async fn signed_in(app: &Application) -> TestResponse {
    let response = app.post("/signin").await;
    response.assert_ok();
    response
}

fn more(app: &Application, url: &str, cursor: &str) -> TestRequest {
    app.get(format!("{url}?cursor={cursor}"))
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
}

fn texts(items: &Value) -> Vec<String> {
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["text"].as_str().unwrap().to_owned())
        .collect()
}

fn block<'a>(page: &'a Value, id: &str) -> &'a Value {
    page["schema"]["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|block| block["id"] == id)
        .unwrap()
}

async fn end(response: TestResponse) {
    response.assert_ok();
    assert_eq!(response.header("cache-control"), Some("no-store, private"));
    assert_eq!(response.json(), json!({"items": [], "cursor": null}));
}

#[laravel::test]
async fn older_entries_load_page_by_page_filtered_before_the_cut() {
    let app = app();
    let session = signed_in(&app).await;
    let page = app.get("/items/1").with_cookies_from(&session).await;
    page.assert_ok();
    let page = page.json();
    let history = block(&page, "history");
    assert_eq!(
        texts(&history["items"]),
        ["history 10 of item 1", "history 9 of item 1"]
    );
    assert_eq!(history["url"], "/_xk/items/1/activity/history");
    let mut cursor = history["cursor"].as_str().unwrap().to_owned();
    assert!(!cursor.contains("0009"), "the keyset is sealed: {cursor}");

    let mut seen = Vec::new();
    loop {
        let answer = more(&app, "/_xk/items/1/activity/history", &cursor)
            .with_cookies_from(&session)
            .await;
        answer.assert_ok();
        assert_eq!(answer.header("cache-control"), Some("no-store, private"));
        assert_no_leak(&answer, &["secret"]);
        let answer = answer.json();
        let items = texts(&answer["items"]);
        match answer["cursor"].as_str() {
            Some(next) => {
                // A page with a cursor is always full: hidden entries never shorten it.
                assert_eq!(items.len(), PAGE);
                cursor = next.to_owned();
                seen.extend(items);
            }
            None => {
                seen.extend(items);
                break;
            }
        }
    }
    assert_eq!(
        seen,
        ["8", "6", "4", "3", "2", "1"].map(|id| format!("history {id} of item 1"))
    );
}

#[laravel::test]
async fn a_cursor_opens_only_for_its_actor_session_record_and_block() {
    let app = app();
    let session = signed_in(&app).await;
    let page = app.get("/items/1").with_cookies_from(&session).await.json();
    let cursor = block(&page, "history")["cursor"]
        .as_str()
        .unwrap()
        .to_owned();
    let other_record = app.get("/items/3").with_cookies_from(&session).await.json();
    assert!(block(&other_record, "history")["cursor"].is_string());

    // Another block of the same record, another record of the same team, another actor.
    end(more(&app, "/_xk/items/1/activity/notes", &cursor)
        .with_cookies_from(&session)
        .await)
    .await;
    end(more(&app, "/_xk/items/3/activity/history", &cursor)
        .with_cookies_from(&session)
        .await)
    .await;
    end(more(&app, "/_xk/items/1/activity/history", &cursor)
        .with_cookies_from(&session)
        .header("X-Actor", "a2")
        .await)
    .await;
    // Without the session, and after a new sign-in in the same session.
    end(more(&app, "/_xk/items/1/activity/history", &cursor).await).await;
    let again = app.post("/signin").with_cookies_from(&session).await;
    end(more(&app, "/_xk/items/1/activity/history", &cursor)
        .with_cookies_from(&again)
        .await)
    .await;

    // Forged, junk, too long, missing: the same empty end, never a 4xx.
    let mut forged = cursor.clone().into_bytes();
    forged[20] = if forged[20] == b'A' { b'B' } else { b'A' };
    let forged = more(
        &app,
        "/_xk/items/1/activity/history",
        std::str::from_utf8(&forged).unwrap(),
    )
    .with_cookies_from(&session)
    .await;
    let junk = more(&app, "/_xk/items/1/activity/history", "Mg")
        .with_cookies_from(&session)
        .await;
    assert_same_answer(&forged, &junk);
    end(forged).await;
    end(junk).await;
    end(
        more(&app, "/_xk/items/1/activity/history", &"A".repeat(513))
            .with_cookies_from(&session)
            .await,
    )
    .await;
    end(app
        .get("/_xk/items/1/activity/history")
        .header("X-Xitekit", "1")
        .with_cookies_from(&session)
        .await)
    .await;
}

#[laravel::test]
async fn the_call_is_checked_in_the_spec_order() {
    let app = app();
    let session = signed_in(&app).await;
    let page = app.get("/items/1").with_cookies_from(&session).await.json();
    let cursor = block(&page, "history")["cursor"]
        .as_str()
        .unwrap()
        .to_owned();

    let without_header = app
        .get(format!("/_xk/items/999/activity/nope?cursor={cursor}"))
        .with_cookies_from(&session)
        .await;
    without_header.assert_status(400);
    more(&app, "/_xk/items/1/activity/history", &cursor)
        .header("X-Inertia", "true")
        .with_cookies_from(&session)
        .await
        .assert_status(400);
    more(&app, "/_xk/items/1/activity/history", &cursor)
        .header("X-Actor", "r")
        .with_cookies_from(&session)
        .await
        .assert_status(403);

    // Another team's record answers as an unknown one, without its entries.
    let denied = more(&app, "/_xk/items/2/activity/history", &cursor)
        .header("X-Actor", "a")
        .with_cookies_from(&session)
        .await;
    let unknown = more(&app, "/_xk/items/999/activity/history", &cursor)
        .with_cookies_from(&session)
        .await;
    denied.assert_status(404);
    assert_same_answer(&denied, &unknown);
    assert_no_leak(&denied, &["item 2"]);
    more(&app, "/_xk/items/1/activity/nope", &cursor)
        .with_cookies_from(&session)
        .await
        .assert_status(404);
}

#[laravel::test]
async fn without_a_login_secret_the_block_has_no_cursor() {
    let app = app();
    let page = app.get("/items/1").await;
    page.assert_ok();
    let page = page.json();
    let history = block(&page, "history");
    assert_eq!(texts(&history["items"]).len(), PAGE);
    assert!(history.get("url").is_none());
    assert!(history.get("cursor").is_none());
}

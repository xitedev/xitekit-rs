//! D99 activity "load more": the embedded first page, the sealed cursor bound to actor, login
//! session, record and block, filtering before the page is cut, and the exact `no-store`
//! answer.

#![cfg(feature = "testing")]

use laravel::Application;
use laravel::http::{IntoResponse, Json, Request, Response, StatusCode};
use laravel::routing::Router;
use laravel::testing::{MakesHttpRequests, TestRequest, TestResponse};
use serde_json::{Value, json};
use xitekit_core::{ActivityBlock, ActivityEntry, Detail, Page};
use xitekit_laravel_rust::testing::{assert_no_leak, assert_same_answer};
use xitekit_laravel_rust::{ActivityPaging, activity_page_request, activity_paging};

/// Items: id and team.
const ITEMS: &[(u32, u32)] = &[(1, 1), (2, 2), (3, 1)];
const PAGE: usize = 2;
/// `staff` is visible to actor "a" only; `sparse` hides all but its first and last of 300
/// entries; `short`'s loader answers one entry per call whatever the limit.
const BLOCKS: &[&str] = &["history", "notes", "staff", "sparse", "short"];

fn block_visible(actor: &str, block: &str) -> bool {
    block != "staff" || actor == "a"
}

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
    let (last, limit) = match block {
        "sparse" => (300, limit),
        "short" => (5, 1),
        _ => (10, limit),
    };
    (1..=last)
        .rev()
        .filter(|id| *id < after)
        .take(limit)
        .map(|id| {
            if block == "sparse" {
                let entry = ActivityEntry::new("2026-12-01T09:00:00Z", format!("sparse {id}"))
                    .visible_if(id == 1 || id == last);
                return (format!("{id:04}"), entry);
            }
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

/// The record's paging, or the bare refusal (D157): `403` without the page ability, before the
/// record; `404` for a record out of reach and for an unknown block.
fn paging(request: &Request) -> laravel::Result<Result<(u32, ActivityPaging), Response>> {
    let refuse = |status| Ok(Err(xitekit_laravel_rust::bare_refusal(status)));
    let actor = actor(request);
    if actor == "r" {
        return refuse(StatusCode::FORBIDDEN);
    }
    let Ok(item) = param(request, "item").parse::<u32>() else {
        return refuse(StatusCode::NOT_FOUND);
    };
    if !ITEMS.contains(&(item, team(&actor))) {
        return refuse(StatusCode::NOT_FOUND);
    }
    let block = param(request, "block");
    if !BLOCKS.contains(&block.as_str()) {
        return refuse(StatusCode::NOT_FOUND);
    }
    let url = format!("/_xk/items/{item}/activity/{block}");
    let paging = activity_paging(request, &actor, &item.to_string(), &block, &url)?.page_size(PAGE);
    Ok(Ok((item, paging)))
}

fn routes(route: &mut Router) {
    route.get(
        "/items/{item}",
        async |request: Request| -> laravel::Result<laravel::http::Response> {
            let actor = actor(&request);
            if actor == "r" {
                return Ok(xitekit_laravel_rust::bare_refusal(StatusCode::FORBIDDEN));
            }
            let item = param(&request, "item").parse::<u32>().unwrap_or(0);
            if !ITEMS.contains(&(item, team(&actor))) {
                return Ok(xitekit_laravel_rust::bare_refusal(StatusCode::NOT_FOUND));
            }
            let mut detail = Detail::new("items.show", "Item", format!("/_xk/items/{item}"), item);
            for block in BLOCKS.iter().filter(|block| block_visible(&actor, block)) {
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
            let (item, paging) = match paging(&request)? {
                Ok(paging) => paging,
                Err(refusal) => return Ok(refusal),
            };
            let block = param(&request, "block");
            paging
                .answer(
                    &cursor,
                    block_visible(&actor(&request), &block),
                    |after, limit| {
                        let block = block.clone();
                        async move { Ok(entries(item, &block, after, limit)) }
                    },
                )
                .await
        },
    );
    route.get(
        "/broken/{kind}",
        async |request: Request| -> laravel::Result<&'static str> {
            let kind = param(&request, "kind");
            let paging = activity_paging(&request, "a", "1", "h", "/_xk/h")?.page_size(1);
            paging
                .block(ActivityBlock::new("h"), |_, _| {
                    let kind = kind.clone();
                    async move {
                        let entry = ActivityEntry::new("2026-12-01T09:00:00Z", "e");
                        Ok(match kind.as_str() {
                            "empty-keyset" => vec![(String::new(), entry)],
                            "long-keyset" => {
                                vec![("a".repeat(400), entry.clone()), ("b".repeat(400), entry)]
                            }
                            _ => vec![("1".to_owned(), entry.can("x"))],
                        })
                    }
                })
                .await?;
            Ok("ok")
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

/// D157: no body, no `Content-Type`, exactly `no-store`.
fn assert_bare(response: &TestResponse) {
    assert_eq!(response.text(), "");
    assert_eq!(response.header("content-type"), None);
    assert_eq!(response.header("cache-control"), Some("no-store"));
}

async fn end(response: TestResponse) {
    response.assert_ok();
    assert_eq!(response.header("cache-control"), Some("no-store"));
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
        assert_eq!(answer.header("cache-control"), Some("no-store"));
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
    // Without the page ability: a bare 403 before the record, for every record and block.
    for url in [
        "/_xk/items/1/activity/history",
        "/_xk/items/2/activity/history",
        "/_xk/items/999/activity/nope",
    ] {
        let refused = more(&app, url, &cursor)
            .header("X-Actor", "r")
            .with_cookies_from(&session)
            .await;
        refused.assert_status(403);
        assert_bare(&refused);
    }
    app.get(format!("/_xk/items/1/activity/history?cursor={cursor}"))
        .header("X-Actor", "r")
        .with_cookies_from(&session)
        .await
        .assert_status(400);

    // Another team's record answers as an unknown one, without its entries.
    let denied = more(&app, "/_xk/items/2/activity/history", &cursor)
        .header("X-Actor", "a")
        .with_cookies_from(&session)
        .await;
    let unknown = more(&app, "/_xk/items/999/activity/history", &cursor)
        .with_cookies_from(&session)
        .await;
    denied.assert_status(404);
    assert_bare(&denied);
    assert_same_answer(&denied, &unknown);
    assert_no_leak(&denied, &["item 2"]);
    let unknown_block = more(&app, "/_xk/items/1/activity/nope", &cursor)
        .with_cookies_from(&session)
        .await;
    unknown_block.assert_status(404);
    assert_bare(&unknown_block);
}

#[laravel::test]
async fn the_page_refuses_bare_like_its_activity_calls() {
    let app = app();
    let session = signed_in(&app).await;
    let forbidden = app
        .get("/items/1")
        .header("X-Actor", "r")
        .with_cookies_from(&session)
        .await;
    forbidden.assert_status(403);
    assert_bare(&forbidden);
    let denied = app.get("/items/2").with_cookies_from(&session).await;
    let unknown = app.get("/items/999").with_cookies_from(&session).await;
    denied.assert_status(404);
    assert_bare(&denied);
    assert_same_answer(&denied, &unknown);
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

async fn follow(
    app: &Application,
    session: &TestResponse,
    url: &str,
    first: &Value,
) -> Vec<String> {
    let mut seen = texts(&first["items"]);
    let mut cursor = first["cursor"].as_str().map(str::to_owned);
    let mut calls = 0;
    while let Some(next) = cursor {
        calls += 1;
        assert!(calls < 100, "the list never ends");
        let answer = more(app, url, &next).with_cookies_from(session).await;
        answer.assert_ok();
        let answer = answer.json();
        seen.extend(texts(&answer["items"]));
        cursor = answer["cursor"].as_str().map(str::to_owned);
    }
    seen
}

#[laravel::test]
async fn a_sparse_history_goes_on_past_the_load_budget() {
    let app = app();
    let session = signed_in(&app).await;
    let page = app.get("/items/1").with_cookies_from(&session).await.json();
    let sparse = block(&page, "sparse");
    assert_eq!(texts(&sparse["items"]), ["sparse 300"]);
    let seen = follow(&app, &session, "/_xk/items/1/activity/sparse", sparse).await;
    assert_eq!(seen, ["sparse 300", "sparse 1"]);
}

#[laravel::test]
async fn a_loader_answering_short_batches_does_not_end_the_list() {
    let app = app();
    let session = signed_in(&app).await;
    let page = app.get("/items/1").with_cookies_from(&session).await.json();
    let short = block(&page, "short");
    assert_eq!(texts(&short["items"]).len(), PAGE);
    let seen = follow(&app, &session, "/_xk/items/1/activity/short", short).await;
    // Entry 5 is hidden.
    assert_eq!(
        seen,
        ["4", "3", "2", "1"].map(|id| format!("short {id} of item 1"))
    );
}

#[laravel::test]
async fn a_block_hidden_from_the_actor_answers_as_an_unknown_one() {
    let app = app();
    let session = signed_in(&app).await;
    let page = app.get("/items/1").with_cookies_from(&session).await.json();
    let cursor = block(&page, "staff")["cursor"].as_str().unwrap().to_owned();
    let hidden = more(&app, "/_xk/items/1/activity/staff", &cursor)
        .header("X-Actor", "a2")
        .with_cookies_from(&session)
        .await;
    let unknown = more(&app, "/_xk/items/1/activity/nope", &cursor)
        .header("X-Actor", "a2")
        .with_cookies_from(&session)
        .await;
    hidden.assert_status(404);
    assert_bare(&hidden);
    assert_same_answer(&hidden, &unknown);
    let other = app
        .get("/items/1")
        .header("X-Actor", "a2")
        .with_cookies_from(&session)
        .await
        .json();
    assert!(
        other["schema"]["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|b| b["id"] != "staff")
    );
}

#[laravel::test]
async fn a_next_page_cursor_is_bound_like_the_first() {
    let app = app();
    let session = signed_in(&app).await;
    let page = app.get("/items/1").with_cookies_from(&session).await.json();
    let first = block(&page, "history")["cursor"]
        .as_str()
        .unwrap()
        .to_owned();
    let second = more(&app, "/_xk/items/1/activity/history", &first)
        .with_cookies_from(&session)
        .await
        .json();
    let next = second["cursor"].as_str().unwrap();
    end(more(&app, "/_xk/items/1/activity/notes", next)
        .with_cookies_from(&session)
        .await)
    .await;
    end(more(&app, "/_xk/items/3/activity/history", next)
        .with_cookies_from(&session)
        .await)
    .await;
    more(&app, "/_xk/items/1/activity/history", next)
        .with_cookies_from(&session)
        .await
        .assert_ok();
}

#[laravel::test]
async fn without_a_login_secret_the_endpoint_answers_the_end() {
    let app = app();
    let session = signed_in(&app).await;
    let page = app.get("/items/1").with_cookies_from(&session).await.json();
    let cursor = block(&page, "history")["cursor"]
        .as_str()
        .unwrap()
        .to_owned();
    // A session that never signed in has no per-login secret.
    let fresh = app.get("/items/1").await;
    end(more(&app, "/_xk/items/1/activity/history", &cursor)
        .with_cookies_from(&fresh)
        .await)
    .await;
}

#[laravel::test]
async fn loader_mistakes_are_server_errors() {
    let app = app();
    let session = signed_in(&app).await;
    for kind in ["empty-keyset", "long-keyset", "unresolved"] {
        app.get(format!("/broken/{kind}"))
            .with_cookies_from(&session)
            .await
            .assert_status(500);
    }
}

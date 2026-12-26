//! D66 locked state tokens kept in the session, and the D67 conflict answer of a save.

use laravel::Application;
use laravel::http::{Json, Request};
use laravel::routing::Router;
use laravel::testing::{MakesHttpRequests, TestResponse};
use serde_json::{Value, json};
use xitekit_core::{ConflictResponse, Key, LockedState};
use xitekit_laravel_rust::{
    LOCKED_STATE_MESSAGE, LockScope, LockedStateCheck, check_locked_state, issue_locked_state,
    refuse_locked_state, revoke_locked_states, save_conflict,
};

/// The scope a request names: `X-Actor`, and `X-Scope` as `table:<id>`, `form:<id>:<key>` or
/// `form:<id>:` (a create).
fn scope(request: &Request) -> LockScope {
    let actor = request.header("X-Actor").unwrap_or_default().to_owned();
    let named = request
        .header("X-Scope")
        .unwrap_or("table:items")
        .to_owned();
    match named.split(':').collect::<Vec<_>>().as_slice() {
        ["table", table] => LockScope::table(actor, table),
        ["form", form, ""] => LockScope::form(actor, form, None),
        ["form", form, key] => {
            let key = key
                .parse::<i64>()
                .map(Key::from)
                .unwrap_or_else(|_| Key::from(*key));
            LockScope::form(actor, form, Some(&key))
        }
        _ => panic!("scope {named}"),
    }
}

fn routes(route: &mut Router) {
    route.post(
        "/issue",
        async |request: Request| -> laravel::Result<Json<LockedState>> {
            Ok(Json(issue_locked_state(&request, &scope(&request))?))
        },
    );
    route.post(
        "/run",
        async |request: Request| -> laravel::Result<Json<Value>> {
            let state: Option<LockedState> = request
                .header("X-State")
                .map(|token| LockedState::new(token.to_owned()));
            match check_locked_state(&request, &scope(&request), state.as_ref())? {
                LockedStateCheck::Refused => Err(refuse_locked_state("archive")),
                check => Ok(Json(json!({ "check": format!("{check:?}") }))),
            }
        },
    );
    route.post(
        "/_xk/table/items/actions/{key}",
        async |laravel::routing::Params(key): laravel::routing::Params<String>,
               mut request: Request|
               -> laravel::Result<Json<Value>> {
            let table = xitekit_core::Table::new("items").command(
                xitekit_core::Command::new(
                    "archive",
                    xitekit_core::CommandScope::Bulk,
                    xitekit_core::CommandKind::Action,
                )
                .icon("i-lucide-circle"),
            );
            let (action, run) =
                xitekit_laravel_rust::run_request(&mut request, &table, &key).await?;
            match check_locked_state(&request, &scope(&request), run.state.as_ref())? {
                LockedStateCheck::Refused => Err(refuse_locked_state(action.key.clone())),
                check => Ok(Json(json!({ "check": format!("{check:?}") }))),
            }
        },
    );
    route
        .middleware(xitekit_laravel_rust::FormValues)
        .group(|route| {
            route.post(
                "/lock",
                async |mut request: Request| -> laravel::Result<Json<Value>> {
                    let save = xitekit_laravel_rust::save_lock(&mut request).await?;
                    Ok(Json(json!({
                        "version": save.version,
                        "updatedAt": save.updated_at,
                        "locked": save.locked.map(|locked| locked.token),
                    })))
                },
            );
        });
    route.post(
        "/revoke",
        async |request: Request| -> laravel::Result<Json<Value>> {
            revoke_locked_states(&request)?;
            Ok(Json(json!({})))
        },
    );
    route.post(
        "/regenerate",
        async |request: Request| -> laravel::Result<Json<Value>> {
            request.session()?.regenerate()?;
            Ok(Json(json!({})))
        },
    );
    route.put(
        "/items/{key}",
        async |request: Request| -> xitekit_laravel_rust::Answer {
            let conflict = ConflictResponse::new().version("8");
            let conflict = match request.header("X-Message") {
                Some(message) => conflict.message(message.to_owned()),
                None => conflict,
            };
            save_conflict(&request, conflict, "name")
        },
    );
}

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create()
}

async fn issue(
    app: &Application,
    actor: &str,
    scope: &str,
    from: Option<&TestResponse>,
) -> TestResponse {
    let mut request = app
        .post("/issue")
        .header("Accept", "application/json")
        .header("X-Actor", actor)
        .header("X-Scope", scope);
    if let Some(from) = from {
        request = request.with_cookies_from(from);
    }
    request.await
}

fn token_of(response: &TestResponse) -> String {
    response.json()["token"]
        .as_str()
        .expect("a token")
        .to_owned()
}

async fn run(
    app: &Application,
    actor: &str,
    scope: &str,
    state: Option<&str>,
    from: &TestResponse,
) -> TestResponse {
    let mut request = app
        .post("/run")
        .header("Accept", "application/json")
        .header("X-Actor", actor)
        .header("X-Scope", scope)
        .with_cookies_from(from);
    if let Some(state) = state {
        request = request.header("X-State", state);
    }
    request.await
}

fn resolved(response: &TestResponse) {
    response
        .assert_ok()
        .assert_exact_json(json!({"check": "Resolved"}));
}

fn refused(response: &TestResponse) {
    response.assert_status(422).assert_exact_json(json!({
        "message": LOCKED_STATE_MESSAGE,
        "errors": {"archive": [LOCKED_STATE_MESSAGE]},
    }));
}

#[laravel::test]
async fn a_token_resolves_only_for_its_actor_target_use_and_record() {
    let app = app();
    let issued = issue(&app, "7", "table:items", None).await;
    issued.assert_ok();
    let body = issued.json();
    let token = token_of(&issued);
    assert!(token.len() >= 22 && token.bytes().all(|b| b.is_ascii_alphanumeric()));
    assert!(
        xitekit_core::LockedState::new(token.clone())
            .problem()
            .is_none()
    );
    assert!(
        body["expiresAt"]
            .as_str()
            .is_some_and(|at| at.ends_with('Z') && at.len() == 20)
    );

    resolved(&run(&app, "7", "table:items", Some(&token), &issued).await);
    run(&app, "7", "table:items", None, &issued)
        .await
        .assert_exact_json(json!({"check": "Absent"}));
    for (actor, scope, sent) in [
        ("7", "table:orders", token.as_str()),
        ("7", "form:items:", token.as_str()),
        (
            "7",
            "table:items",
            "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        ),
        ("7", "table:items", &token[..20]),
    ] {
        refused(&run(&app, actor, scope, Some(sent), &issued).await);
    }

    // A form token is bound to its record; an int key and a string key differ.
    let form = issue(&app, "7", "form:items:12", Some(&issued)).await;
    let form_token = token_of(&form);
    resolved(&run(&app, "7", "form:items:12", Some(&form_token), &form).await);
    refused(&run(&app, "7", "form:items:13", Some(&form_token), &form).await);
    refused(&run(&app, "7", "form:items:", Some(&form_token), &form).await);
    refused(&run(&app, "7", "form:items:x12", Some(&form_token), &form).await);
}

#[laravel::test]
async fn another_actor_replaces_the_login_session() {
    let app = app();
    let guest = issue(&app, "", "table:items", None).await;
    let token = token_of(&guest);
    // Signing in: the next request comes from another actor, so the guest's token is gone,
    // and it stays gone for the guest too.
    let signed_in = run(&app, "7", "table:items", Some(&token), &guest).await;
    refused(&signed_in);
    refused(&run(&app, "", "table:items", Some(&token), &signed_in).await);
}

#[laravel::test]
async fn a_regenerated_session_keeps_its_tokens_until_revoked() {
    let app = app();
    let issued = issue(&app, "7", "table:items", None).await;
    let token = token_of(&issued);
    let regenerated = app
        .post("/regenerate")
        .header("Accept", "application/json")
        .with_cookies_from(&issued)
        .await;
    regenerated.assert_ok();
    resolved(&run(&app, "7", "table:items", Some(&token), &regenerated).await);

    let revoked = app
        .post("/revoke")
        .header("Accept", "application/json")
        .with_cookies_from(&regenerated)
        .await;
    refused(&run(&app, "7", "table:items", Some(&token), &revoked).await);
}

#[laravel::test]
async fn a_rotated_token_resolves_for_the_grace_period_only() {
    let app = app();
    let first = issue(&app, "7", "table:items", None).await;
    let old = token_of(&first);
    let second = issue(&app, "7", "table:items", Some(&first)).await;
    let new = token_of(&second);
    assert_ne!(old, new);
    resolved(&run(&app, "7", "table:items", Some(&old), &second).await);
    resolved(&run(&app, "7", "table:items", Some(&new), &second).await);

    app.travel(laravel::time::SignedDuration::from_secs(
        xitekit_laravel_rust::LOCKED_STATE_GRACE + 1,
    ));
    refused(&run(&app, "7", "table:items", Some(&old), &second).await);
    resolved(&run(&app, "7", "table:items", Some(&new), &second).await);

    app.travel(laravel::time::SignedDuration::from_secs(
        xitekit_laravel_rust::LOCKED_STATE_TTL,
    ));
    refused(&run(&app, "7", "table:items", Some(&new), &second).await);
}

#[laravel::test]
async fn only_a_few_tokens_live_per_scope() {
    let app = app();
    let mut last = issue(&app, "7", "table:items", None).await;
    let first = token_of(&last);
    for _ in 0..xitekit_laravel_rust::MAX_LOCKED_STATES_PER_SCOPE {
        last = issue(&app, "7", "table:items", Some(&last)).await;
    }
    refused(&run(&app, "7", "table:items", Some(&first), &last).await);
    resolved(&run(&app, "7", "table:items", Some(&token_of(&last)), &last).await);
}

#[test]
fn debug_leaves_the_token_out() {
    let state = LockedState::new("a-secret-token-0123456789");
    assert!(!format!("{state:?}").contains("secret"));
}

#[laravel::test]
async fn a_save_conflict_carries_the_lock_not_the_values() {
    let app = app();
    app.put("/items/12")
        .header("X-Xitekit", "1")
        .header("X-Message", "Someone else saved this item.")
        .header("Accept", "application/json")
        .json(json!({"values": {"name": "x"}, "version": "7"}))
        .await
        .assert_status(409)
        .assert_exact_json(json!({
            "conflict": true,
            "message": "Someone else saved this item.",
            "version": "8",
        }));
}

#[laravel::test]
async fn a_conflict_without_a_message_still_answers_an_inertia_visit() {
    let app = app();
    let answer = app
        .put("/items/12")
        .header("X-Inertia", "true")
        .json(json!({"values": {"name": "x"}, "version": "7"}))
        .await;
    // No `PageForm` here: the framework answers the failed save itself, with the default
    // message under the key, and nothing panics on the missing message.
    answer
        .assert_status(422)
        .assert_json_path("errors.name.0", xitekit_laravel_rust::CONFLICT_MESSAGE);
    let long = "x".repeat(4001);
    app.put("/items/12")
        .header("X-Xitekit", "1")
        .header("X-Message", long.as_str())
        .header("Accept", "application/json")
        .await
        .assert_status(500);
}

/// D66 item 8: a malformed token in a run body gets the same refusal as an unknown one.
#[laravel::test]
async fn a_malformed_token_in_the_body_is_refused_like_an_unknown_one() {
    let app = app();
    let issued = issue(&app, "7", "table:items", None).await;
    let good = token_of(&issued);
    let run = |state: Value| {
        app.post("/_xk/table/items/actions/archive")
            .header("X-Xitekit", "1")
            .header("Accept", "application/json")
            .header("X-Actor", "7")
            .with_cookies_from(&issued)
            .json(json!({"fields": {}, "state": state}))
    };
    resolved(&run(json!({"token": good})).await);
    // `expiresAt` is the server's hint and is not read back.
    resolved(&run(json!({"token": good, "expiresAt": "tomorrow"})).await);
    for state in [
        json!({"token": "short"}),
        json!({"token": "x".repeat(2000)}),
        json!({"token": 12}),
        json!("x"),
        json!({"token": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}),
    ] {
        refused(&run(state.clone()).await);
    }
}

#[laravel::test]
async fn a_field_named_like_the_lock_cannot_replace_it() {
    let app = app();
    app.post("/lock")
        .header("Accept", "application/json")
        .json(json!({
            "values": {"version": "mine", "updatedAt": "x", "locked": "y"},
            "version": "r1",
            "updatedAt": "2026-12-04T10:00:00Z",
            "locked": {"token": "a-token-of-sixteen"},
        }))
        .await
        .assert_ok()
        .assert_exact_json(json!({
            "version": "r1",
            "updatedAt": "2026-12-04T10:00:00Z",
            "locked": "a-token-of-sixteen",
        }));
}

#[laravel::test]
async fn a_b_a_starts_a_new_login_session() {
    let app = app();
    let issued = issue(&app, "7", "table:items", None).await;
    let token = token_of(&issued);
    let other = run(&app, "8", "table:items", Some(&token), &issued).await;
    refused(&other);
    refused(&run(&app, "7", "table:items", Some(&token), &other).await);
}

#[laravel::test]
async fn the_login_session_keeps_a_bounded_number_of_tokens() {
    let app = app();
    let mut last = issue(&app, "7", "form:items:0", None).await;
    let first = token_of(&last);
    for record in 1..xitekit_laravel_rust::MAX_LOCKED_STATES {
        last = issue(&app, "7", &format!("form:items:{record}"), Some(&last)).await;
    }
    resolved(&run(&app, "7", "form:items:0", Some(&first), &last).await);
    last = issue(&app, "7", "table:items", Some(&last)).await;
    refused(&run(&app, "7", "form:items:0", Some(&first), &last).await);
}

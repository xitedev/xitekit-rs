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
            let conflict = ConflictResponse::new()
                .message("Someone else saved this item.")
                .version("8");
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

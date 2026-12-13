//! The MCP server (D243) and the profile's MCP tokens (D242) end to end in the demo: a
//! personal token made in the profile signs in on `/mcp`, its level and the actor's
//! permissions decide the tools, a raise rotates the secret, a revoke and a password change
//! end it.

use laravel::Application;
use laravel::testing::{MakesConsoleRequests, MakesHttpRequests, TestResponse};
use serde_json::{Value, json};

use crate::tests_social::{Browser, json_client};
use crate::users::DEMO_PASSWORD;

const ADMIN: &str = "admin@example.test";
const VIEWER: &str = "viewer@example.test";
const TOKENS: &str = "/_xk/profile/mcp/tokens";

async fn demo(directory: &std::path::Path) -> Application {
    let database = xitekit_laravel_rust::testing::TestDatabase::create(directory).await;
    let options = crate::DemoOptions {
        mcp: true,
        ..crate::DemoOptions::default()
    };
    let app = database
        .configure(crate::app_with(Some(options)).for_testing(env!("CARGO_MANIFEST_DIR")))
        .create();
    app.command("migrate --no-interaction")
        .await
        .assert_successful();
    app
}

async fn log_in(app: &Application, email: &str) -> Browser {
    let mut browser = Browser::default();
    browser
        .send(
            json_client(app.post(xitekit_core::auth::LOGIN)).json(json!({
                "values": {"email": email, "password": DEMO_PASSWORD, "remember": false}
            })),
        )
        .await
        .assert_ok();
    browser
}

/// A profile call's answer: every one is `no-store` (D242 item 3).
struct Answer {
    status: u16,
    body: Value,
}

impl Answer {
    fn assert_status(&self, status: u16) {
        assert_eq!(self.status, status, "{}", self.body);
    }

    fn assert_ok(&self) {
        self.assert_status(200);
    }
}

async fn post(app: &Application, browser: &mut Browser, path: &str, body: Value) -> Answer {
    let response = browser.send(json_client(app.post(path)).json(body)).await;
    assert!(
        response
            .header("cache-control")
            .is_some_and(|value| value.contains("no-store")),
        "{path} is not no-store"
    );
    Answer {
        status: response.status().as_u16(),
        body: serde_json::from_str(&response.text()).unwrap_or(Value::Null),
    }
}

fn with_password(mut body: Value) -> Value {
    body["values"] = json!({"current_password": DEMO_PASSWORD});
    body
}

async fn rpc(app: &Application, token: &str, method: &str, params: Value) -> TestResponse {
    app.post("/mcp")
        .json(json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}))
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2025-06-18")
        .header("Authorization", format!("Bearer {token}"))
        .await
}

async fn tools(app: &Application, token: &str) -> Vec<String> {
    let response = rpc(app, token, "tools/list", json!({})).await;
    response.assert_ok();
    response.json()["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn issued(response: &Answer) -> (i64, String) {
    response.assert_ok();
    let body = &response.body;
    (
        body["token"]["id"].as_i64().expect("a numeric id"),
        body["secret"]
            .as_str()
            .expect("the secret, once")
            .to_owned(),
    )
}

#[laravel::test]
async fn a_profile_token_signs_in_and_follows_level_and_permissions() {
    let directory = tempfile::TempDir::new().unwrap();
    let app = demo(directory.path()).await;
    let mut admin = log_in(&app, ADMIN).await;

    // The settings page renders the preset with the actor's cap.
    let page = admin
        .send(xitekit_laravel_rust::testing::inertia_visit(
            app.get(crate::mcp::SETTINGS_PAGE),
            "",
        ))
        .await;
    page.assert_ok();

    // No re-authentication, no token.
    let refused = post(
        &app,
        &mut admin,
        TOKENS,
        json!({"name": "Laptop", "level": "read"}),
    )
    .await;
    refused.assert_status(422);
    // A call without `X-Xitekit`, or an Inertia visit, is a 400; a guest gets a 401.
    admin
        .send(
            app.post(TOKENS)
                .header("Accept", "application/json")
                .json(json!({})),
        )
        .await
        .assert_status(400);
    admin
        .send(
            json_client(app.post(TOKENS))
                .header("X-Inertia", "true")
                .json(json!({})),
        )
        .await
        .assert_status(400);
    json_client(app.post(TOKENS))
        .json(json!({}))
        .await
        .assert_status(401);

    let created = post(
        &app,
        &mut admin,
        TOKENS,
        with_password(json!({"name": "Laptop", "level": "read"})),
    )
    .await;
    let (id, read_secret) = issued(&created);
    assert!(read_secret.starts_with("xkmcp_pat_"));
    assert_eq!(tools(&app, &read_secret).await, ["items_list", "whoami"]);

    // A raise re-authenticates and rotates the secret; the old one stops working.
    let raised = post(
        &app,
        &mut admin,
        &format!("{TOKENS}/{id}/level"),
        with_password(json!({"level": "write"})),
    )
    .await;
    let (_, write_secret) = issued(&raised);
    assert_ne!(read_secret, write_secret);
    rpc(&app, &read_secret, "tools/list", json!({}))
        .await
        .assert_status(401);
    assert_eq!(
        tools(&app, &write_secret).await,
        ["items_list", "items_touch", "whoami"]
    );

    // A lower level keeps the secret and answers no new one.
    let lowered = post(
        &app,
        &mut admin,
        &format!("{TOKENS}/{id}/level"),
        json!({"level": "read"}),
    )
    .await;
    lowered.assert_ok();
    assert!(lowered.body.get("secret").is_none());
    assert_eq!(tools(&app, &write_secret).await, ["items_list", "whoami"]);

    // Another actor never sees the id: the bare 404.
    let mut viewer = log_in(&app, VIEWER).await;
    post(
        &app,
        &mut viewer,
        &format!("{TOKENS}/{id}/revoke"),
        json!({}),
    )
    .await
    .assert_status(404);
    rpc(&app, &write_secret, "tools/list", json!({}))
        .await
        .assert_ok();

    let revoked = post(
        &app,
        &mut admin,
        &format!("{TOKENS}/{id}/revoke"),
        json!({}),
    )
    .await;
    revoked.assert_ok();
    assert_eq!(revoked.body, json!({"status": "revoked"}));
    rpc(&app, &write_secret, "tools/list", json!({}))
        .await
        .assert_status(401);
}

#[laravel::test]
async fn the_viewer_holds_write_without_item_tools_and_a_password_change_revokes() {
    let directory = tempfile::TempDir::new().unwrap();
    let app = demo(directory.path()).await;
    let mut viewer = log_in(&app, VIEWER).await;

    // `full` is above the viewer's cap.
    post(
        &app,
        &mut viewer,
        TOKENS,
        with_password(json!({"name": "Agent", "level": "full"})),
    )
    .await
    .assert_status(403);

    let created = post(
        &app,
        &mut viewer,
        TOKENS,
        with_password(json!({"name": "Agent", "level": "write"})),
    )
    .await;
    let (_, secret) = issued(&created);
    // The level is not a permission: the item tools stay hidden.
    assert_eq!(tools(&app, &secret).await, ["whoami"]);

    app.scope(async || {
        let users = laravel::container::resolve::<crate::users::DemoUsers>().await?;
        let user = laravel::auth::UserProvider::find(&*users, &2)
            .await?
            .expect("the viewer");
        crate::pages::password_changed(&user).await
    })
    .await
    .unwrap();
    rpc(&app, &secret, "tools/list", json!({}))
        .await
        .assert_status(401);
}

#[laravel::test]
async fn the_mcp_routes_are_absent_when_switched_off() {
    let app = crate::app_with(Some(crate::DemoOptions::default()))
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .create();
    app.get("/mcp/health").await.assert_status(404);
}

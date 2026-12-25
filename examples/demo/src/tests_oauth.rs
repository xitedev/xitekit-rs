//! OAuth sign-in of an agent (D241, D243) end to end in the demo: the authorization endpoint
//! fetches the agent's client metadata document (faked), stores the request, the consent page
//! shows it, the decision answers the agent's redirect URI, the code becomes tokens that reach
//! `/mcp`; and every refusal of D241 items 1, 2 and 5.

use laravel::Application;
use laravel::http::client::{self, HttpFake};
use laravel::prelude::*;
use laravel::testing::{MakesConsoleRequests, MakesHttpRequests, TestResponse};
use serde_json::{Value, json};
use xitekit_laravel_rust::mcp::xitekit_mcp::oauth::pkce;
use xitekit_laravel_rust::testing::inertia_visit;

use crate::tests_social::{Browser, json_client};
use crate::users::DEMO_PASSWORD;

const ADMIN: &str = "admin@example.test";
const VIEWER: &str = "viewer@example.test";
const CLIENT: &str = "https://agent.example.com/client.json";
const ASSERTION: &str = "https://assertion.example.com/client.json";
const JWT_BEARER: &str = "urn:ietf:params:oauth:grant-type:jwt-bearer";
const REDIRECT: &str = "https://agent.example.com/callback";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const RESOURCE: &str = "https://demo.example.test/mcp";
const ISSUER: &str = "https://demo.example.test";
const DECIDE: &str = xitekit_core::auth::AUTH_CONSENT;
/// The agent of the audit test, used by no other test (the audit list is process-wide).
const AUDITED: &str = "https://audited.example.com/client.json";
const AUDITED_REDIRECT: &str = "https://audited.example.com/callback";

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

fn document(client_id: &str, redirects: &[&str]) -> Value {
    json!({
        "client_id": client_id,
        "client_name": "Synthetic Agent",
        "redirect_uris": redirects,
        "token_endpoint_auth_method": "none",
    })
}

/// The agents' metadata documents: `agent` lists [`REDIRECT`], `trusted` is on the demo's
/// trusted list, `assertion` also lists a grant type this server does not have, `implicit` lists
/// only such types, `local` lists only a loopback redirect, `missing` answers 404, `moved`
/// redirects.
async fn documents(app: &Application) -> HttpFake {
    app.scope(async || {
        client::fake()
            .with(
                "https://agent.example.com/client.json",
                client::response()
                    .header("cache-control", "max-age=600")
                    .json(document(CLIENT, &[REDIRECT])),
            )
            .with(
                "https://trusted.example.com/client.json",
                document(
                    "https://trusted.example.com/client.json",
                    &["https://trusted.example.com/callback"],
                ),
            )
            .with(
                "https://local.example.com/client.json",
                document(
                    "https://local.example.com/client.json",
                    &["http://127.0.0.1:33418/callback"],
                ),
            )
            .with(
                "https://split.example.com/client.json",
                document(
                    "https://split.example.com/client.json",
                    &["https://other.example.net/callback"],
                ),
            )
            .with(
                "https://trusted.example.com/split.json",
                document(
                    "https://trusted.example.com/split.json",
                    &[
                        "https://other.example.net/callback",
                        "https://callback.example.com/cb",
                    ],
                ),
            )
            .with(
                "https://private.example.com/client.json",
                document("https://private.example.com/client.json", &[REDIRECT]),
            )
            .with(
                "https://mixed.example.com/client.json",
                document("https://mixed.example.com/client.json", &[REDIRECT]),
            )
            .with(
                "https://big.example.com/client.json",
                client::response().body(format!("{{\"pad\": \"{}\"}}", "x".repeat(17 * 1024))),
            )
            .with(
                "https://audited.example.com/client.json",
                document(AUDITED, &[AUDITED_REDIRECT]),
            )
            .with(
                "https://elsewhere.example.com/client.json",
                document(
                    "https://elsewhere.example.com/client.json",
                    &["https://elsewhere.example.com/callback"],
                ),
            )
            .with(ASSERTION, {
                let mut wide = document(ASSERTION, &[REDIRECT]);
                wide["grant_types"] = json!(["authorization_code", "refresh_token", JWT_BEARER]);
                wide["response_types"] = json!(["code"]);
                wide
            })
            .with("https://implicit.example.com/client.json", {
                let mut other = document("https://implicit.example.com/client.json", &[REDIRECT]);
                other["grant_types"] = json!(["implicit", JWT_BEARER]);
                other
            })
            .with("https://missing.example.com/client.json", 404)
            .with(
                "https://moved.example.com/client.json",
                client::response()
                    .status(302)
                    .header("location", "https://agent.example.com/client.json"),
            )
            .prevent_stray_requests()
    })
    .await
}

fn encode(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect()
}

fn authorize_url(client_id: &str, redirect: &str, extra: &str) -> String {
    format!(
        "/oauth/authorize?client_id={}&redirect_uri={}&response_type=code&code_challenge={}\
         &code_challenge_method=S256&state=st-1&scope=mcp%3Awrite{extra}",
        encode(client_id),
        encode(redirect),
        pkce::challenge_of(VERIFIER),
    )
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

fn private(response: &TestResponse) {
    assert_eq!(response.header("cache-control"), Some("no-store"));
    assert_eq!(response.header("referrer-policy"), Some("no-referrer"));
}

/// Authorizes and opens the consent page: the page's `consent` state.
async fn consent(app: &Application, browser: &mut Browser, url: &str) -> Value {
    let stored = browser.send(app.get(url)).await;
    stored.assert_status(303);
    private(stored);
    assert_eq!(
        stored.header("location"),
        Some(crate::mcp::CONSENT_PAGE),
        "no OAuth query stays in the page URL"
    );
    let page = browser
        .send(inertia_visit(app.get(crate::mcp::CONSENT_PAGE), ""))
        .await;
    page.assert_ok();
    private(page);
    assert_eq!(page.header("x-frame-options"), Some("DENY"));
    assert!(
        page.header("content-security-policy")
            .is_some_and(|policy| policy.contains("frame-ancestors 'none'")),
        "the page cannot be framed"
    );
    let state = page.json()["props"]["schema"]["consent"].clone();
    assert!(state.is_object(), "{}", page.text());
    state
}

/// A decision's answer.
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

    fn json(&self) -> &Value {
        &self.body
    }
}

async fn decide(app: &Application, browser: &mut Browser, body: Value) -> Answer {
    let response = browser.send(json_client(app.post(DECIDE)).json(body)).await;
    private(response);
    Answer {
        status: response.status().as_u16(),
        body: serde_json::from_str(&response.text()).unwrap_or(Value::Null),
    }
}

fn query(url: &str) -> Vec<(String, String)> {
    let (_, query) = url.split_once('?').expect("a query");
    url::form_urlencoded::parse(query.as_bytes())
        .into_owned()
        .collect()
}

fn param(url: &str, name: &str) -> Option<String> {
    query(url)
        .into_iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

async fn tools(app: &Application, token: &str) -> Vec<String> {
    let response = app
        .post("/mcp")
        .json(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}))
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2025-06-18")
        .header("Authorization", format!("Bearer {token}"))
        .await;
    response.assert_ok();
    let mut names: Vec<String> = response.json()["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    names
}

#[laravel::test]
async fn an_agent_signs_in_through_the_consent_page() {
    let directory = tempfile::TempDir::new().unwrap();
    let app = demo(directory.path()).await;
    let http = documents(&app).await;

    // A guest logs in first: the authorization endpoint is behind sign-in.
    let guest = app.get(authorize_url(CLIENT, REDIRECT, "")).await;
    assert!(guest.status().is_redirection());
    assert!(
        guest
            .header("location")
            .is_some_and(|location| location.ends_with("/login"))
    );

    let mut admin = log_in(&app, ADMIN).await;
    let state = consent(&app, &mut admin, &authorize_url(CLIENT, REDIRECT, "")).await;
    http.assert_sent(|sent| sent.url() == CLIENT);
    assert_eq!(state["client"]["name"], "Synthetic Agent");
    assert_eq!(state["client"]["clientHost"], "agent.example.com");
    assert_eq!(state["client"]["verified"], false);
    assert_eq!(state["redirectHost"], "agent.example.com");
    assert_eq!(state["loopbackOnly"], false);
    assert_eq!(state["account"], ADMIN);
    assert_eq!(state["requested"], "write");
    assert_eq!(state["reauth"], json!(["write", "full"]));
    let request = state["request"].as_str().unwrap().to_owned();
    // Nothing of the OAuth query travels in props.
    let text = state.to_string();
    assert!(!text.contains("st-1") && !text.contains(&pkce::challenge_of(VERIFIER)));

    // Write needs the password; a failure is a 422 that leaves the request unspent.
    let refused = decide(
        &app,
        &mut admin,
        json!({"request": request, "decision": "approve", "level": "write", "values": {}}),
    )
    .await;
    refused.assert_status(422);
    let wrong = decide(
        &app,
        &mut admin,
        json!({"request": request, "decision": "approve", "level": "write",
               "values": {"current_password": "Synthetic-Wrong-0001"}}),
    )
    .await;
    wrong.assert_status(422);
    // A decision without `X-Xitekit` or as an Inertia visit is a 400.
    admin
        .send(
            app.post(DECIDE)
                .header("Accept", "application/json")
                .json(json!({"request": request})),
        )
        .await
        .assert_status(400);

    let approved = decide(
        &app,
        &mut admin,
        json!({"request": request, "decision": "approve", "level": "write",
               "values": {"current_password": DEMO_PASSWORD}}),
    )
    .await;
    approved.assert_ok();
    let redirect = approved.json()["redirect"].as_str().unwrap().to_owned();
    assert!(
        redirect.starts_with(&format!("{REDIRECT}?code=")),
        "{redirect}"
    );
    assert_eq!(param(&redirect, "state").as_deref(), Some("st-1"));
    assert_eq!(param(&redirect, "iss").as_deref(), Some(ISSUER));
    let code = param(&redirect, "code").unwrap();

    // The request is spent: a second decision is a 409.
    decide(
        &app,
        &mut admin,
        json!({"request": request, "decision": "deny"}),
    )
    .await
    .assert_status(409);

    let tokens = app
        .post("/oauth/token")
        .form([
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", REDIRECT),
            ("code_verifier", VERIFIER),
            ("client_id", CLIENT),
            ("resource", RESOURCE),
        ])
        .await;
    tokens.assert_ok();
    let access = tokens.json()["access_token"].as_str().unwrap().to_owned();
    assert_eq!(tokens.json()["scope"], "mcp:write");
    assert_eq!(
        tools(&app, &access).await,
        ["items_list", "items_touch", "whoami"]
    );

    // The profile lists the connection, without token, code or redirect URI.
    let page = admin
        .send(inertia_visit(app.get(crate::mcp::SETTINGS_PAGE), ""))
        .await;
    page.assert_ok();
    let connections = page.json()["props"]["schema"]["mcp"]["connections"].clone();
    assert_eq!(connections.as_array().unwrap().len(), 1, "{connections}");
    let connection = &connections[0];
    assert_eq!(connection["client"]["clientHost"], "agent.example.com");
    assert_eq!(connection["level"], "write");
    assert!(!connection.to_string().contains("callback"));
    let id = connection["id"].as_i64().unwrap();
    let path = |action: &str| format!("/_xk/profile/mcp/connections/{id}/{action}");

    // Lowering needs no password and applies on the agent's next call.
    let lowered = admin
        .send(json_client(app.post(path("level"))).json(json!({"level": "read"})))
        .await;
    lowered.assert_ok();
    assert_eq!(lowered.json()["connection"]["level"], "read");
    assert_eq!(tools(&app, &access).await, ["items_list", "whoami"]);
    // A raise re-authenticates.
    admin
        .send(json_client(app.post(path("level"))).json(json!({"level": "write"})))
        .await
        .assert_status(422);
    admin
        .send(json_client(app.post(path("level"))).json(json!({
            "level": "write", "values": {"current_password": DEMO_PASSWORD}
        })))
        .await
        .assert_ok();
    assert_eq!(
        tools(&app, &access).await,
        ["items_list", "items_touch", "whoami"]
    );

    // Another actor gets the bare 404, and above the viewer's cap is refused.
    let mut viewer = log_in(&app, VIEWER).await;
    viewer
        .send(json_client(app.post(path("revoke"))).json(json!({})))
        .await
        .assert_status(404);
    viewer
        .send(json_client(app.post(path("level"))).json(json!({"level": "read"})))
        .await
        .assert_status(404);

    // Revoking ends the grant: the access and refresh tokens stop at once.
    let revoked = admin
        .send(json_client(app.post(path("revoke"))).json(json!({})))
        .await;
    revoked.assert_ok();
    assert_eq!(revoked.json(), json!({"status": "revoked"}));
    app.post("/mcp")
        .json(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}))
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2025-06-18")
        .header("Authorization", format!("Bearer {access}"))
        .await
        .assert_status(401);
    let refresh = tokens.json()["refresh_token"].as_str().unwrap().to_owned();
    app.post("/oauth/token")
        .form([
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.as_str()),
            ("client_id", CLIENT),
        ])
        .await
        .assert_status(400);
}

#[laravel::test]
async fn an_agent_listing_other_grants_connects_but_cannot_use_them() {
    let directory = tempfile::TempDir::new().unwrap();
    let app = demo(directory.path()).await;
    let _http = documents(&app).await;
    let mut admin = log_in(&app, ADMIN).await;
    let state = consent(&app, &mut admin, &authorize_url(ASSERTION, REDIRECT, "")).await;
    assert_eq!(state["client"]["clientHost"], "assertion.example.com");
    let approved = decide(
        &app,
        &mut admin,
        json!({"request": state["request"], "decision": "approve", "level": "write",
               "values": {"current_password": DEMO_PASSWORD}}),
    )
    .await;
    approved.assert_ok();
    let code = param(approved.json()["redirect"].as_str().unwrap(), "code").unwrap();

    let refused = app
        .post("/oauth/token")
        .form([
            ("grant_type", JWT_BEARER),
            ("client_id", ASSERTION),
            ("assertion", "a.b.c"),
        ])
        .await;
    refused.assert_status(400);
    assert_eq!(refused.json()["error"], "unsupported_grant_type");

    let exchanged = app
        .post("/oauth/token")
        .form([
            ("grant_type", "authorization_code"),
            ("client_id", ASSERTION),
            ("code", code.as_str()),
            ("redirect_uri", REDIRECT),
            ("code_verifier", VERIFIER),
        ])
        .await;
    exchanged.assert_ok();
    assert!(exchanged.json()["access_token"].is_string());
}

#[laravel::test]
async fn untrusted_requests_are_an_error_page_and_later_errors_redirect() {
    let directory = tempfile::TempDir::new().unwrap();
    let app = demo(directory.path()).await;
    let http = documents(&app).await;
    let mut admin = log_in(&app, ADMIN).await;

    // Before the client and redirect URI are trusted: a 400 page, never a redirect.
    for url in [
        authorize_url("xkmcp_client_unknownunknownunknow", REDIRECT, ""),
        authorize_url(CLIENT, "https://evil.example.com/callback", ""),
        authorize_url("https://missing.example.com/client.json", REDIRECT, ""),
        authorize_url("https://implicit.example.com/client.json", REDIRECT, ""),
        authorize_url("https://moved.example.com/client.json", REDIRECT, ""),
        authorize_url("https://private.example.com/client.json", REDIRECT, ""),
        authorize_url("https://mixed.example.com/client.json", REDIRECT, ""),
        authorize_url("https://big.example.com/client.json", REDIRECT, ""),
        authorize_url("https://unknown.example.org/client.json", REDIRECT, ""),
        authorize_url(CLIENT, REDIRECT, "&client_id=again"),
        "/oauth/authorize?client_id=x".to_owned(),
    ] {
        let response = admin.send(app.get(&url)).await;
        assert_eq!(response.status().as_u16(), 400, "{url}");
        assert!(response.header("location").is_none(), "{url}");
    }
    // Fetched, then refused for its types.
    http.assert_sent(|sent| sent.url() == "https://implicit.example.com/client.json");
    // Hosts that resolve to a private address are never fetched, and a redirect is never
    // followed: the agent's document was fetched once (for the unregistered redirect above).
    http.assert_not_sent(|sent| {
        sent.url().contains("private.example.com") || sent.url().contains("mixed.example.com")
    });
    assert_eq!(
        http.sent()
            .iter()
            .filter(|sent| sent.url() == CLIENT)
            .count(),
        1
    );

    // After: the agent gets the error with its state and our issuer.
    let response = admin
        .send(app.get(authorize_url(
            CLIENT,
            REDIRECT,
            "&resource=https%3A%2F%2Fother.example.com%2Fmcp",
        )))
        .await;
    response.assert_status(303);
    let location = response.header("location").unwrap().to_owned();
    assert!(location.starts_with(REDIRECT), "{location}");
    assert_eq!(param(&location, "error").as_deref(), Some("invalid_target"));
    assert_eq!(param(&location, "state").as_deref(), Some("st-1"));
    assert_eq!(param(&location, "iss").as_deref(), Some(ISSUER));

    let response = admin
        .send(app.get(authorize_url(
            CLIENT,
            REDIRECT,
            "&request_uri=https%3A%2F%2Fagent.example.com%2Fr",
        )))
        .await;
    response.assert_status(303);
    let location = response.header("location").unwrap().to_owned();
    assert_eq!(
        param(&location, "error").as_deref(),
        Some("invalid_request")
    );

    // An Inertia visit gets a full document load instead.
    let visit = admin
        .send(inertia_visit(
            app.get(authorize_url(CLIENT, REDIRECT, "")),
            "",
        ))
        .await;
    visit.assert_status(409);
    assert!(
        visit
            .header("x-inertia-location")
            .is_some_and(|location| location.starts_with("/oauth/authorize?"))
    );

    // No stored request: the consent page is a 400 page.
    let mut viewer = log_in(&app, VIEWER).await;
    viewer
        .send(app.get(crate::mcp::CONSENT_PAGE))
        .await
        .assert_status(400);
}

#[laravel::test]
async fn a_denial_answers_access_denied_and_requests_stay_with_their_session() {
    let directory = tempfile::TempDir::new().unwrap();
    let app = demo(directory.path()).await;
    let _http = documents(&app).await;
    let mut admin = log_in(&app, ADMIN).await;
    let first = consent(&app, &mut admin, &authorize_url(CLIENT, REDIRECT, "")).await;
    let first = first["request"].as_str().unwrap().to_owned();

    // Another actor (and session) cannot decide it, and a level above its cap is a 422.
    let mut viewer = log_in(&app, VIEWER).await;
    decide(
        &app,
        &mut viewer,
        json!({"request": first, "decision": "deny"}),
    )
    .await
    .assert_status(409);
    let own = consent(&app, &mut viewer, &authorize_url(CLIENT, REDIRECT, "")).await;
    assert_eq!(own["levels"][2], json!({"id": "full", "allowed": false}));
    let above = decide(
        &app,
        &mut viewer,
        json!({"request": own["request"], "decision": "approve", "level": "full",
               "values": {"current_password": DEMO_PASSWORD}}),
    )
    .await;
    above.assert_status(422);
    assert!(above.json()["errors"]["level"].is_array(), "{}", above.body);

    // Five more requests in the admin's session drop the oldest.
    for _ in 0..5 {
        consent(&app, &mut admin, &authorize_url(CLIENT, REDIRECT, "")).await;
    }
    decide(
        &app,
        &mut admin,
        json!({"request": first, "decision": "deny"}),
    )
    .await
    .assert_status(409);

    let latest = consent(&app, &mut admin, &authorize_url(CLIENT, REDIRECT, "")).await;
    let denied = decide(
        &app,
        &mut admin,
        json!({"request": latest["request"], "decision": "deny"}),
    )
    .await;
    denied.assert_ok();
    let redirect = denied.json()["redirect"].as_str().unwrap().to_owned();
    assert_eq!(param(&redirect, "error").as_deref(), Some("access_denied"));
    assert_eq!(param(&redirect, "state").as_deref(), Some("st-1"));
    assert_eq!(param(&redirect, "iss").as_deref(), Some(ISSUER));
    assert!(param(&redirect, "code").is_none());
}

#[laravel::test]
async fn verified_needs_a_trusted_host_and_a_public_redirect() {
    let directory = tempfile::TempDir::new().unwrap();
    let app = demo(directory.path()).await;
    let _http = documents(&app).await;
    let mut admin = log_in(&app, ADMIN).await;

    let trusted = consent(
        &app,
        &mut admin,
        &authorize_url(
            "https://trusted.example.com/client.json",
            "https://trusted.example.com/callback",
            "",
        ),
    )
    .await;
    assert_eq!(trusted["client"]["verified"], true);

    // Verified needs the redirect host on the list too.
    let split = |client: &str, redirect: &str| authorize_url(client, redirect, "");
    for (client, redirect, verified) in [
        (
            "https://trusted.example.com/split.json",
            "https://other.example.net/callback",
            false,
        ),
        (
            "https://trusted.example.com/split.json",
            "https://callback.example.com/cb",
            true,
        ),
        (
            "https://split.example.com/client.json",
            "https://other.example.net/callback",
            false,
        ),
    ] {
        let state = consent(&app, &mut admin, &split(client, redirect)).await;
        assert_eq!(state["client"]["verified"], verified, "{client} {redirect}");
    }

    let local = consent(
        &app,
        &mut admin,
        &authorize_url(
            "https://local.example.com/client.json",
            "http://127.0.0.1:33418/callback",
            "",
        ),
    )
    .await;
    assert_eq!(local["client"]["verified"], false);
    assert_eq!(local["loopbackOnly"], true);
    assert_eq!(local["redirectHost"], "127.0.0.1:33418");
    assert_eq!(local["client"]["clientHost"], "local.example.com");
}

#[laravel::test]
async fn a_request_belongs_to_its_session_and_expires() {
    let directory = tempfile::TempDir::new().unwrap();
    let app = demo(directory.path()).await;
    let _http = documents(&app).await;
    let mut admin = log_in(&app, ADMIN).await;
    let state = consent(&app, &mut admin, &authorize_url(CLIENT, REDIRECT, "")).await;
    let request = state["request"].clone();

    // The same actor in another session cannot decide it.
    let mut elsewhere = log_in(&app, ADMIN).await;
    decide(
        &app,
        &mut elsewhere,
        json!({"request": request, "decision": "deny"}),
    )
    .await
    .assert_status(409);
    // A guest gets a 401, an Inertia visit a 400.
    let guest = json_client(app.post(DECIDE))
        .json(json!({"request": request, "decision": "deny"}))
        .await;
    guest.assert_status(401);
    admin
        .send(
            json_client(app.post(DECIDE))
                .header("X-Inertia", "true")
                .json(json!({"request": request, "decision": "deny"})),
        )
        .await
        .assert_status(400);

    // After 10 minutes it is gone.
    app.travel(11.minutes());
    decide(
        &app,
        &mut admin,
        json!({"request": request, "decision": "deny"}),
    )
    .await
    .assert_status(409);
}

#[laravel::test]
async fn a_disabled_client_cannot_be_approved() {
    let directory = tempfile::TempDir::new().unwrap();
    let app = demo(directory.path()).await;
    let _http = documents(&app).await;
    let mut admin = log_in(&app, ADMIN).await;
    let state = consent(&app, &mut admin, &authorize_url(CLIENT, REDIRECT, "")).await;

    app.scope(async || xitekit_laravel_rust::mcp::clients::disable(CLIENT).await)
        .await
        .unwrap();
    decide(
        &app,
        &mut admin,
        json!({"request": state["request"], "decision": "approve", "level": "read"}),
    )
    .await
    .assert_status(409);
    admin
        .send(app.get(authorize_url(CLIENT, REDIRECT, "")))
        .await
        .assert_status(400);
}

/// Connects the agent at `level` for the signed-in `browser`: its access and refresh tokens.
async fn connect(app: &Application, browser: &mut Browser, level: &str) -> (String, String) {
    let state = consent(app, browser, &authorize_url(CLIENT, REDIRECT, "")).await;
    let approved = decide(
        app,
        browser,
        json!({"request": state["request"], "decision": "approve", "level": level,
               "values": {"current_password": DEMO_PASSWORD}}),
    )
    .await;
    approved.assert_ok();
    let code = param(approved.json()["redirect"].as_str().unwrap(), "code").unwrap();
    let tokens = app
        .post("/oauth/token")
        .form([
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", REDIRECT),
            ("code_verifier", VERIFIER),
            ("client_id", CLIENT),
        ])
        .await;
    tokens.assert_ok();
    let body = tokens.json();
    (
        body["access_token"].as_str().unwrap().to_owned(),
        body["refresh_token"].as_str().unwrap().to_owned(),
    )
}

async fn connection_call(
    app: &Application,
    browser: &mut Browser,
    path: &str,
    body: Value,
) -> Answer {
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

async fn only_connection(app: &Application, browser: &mut Browser) -> Value {
    let page = browser
        .send(inertia_visit(app.get(crate::mcp::SETTINGS_PAGE), ""))
        .await;
    page.assert_ok();
    let connections = page.json()["props"]["schema"]["mcp"]["connections"].clone();
    assert_eq!(connections.as_array().unwrap().len(), 1, "{connections}");
    let text = connections.to_string();
    assert!(
        !text.contains("xkmcp_") && !text.contains("redirect"),
        "{text}"
    );
    connections[0].clone()
}

#[laravel::test]
async fn a_connection_level_is_capped_clamped_and_narrowed_tokens_stay_narrow() {
    let directory = tempfile::TempDir::new().unwrap();
    let app = demo(directory.path()).await;
    let _http = documents(&app).await;

    // Above the viewer's cap is refused.
    let mut viewer = log_in(&app, VIEWER).await;
    connect(&app, &mut viewer, "read").await;
    let id = only_connection(&app, &mut viewer).await["id"]
        .as_i64()
        .unwrap();
    connection_call(
        &app,
        &mut viewer,
        &format!("/_xk/profile/mcp/connections/{id}/level"),
        json!({"level": "full", "values": {"current_password": DEMO_PASSWORD}}),
    )
    .await
    .assert_status(403);

    // A grant consented at read lasts 180 days; after 31, full (30 days) is too short for it and
    // nothing changes, while write clamps it to 90 days from consent.
    let mut admin = log_in(&app, ADMIN).await;
    connect(&app, &mut admin, "read").await;
    let connection = only_connection(&app, &mut admin).await;
    let id = connection["id"].as_i64().unwrap();
    let created = connection["createdAt"].as_str().unwrap().to_owned();
    let level = format!("/_xk/profile/mcp/connections/{id}/level");
    app.travel(31.days());
    // The refresh token outlived its idle life; the grant stays.
    let mut admin = log_in(&app, ADMIN).await;
    let refused = connection_call(
        &app,
        &mut admin,
        &level,
        json!({"level": "full", "values": {"current_password": DEMO_PASSWORD}}),
    )
    .await;
    refused.assert_status(422);
    assert_eq!(only_connection(&app, &mut admin).await["level"], "read");
    let raised = connection_call(
        &app,
        &mut admin,
        &level,
        json!({"level": "write", "values": {"current_password": DEMO_PASSWORD}}),
    )
    .await;
    raised.assert_ok();
    let expires = raised.json()["connection"]["expiresAt"].as_str().unwrap();
    let days = |instant: &str| {
        instant
            .parse::<laravel::time::Timestamp>()
            .unwrap()
            .as_second()
            / 86_400
    };
    assert_eq!(days(expires) - days(&created), 90);

    // Revoking twice: the second is the bare 404.
    let revoke = format!("/_xk/profile/mcp/connections/{id}/revoke");
    connection_call(&app, &mut admin, &revoke, json!({}))
        .await
        .assert_ok();
    connection_call(&app, &mut admin, &revoke, json!({}))
        .await
        .assert_status(404);
}

#[laravel::test]
async fn a_lowered_connection_refuses_a_wider_refresh_scope() {
    let directory = tempfile::TempDir::new().unwrap();
    let app = demo(directory.path()).await;
    let _http = documents(&app).await;
    let mut admin = log_in(&app, ADMIN).await;
    let (_, refresh) = connect(&app, &mut admin, "write").await;
    let id = only_connection(&app, &mut admin).await["id"]
        .as_i64()
        .unwrap();

    connection_call(
        &app,
        &mut admin,
        &format!("/_xk/profile/mcp/connections/{id}/level"),
        json!({"level": "read"}),
    )
    .await
    .assert_ok();
    let wider = app
        .post("/oauth/token")
        .form([
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.as_str()),
            ("client_id", CLIENT),
            ("scope", "mcp:write"),
        ])
        .await;
    wider.assert_status(400);
    assert_eq!(wider.json()["error"], "invalid_scope");
    let rotated = app
        .post("/oauth/token")
        .form([
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.as_str()),
            ("client_id", CLIENT),
        ])
        .await;
    rotated.assert_ok();
    assert_eq!(rotated.json()["scope"], "mcp:read");
}

/// The audit entries of the [`AUDITED`] agent: (action, level, reason).
fn audits() -> Vec<(String, Option<String>, Option<String>)> {
    crate::mcp::AUDITS
        .lock()
        .unwrap()
        .iter()
        .filter(|entry| entry.client_id == AUDITED)
        .map(|entry| {
            (
                entry.action.to_owned(),
                entry.level.map(|level| level.as_str().to_owned()),
                entry.reason.map(str::to_owned),
            )
        })
        .collect()
}

/// Approves the [`AUDITED`] agent at `read` and exchanges the code: the code and the tokens.
async fn audited_grant(app: &Application, browser: &mut Browser) -> (String, Value) {
    let state = consent(app, browser, &authorize_url(AUDITED, AUDITED_REDIRECT, "")).await;
    let approved = decide(
        app,
        browser,
        json!({"request": state["request"], "decision": "approve", "level": "read"}),
    )
    .await;
    approved.assert_ok();
    let code = param(approved.json()["redirect"].as_str().unwrap(), "code").unwrap();
    let tokens = app
        .post("/oauth/token")
        .form([
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", AUDITED_REDIRECT),
            ("code_verifier", VERIFIER),
            ("client_id", AUDITED),
        ])
        .await;
    tokens.assert_ok();
    let body = tokens.json();
    (code, body)
}

#[laravel::test]
async fn oauth_events_are_audited_without_secrets() {
    let directory = tempfile::TempDir::new().unwrap();
    let app = demo(directory.path()).await;
    let _http = documents(&app).await;
    let mut admin = log_in(&app, ADMIN).await;
    let url = authorize_url(AUDITED, AUDITED_REDIRECT, "");

    let state = consent(&app, &mut admin, &url).await;
    decide(
        &app,
        &mut admin,
        json!({"request": state["request"], "decision": "deny"}),
    )
    .await
    .assert_ok();

    let state = consent(&app, &mut admin, &url).await;
    let approved = decide(
        &app,
        &mut admin,
        json!({"request": state["request"], "decision": "approve", "level": "read"}),
    )
    .await;
    approved.assert_ok();
    let code = param(approved.json()["redirect"].as_str().unwrap(), "code").unwrap();
    let exchange = || {
        app.post("/oauth/token").form([
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", AUDITED_REDIRECT),
            ("code_verifier", VERIFIER),
            ("client_id", AUDITED),
        ])
    };
    exchange().await.assert_ok();
    let id = only_connection(&app, &mut admin).await["id"]
        .as_i64()
        .unwrap();
    connection_call(
        &app,
        &mut admin,
        &format!("/_xk/profile/mcp/connections/{id}/level"),
        json!({"level": "write", "values": {"current_password": DEMO_PASSWORD}}),
    )
    .await
    .assert_ok();
    // The code again: the grant ends as a replay.
    exchange().await.assert_status(400);

    // A second grant, revoked from the profile.
    let (_, second) = audited_grant(&app, &mut admin).await;
    let id = only_connection(&app, &mut admin).await["id"]
        .as_i64()
        .unwrap();
    connection_call(
        &app,
        &mut admin,
        &format!("/_xk/profile/mcp/connections/{id}/revoke"),
        json!({}),
    )
    .await
    .assert_ok();

    // A third, whose refresh token is replayed after the leeway.
    let (_, third) = audited_grant(&app, &mut admin).await;
    let refresh = |token: String| {
        app.post("/oauth/token").form([
            ("grant_type", "refresh_token".to_owned()),
            ("refresh_token", token),
            ("client_id", AUDITED.to_owned()),
        ])
    };
    let first_refresh = third["refresh_token"].as_str().unwrap().to_owned();
    refresh(first_refresh.clone()).await.assert_ok();
    app.travel(31.seconds());
    refresh(first_refresh).await.assert_status(400);

    // A fourth, revoked by the agent.
    let (_, fourth) = audited_grant(&app, &mut admin).await;
    app.post("/oauth/revoke")
        .form([
            ("token", fourth["refresh_token"].as_str().unwrap()),
            ("client_id", AUDITED),
        ])
        .await
        .assert_ok();

    let some = |text: &str| Some(text.to_owned());
    assert_eq!(
        audits(),
        vec![
            ("mcp.oauth.denied".to_owned(), None, None),
            ("mcp.oauth.authorized".to_owned(), some("read"), None),
            ("mcp.oauth.connected".to_owned(), some("read"), None),
            ("mcp.oauth.connection_level".to_owned(), some("write"), None),
            (
                "mcp.oauth.connection_ended".to_owned(),
                None,
                some("code_replay")
            ),
            ("mcp.oauth.authorized".to_owned(), some("read"), None),
            ("mcp.oauth.connected".to_owned(), some("read"), None),
            ("mcp.oauth.connection_revoked".to_owned(), None, None),
            ("mcp.oauth.authorized".to_owned(), some("read"), None),
            ("mcp.oauth.connected".to_owned(), some("read"), None),
            (
                "mcp.oauth.connection_ended".to_owned(),
                None,
                some("refresh_reuse")
            ),
            ("mcp.oauth.authorized".to_owned(), some("read"), None),
            ("mcp.oauth.connected".to_owned(), some("read"), None),
            (
                "mcp.oauth.connection_ended".to_owned(),
                None,
                some("client_revoked")
            ),
        ]
    );
    let entries = format!("{:?}", *crate::mcp::AUDITS.lock().unwrap());
    for secret in [
        "xkmcp_",
        code.as_str(),
        "st-1",
        "/callback",
        second["access_token"].as_str().unwrap(),
        third["refresh_token"].as_str().unwrap(),
    ] {
        assert!(!entries.contains(secret), "an audit entry carries {secret}");
    }
}

#[laravel::test]
async fn a_redirect_host_off_the_list_is_an_error_page() {
    let directory = tempfile::TempDir::new().unwrap();
    let app = demo(directory.path()).await;
    let _http = documents(&app).await;
    let mut admin = log_in(&app, ADMIN).await;
    let response = admin
        .send(app.get(authorize_url(
            "https://elsewhere.example.com/client.json",
            "https://elsewhere.example.com/callback",
            "",
        )))
        .await;
    response.assert_status(400);
    assert!(response.header("location").is_none());
    // A loopback redirect stays allowed whatever the list says.
    consent(
        &app,
        &mut admin,
        &authorize_url(
            "https://local.example.com/client.json",
            "http://127.0.0.1:33418/callback",
            "",
        ),
    )
    .await;
}

#[laravel::test]
async fn clients_are_registered_and_disabled_from_the_console() {
    let directory = tempfile::TempDir::new().unwrap();
    let app = demo(directory.path()).await;
    let created = app
        .command(
            "mcp:client:create Agent --redirect-uri https://agent.example.com/cb --confidential",
        )
        .await;
    created.assert_successful();
    let output = format!("{}{}", created.output(), created.error_output());
    let client_id = output
        .lines()
        .find_map(|line| line.trim().strip_prefix("client_id: "))
        .expect("the client id")
        .to_owned();
    assert!(output.contains("client_secret: "), "{output}");
    app.command("mcp:client:create Agent --redirect-uri https://127.0.0.1/cb")
        .await
        .assert_exit_code(1);
    app.command(&format!("mcp:client:disable {client_id}"))
        .await
        .assert_successful();
    app.command(&format!("mcp:client:disable {client_id}"))
        .await
        .assert_exit_code(1);
    app.command("mcp:prune")
        .await
        .assert_successful()
        .assert_error_output_contains("MCP rows pruned");
}

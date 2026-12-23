//! The MCP adapter (D242, D243): personal tokens, the bearer guard, the step-up answer, tools
//! filtered by permission and level, write guards on the database, budgets and the audit, on
//! the test database (SQLite, or `XK_TEST_DATABASE_URL`) through the real `/mcp` route.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};

use std::sync::{Arc, Mutex};

use laravel::Application;
use laravel::auth::Authenticatable;
use laravel::hash::PasswordHash;
use laravel::prelude::*;
use laravel::testing::{MakesConsoleRequests, MakesHttpRequests, TestResponse};
use serde_json::{Value, json};
use tempfile::TempDir;
use xitekit_core::auth::{LevelDays, McpLimits};
use xitekit_laravel_rust::mcp::tokens::{self, Owner, Refused};
use xitekit_laravel_rust::mcp::xitekit_mcp::Registry;
use xitekit_laravel_rust::mcp::xitekit_mcp::oauth::pkce;
use xitekit_laravel_rust::mcp::{
    AuditEntry, Budget, McpApp, McpInfo, McpLevel, McpMaxLevel, McpServer, Mode, NoArgs, Principal,
    Tool, ToolError,
};
use xitekit_laravel_rust::mcp::{clients, grants};
use xitekit_laravel_rust::testing::TestDatabase;

laravel::db::migrations!(fn migrations = "tests/mcp_migrations");

#[derive(Clone, Debug)]
struct Admin {
    id: i64,
}

impl Authenticatable for Admin {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        self.id
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }

    fn remember_token(&self) -> Option<&str> {
        None
    }
}

/// One actor the test application knows: active, cap, permissions.
#[derive(Clone)]
struct Account {
    active: bool,
    cap: McpMaxLevel,
    permissions: Vec<&'static str>,
}

#[derive(Default)]
struct State {
    accounts: Mutex<HashMap<i64, Account>>,
    audit: Mutex<Vec<AuditEntry>>,
    renames: AtomicU32,
    purges: AtomicU32,
    budget: Mutex<Budget>,
}

struct TestMcp {
    registry: Registry<Arc<State>>,
    state: Arc<State>,
}

impl TestMcp {
    fn new(state: Arc<State>) -> Self {
        let registry = Registry::new([
            Tool::whoami("whoami", "Who the actor is.", |_: Arc<State>| async {
                Ok::<_, ToolError>(json!({ "ok": true }))
            }),
            Tool::read(
                "items_list",
                "items.view",
                "Lists items.",
                |_: Arc<State>, _: NoArgs| async { Ok::<_, ToolError>(json!({ "items": [1, 2] })) },
            ),
            Tool::read(
                "secrets_list",
                "secrets.view",
                "Lists secrets.",
                |_: Arc<State>, _: NoArgs| async { Ok::<_, ToolError>(json!({ "secrets": [] })) },
            ),
            Tool::write(
                "items_rename",
                "items.manage",
                "Renames an item.",
                |state: Arc<State>, _: NoArgs, mode: Mode| async move {
                    if mode == Mode::Apply {
                        state.renames.fetch_add(1, Ordering::SeqCst);
                    }
                    Ok::<_, ToolError>(json!({ "applied": mode == Mode::Apply }))
                },
            ),
            Tool::two_step(
                "items_purge",
                "items.manage",
                "Deletes all items.",
                |state: Arc<State>, _: NoArgs, mode: Mode| async move {
                    if mode == Mode::Apply {
                        state.purges.fetch_add(1, Ordering::SeqCst);
                    }
                    Ok::<_, ToolError>(json!({ "would_delete": 2 }))
                },
            ),
        ])
        .unwrap();
        Self { registry, state }
    }

    fn account(&self, id: &str) -> Option<Account> {
        let id: i64 = id.parse().ok()?;
        self.state.accounts.lock().unwrap().get(&id).cloned()
    }
}

impl McpApp for TestMcp {
    type User = Admin;
    type Ctx = Arc<State>;
    const USER_TYPE: &'static str = "admin";

    fn registry(&self) -> &Registry<Arc<State>> {
        &self.registry
    }

    fn mcp_url(&self) -> String {
        "https://app.example.test/mcp".to_owned()
    }

    fn impersonated(&self, _request: &Request) -> bool {
        false
    }

    fn account(&self, user: &Admin) -> String {
        format!("admin {}", user.id)
    }

    fn info(&self) -> McpInfo {
        McpInfo::new("test-admin", "1.0.0").instructions("Start with whoami.")
    }

    async fn user(&self, id: &str) -> laravel::Result<Option<Admin>> {
        Ok(self
            .account(id)
            .filter(|account| account.active)
            .map(|_| Admin {
                id: id.parse().unwrap(),
            }))
    }

    async fn max_level(&self, user: &Admin) -> laravel::Result<McpMaxLevel> {
        Ok(self
            .account(&user.id.to_string())
            .map_or(McpMaxLevel::None, |account| account.cap))
    }

    async fn permissions(&self, user: &Admin) -> laravel::Result<HashSet<String>> {
        Ok(self
            .account(&user.id.to_string())
            .map(|account| {
                account
                    .permissions
                    .iter()
                    .map(|p| (*p).to_owned())
                    .collect()
            })
            .unwrap_or_default())
    }

    fn context(&self, _user: &Admin, _principal: &Principal, _request_id: &str) -> Arc<State> {
        Arc::clone(&self.state)
    }

    async fn audit(&self, _user: &Admin, entry: &AuditEntry) -> laravel::Result<()> {
        self.state.audit.lock().unwrap().push(entry.clone());
        Ok(())
    }

    fn budget(&self) -> Budget {
        *self.state.budget.lock().unwrap()
    }
}

async fn mcp(request: Request) -> laravel::Result<Response> {
    laravel::container::resolve::<McpServer<TestMcp>>()
        .await?
        .handle(request)
        .await
}

async fn oauth_token(request: Request) -> laravel::Result<Response> {
    laravel::container::resolve::<McpServer<TestMcp>>()
        .await?
        .oauth_token(request)
        .await
}

async fn oauth_revoke(request: Request) -> laravel::Result<Response> {
    laravel::container::resolve::<McpServer<TestMcp>>()
        .await?
        .oauth_revoke(request)
        .await
}

async fn authorization_server() -> laravel::Result<Response> {
    Ok(laravel::container::resolve::<McpServer<TestMcp>>()
        .await?
        .authorization_server_metadata())
}

async fn protected_resource() -> laravel::Result<Response> {
    Ok(laravel::container::resolve::<McpServer<TestMcp>>()
        .await?
        .protected_resource_metadata())
}

struct Harness {
    app: Application,
    state: Arc<State>,
    _directory: TempDir,
}

async fn harness() -> Harness {
    let directory = TempDir::new().unwrap();
    let state = Arc::new(State::default());
    *state.budget.lock().unwrap() = Budget::default();
    let server_state = Arc::clone(&state);
    let app = TestDatabase::create(directory.path())
        .await
        .configure(
            Application::configure()
                .for_testing(directory.path())
                .with_services(move |app| {
                    app.instance(McpServer::new(TestMcp::new(Arc::clone(&server_state))));
                })
                .with_routing(|routing, _| {
                    routing.routes(|route| {
                        route.post("/mcp", mcp);
                        route.post("/oauth/token", oauth_token);
                        route.post("/oauth/revoke", oauth_revoke);
                        route.get(
                            "/.well-known/oauth-authorization-server",
                            authorization_server,
                        );
                        route.get(
                            "/.well-known/oauth-protected-resource/mcp",
                            protected_resource,
                        );
                    });
                })
                .with_migrations(migrations()),
        )
        .create();
    app.command("migrate --no-interaction")
        .await
        .assert_successful();
    Harness {
        app,
        state,
        _directory: directory,
    }
}

impl Harness {
    fn account(&self, id: i64, cap: McpMaxLevel, permissions: &[&'static str]) {
        self.state.accounts.lock().unwrap().insert(
            id,
            Account {
                active: true,
                cap,
                permissions: permissions.to_vec(),
            },
        );
    }

    async fn token(&self, id: i64, level: McpLevel) -> String {
        let owner = owner(id);
        self.app
            .scope(async || {
                let issued = tokens::create(
                    &owner,
                    "agent",
                    level,
                    None,
                    McpMaxLevel::Full,
                    &McpLimits::default(),
                )
                .await?
                .unwrap();
                Ok::<_, laravel::Error>(issued.secret.expose().to_owned())
            })
            .await
            .unwrap()
    }

    async fn rpc(&self, token: Option<&str>, method: &str, params: Value) -> TestResponse {
        self.rpc_from(std::net::Ipv4Addr::LOCALHOST.into(), token, method, params)
            .await
    }

    async fn rpc_from(
        &self,
        ip: std::net::IpAddr,
        token: Option<&str>,
        method: &str,
        params: Value,
    ) -> TestResponse {
        let mut request = self
            .app
            .post("/mcp")
            .with_ip(ip)
            .json(json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }))
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2025-06-18");
        if let Some(token) = token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        request.await
    }

    async fn tools(&self, token: &str) -> Vec<String> {
        let response = self.rpc(Some(token), "tools/list", json!({})).await;
        response.assert_ok();
        response.json()["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap().to_owned())
            .collect()
    }

    async fn call(&self, token: &str, tool: &str, args: Value) -> Result<Value, Value> {
        let response = self
            .rpc(
                Some(token),
                "tools/call",
                json!({ "name": tool, "arguments": args }),
            )
            .await;
        response.assert_ok();
        let result = response.json()["result"].clone();
        if result["isError"] == json!(true) {
            Err(result["structuredContent"]["error"].clone())
        } else {
            Ok(result["structuredContent"].clone())
        }
    }
}

fn owner(id: i64) -> Owner {
    Owner {
        user_type: "admin".to_owned(),
        user_id: id.to_string(),
    }
}

const ALL: &[&str] = &["items.view", "items.manage"];

#[laravel::test]
async fn a_missing_or_dead_token_answers_401() {
    let h = harness().await;
    let response = h.rpc(None, "tools/list", json!({})).await;
    response.assert_status(401);
    assert_eq!(
        response.header("www-authenticate"),
        Some(
            "Bearer scope=\"mcp:read\", resource_metadata=\"https://app.example.test/.well-known/oauth-protected-resource/mcp\""
        )
    );

    let response = h
        .rpc(
            Some("xkmcp_pat_notarealtokenatallnotarealtokenatallnotarealtok"),
            "tools/list",
            json!({}),
        )
        .await;
    response.assert_status(401);
    assert_eq!(
        response.header("www-authenticate"),
        Some(
            "Bearer error=\"invalid_token\", scope=\"mcp:read\", resource_metadata=\"https://app.example.test/.well-known/oauth-protected-resource/mcp\""
        )
    );

    h.account(1, McpMaxLevel::Full, ALL);
    let token = h.token(1, McpLevel::Read).await;
    h.rpc(Some(&token), "tools/list", json!({}))
        .await
        .assert_ok();

    // Blocked actor, then an actor whose cap became `none`, then a revoked token.
    h.state.accounts.lock().unwrap().get_mut(&1).unwrap().active = false;
    h.rpc(Some(&token), "tools/list", json!({}))
        .await
        .assert_status(401);
    h.state.accounts.lock().unwrap().get_mut(&1).unwrap().active = true;
    h.state.accounts.lock().unwrap().get_mut(&1).unwrap().cap = McpMaxLevel::None;
    h.rpc(Some(&token), "tools/list", json!({}))
        .await
        .assert_status(401);
    h.state.accounts.lock().unwrap().get_mut(&1).unwrap().cap = McpMaxLevel::Full;
    h.app
        .scope(async || tokens::revoke_all(&owner(1)).await)
        .await
        .unwrap();
    h.rpc(Some(&token), "tools/list", json!({}))
        .await
        .assert_status(401);
}

#[laravel::test]
async fn a_token_of_another_user_model_answers_401() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let other = Owner {
        user_type: "client".to_owned(),
        user_id: "1".to_owned(),
    };
    let secret = h
        .app
        .scope(async || {
            let issued = tokens::create(
                &other,
                "x",
                McpLevel::Read,
                None,
                McpMaxLevel::Full,
                &McpLimits::default(),
            )
            .await?
            .unwrap();
            Ok::<_, laravel::Error>(issued.secret.expose().to_owned())
        })
        .await
        .unwrap();
    h.rpc(Some(&secret), "tools/list", json!({}))
        .await
        .assert_status(401);
}

#[laravel::test]
async fn tools_follow_permissions_the_token_level_and_the_cap() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let read = h.token(1, McpLevel::Read).await;
    let write = h.token(1, McpLevel::Write).await;
    assert_eq!(h.tools(&read).await, ["items_list", "whoami"]);
    assert_eq!(
        h.tools(&write).await,
        ["items_list", "items_rename", "whoami"]
    );
    assert_eq!(
        h.call(&read, "items_list", json!({})).await,
        Ok(json!({ "items": [1, 2] }))
    );

    // A permitted tool above the token's level: 403 with the scope to ask for.
    let response = h
        .rpc(
            Some(&read),
            "tools/call",
            json!({ "name": "items_rename", "arguments": {} }),
        )
        .await;
    response.assert_status(403);
    assert_eq!(
        response.header("www-authenticate"),
        Some(
            "Bearer error=\"insufficient_scope\", scope=\"mcp:write\", resource_metadata=\"https://app.example.test/.well-known/oauth-protected-resource/mcp\""
        )
    );

    // A tool outside the actor's permissions and an unknown tool answer alike.
    let hidden = h.call(&read, "secrets_list", json!({})).await.unwrap_err();
    let unknown = h.call(&read, "nope", json!({})).await.unwrap_err();
    assert_eq!(hidden, unknown);
    assert_eq!(hidden["code"], "forbidden");

    // The cap narrows a write token silently: no step-up, since consent could not grant more.
    h.state.accounts.lock().unwrap().get_mut(&1).unwrap().cap = McpMaxLevel::Read;
    assert_eq!(h.tools(&write).await, ["items_list", "whoami"]);
    let response = h
        .rpc(
            Some(&write),
            "tools/call",
            json!({ "name": "items_rename", "arguments": {} }),
        )
        .await;
    response.assert_ok();
    assert_eq!(
        response.json()["result"]["structuredContent"]["error"]["code"],
        "forbidden"
    );
}

#[laravel::test]
async fn a_write_replays_by_its_key_and_is_audited() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let write = h.token(1, McpLevel::Write).await;
    let dry = h
        .call(&write, "items_rename", json!({ "dry_run": true }))
        .await
        .unwrap();
    assert_eq!(dry["applied"], false);
    let args = json!({ "idempotency_key": "rename-0000000001" });
    let first = h.call(&write, "items_rename", args.clone()).await.unwrap();
    let again = h.call(&write, "items_rename", args).await.unwrap();
    assert_eq!(first, again);
    assert_eq!(h.state.renames.load(Ordering::SeqCst), 1);

    // Another principal of the same actor does not share the key.
    let other = h.token(1, McpLevel::Write).await;
    h.call(
        &other,
        "items_rename",
        json!({ "idempotency_key": "rename-0000000001" }),
    )
    .await
    .unwrap();
    assert_eq!(h.state.renames.load(Ordering::SeqCst), 2);
    // Keys compare byte for byte on every engine (MySQL's default collation ignores case).
    h.call(
        &other,
        "items_rename",
        json!({ "idempotency_key": "RENAME-0000000001" }),
    )
    .await
    .unwrap();
    assert_eq!(h.state.renames.load(Ordering::SeqCst), 3);

    let audit = h.state.audit.lock().unwrap().clone();
    let renames: Vec<_> = audit.iter().filter(|e| e.tool == "items_rename").collect();
    assert_eq!(renames.len(), 5);
    assert!(renames[0].dry_run);
    assert!(!renames[1].replayed);
    assert!(renames[2].replayed);
    assert!(renames.iter().all(|e| e.outcome == "ok" && !e.throttled));
    assert_ne!(renames[2].principal, renames[3].principal);
}

#[laravel::test]
async fn budgets_refuse_and_a_flood_writes_one_audit_entry() {
    let h = harness().await;
    *h.state.budget.lock().unwrap() = Budget::default().per_minute(2, 1, 1);
    h.account(1, McpMaxLevel::Full, ALL);
    let read = h.token(1, McpLevel::Read).await;
    assert!(h.call(&read, "items_list", json!({})).await.is_ok());
    assert!(h.call(&read, "items_list", json!({})).await.is_ok());
    for _ in 0..3 {
        let error = h.call(&read, "items_list", json!({})).await.unwrap_err();
        assert_eq!(error["code"], "rate_limited");
        assert!(error["retry_after"].as_u64().unwrap() >= 1);
    }
    let audit = h.state.audit.lock().unwrap().clone();
    assert_eq!(audit.iter().filter(|e| e.throttled).count(), 1);

    // The actor's budget spans principals: twice the principal's.
    let second = h.token(1, McpLevel::Read).await;
    assert!(h.call(&second, "items_list", json!({})).await.is_ok());
    assert!(h.call(&second, "items_list", json!({})).await.is_ok());
    let third = h.token(1, McpLevel::Read).await;
    assert_eq!(
        h.call(&third, "items_list", json!({})).await.unwrap_err()["code"],
        "rate_limited"
    );
}

#[laravel::test]
async fn a_body_over_the_budget_answers_413() {
    let h = harness().await;
    *h.state.budget.lock().unwrap() = Budget::default().max_body(256);
    h.account(1, McpMaxLevel::Full, ALL);
    let read = h.token(1, McpLevel::Read).await;
    h.rpc(
        Some(&read),
        "tools/call",
        json!({ "name": "items_list", "arguments": { "pad": "x".repeat(300) } }),
    )
    .await
    .assert_status(413);
}

#[laravel::test]
async fn arguments_are_redacted_in_the_audit() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let read = h.token(1, McpLevel::Read).await;
    let _ = h
        .call(
            &read,
            "items_list",
            json!({ "password": "hunter2-synthetic" }),
        )
        .await;
    let audit = h.state.audit.lock().unwrap().clone();
    let text = audit.last().unwrap().args.to_string();
    assert!(!text.contains("hunter2-synthetic"), "{text}");
}

#[laravel::test]
async fn personal_tokens_rotate_on_a_raise_and_never_live_longer() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let limits = McpLimits::new(2, LevelDays::new(365, 90, 30));
    let owner = owner(1);
    let (issued_secret, raised_secret) = h
        .app
        .scope(async || {
            assert_eq!(
                tokens::create(
                    &owner,
                    " ",
                    McpLevel::Read,
                    None,
                    McpMaxLevel::Full,
                    &limits
                )
                .await?
                .unwrap_err(),
                Refused::BadName
            );
            assert_eq!(
                tokens::create(
                    &owner,
                    "a",
                    McpLevel::Full,
                    Some(31),
                    McpMaxLevel::Full,
                    &limits
                )
                .await?
                .unwrap_err(),
                Refused::BadDays
            );
            let issued = tokens::create(
                &owner,
                "a",
                McpLevel::Read,
                Some(300),
                McpMaxLevel::Full,
                &limits,
            )
            .await?
            .unwrap();
            assert!(issued.secret.expose().starts_with("xkmcp_pat_"));
            assert_eq!(issued.token.prefix, issued.secret.shown_prefix());
            tokens::create(
                &owner,
                "b",
                McpLevel::Read,
                None,
                McpMaxLevel::Full,
                &limits,
            )
            .await?
            .unwrap();
            assert_eq!(
                tokens::create(
                    &owner,
                    "c",
                    McpLevel::Read,
                    None,
                    McpMaxLevel::Full,
                    &limits
                )
                .await?
                .unwrap_err(),
                Refused::TooMany
            );
            assert_eq!(tokens::list(&owner).await?.len(), 2);

            let id = issued.token.id;
            let (raised, secret) = tokens::change_level(
                &owner,
                id,
                McpLevel::Read,
                McpLevel::Full,
                McpMaxLevel::Full,
                &limits,
            )
            .await?
            .unwrap();
            let secret = secret.expect("a raise rotates the secret");
            assert_eq!(raised.level(), Some(McpLevel::Full));
            let lifetime = raised.expires_at.as_second() - raised.created_at.as_second();
            assert_eq!(lifetime, 30 * 24 * 3600);
            let (lowered, none) = tokens::change_level(
                &owner,
                id,
                McpLevel::Full,
                McpLevel::Read,
                McpMaxLevel::Full,
                &limits,
            )
            .await?
            .unwrap();
            assert!(none.is_none());
            assert_eq!(lowered.expires_at, raised.expires_at);
            // A change decided on a level the token no longer holds writes nothing: a stale
            // "same level" call never becomes an unauthenticated raise.
            assert_eq!(
                tokens::change_level(
                    &owner,
                    id,
                    McpLevel::Full,
                    McpLevel::Full,
                    McpMaxLevel::Full,
                    &limits
                )
                .await?
                .unwrap_err(),
                Refused::Changed
            );
            assert!(
                tokens::list(&owner)
                    .await?
                    .iter()
                    .any(|token| token.id == id && token.level() == Some(McpLevel::Read))
            );

            // Another owner reaches nothing.
            assert_eq!(
                tokens::change_level(
                    &self::owner(2),
                    id,
                    McpLevel::Read,
                    McpLevel::Full,
                    McpMaxLevel::Full,
                    &limits
                )
                .await?
                .unwrap_err(),
                Refused::NotFound
            );
            assert!(!tokens::revoke(&self::owner(2), id).await?);
            Ok::<_, laravel::Error>((
                issued.secret.expose().to_owned(),
                secret.expose().to_owned(),
            ))
        })
        .await
        .unwrap();
    h.rpc(Some(&issued_secret), "tools/list", json!({}))
        .await
        .assert_status(401);
    h.rpc(Some(&raised_secret), "tools/list", json!({}))
        .await
        .assert_ok();
}

#[laravel::test]
async fn a_two_step_confirm_token_is_sealed_and_spent_once() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let full = h.token(1, McpLevel::Full).await;
    let dry = h
        .call(&full, "items_purge", json!({ "dry_run": true }))
        .await
        .unwrap();
    let token = dry["confirm_token"].as_str().unwrap().to_owned();
    let apply = |key: &str| {
        json!({
            "confirm": true,
            "reason": "synthetic cleanup of items",
            "confirm_token": token,
            "idempotency_key": key,
        })
    };
    h.call(&full, "items_purge", apply("purge-000000000001"))
        .await
        .unwrap();
    assert_eq!(h.state.purges.load(Ordering::SeqCst), 1);
    let spent = h
        .call(&full, "items_purge", apply("purge-000000000002"))
        .await
        .unwrap_err();
    assert_eq!(spent["code"], "confirm_invalid");

    // Another principal of the same actor cannot spend it either.
    let dry = h
        .call(&full, "items_purge", json!({ "dry_run": true }))
        .await
        .unwrap();
    let token = dry["confirm_token"].as_str().unwrap().to_owned();
    let other = h.token(1, McpLevel::Full).await;
    let stolen = h
        .call(
            &other,
            "items_purge",
            json!({
                "confirm": true,
                "reason": "synthetic cleanup of items",
                "confirm_token": token,
                "idempotency_key": "purge-000000000003",
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(stolen["code"], "confirm_invalid");
    assert_eq!(h.state.purges.load(Ordering::SeqCst), 1);
}

#[laravel::test]
async fn a_cap_of_none_revokes_every_token_for_good() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let token = h.token(1, McpLevel::Read).await;
    h.state.accounts.lock().unwrap().get_mut(&1).unwrap().cap = McpMaxLevel::None;
    h.rpc(Some(&token), "tools/list", json!({}))
        .await
        .assert_status(401);
    h.state.accounts.lock().unwrap().get_mut(&1).unwrap().cap = McpMaxLevel::Full;
    h.rpc(Some(&token), "tools/list", json!({}))
        .await
        .assert_status(401);
}

#[laravel::test]
async fn an_unknown_access_token_answers_401() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let shaped = format!("xkmcp_at_{}", "A".repeat(43));
    let response = h.rpc(Some(&shaped), "tools/list", json!({})).await;
    response.assert_status(401);
}

#[laravel::test]
async fn failed_authentications_from_one_address_are_throttled() {
    let h = harness().await;
    let bogus = format!("xkmcp_pat_{}", "B".repeat(43));
    for _ in 0..30 {
        h.rpc(Some(&bogus), "tools/list", json!({}))
            .await
            .assert_status(401);
    }
    let response = h.rpc(Some(&bogus), "tools/list", json!({})).await;
    response.assert_status(429);
    assert!(response.header("retry-after").is_some());
    // Others' failures never hold back a valid token or the tokenless discovery request.
    h.account(1, McpMaxLevel::Full, ALL);
    let read = h.token(1, McpLevel::Read).await;
    h.rpc(Some(&read), "tools/list", json!({}))
        .await
        .assert_ok();
    h.rpc(None, "tools/list", json!({}))
        .await
        .assert_status(401);
}

#[laravel::test]
async fn a_same_level_change_answers_the_token() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let owner = owner(1);
    h.app
        .scope(async || {
            let limits = McpLimits::default();
            let issued = tokens::create(
                &owner,
                "a",
                McpLevel::Write,
                None,
                McpMaxLevel::Full,
                &limits,
            )
            .await?
            .unwrap();
            let (same, secret) = tokens::change_level(
                &owner,
                issued.token.id,
                McpLevel::Write,
                McpLevel::Write,
                McpMaxLevel::Full,
                &limits,
            )
            .await?
            .unwrap();
            assert!(secret.is_none());
            assert_eq!(same.id, issued.token.id);
            Ok::<_, laravel::Error>(())
        })
        .await
        .unwrap();
}

#[laravel::test]
async fn oversized_arguments_keep_the_guard_arguments_in_the_audit() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let write = h.token(1, McpLevel::Write).await;
    let padding: Vec<String> = (0..2000).map(|i| format!("pad-{i:04}")).collect();
    let _ = h
        .call(
            &write,
            "items_rename",
            json!({ "dry_run": true, "pad": padding }),
        )
        .await;
    let audit = h.state.audit.lock().unwrap().clone();
    let entry = audit.last().unwrap();
    assert!(entry.dry_run);
    assert_eq!(entry.args["dry_run"], true);
    assert!(entry.args["pad"]["bytes"].as_u64().unwrap() > 1024);
}

#[laravel::test]
async fn a_step_up_refusal_is_audited_as_denied() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let read = h.token(1, McpLevel::Read).await;
    h.rpc(
        Some(&read),
        "tools/call",
        json!({ "name": "items_rename", "arguments": {} }),
    )
    .await
    .assert_status(403);
    let audit = h.state.audit.lock().unwrap().clone();
    let entry = audit.last().unwrap();
    assert_eq!(entry.tool, "items_rename");
    assert_eq!(entry.outcome, "denied");
}

#[laravel::test]
async fn token_changes_stay_within_the_cap_and_never_destroy_a_token() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let limits = McpLimits::default();
    let owner = owner(1);
    let secret = h
        .app
        .scope(async || {
            assert_eq!(
                tokens::create(
                    &owner,
                    "a",
                    McpLevel::Full,
                    None,
                    McpMaxLevel::Write,
                    &limits
                )
                .await?
                .unwrap_err(),
                Refused::AboveCap
            );
            assert_eq!(
                tokens::create(
                    &owner,
                    "a\u{202E}gnp",
                    McpLevel::Read,
                    None,
                    McpMaxLevel::Full,
                    &limits
                )
                .await?
                .unwrap_err(),
                Refused::BadName
            );
            let issued = tokens::create(
                &owner,
                "a",
                McpLevel::Read,
                None,
                McpMaxLevel::Full,
                &limits,
            )
            .await?
            .unwrap();
            let id = issued.token.id;
            assert_eq!(
                tokens::change_level(
                    &owner,
                    id,
                    McpLevel::Read,
                    McpLevel::Full,
                    McpMaxLevel::Write,
                    &limits
                )
                .await?
                .unwrap_err(),
                Refused::AboveCap
            );
            // Created 40 days ago: full lives at most 30 days, so a raise is refused and the
            // read token keeps working.
            let old = laravel::time::Timestamp::from(laravel::now()) - (40 * 24).hours();
            laravel::db::query!("UPDATE xk_mcp_tokens SET created_at = {old} WHERE id = {id}")
                .update()
                .await?;
            assert_eq!(
                tokens::change_level(
                    &owner,
                    id,
                    McpLevel::Read,
                    McpLevel::Full,
                    McpMaxLevel::Full,
                    &limits
                )
                .await?
                .unwrap_err(),
                Refused::BadDays
            );
            assert_eq!(tokens::list(&owner).await?.len(), 1);
            Ok::<_, laravel::Error>(issued.secret.expose().to_owned())
        })
        .await
        .unwrap();
    h.rpc(Some(&secret), "tools/list", json!({}))
        .await
        .assert_ok();
}

// OAuth: the token and revocation endpoints, access tokens on /mcp (XIT-522, brief §5.4).

const REDIRECT: &str = "https://agent.example.com/callback";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const RESOURCE: &str = "https://app.example.test/mcp";

struct Registered {
    client_id: String,
    secret: Option<String>,
}

impl Harness {
    async fn client(&self, confidential: bool) -> Registered {
        self.app
            .scope(async || {
                let registered = clients::register("Agent", &[REDIRECT.to_owned()], confidential)
                    .await?
                    .unwrap();
                Ok::<_, laravel::Error>(Registered {
                    client_id: registered.client.client_id.clone(),
                    secret: registered.secret.clone(),
                })
            })
            .await
            .unwrap()
    }

    /// A code of a new consent of actor `id` for `client` at `level`.
    async fn code(&self, id: i64, client: &Registered, level: McpLevel) -> String {
        let owner = owner(id);
        let client_id = client.client_id.clone();
        self.app
            .scope(async || {
                let client = clients::find(&client_id).await?.unwrap();
                let challenge = pkce::challenge_of(VERIFIER);
                let issued = grants::approve(grants::Approval::new(
                    &owner, &client, level, RESOURCE, REDIRECT, &challenge,
                ))
                .await?
                .unwrap();
                Ok::<_, laravel::Error>(issued.code)
            })
            .await
            .unwrap()
    }

    async fn token_endpoint(&self, form: &[(&str, &str)], basic: Option<&str>) -> TestResponse {
        let mut request = self.app.post("/oauth/token").form(form);
        if let Some(basic) = basic {
            request = request.header("Authorization", basic);
        }
        request.await
    }

    async fn exchange(&self, client: &Registered, code: &str) -> TestResponse {
        self.token_endpoint(
            &[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", REDIRECT),
                ("code_verifier", VERIFIER),
                ("client_id", &client.client_id),
            ],
            None,
        )
        .await
    }

    async fn refresh(
        &self,
        client: &Registered,
        refresh: &str,
        scope: Option<&str>,
    ) -> TestResponse {
        let mut form = vec![
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh),
            ("client_id", client.client_id.as_str()),
        ];
        if let Some(scope) = scope {
            form.push(("scope", scope));
        }
        self.token_endpoint(&form, None).await
    }

    async fn revoke_at_endpoint(&self, client: &Registered, token: &str) -> TestResponse {
        self.app
            .post("/oauth/revoke")
            .form([("token", token), ("client_id", client.client_id.as_str())])
            .await
    }

    async fn pair(&self, id: i64, client: &Registered, level: McpLevel) -> (String, String) {
        let code = self.code(id, client, level).await;
        let response = self.exchange(client, &code).await;
        response.assert_ok();
        let body = response.json();
        (
            body["access_token"].as_str().unwrap().to_owned(),
            body["refresh_token"].as_str().unwrap().to_owned(),
        )
    }
}

fn error_of(response: &TestResponse) -> String {
    response.json()["error"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

#[laravel::test]
async fn discovery_documents_come_from_configuration_and_are_public() {
    let h = harness().await;
    let response = h
        .app
        .get("/.well-known/oauth-authorization-server")
        .header("Host", "evil.example.com")
        .await;
    response.assert_ok();
    assert_eq!(
        response
            .headers()
            .get("access-control-allow-origin")
            .unwrap(),
        "*"
    );
    let body = response.json();
    assert_eq!(body["issuer"], "https://app.example.test");
    assert_eq!(
        body["token_endpoint"],
        "https://app.example.test/oauth/token"
    );
    assert_eq!(body["code_challenge_methods_supported"], json!(["S256"]));
    assert!(body.get("registration_endpoint").is_none());
    let resource = h.app.get("/.well-known/oauth-protected-resource/mcp").await;
    resource.assert_ok();
    assert_eq!(resource.json()["resource"], RESOURCE);
    assert_eq!(
        resource.json()["authorization_servers"],
        json!(["https://app.example.test"])
    );
}

#[laravel::test]
async fn a_code_exchanges_once_and_a_replay_ends_the_grant() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let client = h.client(false).await;
    let code = h.code(1, &client, McpLevel::Read).await;
    let response = h.exchange(&client, &code).await;
    response.assert_ok();
    assert_eq!(response.headers().get("cache-control").unwrap(), "no-store");
    let body = response.json();
    assert_eq!(body["token_type"], "Bearer");
    assert_eq!(body["scope"], "mcp:read");
    assert_eq!(body["expires_in"], 3600);
    let access = body["access_token"].as_str().unwrap().to_owned();
    assert!(access.starts_with("xkmcp_at_"));
    assert!(
        body["refresh_token"]
            .as_str()
            .unwrap()
            .starts_with("xkmcp_rt_")
    );
    // Read level: the write tool is above it, reads follow permissions.
    let tools = h.tools(&access).await;
    assert!(tools.contains(&"items_list".to_owned()));
    assert!(!tools.contains(&"items_rename".to_owned()));
    // The replay is refused and ends the grant: the access token stops working.
    let replay = h.exchange(&client, &code).await;
    replay.assert_status(400);
    assert_eq!(error_of(&replay), "invalid_grant");
    h.rpc(Some(&access), "tools/list", json!({}))
        .await
        .assert_status(401);
}

#[laravel::test]
async fn a_code_needs_its_verifier_redirect_and_client() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let client = h.client(false).await;
    let other = h.client(false).await;

    // Another client cannot spend the code, and its attempt does not burn it.
    let code = h.code(1, &client, McpLevel::Read).await;
    assert_eq!(error_of(&h.exchange(&other, &code).await), "invalid_grant");
    h.exchange(&client, &code).await.assert_ok();

    let code = h.code(1, &client, McpLevel::Read).await;
    let wrong_verifier = h
        .token_endpoint(
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", REDIRECT),
                ("code_verifier", &"x".repeat(43)),
                ("client_id", &client.client_id),
            ],
            None,
        )
        .await;
    assert_eq!(error_of(&wrong_verifier), "invalid_grant");
    // A code is tried once: the right verifier after a wrong one is refused too.
    assert_eq!(error_of(&h.exchange(&client, &code).await), "invalid_grant");

    let code = h.code(1, &client, McpLevel::Read).await;
    let wrong_redirect = h
        .token_endpoint(
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", "https://agent.example.com/callback/"),
                ("code_verifier", VERIFIER),
                ("client_id", &client.client_id),
            ],
            None,
        )
        .await;
    assert_eq!(error_of(&wrong_redirect), "invalid_grant");

    let code = h.code(1, &client, McpLevel::Read).await;
    let elsewhere = h
        .token_endpoint(
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", REDIRECT),
                ("code_verifier", VERIFIER),
                ("client_id", &client.client_id),
                ("resource", "https://other.example.com/mcp"),
            ],
            None,
        )
        .await;
    assert_eq!(error_of(&elsewhere), "invalid_target");

    // Codes live 60 seconds.
    let code = h.code(1, &client, McpLevel::Read).await;
    h.app.travel(61.seconds());
    assert_eq!(error_of(&h.exchange(&client, &code).await), "invalid_grant");
}

#[laravel::test]
async fn refresh_rotates_with_a_leeway_and_reuse_ends_the_grant() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let client = h.client(false).await;
    let (_, refresh) = h.pair(1, &client, McpLevel::Write).await;
    h.app.freeze_second();

    let first = h.refresh(&client, &refresh, None).await;
    first.assert_ok();
    let first = first.json();
    assert_ne!(first["refresh_token"].as_str().unwrap(), refresh);
    // The same token again within 30 seconds: the same pair, not theft.
    h.app.travel(10.seconds());
    let again = h.refresh(&client, &refresh, None).await;
    again.assert_ok();
    assert_eq!(again.json()["access_token"], first["access_token"]);
    assert_eq!(again.json()["refresh_token"], first["refresh_token"]);

    // After the leeway, reuse ends the grant and every token of it.
    h.app.travel(31.seconds());
    assert_eq!(
        error_of(&h.refresh(&client, &refresh, None).await),
        "invalid_grant"
    );
    let access = first["access_token"].as_str().unwrap();
    h.rpc(Some(access), "tools/list", json!({}))
        .await
        .assert_status(401);
    assert_eq!(
        error_of(
            &h.refresh(&client, first["refresh_token"].as_str().unwrap(), None)
                .await
        ),
        "invalid_grant"
    );
}

#[laravel::test]
async fn a_refresh_may_narrow_the_scope_never_widen_it() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let client = h.client(false).await;
    let (_, refresh) = h.pair(1, &client, McpLevel::Write).await;
    let wider = h.refresh(&client, &refresh, Some("mcp:full")).await;
    assert_eq!(error_of(&wider), "invalid_scope");
    let narrower = h.refresh(&client, &refresh, Some("mcp:read")).await;
    narrower.assert_ok();
    assert_eq!(narrower.json()["scope"], "mcp:read");
    let access = narrower.json()["access_token"].as_str().unwrap().to_owned();
    assert!(!h.tools(&access).await.contains(&"items_rename".to_owned()));
}

#[laravel::test]
async fn the_cap_narrows_tokens_and_none_ends_every_grant() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Read, ALL);
    let client = h.client(false).await;
    let code = h.code(1, &client, McpLevel::Full).await;
    let response = h.exchange(&client, &code).await;
    response.assert_ok();
    assert_eq!(response.json()["scope"], "mcp:read");
    let refresh = response.json()["refresh_token"]
        .as_str()
        .unwrap()
        .to_owned();
    let access = response.json()["access_token"].as_str().unwrap().to_owned();
    assert!(!h.tools(&access).await.contains(&"items_rename".to_owned()));

    h.account(1, McpMaxLevel::None, ALL);
    assert_eq!(
        error_of(&h.refresh(&client, &refresh, None).await),
        "invalid_grant"
    );
    h.account(1, McpMaxLevel::Full, ALL);
    h.rpc(Some(&access), "tools/list", json!({}))
        .await
        .assert_status(401);
}

#[laravel::test]
async fn revoking_all_tokens_ends_oauth_grants_too() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let client = h.client(false).await;
    let (access, refresh) = h.pair(1, &client, McpLevel::Read).await;
    h.app
        .scope(async || tokens::revoke_all(&owner(1)).await)
        .await
        .unwrap();
    h.rpc(Some(&access), "tools/list", json!({}))
        .await
        .assert_status(401);
    assert_eq!(
        error_of(&h.refresh(&client, &refresh, None).await),
        "invalid_grant"
    );
}

#[laravel::test]
async fn revocation_ends_the_grant_of_its_own_client_only() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let client = h.client(false).await;
    let other = h.client(false).await;
    let (access, refresh) = h.pair(1, &client, McpLevel::Read).await;

    h.revoke_at_endpoint(&other, &refresh).await.assert_ok();
    h.rpc(Some(&access), "tools/list", json!({}))
        .await
        .assert_ok();
    h.revoke_at_endpoint(&client, "unknown").await.assert_ok();

    let personal = h.token(1, McpLevel::Read).await;
    let refused = h.revoke_at_endpoint(&client, &personal).await;
    refused.assert_status(400);
    assert_eq!(error_of(&refused), "unsupported_token_type");

    h.revoke_at_endpoint(&client, &refresh).await.assert_ok();
    h.rpc(Some(&access), "tools/list", json!({}))
        .await
        .assert_status(401);
}

#[laravel::test]
async fn a_confidential_client_authenticates_and_a_disabled_one_is_refused() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let client = h.client(true).await;
    let secret = client.secret.clone().unwrap();
    let code = h.code(1, &client, McpLevel::Read).await;

    let missing = h.exchange(&client, &code).await;
    missing.assert_status(401);
    assert_eq!(error_of(&missing), "invalid_client");

    let basic = |secret: &str| {
        use base64::Engine as _;
        format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD
                .encode(format!("{}:{secret}", client.client_id))
        )
    };
    let form = [
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", REDIRECT),
        ("code_verifier", VERIFIER),
    ];
    let wrong = h.token_endpoint(&form, Some(&basic("nope"))).await;
    wrong.assert_status(401);
    assert!(
        wrong
            .headers()
            .get("www-authenticate")
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("Basic")
    );
    let right = h.token_endpoint(&form, Some(&basic(&secret))).await;
    right.assert_ok();
    let access = right.json()["access_token"].as_str().unwrap().to_owned();
    h.rpc(Some(&access), "tools/list", json!({}))
        .await
        .assert_ok();

    let client_id = client.client_id.clone();
    h.app
        .scope(async || clients::disable(&client_id).await)
        .await
        .unwrap();
    h.rpc(Some(&access), "tools/list", json!({}))
        .await
        .assert_status(401);
}

#[laravel::test]
async fn the_token_endpoint_takes_only_a_form() {
    let h = harness().await;
    let response = h
        .app
        .post("/oauth/token")
        .json(json!({ "grant_type": "refresh_token" }))
        .await;
    response.assert_status(400);
    assert_eq!(error_of(&response), "invalid_request");
    let unknown = h
        .token_endpoint(
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", "x"),
                ("client_id", "nobody"),
            ],
            None,
        )
        .await;
    unknown.assert_status(401);
    assert_eq!(error_of(&unknown), "invalid_client");
}

#[laravel::test]
async fn a_refresh_token_from_another_client_ends_the_grant() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let client = h.client(false).await;
    let other = h.client(false).await;
    let (access, refresh) = h.pair(1, &client, McpLevel::Read).await;
    assert_eq!(
        error_of(&h.refresh(&other, &refresh, None).await),
        "invalid_grant"
    );
    h.rpc(Some(&access), "tools/list", json!({}))
        .await
        .assert_status(401);
    assert_eq!(
        error_of(&h.refresh(&client, &refresh, None).await),
        "invalid_grant"
    );
}

#[laravel::test]
async fn the_leeway_answers_only_while_the_next_pair_is_unused() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let client = h.client(false).await;
    let (_, refresh) = h.pair(1, &client, McpLevel::Read).await;
    let first = h.refresh(&client, &refresh, None).await;
    first.assert_ok();
    let next = first.json()["refresh_token"].as_str().unwrap().to_owned();
    h.refresh(&client, &next, None).await.assert_ok();
    // The chain moved on: the first token again is reuse, even within 30 seconds.
    assert_eq!(
        error_of(&h.refresh(&client, &refresh, None).await),
        "invalid_grant"
    );
    let latest = h.refresh(&client, &next, None).await;
    assert_eq!(error_of(&latest), "invalid_grant");
}

#[laravel::test]
async fn narrowing_never_comes_back_wider_and_tokens_stop_at_the_ceiling() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let client = h.client(false).await;
    let (_, refresh) = h.pair(1, &client, McpLevel::Full).await;
    let narrowed = h.refresh(&client, &refresh, Some("mcp:read")).await;
    narrowed.assert_ok();
    let narrowed = narrowed.json()["refresh_token"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        error_of(&h.refresh(&client, &narrowed, Some("mcp:write")).await),
        "invalid_scope"
    );
    // A full grant lives 30 days at most: past it, nothing refreshes.
    h.app.travel((31 * 24).hours());
    assert_eq!(
        error_of(&h.refresh(&client, &narrowed, None).await),
        "invalid_grant"
    );
}

#[laravel::test]
async fn a_lower_cap_narrows_the_refreshed_scope() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let client = h.client(false).await;
    let (_, refresh) = h.pair(1, &client, McpLevel::Write).await;
    h.account(1, McpMaxLevel::Read, ALL);
    let response = h.refresh(&client, &refresh, None).await;
    response.assert_ok();
    assert_eq!(response.json()["scope"], "mcp:read");
}

#[laravel::test]
async fn oauth_tokens_of_a_blocked_actor_stop_working() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let client = h.client(false).await;
    let (access, refresh) = h.pair(1, &client, McpLevel::Read).await;
    h.state.accounts.lock().unwrap().get_mut(&1).unwrap().active = false;
    h.rpc(Some(&access), "tools/list", json!({}))
        .await
        .assert_status(401);
    assert_eq!(
        error_of(&h.refresh(&client, &refresh, None).await),
        "invalid_grant"
    );
}

#[laravel::test]
async fn only_access_tokens_reach_mcp_and_only_while_they_live() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let client = h.client(false).await;
    let (access, refresh) = h.pair(1, &client, McpLevel::Read).await;
    h.rpc(Some(&refresh), "tools/list", json!({}))
        .await
        .assert_status(401);
    h.app.travel(61.minutes());
    h.rpc(Some(&access), "tools/list", json!({}))
        .await
        .assert_status(401);
}

#[laravel::test]
async fn revocation_takes_an_access_token_and_a_disabled_client_is_refused() {
    let h = harness().await;
    h.account(1, McpMaxLevel::Full, ALL);
    let client = h.client(false).await;
    let (access, refresh) = h.pair(1, &client, McpLevel::Read).await;
    let revoked = h.revoke_at_endpoint(&client, &access).await;
    revoked.assert_ok();
    assert_eq!(revoked.headers().get("cache-control").unwrap(), "no-store");
    assert_eq!(
        error_of(&h.refresh(&client, &refresh, None).await),
        "invalid_grant"
    );

    let client_id = client.client_id.clone();
    h.app
        .scope(async || clients::disable(&client_id).await)
        .await
        .unwrap();
    let refused = h.revoke_at_endpoint(&client, &refresh).await;
    refused.assert_status(401);
    assert_eq!(error_of(&refused), "invalid_client");
    assert_eq!(refused.headers().get("cache-control").unwrap(), "no-store");
}

#[laravel::test]
async fn malformed_token_requests_are_refused() {
    let h = harness().await;
    let client = h.client(false).await;
    let big = "a".repeat(9 * 1024);
    let oversize = h
        .token_endpoint(&[("grant_type", "refresh_token"), ("pad", &big)], None)
        .await;
    oversize.assert_status(400);
    let repeated = h
        .app
        .post("/oauth/token")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(format!(
            "grant_type=refresh_token&grant_type=refresh_token&client_id={}",
            client.client_id
        ))
        .await;
    repeated.assert_status(400);
    assert_eq!(error_of(&repeated), "invalid_request");
}

#[laravel::test]
async fn refused_requests_from_one_address_are_throttled() {
    let h = harness().await;
    for _ in 0..30 {
        h.token_endpoint(
            &[("grant_type", "refresh_token"), ("client_id", "nobody")],
            None,
        )
        .await
        .assert_status(401);
    }
    h.token_endpoint(
        &[("grant_type", "refresh_token"), ("client_id", "nobody")],
        None,
    )
    .await
    .assert_status(429);
}

#[laravel::test]
async fn failed_authentications_count_an_ipv6_network_together() {
    let h = harness().await;
    let bogus = format!("xkmcp_pat_{}", "C".repeat(43));
    for host in 0..30u16 {
        let ip = std::net::Ipv6Addr::new(0x2001, 0xdb8, 0, 1, 0, 0, 0, host + 1);
        h.rpc_from(ip.into(), Some(&bogus), "tools/list", json!({}))
            .await
            .assert_status(401);
    }
    // Another address of the same /64 is over the limit; another /64 is not.
    let same = std::net::Ipv6Addr::new(0x2001, 0xdb8, 0, 1, 0xffff, 0, 0, 9);
    h.rpc_from(same.into(), Some(&bogus), "tools/list", json!({}))
        .await
        .assert_status(429);
    let other = std::net::Ipv6Addr::new(0x2001, 0xdb8, 0, 2, 0, 0, 0, 1);
    h.rpc_from(other.into(), Some(&bogus), "tools/list", json!({}))
        .await
        .assert_status(401);
}

#[laravel::test]
async fn an_approval_checks_the_client_its_redirect_and_the_cap() {
    let h = harness().await;
    let client = h.client(false).await;
    let client_id = client.client_id.clone();
    let owner = owner(1);
    h.app
        .scope(async || {
            let client = clients::find(&client_id).await?.unwrap();
            let challenge = pkce::challenge_of(VERIFIER);
            let refused = |redirect: &'static str, challenge: String| {
                let client = client.clone();
                let owner = owner.clone();
                async move {
                    grants::approve(grants::Approval::new(
                        &owner,
                        &client,
                        McpLevel::Read,
                        RESOURCE,
                        redirect,
                        &challenge,
                    ))
                    .await
                }
            };
            assert_eq!(
                refused("https://evil.example.com/cb", challenge.clone())
                    .await?
                    .unwrap_err(),
                grants::Refused::BadRequest
            );
            assert_eq!(
                refused(REDIRECT, "short".to_owned()).await?.unwrap_err(),
                grants::Refused::BadRequest
            );
            let mut limited = grants::Approval::new(
                &owner,
                &client,
                McpLevel::Read,
                RESOURCE,
                REDIRECT,
                &challenge,
            );
            limited.max_grants = 1;
            grants::approve(limited.clone()).await?.unwrap();
            assert_eq!(
                grants::approve(limited).await?.unwrap_err(),
                grants::Refused::TooMany
            );
            clients::disable(&client_id).await?;
            let client = clients::find(&client_id).await?.unwrap();
            assert_eq!(
                grants::approve(grants::Approval::new(
                    &owner,
                    &client,
                    McpLevel::Read,
                    RESOURCE,
                    REDIRECT,
                    &challenge,
                ))
                .await?
                .unwrap_err(),
                grants::Refused::Disabled
            );
            Ok::<_, laravel::Error>(())
        })
        .await
        .unwrap();
}

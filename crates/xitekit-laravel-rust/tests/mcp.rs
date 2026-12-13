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
use xitekit_laravel_rust::mcp::{
    AuditEntry, Budget, McpApp, McpInfo, McpLevel, McpMaxLevel, McpServer, Mode, NoArgs, Principal,
    Tool, ToolError,
};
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
        let mut request = self
            .app
            .post("/mcp")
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
    assert_eq!(response.header("www-authenticate"), Some("Bearer"));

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
        Some("Bearer error=\"invalid_token\"")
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
        Some("Bearer error=\"insufficient_scope\", scope=\"mcp:write\"")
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
async fn access_tokens_wait_for_the_authorization_server() {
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

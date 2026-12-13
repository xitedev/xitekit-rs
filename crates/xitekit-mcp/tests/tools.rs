//! Tools, write guards and the registry's decision (D243 items 2 and 9).
#![allow(clippy::result_large_err)]

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use xitekit_mcp::{
    BoxFuture, Caller, ConfirmClaims, Decision, Guards, McpLevel, McpMaxLevel, Mode, Principal,
    Ran, Refusal, Registry, RegistryError, Reserved, Settle, Tool, ToolError, ToolErrorCode,
};

fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
    }
}

/// (principal, key) -> (tool, args digest, outcome once settled).
type Keys = HashMap<(String, String), (String, String, Option<Result<Value, ToolError>>)>;

#[derive(Default)]
struct Memory {
    keys: Mutex<Keys>,
    spent: Mutex<HashSet<String>>,
    now: AtomicI64,
}

impl Guards for Memory {
    fn reserve<'a>(
        &'a self,
        principal: &'a str,
        key: &'a str,
        tool: &'a str,
        args_sha256: &'a str,
    ) -> BoxFuture<'a, Result<Reserved, ToolError>> {
        Box::pin(async move {
            let mut keys = self.keys.lock().unwrap();
            let slot = (principal.to_owned(), key.to_owned());
            Ok(match keys.get(&slot) {
                None => {
                    keys.insert(slot, (tool.to_owned(), args_sha256.to_owned(), None));
                    Reserved::Fresh
                }
                Some((t, a, _)) if t != tool || a != args_sha256 => Reserved::Mismatch,
                Some((_, _, None)) => Reserved::Running,
                Some((_, _, Some(Ok(answer)))) => Reserved::Replay(answer.clone()),
                Some((_, _, Some(Err(error)))) => Reserved::ReplayError(error.clone()),
            })
        })
    }

    fn settle<'a>(
        &'a self,
        principal: &'a str,
        key: &'a str,
        outcome: Settle<'a>,
    ) -> BoxFuture<'a, Result<(), ToolError>> {
        Box::pin(async move {
            let mut keys = self.keys.lock().unwrap();
            let slot = (principal.to_owned(), key.to_owned());
            match outcome {
                Settle::Answer(answer) => keys.get_mut(&slot).unwrap().2 = Some(Ok(answer.clone())),
                Settle::Failed(error) => keys.get_mut(&slot).unwrap().2 = Some(Err(error.clone())),
                _ => {
                    keys.remove(&slot);
                }
            }
            Ok(())
        })
    }

    fn seal(&self, claims: &ConfirmClaims) -> Result<String, ToolError> {
        Ok(format!("sealed:{}", serde_json::to_string(claims).unwrap()))
    }

    fn open(&self, sealed: &str) -> Option<ConfirmClaims> {
        serde_json::from_str(sealed.strip_prefix("sealed:")?).ok()
    }

    fn spend_once<'a>(&'a self, nonce: &'a str, _: i64) -> BoxFuture<'a, Result<bool, ToolError>> {
        Box::pin(async move { Ok(self.spent.lock().unwrap().insert(nonce.to_owned())) })
    }

    fn now(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }
}

/// The test application's context: a counter of applies and the records' state.
#[derive(Clone, Default)]
struct App {
    applied: Arc<Mutex<u32>>,
    state: Arc<Mutex<u32>>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Ids {
    ids: Vec<u32>,
}

fn write_tool() -> Tool<App> {
    Tool::write(
        "items_touch",
        "admin.items.manage",
        "Touches items.",
        |app: App, args: Ids, mode| async move {
            if mode == Mode::Apply {
                *app.applied.lock().unwrap() += 1;
            }
            Ok(json!({ "mode": format!("{mode:?}"), "ids": args.ids }))
        },
    )
}

fn delete_tool() -> Tool<App> {
    Tool::two_step(
        "items_delete_many",
        "admin.items.manage",
        "Deletes items.",
        |app: App, args: Ids, mode| async move {
            let blockers: Vec<&str> = if args.ids.contains(&0) {
                vec!["item 0 is locked"]
            } else {
                vec![]
            };
            if mode == Mode::Apply {
                *app.applied.lock().unwrap() += 1;
                return Ok(json!({ "deleted": args.ids.len() }));
            }
            Ok(json!({ "before": *app.state.lock().unwrap(), "after": 0, "blockers": blockers }))
        },
    )
}

fn alice() -> Principal {
    Principal::grant("g1", "7")
}

fn everything(_: &str) -> bool {
    true
}

fn nothing(_: &str) -> bool {
    false
}

fn viewer(permission: &str) -> bool {
    permission == "admin.items.view"
}

fn manager(permission: &str) -> bool {
    permission.starts_with("admin.items.")
}

/// Calls the registry's only tool as `principal` at full level.
fn call_as(
    registry: &Registry<App>,
    principal: &Principal,
    app: &App,
    guards: &Memory,
    args: Value,
) -> Result<Ran, ToolError> {
    let caller = Caller {
        principal,
        token: McpLevel::Full,
        cap: McpMaxLevel::Full,
        permitted: &everything,
        guards,
    };
    let name = registry.all().next().unwrap().name();
    block_on(registry.call(&caller, name, app.clone(), args)).map_err(|refusal| match refusal {
        Refusal::Error(error) => error,
        other => panic!("{other:?}"),
    })
}

fn call(
    registry: &Registry<App>,
    app: &App,
    guards: &Memory,
    args: Value,
) -> Result<Ran, ToolError> {
    call_as(registry, &alice(), app, guards, args)
}

fn one(tool: Tool<App>) -> Registry<App> {
    Registry::new([tool]).unwrap()
}

#[test]
fn a_write_tool_dry_runs_and_replays_by_key() {
    let (app, guards, tool) = (App::default(), Memory::default(), one(write_tool()));
    let dry = call(&tool, &app, &guards, json!({"ids": [1], "dry_run": true})).unwrap();
    assert_eq!(dry.value["mode"], "DryRun");
    assert_eq!(*app.applied.lock().unwrap(), 0);

    let args = json!({"ids": [1], "idempotency_key": "key-0123456789abcdef"});
    let first = call(&tool, &app, &guards, args.clone()).unwrap();
    let again = call(&tool, &app, &guards, args).unwrap();
    assert!(!first.replayed && again.replayed);
    assert_eq!(first.value, again.value);
    assert_eq!(*app.applied.lock().unwrap(), 1);

    let other = call(
        &tool,
        &app,
        &guards,
        json!({"ids": [2], "idempotency_key": "key-0123456789abcdef"}),
    );
    assert_eq!(other.unwrap_err().code, ToolErrorCode::Conflict);

    // Another principal's key space is its own.
    let bob = call_as(
        &tool,
        &Principal::personal("p1", "7"),
        &app,
        &guards,
        json!({"ids": [2], "idempotency_key": "key-0123456789abcdef"}),
    );
    assert!(!bob.unwrap().replayed);

    for key in ["short", "key with spaces 0123", &"k".repeat(65)] {
        let bad = call(
            &tool,
            &app,
            &guards,
            json!({"ids": [1], "idempotency_key": key}),
        );
        assert_eq!(bad.unwrap_err().code, ToolErrorCode::Invalid, "{key}");
    }
    let unknown = call(&tool, &app, &guards, json!({"ids": [1], "confirm": true}));
    assert_eq!(unknown.unwrap_err().code, ToolErrorCode::Invalid);
    let not_object = call(&tool, &app, &guards, json!([1]));
    assert_eq!(not_object.unwrap_err().code, ToolErrorCode::Invalid);
}

#[test]
fn a_destructive_apply_needs_confirm_and_a_reason() {
    let (app, guards) = (App::default(), Memory::default());
    let tool = one(Tool::destructive(
        "items_purge",
        "admin.items.manage",
        "Purges items.",
        |_: App, _: Ids, _| async { Ok(json!({})) },
    ));
    let refused = |args: Value| call(&tool, &app, &guards, args).unwrap_err().code;
    assert_eq!(refused(json!({"ids": [1]})), ToolErrorCode::ConfirmRequired);
    assert_eq!(
        refused(json!({"ids": [1], "confirm": true, "reason": "   short   "})),
        ToolErrorCode::ConfirmRequired
    );
    assert_eq!(
        refused(json!({"ids": [1], "confirm": false, "reason": "a reason long enough"})),
        ToolErrorCode::ConfirmRequired
    );
    assert_eq!(
        refused(json!({"ids": [1], "confirm": true, "reason": "x".repeat(501)})),
        ToolErrorCode::Invalid
    );
    assert_eq!(
        refused(
            json!({"ids": [1], "confirm": true, "reason": format!("{}a long reason", " ".repeat(500))})
        ),
        ToolErrorCode::Invalid
    );
    assert!(call(&tool, &app, &guards, json!({"ids": [1], "dry_run": true})).is_ok());
    assert!(
        call(
            &tool,
            &app,
            &guards,
            json!({"ids": [1], "confirm": true, "reason": "a reason long enough"})
        )
        .is_ok()
    );
}

#[test]
fn a_two_step_apply_spends_the_dry_runs_token_once() {
    let (app, guards, tool) = (App::default(), Memory::default(), one(delete_tool()));
    let dry = call(
        &tool,
        &app,
        &guards,
        json!({"ids": [1, 2], "dry_run": true}),
    )
    .unwrap();
    let token = dry.value["confirm_token"].as_str().unwrap().to_owned();
    let apply = |ids: Value, token: &str| json!({"ids": ids, "confirm": true, "reason": "cleanup of test items", "confirm_token": token});

    let no_token = call(
        &tool,
        &app,
        &guards,
        json!({"ids": [1, 2], "confirm": true, "reason": "cleanup of test items"}),
    );
    assert_eq!(no_token.unwrap_err().code, ToolErrorCode::ConfirmRequired);
    let other_args = call(&tool, &app, &guards, apply(json!([1]), &token));
    assert_eq!(other_args.unwrap_err().code, ToolErrorCode::ConfirmInvalid);
    let other_principal = call_as(
        &tool,
        &Principal::grant("g2", "7"),
        &app,
        &guards,
        apply(json!([1, 2]), &token),
    );
    assert_eq!(
        other_principal.unwrap_err().code,
        ToolErrorCode::ConfirmInvalid
    );
    let forged = call(&tool, &app, &guards, apply(json!([1, 2]), "forged"));
    assert_eq!(forged.unwrap_err().code, ToolErrorCode::ConfirmInvalid);
    assert_eq!(*app.applied.lock().unwrap(), 0);

    let done = call(&tool, &app, &guards, apply(json!([1, 2]), &token)).unwrap();
    assert_eq!(done.value["deleted"], 2);
    let reused = call(&tool, &app, &guards, apply(json!([1, 2]), &token));
    assert_eq!(reused.unwrap_err().code, ToolErrorCode::ConfirmInvalid);
    assert_eq!(*app.applied.lock().unwrap(), 1);
}

#[test]
fn a_two_step_token_expires_breaks_on_change_and_skips_blocked_previews() {
    let (app, guards, tool) = (App::default(), Memory::default(), one(delete_tool()));
    let token = |guards: &Memory| {
        call(&tool, &app, guards, json!({"ids": [1], "dry_run": true}))
            .unwrap()
            .value["confirm_token"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let apply = |token: String| json!({"ids": [1], "confirm": true, "reason": "cleanup of test items", "confirm_token": token});

    let stale = token(&guards);
    *app.state.lock().unwrap() = 5;
    let changed = call(&tool, &app, &guards, apply(stale.clone()));
    assert_eq!(changed.unwrap_err().code, ToolErrorCode::Conflict);
    // Spent all the same.
    assert_eq!(
        call(&tool, &app, &guards, apply(stale)).unwrap_err().code,
        ToolErrorCode::ConfirmInvalid
    );

    let old = token(&guards);
    guards.now.store(15 * 60, Ordering::SeqCst);
    let expired = call(&tool, &app, &guards, apply(old));
    assert_eq!(expired.unwrap_err().code, ToolErrorCode::ConfirmInvalid);

    let blocked = call(&tool, &app, &guards, json!({"ids": [0], "dry_run": true})).unwrap();
    assert!(blocked.value.get("confirm_token").is_none());
    let odd = one(Tool::two_step(
        "items_odd",
        "admin.items.manage",
        "",
        |_: App, _: Ids, _| async { Ok(json!({"blockers": {"locked": true}})) },
    ));
    let odd = call(&odd, &app, &guards, json!({"ids": [1], "dry_run": true})).unwrap();
    assert!(
        odd.value.get("confirm_token").is_none(),
        "a blocker of another shape"
    );
    assert_eq!(*app.applied.lock().unwrap(), 0);
}

#[test]
fn the_registry_hides_what_the_actor_may_not_reach_and_steps_up_the_rest() {
    let read = Tool::read(
        "items_list",
        "admin.items.view",
        "Lists items.",
        |_: App, _: xitekit_mcp::NoArgs| async { Ok(json!([])) },
    );
    let whoami = Tool::whoami("whoami", "Who the actor is.", |_: App| async {
        Ok(json!({}))
    });
    let registry = Registry::new([read, write_tool(), delete_tool(), whoami]).unwrap();
    let guards = Memory::default();
    let principal = alice();
    let caller = |token, cap, permitted: &'static (dyn Fn(&str) -> bool + Sync)| Caller {
        principal: &principal,
        token,
        cap,
        permitted,
        guards: &guards,
    };
    let names = |caller: &Caller<'_>| registry.listed(caller).map(Tool::name).collect::<Vec<_>>();
    assert_eq!(
        names(&caller(McpLevel::Full, McpMaxLevel::Full, &viewer)),
        ["items_list", "whoami"]
    );
    assert_eq!(
        names(&caller(McpLevel::Write, McpMaxLevel::Full, &manager)),
        ["items_list", "items_touch", "whoami"]
    );
    assert_eq!(
        names(&caller(McpLevel::Full, McpMaxLevel::Read, &manager)),
        ["items_list", "whoami"],
        "the cap narrows silently"
    );
    assert!(names(&caller(McpLevel::Full, McpMaxLevel::None, &manager)).is_empty());

    let decide = |caller: Caller<'_>, name: &str| format!("{:?}", registry.decide(&caller, name));
    let full = |permitted| caller(McpLevel::Full, McpMaxLevel::Full, permitted);
    assert_eq!(decide(full(&viewer), "items_touch"), "Unknown");
    assert_eq!(decide(full(&manager), "nope"), "Unknown");
    assert_eq!(
        decide(
            caller(McpLevel::Write, McpMaxLevel::Full, &manager),
            "items_delete_many"
        ),
        "StepUp(full)"
    );
    assert_eq!(
        decide(
            caller(McpLevel::Full, McpMaxLevel::Write, &manager),
            "items_delete_many"
        ),
        "Unknown",
        "no step-up the cap could never grant"
    );
    assert_eq!(
        decide(
            caller(McpLevel::Read, McpMaxLevel::Full, &nothing),
            "whoami"
        ),
        "Run(whoami)"
    );
    assert!(matches!(
        registry.decide(&full(&manager), "items_touch"),
        Decision::Run(_)
    ));

    let refused = block_on(registry.call(
        &caller(McpLevel::Read, McpMaxLevel::Full, &manager),
        "items_touch",
        App::default(),
        json!({"ids": [1]}),
    ));
    assert_eq!(refused.unwrap_err(), Refusal::StepUp(McpLevel::Write));
    let hidden = block_on(registry.call(
        &full(&viewer),
        "items_touch",
        App::default(),
        json!({"ids": [1]}),
    ));
    assert_eq!(
        hidden.unwrap_err(),
        Refusal::Error(ToolError::unknown_tool())
    );

    assert_eq!(
        Registry::new([write_tool(), write_tool()]).unwrap_err(),
        RegistryError::Duplicate("items_touch")
    );
    let bad = Tool::whoami("Who", "", |_: App| async { Ok(json!({})) });
    assert_eq!(
        Registry::new([bad]).unwrap_err(),
        RegistryError::BadName("Who")
    );
}

#[test]
fn the_registry_refuses_unsafe_tools() {
    #[derive(Deserialize, JsonSchema)]
    #[allow(dead_code)]
    struct WithReason {
        reason: String,
    }
    let clash = Tool::destructive(
        "items_purge",
        "admin.items.manage",
        "",
        |_: App, _: WithReason, _| async { Ok(json!({})) },
    );
    assert_eq!(
        Registry::new([clash]).unwrap_err(),
        RegistryError::ReservedArgument("items_purge", "reason".into())
    );

    let raise = || {
        Tool::two_step(
            "mcp_tokens_create",
            "admin.admins.manage",
            "",
            |_: App, _: Ids, _| async { Ok(json!({})) },
        )
        .account_security()
    };
    assert_eq!(
        Registry::new([raise()]).unwrap_err(),
        RegistryError::AccountSecurity("mcp_tokens_create")
    );
    assert!(Registry::allowing([raise()], &["mcp_tokens_create"]).is_ok());
    assert_eq!(
        Registry::allowing([raise()], &["mcp_tokens_create", "mcp_token_create"]).unwrap_err(),
        RegistryError::NotAccountSecurity("mcp_token_create".into())
    );
    let quick = Tool::write(
        "admin_role_set",
        "admin.admins.manage",
        "",
        |_: App, _: Ids, _| async { Ok(json!({})) },
    )
    .account_security();
    assert_eq!(
        Registry::allowing([quick], &["admin_role_set"]).unwrap_err(),
        RegistryError::AccountSecurityKind("admin_role_set")
    );
}

#[test]
fn a_failure_after_a_write_is_replayed_and_one_before_frees_the_key() {
    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Fail {
        code: String,
    }
    let app = App::default();
    let guards = Memory::default();
    let tool = one(Tool::write(
        "items_push",
        "admin.items.manage",
        "",
        |app: App, args: Fail, mode| async move {
            if mode == Mode::Apply {
                *app.applied.lock().unwrap() += 1;
            }
            Err::<Value, _>(match args.code.as_str() {
                "upstream" => ToolError::new(ToolErrorCode::UpstreamError, "gateway failed"),
                _ => ToolError::new(ToolErrorCode::Blocked, "not now"),
            })
        },
    ));
    let key = "key-0123456789abcdef";
    for _ in 0..2 {
        let error = call(
            &tool,
            &app,
            &guards,
            json!({"code": "upstream", "idempotency_key": key}),
        );
        assert_eq!(error.unwrap_err().code, ToolErrorCode::UpstreamError);
    }
    assert_eq!(*app.applied.lock().unwrap(), 1, "replayed, not run again");

    let other = "key-fedcba9876543210";
    for _ in 0..2 {
        let error = call(
            &tool,
            &app,
            &guards,
            json!({"code": "blocked", "idempotency_key": other}),
        );
        assert_eq!(error.unwrap_err().code, ToolErrorCode::Blocked);
    }
    assert_eq!(*app.applied.lock().unwrap(), 3, "freed, so run again");

    // A reservation never settled answers running.
    guards.keys.lock().unwrap().insert(
        (alice().key(), "key-stuck-0123456789".into()),
        ("items_push".into(), "x".into(), None),
    );
    let running = call(
        &tool,
        &app,
        &guards,
        json!({"code": "blocked", "idempotency_key": "key-stuck-0123456789"}),
    );
    assert_eq!(running.unwrap_err().code, ToolErrorCode::Conflict);
}

#[test]
fn a_two_step_preview_failure_frees_the_key() {
    let app = App::default();
    let guards = Memory::default();
    let failing = Arc::new(Mutex::new(true));
    let flag = Arc::clone(&failing);
    let tool = one(Tool::two_step(
        "items_wipe",
        "admin.items.manage",
        "",
        move |app: App, _: Ids, mode| {
            let flag = Arc::clone(&flag);
            async move {
                if mode == Mode::Apply {
                    *app.applied.lock().unwrap() += 1;
                    return Ok(json!({"wiped": true}));
                }
                if *flag.lock().unwrap() {
                    return Err(ToolError::new(ToolErrorCode::UpstreamError, "down"));
                }
                Ok(json!({"blockers": []}))
            }
        },
    ));
    *failing.lock().unwrap() = false;
    let token = call(&tool, &app, &guards, json!({"ids": [1], "dry_run": true}))
        .unwrap()
        .value["confirm_token"]
        .as_str()
        .unwrap()
        .to_owned();
    let apply = json!({"ids": [1], "confirm": true, "reason": "cleanup of test items",
        "confirm_token": token, "idempotency_key": "key-0123456789abcdef"});
    *failing.lock().unwrap() = true;
    let down = call(&tool, &app, &guards, apply.clone());
    assert_eq!(down.unwrap_err().code, ToolErrorCode::UpstreamError);
    *failing.lock().unwrap() = false;
    let done = call(&tool, &app, &guards, apply).unwrap();
    assert!(
        !done.replayed,
        "the failed preview wrote nothing and kept no answer"
    );
    assert_eq!(*app.applied.lock().unwrap(), 1);
}

#[test]
fn argument_errors_never_echo_values() {
    let (app, guards, tool) = (App::default(), Memory::default(), one(write_tool()));
    for args in [
        json!({"ids": "xkmcp_pat_SECRETVALUE"}),
        json!({"ids": [1], "sk_live_abcdef": 1}),
        json!({"ids": [1], "dry_run": "hunter2"}),
    ] {
        let error = call(&tool, &app, &guards, args).unwrap_err();
        let text = error.to_value().to_string();
        assert_eq!(error.code, ToolErrorCode::Invalid);
        for secret in ["SECRETVALUE", "sk_live", "hunter2"] {
            assert!(!text.contains(secret), "{text}");
        }
    }
}

#[test]
fn principals_bind_the_actor_and_calls_are_send() {
    assert_ne!(
        Principal::grant("1", "2").key(),
        Principal::personal("1", "2").key()
    );
    assert_ne!(
        Principal::grant("1:2", "3").key(),
        Principal::grant("1", "2:3").key()
    );
    fn is_send<T: Send>(_: &T) {}
    let registry = one(write_tool());
    let guards = Memory::default();
    let principal = alice();
    let caller = Caller {
        principal: &principal,
        token: McpLevel::Full,
        cap: McpMaxLevel::Full,
        permitted: &everything,
        guards: &guards,
    };
    is_send(&registry.call(&caller, "items_touch", App::default(), json!({})));
}

#[test]
fn schemas_and_annotations_follow_the_kind() {
    let delete = delete_tool();
    let properties = delete.input_schema()["properties"].as_object().unwrap();
    for name in [
        "ids",
        "dry_run",
        "idempotency_key",
        "confirm",
        "reason",
        "confirm_token",
    ] {
        assert!(properties.contains_key(name), "{name}");
    }
    assert_eq!(delete.input_schema()["type"], "object");
    assert!(delete.annotations().destructive_hint);
    assert!(!delete.annotations().read_only_hint);
    let touch = write_tool();
    assert!(
        !touch.input_schema()["properties"]
            .as_object()
            .unwrap()
            .contains_key("confirm")
    );
    let annotations = serde_json::to_value(touch.open_world().annotations()).unwrap();
    assert_eq!(
        annotations,
        json!({"readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": true})
    );
}

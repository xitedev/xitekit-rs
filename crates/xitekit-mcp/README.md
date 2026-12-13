# xitekit-mcp

The framework-free core of a xitekit MCP server, after decisions D241 to D243 of
[xitekit-spec](https://github.com/xitedev/xitekit-spec) (`docs/security.md` §10).

An application exposes its own MCP server so AI agents call its tools for a signed-in actor.
The application writes only its tools; this crate decides what a call may do:

- **Levels** `mcp:read` ⊂ `mcp:write` ⊂ `mcp:full`. A call runs at the token's level capped by
  the actor's cap now (`effective_level`); a cap of `none` ends every call.
- **Tools** carry the permission of the matching screen. A tool the actor's permissions or cap
  leave out answers like an unknown one; a permitted tool within the cap but above the token's
  level answers a step-up (`403 insufficient_scope`).
- **Write guards**: write tools take `dry_run` and `idempotency_key`; destructive tools also
  `confirm` and a `reason`; two-step tools also the `confirm_token` of their dry run, sealed,
  single use, 15 minutes, bound to the principal (grant or personal token), the tool, the
  arguments and the preview.
- **Secrets**: 256 bits from the operating system, prefixed `xkmcp_pat_`, `xkmcp_at_` or
  `xkmcp_rt_` for secret scanners, stored only as SHA-256.
- **Redaction** of arguments for the audit log.

```rust
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use xitekit_mcp::{Caller, Decision, Guards, McpLevel, McpMaxLevel, Mode, Principal, Registry, Tool};

#[derive(Clone)]
struct App; // the actor and a database handle

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Ids { ids: Vec<u64> }

let registry = Registry::new([
    Tool::write("items_archive", "admin.items.manage", "Archives items.",
        |_app: App, args: Ids, mode: Mode| async move {
            Ok(json!({ "archived": args.ids.len(), "dry_run": mode == Mode::DryRun }))
        }),
]).unwrap();

fn check(registry: &Registry<App>, guards: &dyn Guards) {
    let principal = Principal::grant("42", "7");
    let caller = Caller {
        principal: &principal,
        token: McpLevel::Read,
        cap: McpMaxLevel::Full,
        permitted: &|permission: &str| permission == "admin.items.manage",
        guards,
    };
    // A read token asks for more; `registry.call(&caller, ...)` answers `Refusal::StepUp`.
    assert!(matches!(registry.decide(&caller, "items_archive"), Decision::StepUp(McpLevel::Write)));
}
let _ = (registry, check);
```

Storage, encryption and the clock come from the framework through the `Guards` trait; the
laravel-rust adapter's feature `mcp` will implement it, with the transport and personal tokens
(RS-151). Account-security tools (D243 item 9) are refused unless the application allows each
by name with `Registry::allowing`, as a two-step tool.

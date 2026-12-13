# MCP server with OAuth

This guide adds an MCP server to an application built on the laravel-rust adapter (D241–D243). AI agents such as Claude, ChatGPT, Gemini or a local client connect to it by signing in with OAuth or by using a personal token. The application writes only its tools and a few hooks. xitekit owns the rest:

- the protocol (rmcp, stateless Streamable HTTP);
- token checks, level caps, permission filtering, budgets and the audit;
- the OAuth 2.1 authorization server, with client ID metadata documents (CIMD), PKCE, consent, rotating refresh tokens and revocation;
- the consent page and the profile section where actors manage access.

The working reference is the demo: `examples/demo/src/mcp.rs` (hooks, tools, handlers) and `examples/demo/src/tests_oauth.rs` (sign-in end to end).

## How access works

- **Levels.** Every token or OAuth connection has a level: `read`, `write` or `full`. `read` reaches read tools, `write` adds write tools, and `full` adds destructive and two-step tools.
- **Two caps.** The actor's cap (`McpApp::max_level`) bounds what they can hold. The actor's own permissions (`McpApp::permissions`) decide which tools they see and can call. A tool behind `admin.items.manage` is invisible to an actor without that permission, whatever the level.
- **Personal tokens.** An actor creates them in the profile. A token is shown once, stored hashed, and lives for at most `limits().max_days`.
- **OAuth connections.** One connection is one grant, per agent the actor approved. Access tokens last 1 hour. Refresh tokens rotate, and reusing one ends the grant. A grant lives at most 180, 90 or 30 days for `read`, `write` or `full` (`grant_days`).
- **When access ends.** A password change or reset, a second-factor reset, blocking or deleting the actor, or a cap of `none` ends all MCP access of that actor.

## 1. Dependencies and tables

```toml
xitekit-laravel-rust = { version = "…", features = ["mcp"] }
```

The adapter re-exports the tool kit as `xitekit_laravel_rust::mcp::xitekit_mcp`, so you need no extra crate. Add one migration after your users table:

```rust
pub async fn migrate(tx: &mut laravel::db::Transaction<'_>) -> laravel::Result<()> {
    xitekit_laravel_rust::mcp::schema::migrate(tx).await
}
```

This creates `xk_mcp_tokens`, `xk_mcp_idempotency`, `xk_mcp_clients`, `xk_mcp_grants`, `xk_mcp_codes` and `xk_mcp_requests` on SQLite, PostgreSQL and MySQL.

## 2. Tools

A tool is a name, the permission it needs, a description and an async function that takes your context and typed arguments (`serde` + `schemars`). Call your existing domain actions from it: a tool holds no business logic of its own.

```rust
use xitekit_laravel_rust::mcp::{Mode, NoArgs, Tool, ToolError};
use xitekit_laravel_rust::mcp::xitekit_mcp::Registry;

let registry = Registry::new([
    Tool::whoami("whoami", "Who you are and what you may do.", |ctx: Ctx| async move {
        Ok::<_, ToolError>(json!({ "id": ctx.user.id }))
    }),
    Tool::read("orders_list", "admin.orders.view", "Lists orders.", |ctx: Ctx, args: ListArgs| async move {
        queries::orders::list(&ctx.actor(), args).await.map_err(ToolError::from)
    }),
    Tool::write("orders_note", "admin.orders.manage", "Adds a note.", |ctx: Ctx, args: NoteArgs, mode: Mode| async move {
        actions::orders::note(&ctx.actor(), args, mode).await.map_err(ToolError::from)
    }),
])?;
```

| Builder | Level | Notes |
| --- | --- | --- |
| `Tool::whoami` | any | The only tool without a permission. |
| `Tool::read` | `read` | Must not change anything. |
| `Tool::write` | `write` | Gets `Mode::DryRun` or `Mode::Apply`. Calls carry an idempotency key, and a replay answers the stored outcome. |
| `Tool::destructive` | `full` | Deletes or ends something. The agent confirms with a reason. |
| `Tool::two_step` | `full` | The dry run answers a preview (with `blockers`) and a `confirm_token`. Applying needs the token, and the preview must still be the same. |

`.open_world()` marks a tool that reaches outside the application. Such a call counts against the destructive budget.

Never offer account-security tools over MCP: passwords, the second factor, MCP tokens, sessions, admins' roles. `Registry::new` refuses them. `Registry::allowing` exists only for a reviewed exception, which must be two-step.

## 3. The hooks (`McpApp`)

```rust
pub struct AppMcp { registry: Registry<Ctx> }

impl McpApp for AppMcp {
    type User = Admin;
    type Ctx = Ctx;
    const USER_TYPE: &'static str = "admin";
    // …
}
```

Required:

| Hook | What it answers |
| --- | --- |
| `registry`, `info` | The tools; the server's name, version and instructions for agents. |
| `user(id)` | The actor if they may use MCP now: active, not blocked, not deleted. There is no default, so a forgotten check fails closed. |
| `max_level(user)` | `Read`, `Write`, `Full` or `None`. For example, every admin gets `Write`, and `Full` needs `admin.admins.manage`. |
| `permissions(user)` | The actor's permissions, named as the tools name them. Read them from the same source as the admin panel. |
| `context(user, principal, request_id)` | What a tool runs with: the actor, often an `Actor` value with a channel such as `Mcp`. |
| `mcp_url` | The absolute `https` endpoint, taken from configuration and never from `Host`. |
| `account(user)` | What the consent page shows as "signed in as" (the email). |
| `impersonated(request)` | `true` while an admin is acting as someone else. The profile and consent then refuse. |

Defaults you may override:

| Hook | Default |
| --- | --- |
| `issuer` | The origin of `mcp_url`. |
| `grant_days`, `refresh_days` | 180/90/30 and 30/30/7 days by level. |
| `limits` | Token count and lifetime caps for the profile. |
| `signed_in_at(request)` | `None`. Return the sign-in time so a fresh sign-in can stand in for re-authentication. |
| `consent_url` | `/oauth/authorize/consent`. |
| `trusted_client_hosts` | Empty. Hosts whose agents get the "verified" badge on the consent page. |
| `redirect_hosts` | `None`, meaning any public `https` host. Return a list to accept only your agents' redirect hosts. Loopback redirects always pass. |
| `audit(user, entry)` | A `tracing` event per tool call. Store it in your activity log. |
| `oauth_audit(entry)` | A `tracing` event per OAuth event (`mcp.oauth.authorized`, `.denied`, `.connected`, `.connection_ended`, `.connection_level`, `.connection_revoked`). It never carries a token, code, `state` or redirect URI. |
| `notify(user, event)` | Nothing. Tell the actor about a new token, a raised level or a new connection (mail, Telegram, the inbox). It runs before the answer, so queue anything slow. |
| `budget` | 120 reads, 30 writes and 10 destructive calls a minute, 4 at once, 1 MiB bodies. |

Register the server once: `app.instance(McpServer::new(AppMcp::new()))`.

## 4. Routes

Handlers stay thin: resolve the server from the container and call one method.

Outside the `web` group (no session, no CSRF):

| Route | Method |
| --- | --- |
| `POST /mcp` (`GET`, `DELETE` answer `405`) | `handle(request)` |
| `POST /oauth/token` | `oauth_token(request)` |
| `POST /oauth/revoke` | `oauth_revoke(request)` |
| `GET /.well-known/oauth-authorization-server` | `authorization_server_metadata()` |
| `GET /.well-known/oauth-protected-resource/mcp` | `protected_resource_metadata()` |
| `GET /mcp/health` (optional) | `McpServer::<AppMcp>::health()` |

In the `web` group, behind your sign-in and two-factor middleware:

| Route | Method |
| --- | --- |
| `GET /oauth/authorize` | `authorize(&request, &user)` |
| `GET` `consent_url()` | `consent_page(&request, &two_factor, &user)` |
| `POST /_xk/auth/consent` | `consent_decision(&mut request, &auth, &two_factor)` |
| `GET /profile/mcp` (your path) | `profile_form(&request, &two_factor, &user)`, then render the form; `None` answers `403` |
| `POST /_xk/profile/mcp/tokens` | `profile_action(…, "tokens")` |
| `POST /_xk/profile/mcp/tokens/{id}/{action}` | `profile_action(…, "tokens/{id}/{action}")` |
| `POST /_xk/profile/mcp/connections/{id}/{action}` | `profile_action(…, "connections/{id}/{action}")` |

Keep the whole surface behind one switch (the demo's `DEMO_MCP`), so a deployment without MCP answers `404` everywhere.

## 5. Lifecycle duties

- Call `tokens::revoke_all(&owner)` when a password is changed or reset, when the second factor is reset or turned off, and when the actor is blocked or deleted. `user()` returning `None` only refuses requests: a token works again once the actor is let back in.
- Register the console commands with `.with_commands(|commands, _| mcp::console::register(commands))`, and schedule `schedule.command("mcp:prune").hourly()`.
- An agent that supports neither client ID metadata documents nor dynamic registration (DCR) can use a pre-registered client: `mcp:client:create "Agent" --redirect-uri https://agent.example.com/callback [--confidential]`. A confidential client's secret is printed once. `mcp:client:disable CLIENT_ID` stops its tokens at once.

## 6. Pages in the renderer

`auth.consent` and `profile.mcp` are xitekit presets, so xitekit-vue renders them without your code. The consent page renders in the auth layout. The profile form renders wherever you place it (see the next section).

## 7. Custom profile pages

An application with its own extended profile keeps every guarantee as long as its actions go through `profile_action`. Three ways, from safest to least safe:

1. **Your own xitekit page.** Build your profile `Page` with your own sections and add the server's preset forms: `McpServer::profile_form` for MCP, and the two-factor and social helpers in the same way. Mount the action routes from §4. Nothing is lost: re-authentication on create and raise, the cap, compare-and-set level changes, the impersonation `403`, `no-store`, the bare `404` for another actor's id and the show-once secret all live in `profile_action`.
2. **Your own Inertia page in Vue.** Pass the form from `profile_form` as a prop and embed one block with `XitekitMcpSettings` (or `XitekitTwoFactorSettings`, `XitekitSocialSettings`) from `@xitedev/xitekit`. The block posts to the same action routes, so the server guarantees are the same. A form of another preset shows an error and nothing that submits.
3. **Your own UI and your own endpoints** calling `tokens::create`, `tokens::change_level`, `tokens::revoke`, `grants::change_level` and `grants::revoke` directly. This is possible but discouraged. Your handlers then own every guard listed in item 1, plus the throttles, and the `profile.mcp` conformance cases no longer cover them.

## 8. Testing

- Follow `examples/demo/src/tests_mcp.rs` (personal tokens, levels, permission filtering) and `tests_oauth.rs` (CIMD fetch faked with `client::fake()`, consent, code exchange, refresh, revocation, the audit, redirect hosts, the console).
- Override `McpApp::resolve` under `#[cfg(test)]` so client documents resolve to a public test address.
- Run the tests on every database you deploy on. The exchange and refresh paths lock rows on PostgreSQL and MySQL.

## 9. Moving from an older MCP token scheme

Reissue tokens rather than mapping old ones. Old tokens often carry area scopes or a prefix that the new levels do not express. Announce a date, let actors create new personal tokens or reconnect their agents, then delete the old table. Map old scopes to `max_level` and `permissions`, not to token rows.

## Checklist before turning it on

- `mcp_url` and `issuer` come from configuration; the server panics at boot on a bad one.
- `user()` refuses blocked and deleted actors, and every lifecycle event in §5 calls `revoke_all`.
- `permissions()` reads the same permissions as the admin panel, and every tool names one.
- No account-security tool is registered; destructive tools are `destructive` or `two_step`.
- `audit` and `oauth_audit` write to your activity log; `notify` queues its messages.
- `mcp:prune` is scheduled; the MCP routes sit outside the `web` group and the consent and profile routes inside it.
- `redirect_hosts` is set if only known agents may connect.
- See `docs/security.md` (the MCP rows) for each entry point's guard.

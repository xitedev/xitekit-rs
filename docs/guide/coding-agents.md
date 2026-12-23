# Coding agents: the development MCP server

A coding agent that builds or changes an application on xitekit can ask a local MCP server about the installed versions and the application itself (D248). The server runs over stdio from the console command `xitekit:mcp`, never over HTTP, and shares nothing with the production MCP server ([mcp.md](mcp.md)).

| Tool | Answers |
| --- | --- |
| `search-docs`, `read-doc` | the docs of the installed spec and this crate, built into it, and the renderer's `docs.json` when `node_modules/@xitedev/xitekit` is installed beside the application |
| `list-pages` | the pages the application lists through `DevMcpApp::pages` |
| `describe-page` | each column, field, filter, command, widget, block, export and views store the page declares, the ability its declaration checks and whether the user receives it |
| `page-schema` | the payload and shared props the user receives, every value redacted by the spec's allowlist |
| `doctor` | the renderer's spec version, session cookie settings, and with `as` the pages as that user: failures, payloads that do not read as Xitekit pages, commands and exports with no ability, missing strict CSP |

## Turning it on

The crate compiles the server only with the feature `dev-mcp`, which no default includes. The command answers only while both locks are open, read when it starts and on every call:

1. the process environment has `XITEKIT_DEV_MCP=true` (set it in the agent's MCP server entry; a `.env` file does not count), and
2. the application's `APP_ENV` is exactly `local` or `testing`.

Otherwise `tools/list` is empty and the command exits with status 1 before it serves.

```toml
# Cargo.toml of the application
xitekit-laravel-rust = { version = "1.8", features = ["dev-mcp"] }
```

```rust
use std::sync::Arc;
use laravel::auth::UserProvider;
use laravel::routing::RouteTable;
use laravel::testing::TestRequest;
use xitekit_laravel_rust::dev_mcp::{self, ActAs, DevMcpApp, DevPage, PageKind};

struct Pages;

impl DevMcpApp for Pages {
    fn pages(&self, routes: &RouteTable) -> Vec<DevPage> {
        [
            DevPage::of(routes, handlers::items::index, PageKind::Table),
            DevPage::of(routes, handlers::items::show, PageKind::Detail),
        ]
        .concat()
    }

    fn act_as<'a>(&'a self, key: &'a str, request: TestRequest) -> ActAs<'a> {
        Box::pin(async move {
            let Ok(id) = key.parse::<i64>() else { return Ok(None) };
            let users = laravel::container::resolve::<Users>().await?;
            Ok(users.find(&id).await?.map(|user| request.acting_as(&user)))
        })
    }
}

// Application::configure()
//     .with_services(|app| { app.instance_as::<dyn DevMcpApp>(Arc::new(Pages)); })
//     .with_commands(|commands, _| dev_mcp::register(commands))
```

`DevPage::menu` and `DevPage::ability` add the menu path and the ability that opens a page.

## What a page run needs

`describe-page`, `page-schema` and `doctor` with `as` run the real GET handler in-process as that user, with the application's middleware, scope and policies. laravel-rust 0.5 starts every request outside the caller's transaction, so the server cannot roll back what a handler writes. It runs pages only while:

- every connection the application configures is **read-only** for its process, checked before every call: SQLite `?mode=ro`; PostgreSQL `?options=-c%20default_transaction_read_only%3Don`; MySQL and MariaDB a session that starts read-only on every pooled connection, set with `ConnectionConfig::initialize("SET SESSION TRANSACTION READ ONLY")` (or a pool of one connection, `DB_MAX_CONNECTIONS=1`), since their read-only setting belongs to one session. A connection with a separate writer or readers (`DB_WRITE_URL`, `DB_READ_HOSTS`) is refused, because the probe's read never reaches the writer;
- the default cache store is `memory` or `discard`, and the session driver `memory` or `cookie` (`CACHE_STORE`, `SESSION_DRIVER`).

Mail, queued jobs, notifications, broadcasts, processes and the outbound HTTP client are faked during a run. A handler that writes on a GET answers its error status (usually 500); nothing is written.

The probe checks the session settings, which the application's own code could change (`SET transaction_read_only = off`, `BEGIN READ WRITE`). The firm boundary is the database account: give the server a user that may only `SELECT`. Writes outside the database are outside the guarantee too: files, another named cache store, Redis used directly, a search engine.

Doctor reports every code of D248 except `page.rule` (a typed page whose builders already refuse the schema rules either fails to render or reads as `page.invalid`) and `config.trusted-proxies` (the adapter cannot read the framework's trusted proxies). When a page run is refused, doctor answers the refusal instead of a partial report.

The docs the server reads include the renderer's `docs.json` from `node_modules`, third-party text: treat it as data. `page-schema` keeps record keys and ids in href paths (`/items/12`); everything else from a record is replaced. The `testing` feature's `testing::dev_mcp_call` skips the `XITEKIT_DEV_MCP` lock for tests: never enable `testing` in a release build.

## Registering it with an agent

```json
{
  "mcpServers": {
    "xitekit": {
      "command": "cargo",
      "args": ["run", "--quiet", "--", "xitekit:mcp"],
      "env": {
        "XITEKIT_DEV_MCP": "true",
        "APP_ENV": "local",
        "DATABASE_URL": "sqlite:database/database.sqlite?mode=ro",
        "CACHE_STORE": "memory",
        "SESSION_DRIVER": "cookie"
      }
    }
  }
}
```

Restart the server after a change: it reads the running build.

## What it never answers

`page-schema` keeps only members the spec's allowlist (`keys.json`) names, so values, defaults, options, cells, tokens, handles, breadcrumbs and custom component props come back as `"[redacted:<type>]"`; a local href keeps its path without query or fragment. `describe-page` lists an element the user does not receive by path, name and ability only. `doctor` prints setting names, never values. Free text an application builds from records into titles, labels or menu entries can still pass (D248, "Not yet checked"). `read-doc` reads only built pages, never a path.

## Testing

`xitekit_laravel_rust::testing::dev_mcp_call(&app, tool, arguments)` (feature `testing`) runs one call as the server does, with the environment lock and without the process variable. The demo's `tests_dev_mcp.rs` covers the locks, the per-user description, `page-schema` against `devSchema` of the browser's page, a GET that writes, and the marker test (a value written into every text column never appears in any answer).

# xitekit-rs

The Rust backend of [xitekit](https://github.com/xitedev/xitekit-spec): builders for the tables, forms, dashboards, detail, auth and profile pages of an admin or client cabinet, and the glue that renders them through Inertia on [Laravel for Rust](https://github.com/laravel/rust-framework).

[![crates.io](https://img.shields.io/crates/v/xitekit)](https://crates.io/crates/xitekit) · stable 1.x · spec, laravel-rust and Rust versions, the version policy and which vue and php releases go with each spec: [`docs/compatibility.md`](docs/compatibility.md)

xitekit has three parts: the contract ([xitekit-spec](https://github.com/xitedev/xitekit-spec)), this backend, and the renderer ([xitekit-vue](https://github.com/xitedev/xitekit-vue)). The server builds every page as JSON and checks every call; what an actor may not see never leaves it ([security](docs/security.md)). The crates run every access case of the spec they pin ([conformance](docs/conformance.md)).

| Crate | What |
|-------|------|
| [`xitekit`](crates/xitekit) | The facade: everything below in one dependency |
| [`xitekit-core`](crates/xitekit-core) | Wire types and builders for the spec; serde only, no web framework |
| [`xitekit-laravel-rust`](crates/xitekit-laravel-rust) | Rendering, request helpers, security defaults and test helpers for laravel-rust |
| [`xitekit-mcp`](crates/xitekit-mcp) | The framework-free core of an MCP server for AI agents |

## Install

```sh
cargo add xitekit --features laravel-rust
cargo add --dev xitekit-laravel-rust --features testing
npm install @xitedev/xitekit   # the renderer, with its peers
```

Git pins, laravel-rust from git and icons: [`docs/guide/installation.md`](docs/guide/installation.md).

## Quick start

```rust
use laravel::inertia;
use laravel::prelude::*;
use xitekit::laravel_rust::render;
use xitekit::{Column, Dashboard, Page, Table, TableData, Widget, auth};

// The login page: a spec `auth.login` form posting to /_xk/auth/login.
#[laravel::auth::page(login)]
pub async fn show_login() -> inertia::Page {
    render(Page::form(auth::login()))
}

// A dashboard. Entries behind `.can(..)` are resolved for the user on the server.
pub async fn home(Authenticated(user): Authenticated<User>) -> inertia::Page {
    let table = Table::new("dashboard.recent")
        .column(Column::text("name").title("Name"))
        .authorize(&user);
    let data: TableData = load_rows(&table);
    let dashboard = Dashboard::new("dashboard")
        .widget(Widget::stat("orders", "Orders today", 128).span(4))
        .widget(Widget::stat("revenue", "Revenue", revenue).can("admin.finance.view"))
        .widget(Widget::table("recent", table, data).title("Recent"))
        .authorize(&user);
    render(Page::dashboard(dashboard))
}
```

The shared props and the middleware around it: [`docs/guide/first-app.md`](docs/guide/first-app.md). A complete application with feature tests: [`examples/demo`](examples/demo).

## Documentation

- Guides: [installation](docs/guide/installation.md) · [first application](docs/guide/first-app.md) · [forms](docs/guide/forms.md) · [tables](docs/guide/tables.md) · [options](docs/guide/options.md) · [saves, commands and links](docs/guide/commands.md) · [dashboards and detail pages](docs/guide/dashboards-and-detail.md) · [app chrome](docs/guide/app-chrome.md) · [sign-in and accounts](docs/guide/auth.md) · [files and media](docs/guide/files-and-media.md) · [testing](docs/guide/testing.md)
- [Security](docs/security.md): permissions, masked values, secure defaults, headers, data scoping, every entry point
- [Spatie bridges](docs/spatie-packages.md) · [MCP server](crates/xitekit-mcp/README.md) · [Not covered yet](docs/limitations.md) · [laravel-rust gaps](docs/laravel-rust-gaps.md)
- [Scope and non-goals](docs/scope.md): what belongs in xitekit and what stays in a product
- All docs: [`docs/README.md`](docs/README.md)

## Contributing

[`CONTRIBUTING.md`](CONTRIBUTING.md) has the development commands and rules; coding agents start at [`AGENTS.md`](AGENTS.md). Report vulnerabilities privately ([`SECURITY.md`](SECURITY.md)).

License: MIT.

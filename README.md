# xitekit-rs

Rust backend for xitekit: table and form builder for Laravel for Rust and Inertia.

Status: pre-alpha. The crates are not stable and are not published (`publish = false`); use them
as git dependencies pinned to a commit.

- Spec: [xitekit-spec](https://github.com/xitedev/xitekit-spec) `0.2.0-alpha.0` (pinned in
  [`spec.lock`](spec.lock)).
- MSRV: Rust **1.99** (edition 2024), the same as laravel-rust 0.2.

## Crates

| Crate | What |
|-------|------|
| [`xitekit-core`](crates/xitekit-core) | Wire types and builders for the spec: forms, auth presets, tables and table data, menu, layout, shared props, errors, money. serde only, no web framework. |
| [`xitekit-laravel-rust`](crates/xitekit-laravel-rust) | Glue for [laravel-rust](https://github.com/laravel/rust-framework) 0.2: render through its Inertia middleware, the `xk` shared prop, 403/404/422 mapping, the `FormValues` middleware for the `{values}` save body. |
| [`examples/demo`](examples/demo) | Demo app: login, logout, forgot/reset, profile, and a protected table page. |

## Usage

```toml
[dependencies]
xitekit-core = { git = "https://github.com/xitedev/xitekit-rs", rev = "<commit>" }
xitekit-laravel-rust = { git = "https://github.com/xitedev/xitekit-rs", rev = "<commit>" }
```

```rust
use laravel::inertia::{self, Props};
use laravel::prelude::*;
use xitekit_core::{Column, Layout, Page, SharedProps, Table, TableData, auth};
use xitekit_laravel_rust::render;

// The login page, a spec `auth.login` form posting to /_xk/auth/login.
#[laravel::auth::page(login)]
pub async fn show_login() -> inertia::Page {
    render(Page::form(auth::login()))
}

// A table page. `.can("perm")` entries are resolved for the user, server-side.
pub async fn items(Authenticated(user): Authenticated<User>) -> inertia::Page {
    let table = Table::new("admin.items")
        .column(Column::text("name").title("Name").sortable())
        .authorize(&user);
    let data: TableData = load_rows(&table);
    render(Page::table(table, data))
}

// `HandleInertiaRequests::share`: the `xk` shared prop.
async fn share(&self, request: &Request) -> laravel::Result<Props> {
    let shared = SharedProps::app("en", user.shared(), menu.authorize(&user))
        .layout(Layout::app().brand("Admin", "/dashboard"));
    Ok(xitekit_laravel_rust::share(&shared))
}
```

Register `inertia::middleware(HandleInertiaRequests)` in the `web` group as usual, and wrap the
xitekit form endpoints (`/_xk/auth/*`, `/_xk/profile*`, `/_xk/table/*/buttons/*`) in
`xitekit_laravel_rust::FormValues`. See [`examples/demo/src`](examples/demo/src) for the whole
setup.

### Permissions

Entries take `.can("admin.items.manage")`, `.visible_if(bool)` (and fields also
`.disabled_unless(bool)` / `.readonly_unless(bool)`). Call `.authorize(&perms)` with anything
that implements `xitekit_core::Permissions` (your user, a set of codes, a closure) before
rendering. Hidden entries are removed; serializing an unresolved `.can` fails instead of
leaking the entry. This only shapes the UI: endpoints must still check policies.

### Money

`Money { amount: rust_decimal::Decimal, currency }` serializes as
`{"amount": "<decimal string>", "currency": "UAH"}`.

### Features

- `provisional-dashboard`: `xitekit_core::provisional::dashboard`, a mirror of the dashboard kind
  proposed for spec 0.3.0-alpha.0. Not in the pinned spec and not validated in tests; it may
  change or go away.

## Demo

```sh
cp examples/demo/.env.example .env
cargo run -p xitekit-demo -- key:generate
cargo run -p xitekit-demo        # http://127.0.0.1:8000/login
```

Demo users (synthetic): `admin@example.test` and `viewer@example.test`, password `password`. The
viewer lacks `admin.items.manage`, so the table loses its commands and `/admin/items` is a 403.
The demo has no frontend build; it serves the Inertia page object. With
`--features provisional-dashboard`, `/dashboard` renders the provisional dashboard.

## Development

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace            # also --all-features
bash scripts/check-spec.sh        # spec.lock and vendor/ match the spec commit
bash scripts/check-scrub.sh
cargo deny check licenses
```

`scripts/sync-spec.sh` re-vendors `schema/`, `fixtures/` and `SPEC_VERSION` into
`vendor/xitekit-spec/` for the commit in `spec.lock`. Vendored files are used by tests only.

Notes:

- [`docs/laravel-rust-gaps.md`](docs/laravel-rust-gaps.md): where laravel-rust 0.2 and the contract differ.

Related repositories:

- https://github.com/xitedev/xitekit-spec
- https://github.com/xitedev/xitekit-php
- https://github.com/xitedev/xitekit-vue

License: MIT.

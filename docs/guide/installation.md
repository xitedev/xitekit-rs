# Installation

Adding the crates to an application: crates.io, the facade, git pins, and the setup steps around them. More detail on each step: [`../consumer-setup.md`](../consumer-setup.md).

## The crates

| Crate | What |
|-------|------|
| [`xitekit`](../../crates/xitekit) | Facade: re-exports `xitekit-core` (`xitekit::X` = `xitekit_core::X`) and, with the `laravel-rust` feature, the adapter as `xitekit::laravel_rust`. No code of its own; from 1.1.0. |
| [`xitekit-core`](../../crates/xitekit-core) | Wire types and builders for the spec: forms, auth presets, tables and table data, the table query and reorder requests, dashboards, detail pages, menu, layout, shared props, errors, money. serde only, no web framework. |
| [`xitekit-laravel-rust`](../../crates/xitekit-laravel-rust) | Glue for [laravel-rust](https://github.com/laravel/rust-framework) 0.3: render through its Inertia middleware (`auth` layout kind for auth pages), the `xk` shared prop, 403/404/422 mapping, the `FormValues` middleware for the `{values}` save body, `PageForm` for the page-form answers (D20, D22, D23), `RequireXitekitHeader` for `X-Xitekit` under `/_xk/` (D24), `local_page_urls` and `CheckPageUrl` for a `localHref` page `url`, a password-safe `TrimStrings`, throttled submits (303 or 429, D26) and plain-JSON calls (`json_call_errors`, D50), `errors` on every Inertia answer (D33), `reorder_request` (D34, D52), `table_query` per client class (D48), `button_request` for row and global actions (D39, D40), `IgnoreErrorBag` (D51), `Uploads` for `file` and `media_gallery` uploads with single-use tokens (D69), `WithoutRememberTokens` for users without remember tokens, and test helpers (feature `testing`). |
| [`xitekit-mcp`](../../crates/xitekit-mcp) | The framework-free core of an MCP server (D241–D243): levels, tool policies, write guards, token secrets and redaction; the laravel-rust side is the adapter's `mcp` feature. See its [README](../../crates/xitekit-mcp/README.md). |
| [`examples/demo`](../../examples/demo) | Demo app: login, logout, forgot/reset, profile, a protected dashboard (stat cards, table widgets), a table page and an item's detail page. |

## Install

From crates.io, through the facade (1.1.0 and later):

```sh
cargo add xitekit --features laravel-rust   # xitekit::X = xitekit_core::X, xitekit::laravel_rust
cargo add --dev xitekit-laravel-rust --features testing   # test helpers, same version
```

Or the crates on their own (1.0.0 and later), as the example below does:

```sh
cargo add xitekit-core xitekit-laravel-rust
cargo add --dev xitekit-laravel-rust --features testing
```

Or from git, pinned to a tag or commit:

```toml
[dependencies]
xitekit-core = { git = "https://github.com/xitedev/xitekit-rs", rev = "<commit>" }
xitekit-laravel-rust = { git = "https://github.com/xitedev/xitekit-rs", rev = "<commit>" }

[dev-dependencies]
xitekit-laravel-rust = { git = "https://github.com/xitedev/xitekit-rs", rev = "<commit>", features = ["testing"] }
```

Setting up an application ([`docs/consumer-setup.md`](../consumer-setup.md) has the
details):

- cargo cannot fetch the git dependencies (proxy, SSH-only setup, `insteadOf` rules): set
  `CARGO_NET_GIT_FETCH_WITH_CLI=true` (or `[net] git-fetch-with-cli = true`).
- The renderer: `npm install @xitedev/xitekit` (1.0.1 and later on npm) with its peers, as the
  renderer's README, section "Install", describes.
- `i-heroicons-*` icons sent by the server: `npm install -D @iconify-json/heroicons` and list
  them in `ui({ icon: { clientBundle: { icons: [...] } } })`; otherwise the browser fetches
  them from the Iconify API.
- laravel-rust from git (such as its `0.x` branch): add the same git source under
  `[patch.crates-io]` **before** `cargo add`-ing these crates, or the build has two `laravel`
  crates and fails with `E0308`, or (with an older `Cargo.lock`) stops at "failed to select a
  version for `inertia-laravel-rust`".

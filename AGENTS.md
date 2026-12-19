# AGENTS.md: xitekit-rs

Instructions for coding agents working in this repository or building an application on it.

## What this is

The Rust backend of xitekit, a server-driven admin and cabinet UI toolkit. The contract lives
in [xitekit-spec](https://github.com/xitedev/xitekit-spec) and is pinned in `spec.lock`
(vendored under `vendor/xitekit-spec`, used by tests only). The renderer is
[xitekit-vue](https://github.com/xitedev/xitekit-vue). Version 1.7.1 (1.7.0 is the latest tagged release), released to crates.io by
`release.yml` (`docs/release.md`): `xitekit-core`, `xitekit-laravel-rust` (1.0.0 already there)
and the facade `xitekit` (`crates/xitekit`, re-exports only, from 1.1.0); git dependencies
pinned to a tag or commit also work.

- Building an application on these crates: read `docs/agents/building-apps.md` first.
- Changing these crates: read the rest of this file, then `docs/backlog.md`.

## Map

| Path | What |
|---|---|
| `crates/xitekit-core/src/` | Wire types and builders (serde only): `page.rs`, `form.rs`, `field.rs`, `table.rs`, `table_data.rs`, `column.rs`, `filter.rs`, `query.rs`, `dashboard.rs`, `chart.rs`, `detail.rs`, `detail_block.rs`, `auth.rs`, `shared.rs`, `head.rs`, `scope.rs`, `secret.rs`, `list_progress.rs` (D119), `include.rs` (D120), `export.rs` (D245), `views.rs` (D246), `nested.rs` (D121–D123), `search.rs` (D124), `error_page.rs` (D127), `upload.rs`, ... |
| `crates/xitekit-core/tests/` | Golden tests (`fixtures.rs`) and one file per decision (`head_d125.rs`, `mask_d113.rs`, ...) |
| `crates/xitekit-laravel-rust/src/` | laravel-rust glue: `lib.rs` (render, share, request helpers, answers), `scope.rs`, `button.rs`, `protocol.rs`, `security.rs`, `options.rs`, `search.rs`, `upload.rs`, `two_factor.rs`, `phone.rs`, `document_head.rs`, `idle.rs`, `error_page.rs` (D127), `media.rs` (D130), `parent.rs` (D73, D131), `realtime.rs` (D82, D132), `signed_media.rs` (D134), `session_first.rs` (D169), `social.rs` (D215), `export.rs` (D245), `views.rs` (D246, feature `table-views`), `locked.rs`, `spatie/`, `mcp/` (D243: `server.rs`, `tokens.rs`, `guards.rs`, `schema.rs`, `profile.rs` for D242; feature `mcp`) |
| `crates/xitekit-mcp/` | Framework-free MCP server core (D243): `level.rs`, `secret.rs`, `redact.rs`, `error.rs`, `tool.rs` (write guards, `Guards`), `registry.rs`; published before the adapter |
| `crates/xitekit/` | The facade `xitekit`: `pub use xitekit_core::*`, the adapter as `xitekit::laravel_rust` (feature `laravel-rust`); no code of its own |
| `crates/xitekit-laravel-rust/src/testing.rs`, `crates/xitekit-laravel-rust/src/testing/` | Test helpers (feature `testing`), the spec case runner, `TestDatabase` |
| `examples/demo/src/` | A complete application with feature tests; copy patterns from it |
| `docs/agents/` | Agent docs: contract map, how-tos, commands, security checklist |
| `docs/README.md`, `docs/guide/` | Human docs: the index and the API guides by topic (forms, tables, auth, files and media, ...) |
| `docs/security.md` | Permissions, masks, secure defaults, headers, data scoping; every entry point, its scope owner and guard |
| `docs/compatibility.md`, `docs/conformance.md`, `docs/limitations.md` | Versions per release, how the spec cases run, what stays the application's |
| `docs/spatie-packages.md` | The spatie bridges (permission, media, translatable, tags) |
| `docs/backlog.md` | Task briefs and the task index (RS-n with XIT-NNN) |
| `docs/ci.md` | CI jobs, their pinned containers, database matrix |
| `docs/laravel-rust-gaps.md` | Where laravel-rust 0.4 and the contract differ |
| `scripts/` | `check-all.sh` and the checks it runs, `sync-spec.sh`, `test-db.sh`, `canary.sh`, `check-release.sh` and `wait-for-index.sh` (`release.yml`) |
| `docs/release.md` | What a crates.io release needs, `release.yml` (trusted publishing) and the owner's steps; nothing is tagged or published without the owner's word |
| `spec.lock`, `vendor/xitekit-spec/` | The pinned spec |
| `CHANGELOG.md` | Every change, with Breaking and Behaviour-to-adopt notes |

## Commands

```sh
rustup toolchain install                   # the toolchain of rust-toolchain.toml (1.99)
cargo install --locked cargo-deny          # plus ripgrep, perl and gitleaks 8.28.0 (docs/ci.md)
cargo build --workspace --all-features     # build
scripts/check-all.sh                       # every required check, before every push
XK_SKIP_GITLEAKS=1 scripts/check-all.sh    # without gitleaks
cargo test -p xitekit-core --test fixtures # golden tests after a repin
scripts/test-db.sh postgres                # or mysql: the database matrix
```

What each check does and what its failure means: `docs/agents/commands.md`.

## Rules

1. **Contract first.** The spec decides what a payload may contain. Follow the pinned commit
   exactly; never diverge silently, never decide a spec question here, never edit the spec
   from this repository. A new type or rule starts in the spec, then a repin here.
2. **Fail closed.** A payload the spec forbids fails to serialize or to read. Security checks
   live in the core, not in applications. Hidden or gated parts are absent, never sent
   disabled.
3. **Scope every key.** A helper that takes a key from the client takes a `Scope`; out of
   scope answers exactly like unknown.
4. **Tests with the change**, including denial and fail-closed cases. Golden tests cover every
   vendored fixture (`DEFERRED` and `SCHEMA_CANNOT_REJECT` in
   `crates/xitekit-core/tests/fixtures.rs` carry reasons).
5. **One task, one commit series on `main`.** The coordinator issues task numbers
   (`XIT-NNN`); never invent one. Conventional Commits in English naming the task, such as
   `feat(core): ... (XIT-NNN)`. No task branches unless asked.
6. **Review before push.** `scripts/check-all.sh`, then an independent review of the diff; fix
   or decline each finding and record the outcome in the commit body.
7. **CI runs on push.** Pushes to `main` and pull requests start `CI` on the self-hosted runner; never start workflows by hand (`docs/ci.md`).
8. **Docs move with code.** The page under `docs/guide/` (or `docs/security.md`,
   `docs/limitations.md`), `CHANGELOG.md`, backlog row and, for a decision, a row in
   `docs/agents/contract-map.md`. Never `README.md`: it stays an entry point of at most 120
   lines (`scripts/check-agents.sh`). A release adds its row to `docs/compatibility.md`.

## Never

- Print, log or commit secrets or tokens (environment tokens, keys, runner registration
  tokens). Do not weaken gitleaks.
- Name private applications, companies, hosts or people anywhere in the repository or a
  commit. Say "a downstream app". Test data is synthetic (`example.test`).
- Add `Co-authored-by`, `Made-with`, `Generated-with`, `Claude-Session` or similar trailers.
- Use `git config --global`. Set the identity only in this repository (`git -c user.name=..
  -c user.email=..` or `git config` without `--global`), as `docs/backlog.md` says.
- Tag, publish to crates.io, reserve a package name, merge or change repository settings
  without the owner's word for that action.
- Write migration guides before 1.0; breaking changes go in `CHANGELOG.md`.

## Where decisions live

- Contract decisions (D-numbers): xitekit-spec `docs/decisions.md`; the rs side of each is in
  `docs/agents/contract-map.md`.
- Security model: xitekit-spec `docs/security.md`; this repository's entry points:
  `docs/security.md`.
- Choices made in this repository: commit bodies, `CHANGELOG.md` and `docs/backlog.md`.

## How-tos

- `docs/agents/building-apps.md`: an application on these crates.
- `docs/agents/howto-add-field.md`, `docs/agents/howto-add-filter.md`,
  `docs/agents/howto-add-widget.md`: a new contract type end to end.
- `docs/agents/security-checklist.md`: before a push here (part A) and for every
  application screen (part B).
- Uploads, media and signed media URLs: `docs/agents/building-apps.md`, "Files and media".

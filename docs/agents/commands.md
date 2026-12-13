# Commands (xitekit-rs)

Run from the repository root. The toolchain comes from `rust-toolchain.toml` (1.99, the MSRV).
CI runs the same commands only when a maintainer starts it (`docs/ci.md`); never start it per
change.

## Every push

```sh
scripts/check-all.sh                     # everything below, in this order
XK_SKIP_GITLEAKS=1 scripts/check-all.sh  # without gitleaks 8.28.0 installed
```

| Step | Command | A failure means |
|---|---|---|
| fmt | `cargo fmt --all --check` | Run `cargo fmt --all`. |
| clippy | `cargo clippy --workspace --all-targets [--all-features] --locked -- -D warnings` | A lint; fix it, do not `allow` it without a reason in a comment. `--locked` failing means `Cargo.lock` is stale: run cargo without it once and commit the lock. |
| test | `cargo test --workspace [--all-features] --locked` | A behaviour or golden test failed; read the assertion. |
| cargo-deny | `cargo deny check licenses bans sources` | A dependency with a licence outside `deny.toml`, a banned or duplicated crate, or a source that is not crates.io. |
| spec | `bash scripts/check-spec.sh` | `spec.lock` and `vendor/xitekit-spec` differ from the pinned spec commit (clones the spec; `--from ../xitekit-spec` uses a local checkout). |
| scrub | `bash scripts/check-scrub.sh` | A private name in a tracked file. Use "a downstream app". |
| licence | `bash scripts/check-license.sh` | `LICENSE` is missing, not MIT, or its copyright line changed. |
| links | `bash scripts/check-links.sh` | A relative Markdown link points at a missing file. |
| package | `bash scripts/check-package.sh` | A published crate's package (`xitekit-core`, `xitekit-laravel-rust`, `xitekit`) holds a file other than its sources, `README.md` and `LICENSE`, lacks one of them, its `LICENSE` differs from the root one, or `xitekit-core` does not build from its package (docs/release.md). |
| release (`release.yml` only) | `bash scripts/check-release.sh v<version>` | A published crate's (`xitekit-core`, `xitekit-laravel-rust`, `xitekit`) version is not the tag's, one does not require exactly that version of another, or `CHANGELOG.md` has no `## [<version>] - YYYY-MM-DD` heading (docs/release.md). |
| agents | `bash scripts/check-agents.sh` | A path named in `AGENTS.md`, `llms.txt` or `docs/agents/` is missing, `AGENTS.md` passed 200 lines or `README.md` 120 (usage goes into `docs/guide/`), or `contract-map.md` misses a decision of the pinned spec (or names one it lacks). |
| trailers | part of `check-all.sh` | A commit not on `origin/main` carries `Co-authored-by`, `Made-with`, `Generated-with` or `Claude-Session`. Reword it. |
| gitleaks | `gitleaks detect --source . --redact` and `gitleaks dir . --redact` | Something that looks like a secret, in history or tree. Never print it; remove it. |

## Narrower runs while working

```sh
cargo test -p xitekit-core                           # core only
cargo test -p xitekit-core --test fixtures           # the golden tests
cargo test -p xitekit-laravel-rust --features testing
cargo test -p xitekit-demo                           # the demo's feature tests
cargo test -p xitekit-core --test head_d125          # one test file
cargo test -p xitekit-core title                     # tests whose name contains `title`
```

## Databases

```sh
scripts/test-db.sh postgres   # throwaway socket-only server, or XK_TEST_DATABASE_URL
scripts/test-db.sh mysql
```

Unset `XK_TEST_DATABASE_URL` means SQLite. A failure only on one engine is usually a real
difference (case folding, collation, NULL order); see `docs/ci.md`, "Database matrix".

## Repinning the spec

```sh
# 1. write version, commit and schemaSha256 of the new spec commit into spec.lock;
#    the hash: bash -c 'source scripts/spec-lib.sh; open_spec <commit> ../xitekit-spec; schema_sha256'
bash scripts/sync-spec.sh --from ../xitekit-spec   # re-vendor schema/, fixtures/, SPEC_VERSION
bash scripts/check-spec.sh --from ../xitekit-spec
cargo test -p xitekit-core --test fixtures         # new fixtures: cover, defer or reject
bash scripts/check-agents.sh --from ../xitekit-spec  # new decisions need contract-map rows
```

A repin that brings new decisions fails `check-agents.sh` until each has a row in
`docs/agents/contract-map.md` (with "No rs code" where it binds only the renderer).

## Disk

`target/` grows past tens of gigabytes with both feature sets; `cargo clean` frees it, and
`CARGO_INCREMENTAL=0` keeps it smaller.

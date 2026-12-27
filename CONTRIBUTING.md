# Contributing

Thanks for helping. xitekit-rs implements the [xitekit spec](https://github.com/xitedev/xitekit-spec)
for Laravel for Rust; the spec decides the contract, this repository follows the pinned commit.

## Before you start

- **Security issues** go through private vulnerability reporting, never a public issue: see
  [`SECURITY.md`](SECURITY.md).
- **Contract questions** (what a payload may contain) belong in the spec repository. A change
  here follows the pinned spec (`spec.lock`, `vendor/xitekit-spec`) and never diverges from it
  silently.
- Keep one topic per change.
- Outside contributors open a pull request against `main`. Nothing runs on it automatically,
  so run the checks locally and say so in the description.

## Checks

The toolchain is pinned by `rust-toolchain.toml` (1.99, the MSRV). `scripts/check-all.sh` needs
rustup 1.28 or later, `ripgrep`, `cargo-deny` and gitleaks 8.28.0 (see the tool list in
[`docs/ci.md`](docs/ci.md)). Run every required check:

```sh
scripts/check-all.sh                       # fmt, clippy, tests, cargo-deny, spec, scrub, licence, links, trailers, gitleaks
XK_SKIP_GITLEAKS=1 scripts/check-all.sh    # without gitleaks installed
```

Or the parts you touched, for example `cargo test -p xitekit-core` or
`cargo test -p xitekit-laravel-rust --features testing`. CI runs on the project's runners on every push
to `main` and on pull requests from branches of this repository ([`docs/ci.md`](docs/ci.md)).

## Development

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace            # also --all-features
bash scripts/check-spec.sh        # spec.lock and vendor/ match the spec commit
bash scripts/check-scrub.sh
cargo deny check licenses
bash scripts/canary.sh            # the same against laravel-rust's 0.x branch (network)
```

The `canary (laravel-rust 0.x)` CI job runs `scripts/canary.sh` when a maintainer starts it
(`workflow_dispatch`, [`docs/ci.md`](docs/ci.md)). It is informational (`continue-on-error`): it patches crates.io's
laravel-rust with the git branch in a scratch copy, then checks and tests the workspace, so a
red canary means the next 0.7.x release would break these crates, not that the change
did. It never changes `Cargo.lock`. An application on laravel-rust from git needs the same
patch, or its build fails with `E0308` (gap 16, [`docs/consumer-setup.md`](docs/consumer-setup.md)).

`scripts/sync-spec.sh` re-vendors `schema/`, `fixtures/` and `SPEC_VERSION` into
`vendor/xitekit-spec/` for the commit in `spec.lock`. Vendored files are used by tests only.

Notes:

- [`docs/laravel-rust-gaps.md`](docs/laravel-rust-gaps.md): where laravel-rust 0.7 and the contract differ.
- [`docs/backlog.md`](docs/backlog.md): planned work, as self-sufficient briefs for the next tasks.

## Versions

The minor of xitekit-rs follows the minor of laravel-rust (1.0 with 0.2, 1.1 with 0.3, 1.7 with 0.4, 1.8 with 0.5, 1.9 with 0.7); a change
of xitekit-rs alone bumps the patch. 1.2 to 1.6 went out on laravel-rust 0.3 by mistake and stay
as they are; 1.7.0 brought laravel-rust 0.4, 1.8.0 brought 0.5, and 1.9.0 brings 0.7 (0.6 was skipped). Details and
the table of releases: [`docs/compatibility.md`](docs/compatibility.md), "Version policy".

## Code

- Follow the patterns of the neighbouring code. Security lives in the core and fails closed: a
  payload the spec forbids fails to serialize or to read, it is never sent half-checked.
- Add tests for behaviour, including the denial cases (hidden, masked, out of scope).
- Data in tests, fixtures and examples is synthetic (`example.test`, made-up people). No
  private names (applications, companies, hosts, people) anywhere in the repository; say
  "a downstream app".
- New dependencies must be MIT-compatible (`deny.toml`); commit `Cargo.lock` when it changes.

## Commits

- Conventional Commits in English (`feat(core): …`, `fix(laravel-rust): …`, `docs: …`).
- No `Co-authored-by`, `Made-with`, `Generated-with` or similar trailers
  (`scripts/check-all.sh` refuses the known ones).
- Maintainers reference their internal task id (`XIT-NNN`) in the message; outside contributors
  do not need one.

## Licence

By contributing you agree that your contribution is licensed under the MIT License of this
repository ([`LICENSE`](LICENSE)).

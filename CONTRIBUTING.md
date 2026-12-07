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
`cargo test -p xitekit-laravel-rust --features testing`. CI runs on the project's runners when a
maintainer starts it ([`docs/ci.md`](docs/ci.md)).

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

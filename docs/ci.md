# CI

`.github/workflows/ci.yml` and `canary.yml` run on the project's self-hosted runners
(`runs-on: [self-hosted, linux, x64]`), **only when a maintainer starts them** (Actions →
workflow → Run workflow, `workflow_dispatch`). Pushes and pull requests trigger nothing: every
change runs `scripts/check-all.sh` locally, the same commands, and CI is an occasional
confirmation on the runner, never the only place a check lives.

## Jobs

| Job | Command | Required |
|---|---|---|
| fmt | `cargo fmt --all --check` | yes |
| clippy (1.99) | `cargo clippy --workspace --all-targets [--all-features] --locked -- -D warnings` | yes |
| test (1.99) | `cargo test --workspace [--all-features] --locked` | yes |
| test (stable, informational) | clippy and test with `--all-features` on the newest stable | no (`continue-on-error`) |
| cargo-deny | `cargo deny check licenses bans sources` | yes |
| spec, scrub, licence, links | `scripts/check-spec.sh`, `check-scrub.sh`, `check-license.sh`, `check-links.sh` | yes |
| gitleaks | `gitleaks detect` and `gitleaks dir` (8.28.0) | yes |
| canary (`canary.yml`) | the crates against laravel-rust's `0.x` branch (`scripts/canary.sh`) | no |

`scripts/check-all.sh` also refuses AI or co-author trailers (`Co-authored-by`, `Made-with`,
`Generated-with`, `Claude-Session`) in the commits not yet on `origin/main`.

The toolchain is `rust-toolchain.toml` (1.99, the MSRV): `rustup toolchain install` (rustup
1.28 or later) installs it, so `cargo` in a job and on a laptop is the same compiler.

## Runner image

The job user has no `sudo`, so the image carries every tool; a job that misses one fails with
"tool X missing on runner" instead of installing it.

- `rustup` 1.28 or later with 1.99 and `stable` (profile minimal, `rustfmt`, `clippy`), with
  `~/.cargo/bin` on the PATH of the runner service;
- `cargo-deny` (`cargo install --locked cargo-deny`);
- `ripgrep`, `jq` (canary), `git`, `curl`, `bash`, a C toolchain (`cc`, `pkg-config`) for
  build scripts;
- optionally `gitleaks` 8.28.0 (another version is ignored: the job downloads 8.28.0 and checks
  its sha256).

## Safety rules (public repository)

1. **Ephemeral runners.** Register them with `--ephemeral` (or JIT): one job per clean VM or
   container, no state left between jobs. Caches are keyed and never trusted across forks.
2. **No fork code on the runner.** The workflows have no `push` or `pull_request` trigger, only
   `workflow_dispatch`, which needs write access to the repository. In the repository
   settings, also require approval for workflows from outside collaborators. Adding a
   `pull_request` trigger later needs a fork guard on every job
   (`if: github.event.pull_request.head.repo.full_name == github.repository`).
3. **No `pull_request_target`, no `workflow_run` that trusts pull-request code, no secrets.**
   The token is read-only (`permissions: contents: read`).
4. **Least privilege.** The runner group is limited to the `xitedev/xitekit-*` repositories;
   the runner user has no `sudo`, no mounted `docker.sock`, no keys or tokens on disk, and only
   the egress it needs: `index.crates.io`, `static.crates.io`, `crates.io`; `github.com` and
   `objects.githubusercontent.com` / `release-assets.githubusercontent.com` (gitleaks
   download); `static.rust-lang.org` (rustup); the Actions cache and results hosts
   (`*.actions.githubusercontent.com`, `*.blob.core.windows.net`), or rust-cache only warns.
5. **Pinned actions.** Third-party actions are pinned by full commit SHA (the tag is in a
   comment); the organisation allows only listed actions.
6. **Bounded jobs.** Every job has `timeout-minutes`; a new run on the same ref cancels the
   older one.

## Turning CI on (repository owner)

The workflows were disabled in the repository settings on 2026-12-05. Registering a runner,
its tokens and the repository settings are the owner's steps; a coding agent never registers a
runner or prints a token.

1. Build the runner image above and register an ephemeral runner with the labels
   `self-hosted, linux, x64` in a runner group limited to the xitekit repositories.
2. Settings → Actions → General: allow only listed actions (`actions/checkout`,
   `Swatinem/rust-cache`), require approval for outside collaborators, keep the default token
   read-only.
3. Enable the `CI` and `canary` workflows (Actions → workflow → Enable). Enabling starts
   nothing: they run only when started by hand.
4. When a confirmation on the runner is wanted, start `CI` on `main` (Actions → CI → Run
   workflow) and check that every required job is green.

## Locally

```sh
scripts/check-all.sh                       # every required check
XK_SKIP_GITLEAKS=1 scripts/check-all.sh    # without gitleaks installed
```

Locally, `gitleaks dir .` also walks the ignored `target/`; run `cargo clean` first if it is
slow there.

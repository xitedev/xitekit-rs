# CI

`.github/workflows/ci.yml` runs on the project's self-hosted runner
(`runs-on: [self-hosted, linux, x64]`) on every push to `main`, on pull requests into `main`
from branches of this repository, and by hand (Actions → CI → Run workflow,
`workflow_dispatch`); owner decision 2026-12-15. `canary.yml` stays manual. Every change still
runs `scripts/check-all.sh` locally, the same commands, before it is pushed: CI confirms it on
the runner and is never the only place a check lives. Every job runs isolated in a
Docker container (owner rule, 2026-12-09). `release.yml` differs only in trigger and runner: a
pushed release tag, GitHub-hosted runners, the same pinned container ("Release workflow" below).

## Jobs

| Job | Command | Required |
|---|---|---|
| fmt | `cargo fmt --all --check` | yes |
| clippy (1.99) | `cargo clippy --workspace --all-targets [--all-features] --locked -- -D warnings` | yes |
| test (1.99) | `cargo test --workspace [--all-features] --locked` | yes |
| test (PostgreSQL 17) | `scripts/test-db.sh postgres`, `scripts/test-redis.sh` | yes |
| test (MySQL 8.4) | `scripts/test-db.sh mysql` | yes |
| test (stable, informational) | clippy and test with `--all-features` on the newest stable | no (`continue-on-error`) |
| cargo-deny | `cargo deny check licenses bans sources` | yes |
| spec, scrub, licence, links, agents | `scripts/check-spec.sh`, `check-scrub.sh`, `check-license.sh`, `check-links.sh`, `check-agents.sh`, `check-package.sh` | yes |
| gitleaks | `gitleaks detect` and `gitleaks dir` (8.28.0) | yes |
| canary (`canary.yml`) | the crates against laravel-rust's `0.x` branch (`scripts/canary.sh`) | no |

`scripts/check-all.sh` also refuses AI or co-author trailers (`Co-authored-by`, `Made-with`,
`Generated-with`, `Claude-Session`) in the commits not yet on `origin/main`.

The toolchain is `rust-toolchain.toml` (1.99, the MSRV): `rustup toolchain install` (rustup
1.28 or later) installs it, so `cargo` in a job and on a laptop is the same compiler.

## Containers

Every job runs in a `container:` whose image is pinned by digest, and the database jobs start
their server as a `services:` container pinned the same way; nothing comes from the host but
Docker itself and the runner's own action runtime. Bump a digest on purpose, in a pull request,
after checking the new image.

| Image | Used by | Pinned |
|---|---|---|
| `rust:1.99-bookworm` | every job (git, curl, a C toolchain, perl, rustup with 1.99) | `sha256:e6f2cff35d0f…` |
| `postgres:17-bookworm` | `test (PostgreSQL 17)` service, cluster `C.UTF-8` | `sha256:1eff563f6c86…` |
| `redis:8-bookworm` | `test (PostgreSQL 17)` service, for `scripts/test-redis.sh` | `sha256:af882a19a8c1…` |
| `mysql:8.4` | `test (MySQL 8.4)` service (`utf8mb4_0900_ai_ci` by default) | `sha256:32e5836cf953…` |

The full digests are in the workflows.

Disk: the workspace's `Cargo.toml` builds tests with line tables only for its own crates and
without debug info for dependencies. A test job's two builds (default and `--all-features`)
then take about 9 GB of `target/` instead of about 35 GB (21 GB for the `--all-features`
build alone before, 6 GB now). The largest dependency left is the image stack of
`spatie-laravel-medialibrary` (`image` with AVIF encoding through `rav1e`), which its crate
enables and the `spatie-media` feature pulls in. Backtraces keep file and line for the
workspace's code only, not inside dependencies.

Inside the container `rustup toolchain install` installs
the `rust-toolchain.toml` channel (`1.99`, the latest 1.99 patch, from `static.rust-lang.org`
with rustup's checksums; the image's own toolchain carries another name) with `rustfmt` and
`clippy`, and `stable` for the informational job, which floats on purpose. Then
`scripts/ci-tools.sh` installs the other tools a job needs from their release binaries, each
checked against its sha256 before it is unpacked: `ripgrep` 14.1.1, `jq` 1.7.1, `cargo-deny`
0.22.3, `gitleaks` 8.28.0. The database jobs point `scripts/test-db.sh` at the service through
`XK_TEST_DATABASE_URL`; the image tag pins the server version. MySQL 8.4 signs in with
`caching_sha2_password`, which the MySQL driver completes over TLS with the server's generated certificate:
never add `ssl-mode=disabled` to the URL. Steps that call git after the checkout add the
workspace to `safe.directory`, since the container runs as root.

## Runner

The runner host needs Docker and nothing else from this list: no Rust, databases or tools. The
runner user reaches the Docker daemon; the runner mounts its socket into every job container,
which no job uses ("Host state"). `actions/checkout`
v7 (Node 24) needs runner version 2.327.1 or later.

## Host state

Every job of `ci.yml` and `canary.yml` runs in its container; nothing is shared with the host or between jobs
except what the GitHub runner itself bind-mounts into every job container: the work directory
(`/__w`, with the checkout, `_temp`, `_actions` and the tool cache `_tool`), the job's
`HOME` (`/github/home`) and `/var/run/docker.sock`. The workflows keep their own state off
those mounts: `GIT_CONFIG_GLOBAL`, `XDG_CACHE_HOME` point into the container's `/tmp`, so
`git config --global` (the `safe.directory` step), caches and tools vanish with the
container. `CARGO_TARGET_DIR` is `/tmp/xk-target` in the container (rust-cache caches it through `workspaces`), so no `target/` is left in the host-mounted checkout, and the PostgreSQL service keeps its data in the container's own layer (`PGDATA=/tmp/pgdata`; on a tmpfs the per-test databases filled it) and MySQL on a `--tmpfs`, so no Docker volume full of data is left behind. The checkout is cleaned (`git clean -ffdx`) by `actions/checkout` at the start of
every job. The Docker socket mount is added by the runner and cannot be removed from a
workflow; no job uses it (none runs `docker`), so the runner host should drop it (runner
container hooks, a Docker socket proxy, rootless Docker) or be one throwaway VM per job. That
is a runner setting, not a workflow one.

## Safety rules (public repository)

1. **Ephemeral runners, isolated jobs.** Register them with `--ephemeral` (or JIT), and every
   job runs in a fresh container pinned by digest (above). The workspace is a host directory
   mounted into the container and keeps root-owned files after a job, so the runner host
   itself must be a fresh VM or container per job: no state left between jobs. Caches are keyed and never trusted across forks.
2. **No fork code on the runner.** `ci.yml` runs on pushes to `main` (write access) and on
   pull requests, and every job carries the fork guard
   `if: github.event_name != 'pull_request' || github.event.pull_request.head.repo.full_name == github.repository`,
   so the jobs of a pull request from a fork are skipped and never reach the runner.
   `canary.yml` has only `workflow_dispatch`; `release.yml` runs on a pushed `v*` tag only, on
   GitHub-hosted runners. In the organisation settings, also require approval for workflows
   from outside collaborators.
3. **No `pull_request_target`, no `workflow_run` that trusts pull-request code, no secrets.**
   The token is read-only (`permissions: contents: read`); the `publish` job of `release.yml`
   also has `id-token: write` (OIDC for crates.io only, no repository write).
4. **Least privilege.** The runner group is limited to the `xitedev/xitekit-*` repositories;
   the runner user has no `sudo` and no keys or tokens on disk, the runner's `docker.sock` mount
   into job containers is unused and should be dropped on the host ("Host state"), and the runner has only the egress it needs: Docker Hub
   (`registry-1.docker.io`, `auth.docker.io`, `production.cloudflare.docker.com`) for the
   pinned images; `index.crates.io`, `static.crates.io`, `crates.io`; `github.com` and
   `objects.githubusercontent.com` / `release-assets.githubusercontent.com` (the
   `scripts/ci-tools.sh` downloads); `static.rust-lang.org` (rustup); the Actions cache and results hosts
   (`*.actions.githubusercontent.com`, `*.blob.core.windows.net`), or rust-cache only warns.
5. **Pinned actions.** Third-party actions are pinned by full commit SHA (the tag is in a
   comment); the organisation allows only listed actions (`actions/checkout`,
   `Swatinem/rust-cache`, and `rust-lang/crates-io-auth-action` for `release.yml`).
6. **Bounded jobs.** Every job has `timeout-minutes`; in `ci.yml` and `canary.yml` a new run on
   the same ref cancels the older one (`release.yml` never cancels, below).

## Running CI (repository owner)

`CI` runs on the project's self-hosted runner on every push to `main` and on pull requests
from branches of this repository, and `canary` when started by hand, each job in its pinned
container (above). The runner, its tokens and the repository
settings are the owner's; a coding agent never registers a runner, prints a token or starts a
workflow.

- The runner host has Docker and is registered as an ephemeral runner with the labels
  `self-hosted, linux, x64`, in a runner group limited to the xitekit repositories.
- Settings → Actions → General allow only listed actions (`actions/checkout`,
  `Swatinem/rust-cache`, `rust-lang/crates-io-auth-action`), require approval for outside collaborators and keep the default
  token read-only.
- The CI gate before a release: the push-triggered `CI` run of the commit to tag is green in
  every required job.

## Release workflow

A tag on a commit whose message says `[skip ci]` starts nothing (`docs/release.md`, step 7.3).

`.github/workflows/release.yml` publishes `xitekit-core`, `xitekit-mcp`, `xitekit-laravel-rust` and the facade
`xitekit` to crates.io
by trusted publishing (`docs/release.md`, "Automated publishing"). It runs when a `v[0-9]*` tag
is pushed, on GitHub-hosted `ubuntu-latest` runners, each job in the `rust:1.99-bookworm`
container pinned by the same digest as `ci.yml`. No secret: the crates.io token comes from
OIDC, lives 30 minutes and is revoked after the job.

| Job | Permissions | Runs |
|---|---|---|
| check | `contents: read` | the tagged commit is on `main`, `scripts/check-release.sh <tag>`, `scripts/check-package.sh`, `cargo publish --workspace --dry-run --locked` |
| publish | `contents: read`, `id-token: write`; environment `crates-io` (no required reviewer on 2027-01-02, so it starts when `check` passes) | `scripts/check-release.sh <tag>` again; per crate a read-only crates.io lookup (`200` skip, `404` publish, else fail); `rust-lang/crates-io-auth-action` (v1.0.6, pinned by SHA); `cargo publish --no-verify` of `xitekit-core`, `xitekit-mcp`, `xitekit-laravel-rust`, `xitekit` in that order, each after the crates it requires are in the index (`scripts/wait-for-index.sh`) |

`concurrency: release` never cancels a running release, but GitHub keeps only one pending run
per group: push one release tag at a time. `check` also refuses a tag whose commit is not on
`main` (it fetches `main`). Create the `crates-io` environment
(tag pattern `v*`; a required reviewer is recommended, `docs/release.md`) before the first release tag: a workflow that names a
missing environment makes GitHub create it without protection. No job has `contents: write`;
the GitHub Release stays a manual step.

## Database matrix

The adapter tests that touch a database (`ModelOptions` and its search in
`crates/xitekit-laravel-rust/tests/model_options.rs`, the demo's access cases in
`examples/demo/src/tests_access.rs` and its catalog pages) run on three engines. Each test gets
a database of its own (`xitekit_laravel_rust::testing::TestDatabase`):

| Engine | How | Versions |
|---|---|---|
| SQLite | plain `cargo test`: a file per test | bundled with the SQLite driver (rusqlite) |
| PostgreSQL | `scripts/test-db.sh postgres` (feature `database-postgres`) | CI 17 (service container); checked locally on 16 |
| MySQL | `scripts/test-db.sh mysql` (feature `database-mysql`) | CI 8.4 (service container); checked locally on 8.0 |

With `XK_TEST_DATABASE_URL` set (`postgres://user:pass@host:port/postgres` or
`mysql://user:pass@host:port/mysql`, a user that may create databases) the script uses that
server instead of starting one; each test creates an `xk_t_*` database and leaves it behind, so
point it at a throwaway server that meets the collation requirements below. Without it the
script starts its own server, reachable only through a Unix socket in a private temporary
directory (no TCP port), and stops it at the end; with `XK_TEST_DB_VERSION` (`17`, `8.4`) a
local server of another major version fails instead of passing under the wrong name. CI sets
the URL of its service container, whose image pins the version.

What differs by engine, and what an application has to know:

- **Case folding of search.** `ModelOptions` searches with `LIKE` (`ILIKE` on PostgreSQL). SQLite
  folds ASCII only, so `ялт` does not find `Ялта` there; PostgreSQL folds it with a UTF-8
  `LC_CTYPE`, and MySQL through the column's `_ci` collation. Requirement: PostgreSQL databases
  with a UTF-8 ctype (the CI cluster uses `C.UTF-8`), MySQL columns in `utf8mb4` with a
  case-insensitive collation (`utf8mb4_0900_ai_ci`, which also ignores accents).
- **Exact matches on text.** `exact` search columns and string option values (`IN` / `=`) follow
  the collation too: exact on SQLite and PostgreSQL, case- and accent-insensitive under MySQL's
  `_ci` collations (`ap` finds the code `AP`, a submitted `ua` resolves the row `UA`). Where
  exactness matters (codes, keys), give those MySQL columns a `_bin` or `_as_cs` collation.
- **Where NULL sorts.** Options are ordered by their label (or the declared order) and then the
  value, so paging is stable everywhere, but NULL sorts as the smallest value on SQLite and
  MySQL and as the largest on PostgreSQL (first or last ascending, reversed descending). Not
  normalized: a `CASE` in `ORDER BY` would stop index use.
- **Text order.** Labels sort by the database collation (`C.UTF-8` on the CI cluster,
  `utf8mb4_0900_ai_ci` on MySQL); the tests' synthetic labels sort the same on all three.
- **Seeds.** The spec's case seeds are written for SQLite; the demo turns `TEXT PRIMARY KEY` into
  `VARCHAR(191) PRIMARY KEY` for MySQL, which cannot key a `TEXT` column. MySQL also reads `\`
  in a string literal as an escape, so tests bind such values.

## Locally

```sh
scripts/check-all.sh                       # every required check
XK_SKIP_GITLEAKS=1 scripts/check-all.sh    # without gitleaks installed
scripts/test-redis.sh                      # the registry of sign-ins on a scratch Redis
scripts/test-db.sh postgres                # the database tests on PostgreSQL (or mysql)
```

Locally, `gitleaks dir .` also walks the ignored `target/`; run `cargo clean` first if it is
slow there.

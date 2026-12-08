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
| test (PostgreSQL 17) | `scripts/test-db.sh postgres` | yes |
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

## Runner image

The job user has no `sudo`, so the image carries every tool; a job that misses one fails with
"tool X missing on runner" instead of installing it.

- `rustup` 1.28 or later with 1.99 and `stable` (profile minimal, `rustfmt`, `clippy`), with
  `~/.cargo/bin` on the PATH of the runner service;
- `cargo-deny` (`cargo install --locked cargo-deny`);
- `ripgrep`, `perl` (check-agents), `jq` (canary), `git`, `curl`, `bash`, a C toolchain (`cc`, `pkg-config`) for
  build scripts;
- PostgreSQL 17 server binaries (`initdb`, `pg_ctl`) and MySQL 8.4 (`mysqld`, `mysql`,
  `mysqladmin`) on the PATH: the database jobs start a throwaway server as the job user in a
  temporary directory, without Docker or `sudo`;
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

## Database matrix

The adapter tests that touch a database (`ModelOptions` and its search in
`crates/xitekit-laravel-rust/tests/model_options.rs`, the demo's access cases in
`examples/demo/src/tests_access.rs` and its catalog pages) run on three engines. Each test gets
a database of its own (`xitekit_laravel_rust::testing::TestDatabase`):

| Engine | How | Versions |
|---|---|---|
| SQLite | plain `cargo test`: a file per test | bundled with sqlx |
| PostgreSQL | `scripts/test-db.sh postgres` (feature `database-postgres`) | CI 17; checked locally on 16 |
| MySQL | `scripts/test-db.sh mysql` (feature `database-mysql`) | CI 8.4; checked locally on 8.0 |

With `XK_TEST_DATABASE_URL` set (`postgres://user:pass@host:port/postgres` or
`mysql://user:pass@host:port/mysql`, a user that may create databases) the script uses that
server instead of starting one; each test creates an `xk_t_*` database and leaves it behind, so
point it at a throwaway server that meets the collation requirements below. Without it the
script starts its own server, reachable only through a Unix socket in a private temporary
directory (no TCP port), and stops it at the end; CI sets `XK_TEST_DB_VERSION` (`17`, `8.4`)
so a runner image with another major version fails instead of passing under the wrong name.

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
scripts/test-db.sh postgres                # the database tests on PostgreSQL (or mysql)
```

Locally, `gitleaks dir .` also walks the ignored `target/`; run `cargo clean` first if it is
slow there.

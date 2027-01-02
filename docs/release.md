# Release preparation (crates.io)

Nothing here is done without the owner's word for that action: no tag, no GitHub Release, no
`cargo publish`, no reserved crate name. A pushed tag publishes without a further question, so the word for the
tag is the word for the publish. This file lists what is ready and what the owner decides, so a release is a short, checked sequence.

Four crates are published: `xitekit-core`, `xitekit-mcp` (the MCP tool kit, from the release
after 1.5.0; the adapter's `mcp` feature requires it), `xitekit-laravel-rust` and the facade
`xitekit` (from 1.1.0; it re-exports the core and, with the `laravel-rust` feature, the adapter
as `xitekit::laravel_rust`). All four carry the workspace version.

## Ready now

- The four crates carry the metadata crates.io shows: `description`, `license` (MIT),
  `repository`, `readme` (a crate README), `keywords`, `categories`, `rust-version` (1.99)
  and `edition`.
- Each crate holds a copy of `LICENSE`; `scripts/check-license.sh` keeps it identical to the
  root one.
- A package holds sources, `README.md` and `LICENSE` only (`include` in each `Cargo.toml`).
  The tests stay in the repository: they read the vendored spec outside the crate.
- The workspace dependencies `xitekit-core`, `xitekit-mcp` and `xitekit-laravel-rust` name an exact version
  next to their paths, so each published crate depends on the published crates of its own
  version.
- `scripts/check-package.sh` (part of `scripts/check-all.sh`) lists the four packages,
  refuses anything but those files, and builds `xitekit-core` from its package.
  `cargo publish --workspace --dry-run --locked` builds all four from their packages against
  each other.

## At release (owner's word for each step)

1. Done (RS-87): `spec.lock` pins spec `1.0.0` (`996c87f`) and the conformance table (now
   `docs/compatibility.md`) lists the crates against spec 1.0. Every release adds its row there.
2. Done for 1.0.0 (RS-88): the workspace `version` and the exact `xitekit-core` requirement
   are `1.0.0` (independent semver from the spec, owner 2026-12-09; the two start equal).
3. Done (RS-88): `[workspace.package]` has no `publish = false`; the demo sets its own.
4. Done for 1.0.0: tag `v1.0.0` on `d8e5b6c` and a GitHub Release, before anything was
   published.
5. Done (owner, 2026-12-09): 1.0.0 of `xitekit-core` and `xitekit-laravel-rust` on crates.io,
   published by hand from the tag with the owner's own token, because trusted publishing can
   only be set for a crate that exists (`release.yml` does not run for `v1.0.0`, a tag pushed
   before it existed):

   ```sh
   git checkout v1.0.0
   cargo publish -p xitekit-core --locked
   # wait until xitekit-core 1.0.0 is in the index
   cargo publish -p xitekit-laravel-rust --locked
   ```

6. Done (2026-12-09, tag `v1.1.0` on `e7c2f97`): 1.1.0 is the first automated release (laravel-rust 0.3, the facade): all three crates,
   the facade `xitekit` for the first time as a real version (its name exists on crates.io
   with the placeholder `0.0.0`, so its trusted publisher can be set before the tag). A minor,
   not a patch, since the adapter moves to laravel-rust 0.3 (owner: at most 1.1.0, not 2.0.0).
7. Every version from 1.1.0 on:
   1. Raise `[workspace.package] version` **and** both exact requirements
      `xitekit-core = { path = ..., version = "=X" }`,
   `xitekit-mcp = { path = ..., version = "=X" }` and
      `xitekit-laravel-rust = { path = ..., version = "=X" }` in the root `Cargo.toml`
      (`cargo update -w` for `Cargo.lock`); date the `CHANGELOG.md` heading
      `## [X] - YYYY-MM-DD` with the tag's day.
   2. `scripts/check-all.sh` and `bash scripts/check-release.sh vX` green; start `CI` on the
      commit and check every required job.
   3. Tag `vX` on that commit (the owner's word) and push the tag. The tagged commit must not say
      `[skip ci]`: GitHub then skips the tag's workflow too.
   4. Before pushing the tag, confirm its name and that it points at the commit on `main` that
      the checks were green on. The push is the last step a person takes: `publish` starts when
      `check` passes, because the `crates-io` environment has no required reviewer (2027-01-02),
      and a published version cannot be replaced, only yanked. Push one release tag at a time.
   5. A GitHub Release with the `CHANGELOG.md` section, by hand (the workflow does not make one).

## Automated publishing (trusted publishing)

`.github/workflows/release.yml` runs when a `v[0-9]*` tag is pushed (`docs/ci.md`, "Release
workflow"):

- **check** (no OIDC token): the tagged commit is on `main`; `scripts/check-release.sh` (the
  four crates carry the tag's version and require each other's exact version, a dated
  `CHANGELOG.md` heading), `scripts/check-package.sh`, then
  `cargo publish --workspace --dry-run --locked`, which packs the four crates and builds each
  against the packed crates of the same version.
- **publish** (environment `crates-io`, starts by itself when `check` passes): checks the same commit
  again, asks crates.io read-only whether each version exists (`200` skip, `404` publish, any
  other answer stops the job), takes a crates.io token through
  `rust-lang/crates-io-auth-action`, then publishes `xitekit-core`, `xitekit-mcp`,
  `xitekit-laravel-rust` and `xitekit`, always in that order, waiting up to 5 minutes before each for the crates it
  requires to be in the index (`scripts/wait-for-index.sh`). A re-run after a partial publish
  publishes only what is missing; with every version already out the job ends green without a
  token. A skipped version is not compared with the tag.
- `cargo publish` packs from the checked-out tree, so the publish job checks out the tag again
  and publishes with `--no-verify`: the build from the package already ran in `check` on the
  same commit, so no dependency code (build scripts, proc macros) runs in the job that can
  obtain a crates.io token. That job runs only rustup (which installs the
  `rust-toolchain.toml` channel from `static.rust-lang.org`), cargo, the sha256-pinned `jq` and
  this repository's scripts.
- `check` refuses a tag whose commit is not on `main`. It is an accident guard only: a tag
  pointing elsewhere could carry a changed `release.yml`, so the check before the push
  (step 7.4) and the settings below are what hold.
- The first version of every **new** crate name is published by hand (a trusted publisher
  needs an existing crate), then its trusted publisher is added like the others.
- `xitekit-mcp` is such a new name: before the first tag that carries it, the owner publishes
  a placeholder `0.0.0` by hand (as for the facade, step 6) and adds its trusted publisher
  (step 3 below). Until then a tag fails at `Publish xitekit-mcp` and publishes nothing after
  the core; a re-run after the setup finishes the rest.

### Owner setup (once, before the next release tag)

Create the environment before pushing a tag: a tag that runs the workflow first makes GitHub
create `crates-io` without any protection.

1. Done: 1.0.0 published by hand (step 5 above).
2. GitHub environment `crates-io` (Settings → Environments): deployment branches
   and tags: selected, tag pattern `v*`. Recommended, not set on 2027-01-02: a required reviewer
   (the owner, "Prevent self-review" off). With one, `publish` waits for an approval, and the
   approver confirms the run's commit first.
3. crates.io → each crate (`xitekit-core`, `xitekit-mcp`, `xitekit-laravel-rust`, `xitekit`) → Settings →
   Trusted Publishing → Add → GitHub: owner `xitedev`, repository `xitekit-rs`, workflow `release.yml`,
   environment `crates-io`.
4. If Actions allow only listed actions, add `rust-lang/crates-io-auth-action` (`docs/ci.md`).
5. Recommended: a tag ruleset on `v*` so only owners create tags and none is moved or deleted.
6. After the first trusted publish of the crates, if crates.io offers a setting that allows
   only trusted publishing for a crate, turn it on, so a leaked personal token cannot publish.

## Owner decisions

- Crate names: `xitekit-core` and `xitekit-laravel-rust` were free on crates.io on
  2026-12-08 (read-only check, nothing reserved).
- Package numbering: independent semver with a compatibility table (chosen 2026-12-09 when
  the owner released 1.0).
- Who publishes, and from where: a crates.io token belongs to the owner and never to this
  repository or its CI. No lasting token is stored anywhere in CI: `release.yml` gets a
  crates.io token through OIDC (trusted publishing) that lives 30 minutes, only for the
  `publish` job of a pushed tag, and is revoked when the job ends. The owner's own token is used
  only for the first version of a new crate name.
- The placeholder crate `xitekit` `0.0.0` becomes the facade (owner 2026-12-09): from 1.1.0 it
  re-exports `xitekit-core` and, with the feature `laravel-rust`, the adapter as
  `xitekit::laravel_rust` (a module of its own, since both crates have modules of the same
  names), and `release.yml` publishes it after the other two.

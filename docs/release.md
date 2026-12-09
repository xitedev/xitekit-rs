# Release preparation (crates.io)

Nothing here is done without the owner's word for that action: no tag, no GitHub Release, no
`cargo publish`, no reserved crate name, no approval of a `release.yml` run. This file lists what is ready and what the owner
decides, so the 1.0 release is a short, checked sequence.

## Ready now

- Both library crates carry the metadata crates.io shows: `description`, `license` (MIT),
  `repository`, `readme` (a crate README), `keywords`, `categories`, `rust-version` (1.99)
  and `edition`.
- Each crate holds a copy of `LICENSE`; `scripts/check-license.sh` keeps it identical to the
  root one.
- A package holds sources, `README.md` and `LICENSE` only (`include` in each `Cargo.toml`).
  The tests stay in the repository: they read the vendored spec outside the crate.
- The `xitekit-core` dependency of `xitekit-laravel-rust` names an exact version next to its
  path, so the published crate depends on the published core.
- `scripts/check-package.sh` (part of `scripts/check-all.sh`) lists both packages, refuses
  anything but those files, and builds `xitekit-core` from its package. `xitekit-laravel-rust`
  can only be built from its package once `xitekit-core` of the same version is on
  crates.io.

## At release (owner's word for each step)

1. Done (RS-87): `spec.lock` pins spec `1.0.0` (`996c87f`) and the README conformance table
   lists the crates against spec 1.0.
2. Done for 1.0.0 (RS-88): the workspace `version` and the exact `xitekit-core` requirement
   are `1.0.0` (independent semver from the spec, owner 2026-12-09; the two start equal).
3. Done (RS-88): `[workspace.package]` has no `publish = false`; the demo sets its own.
4. Done for 1.0.0: tag `v1.0.0` on `d8e5b6c` and a GitHub Release, before anything was
   published.
5. 1.0.0 on crates.io: the owner publishes it by hand from the tag, with their own token,
   because trusted publishing can only be set for a crate that exists (`release.yml` does not
   run for `v1.0.0`, a tag pushed before it existed):

   ```sh
   git checkout v1.0.0
   cargo publish -p xitekit-core --locked
   # wait until xitekit-core 1.0.0 is in the index
   cargo publish -p xitekit-laravel-rust --locked
   ```

6. Every later version (the first automated one is the next tag on a commit that has
   `release.yml`):
   1. Raise `[workspace.package] version` **and** the exact requirement
      `xitekit-core = { path = ..., version = "=X" }` in the root `Cargo.toml`; date the
      `CHANGELOG.md` heading `## [X] - YYYY-MM-DD`.
   2. `scripts/check-all.sh` and `bash scripts/check-release.sh vX` green; start `CI` on the
      commit and check every required job.
   3. Tag `vX` on that commit (the owner's word) and push the tag.
   4. Before approving the `publish` job of `release` in the `crates-io` environment, confirm
      the run's commit is the commit on `main` that CI was green on: crates.io checks the
      repository, workflow and environment, not the tag or branch, so the approval decides
      which commit is published. Push one release tag at a time.
   5. A GitHub Release with the `CHANGELOG.md` section, by hand (the workflow does not make one).

## Automated publishing (trusted publishing)

`.github/workflows/release.yml` runs when a `v[0-9]*` tag is pushed (`docs/ci.md`, "Release
workflow"):

- **check** (no OIDC token): `scripts/check-release.sh` (both crates carry the tag's version,
  `xitekit-laravel-rust` requires exactly that `xitekit-core`, a dated `CHANGELOG.md` heading),
  `scripts/check-package.sh`, then `cargo publish --workspace --dry-run --locked`, which packs
  both crates and builds `xitekit-laravel-rust` against the packed core of the same version.
- **publish** (environment `crates-io`, waits for the owner's approval): checks the same commit
  again, asks crates.io read-only whether each version exists (`200` skip, `404` publish, any
  other answer stops the job), takes a crates.io token through
  `rust-lang/crates-io-auth-action`, publishes `xitekit-core`, waits up to 5 minutes for it in
  the index and publishes `xitekit-laravel-rust`. Always in that order. A re-run after a
  partial publish publishes only what is missing; with both versions already out the job ends
  green without a token. A skipped version is not compared with the tag.
- `cargo publish` packs from the checked-out tree, so the publish job checks out the tag again
  and publishes with `--no-verify`: the build from the package already ran in `check` on the
  same commit, so no dependency code (build scripts, proc macros) runs in the job that can
  obtain a crates.io token. That job runs only rustup (which installs the
  `rust-toolchain.toml` channel from `static.rust-lang.org`), cargo, the sha256-pinned `jq` and
  this repository's scripts.
- `check` refuses a tag whose commit is not on `main`. It is an accident guard only: a tag
  pointing elsewhere could carry a changed `release.yml`, so the approver's check (step 6.4)
  and the tag ruleset below are what hold.
- The first version of every **new** crate name is published by hand (a trusted publisher
  needs an existing crate), then its trusted publisher is added like the others.

### Owner setup (once, before the next release tag)

Create the environment before pushing a tag: a tag that runs the workflow first makes GitHub
create `crates-io` without a reviewer.

1. Publish 1.0.0 by hand (step 5 above).
2. GitHub environment `crates-io` (Settings → Environments): required reviewer the owner,
   "Prevent self-review" off (the owner approves their own tag); deployment branches and tags:
   selected, tag pattern `v*`.
3. crates.io → each crate (`xitekit-core`, `xitekit-laravel-rust`) → Settings → Trusted
   Publishing → Add → GitHub: owner `xitedev`, repository `xitekit-rs`, workflow `release.yml`,
   environment `crates-io`.
4. If Actions allow only listed actions, add `rust-lang/crates-io-auth-action` (`docs/ci.md`).
5. Recommended: a tag ruleset on `v*` so only owners create tags and none is moved or deleted.
6. After the first trusted publish of both crates, if crates.io offers a setting that allows
   only trusted publishing for a crate, turn it on, so a leaked personal token cannot publish.

## Owner decisions

- Crate names: `xitekit-core` and `xitekit-laravel-rust` were free on crates.io on
  2026-12-08 (read-only check, nothing reserved).
- Package numbering: independent semver with a compatibility table (chosen 2026-12-09 when
  the owner released 1.0).
- Who publishes, and from where: a crates.io token belongs to the owner and never to this
  repository or its CI. No lasting token is stored anywhere in CI: `release.yml` gets a
  crates.io token through OIDC (trusted publishing) that lives 30 minutes, only after the owner
  approves the `publish` job, and is revoked when the job ends. The owner's own token is used
  only for the first version of a new crate name.
- Open: the placeholder crate `xitekit` `0.0.0` ("Reserved name") on crates.io. A facade that
  re-exports the crates (then `release.yml` would publish it too), leave it as it is, or yank
  `0.0.0`. `release.yml` publishes only `xitekit-core` and `xitekit-laravel-rust`.

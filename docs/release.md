# Release preparation (crates.io)

Nothing here is done without the owner's word for that action: no tag, no GitHub Release, no
`cargo publish`, no reserved crate name. This file lists what is ready and what the owner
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
   lists `main` against spec 1.0. The workspace version and `publish = false` stay as they
   are until the owner decides steps 2 and 3.
2. Set the workspace `version` and the exact `xitekit-core` requirement in `Cargo.toml` to the
   release version (independent semver from the spec, unless the owner chooses lock-step).
3. Remove `publish = false` from `[workspace.package]` (the demo keeps its own
   `publish = false`).
4. `scripts/check-all.sh`, then `cargo publish -p xitekit-core --dry-run` and, once the core is
   published, `cargo publish -p xitekit-laravel-rust --dry-run`.
5. Publish `xitekit-core`, then `xitekit-laravel-rust`; tag `v<version>`; GitHub Release with
   the `CHANGELOG.md` section.

## Owner decisions

- Crate names: `xitekit-core` and `xitekit-laravel-rust` were free on crates.io on
  2026-12-08 (read-only check, nothing reserved).
- Package numbering: independent semver with a compatibility table (recommended) or
  lock-step with the spec.
- Who publishes, and from where: a crates.io token belongs to the owner and never to this
  repository or its CI.

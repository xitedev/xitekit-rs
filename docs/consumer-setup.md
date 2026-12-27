# Consumer setup

What an application needs around the crates: adding them from crates.io (or git), the
renderer's npm package, icons, and laravel-rust from git. Checked on 2026-12-04 with cargo 1.100, npm 11.21
and `@nuxt/ui` 4.13.1 (the renderer's pinned peer); the laravel-rust section again on
2026-12-05 against the `0.x` branch at `e46420b`.

## Cargo: crates.io

The facade `xitekit` (from 1.1.0) is the shortest way: `xitekit::X` is `xitekit_core::X`, and
the `laravel-rust` feature adds the adapter as `xitekit::laravel_rust`.

```sh
cargo add xitekit --features laravel-rust
```

Adapter features (`testing`, `model-options`, the database drivers, the spatie bridges) belong
to `xitekit-laravel-rust`: add it next to the facade with the same version and the feature,
such as `cargo add --dev xitekit-laravel-rust --features testing`.

The crates on their own (from 1.0.0) work the same way:

```sh
cargo add xitekit-core xitekit-laravel-rust
```

## Cargo: git dependencies

Pin the crates to a commit, over `https`, when you need a commit that is not released:

```toml
[dependencies]
xitekit-core = { git = "https://github.com/xitedev/xitekit-rs", rev = "<commit>" }
xitekit-laravel-rust = { git = "https://github.com/xitedev/xitekit-rs", rev = "<commit>" }
```

If cargo fails to fetch them (a proxy, credentials for a private fork, an SSH-only setup, or a
`url.<base>.insteadOf` rule in your git config), let cargo run the `git` program instead of its
built-in client, so your git configuration, credential helpers and SSH agent apply:

```sh
export CARGO_NET_GIT_FETCH_WITH_CLI=true
```

or, per project, in `.cargo/config.toml`:

```toml
[net]
git-fetch-with-cli = true
```

## npm: the renderer

`@xitedev/xitekit` (`xitedev/xitekit-vue`) is on npm (1.0.0 and 1.0.1, speaking spec 1.0.0):
`npm install @xitedev/xitekit` plus its peers. The peers, the Vite plugins and the CSS `@source`
line are described in the renderer's README, sections "Install", "Peers" and "Setup"; a git
install of unreleased renderer work is its section "Unreleased builds from git". Follow that,
this document does not repeat it.

## Icons

Icons are Iconify names: the renderer (Nuxt UI) uses `i-lucide-*`, and the server sends the
names the application picks, such as the demo's `i-heroicons-home` (menu items, widgets,
commands). Nuxt UI's `Icon` renders them with `@iconify/vue`, which fetches an icon from the
Iconify API at runtime unless it was bundled at build time. To bundle them (no runtime fetch,
nothing to allow in the CSP):

1. Install the collections:

   ```sh
   npm install -D @iconify-json/heroicons @iconify-json/lucide
   ```

2. List the icons the server sends in the Nuxt UI Vite plugin. Its scan sees only the frontend
   sources, so names that only travel in the JSON must be listed (Nuxt UI's own icons are
   bundled by default once their collection is installed):

   ```ts
   ui({
     router: 'inertia',
     icon: {
       clientBundle: {
         icons: ['i-heroicons-home', 'i-heroicons-cube', 'i-heroicons-cog-6-tooth'],
       },
     },
   })
   ```

   A listed icon whose collection is not installed fails `vite build` ("Could not resolve the
   icons requested in `icon.clientBundle.icons`").

Without this, icons still show if the browser can reach `api.iconify.design` (allow it in
`connect-src` when the app sends a CSP).

## laravel-rust from git

The crates depend on laravel-rust `0.7` from crates.io (`0.5` from 1.8.0 to 1.8.3, `0.4` from 1.7.0 to 1.7.3, `0.3` from 1.1.0 to 1.6.3, `0.2` up to
1.0.0). An application that takes laravel-rust
from its git repository instead (such as the `0.x` branch) gets two copies of `laravel` in its
build, and every type that crosses between them fails with `E0308 mismatched types` (`expected
laravel::inertia::Page, found a different laravel::inertia::Page`). Replace the crates.io
package with the git one for the whole build:

```toml
[dependencies]
laravel-rust = { git = "https://github.com/laravel/rust-framework", branch = "0.x" }

[patch.crates-io]
laravel-rust = { git = "https://github.com/laravel/rust-framework", branch = "0.x" }
```

`cargo tree -i laravel-rust` should then show a single `laravel-rust`, and
`cargo tree -i inertia-laravel-rust` a single `inertia-laravel-rust`.

### Order of steps: the patch before `cargo add`

Add the `[patch.crates-io]` section **before** adding these crates (`cargo add --git ..`), or
before updating them, in an application that takes laravel-rust from git. Without it the build
mixes two laravel-rust packages, and their requirements on `inertia-laravel-rust` differ:
for example laravel-rust 0.2.0 on crates.io asked for `^0.1.1`, the `0.x` branch of that time
(since `e46420b`, "Support Inertia DevTools") for `^0.1.2`. Two things can go wrong (the
transcript below is from that time):

- with a `Cargo.lock` that already locks `inertia-laravel-rust` 0.1.1, cargo stops before
  compiling:

  ```text
  error: failed to select a version for `inertia-laravel-rust`.
      ... required by package `laravel-rust v0.2.0`
      ... which satisfies dependency `laravel-rust = "^0.2"` (locked to 0.2.0) of package `xitekit-laravel-rust v0.0.0 (..)`
  versions that meet the requirements `^0.1.1` (locked to 0.1.1) are: 0.1.1
  ...
    previously selected package `inertia-laravel-rust v0.1.2`
      ... which satisfies dependency `inertia-laravel-rust = "^0.1.2"` of package `laravel-rust v0.2.0 (https://github.com/laravel/rust-framework?branch=0.x#..)`
  ```

- without such a lock, it resolves and then fails to compile with `E0308` (two `laravel`
  crates, above).

The crates themselves pin nothing here: they ask for `laravel-rust = "0.7"` (caret) and have no
direct `inertia-laravel-rust` dependency, so there is nothing to loosen on this side. Adding the
patch fixes both cases, with or without an old lock: cargo updates `inertia-laravel-rust` to
0.1.2 (`Updating inertia-laravel-rust v0.1.1 -> v0.1.2`) and builds one laravel-rust. An
application on laravel-rust 0.7 from crates.io needs no patch at all. The patch only applies
while the branch's version still matches `0.7` (cargo warns "patch ... was not used"
otherwise). This repository's `canary (laravel-rust 0.x)` CI job checks the crates against that
branch (`scripts/canary.sh`).

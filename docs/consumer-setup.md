# Consumer setup

What an application needs around the crates: fetching them from git, the renderer's npm
package, icons, and laravel-rust from git. Checked on 2026-12-04 with cargo 1.100, npm 11.21
and `@nuxt/ui` 4.13.1 (the renderer's pinned peer).

## Cargo: git dependencies

Pin the crates to a commit, over `https`:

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

## npm: the renderer from git

`@xitedev/xitekit` (`xitedev/xitekit-vue`) is not on npm. Use a `git+https` URL pinned to a
commit, not `git+ssh://git@github.com/..` or `git@github.com:..`:

```json
{
  "dependencies": {
    "@xitedev/xitekit": "git+https://github.com/xitedev/xitekit-vue.git#<commit-sha>"
  }
}
```

The peers (`vue`, `@inertiajs/vue3`, `@nuxt/ui`, `tailwindcss`), the Vite plugins, the CSS
`@source` line and the `allowScripts` approval for the package's `prepare` build are listed in
the renderer's README (Install from git), which spells the dependency `github:xitedev/xitekit-vue#..`;
both name the same repository, and an `allowScripts` key in either spelling (such as
`"github:xitedev/xitekit-vue": true`) covers a `git+https` dependency, since npm compares
GitHub repositories by their canonical URL.

npm 11 records a GitHub dependency as `resolved: "git+ssh://git@github.com/..."` in
`package-lock.json` whatever spelling `package.json` uses, and falls back to HTTPS for a public
repository: `npm ci` from such a lockfile worked on a machine without SSH keys. If a CI runner
still insists on SSH, rewrite the URL for git:

```sh
git config --global url."https://github.com/".insteadOf "ssh://git@github.com/"
```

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

The crates depend on laravel-rust `0.2` from crates.io. An application that takes laravel-rust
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

`cargo tree -i laravel-rust` should then show a single `laravel-rust`. The patch only applies
while the branch's version still matches `0.2` (cargo warns "patch ... was not used"
otherwise). This repository's `canary (laravel-rust 0.x)` CI job checks the crates against that
branch (`scripts/canary.sh`).

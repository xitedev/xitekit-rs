# Spatie packages for Rust: adopt, then bridge to xitekit

Applications moving from PHP Laravel use spatie's packages for roles (laravel-permission, with
teams as tenants), files (laravel-medialibrary), translations, tags and slugs. They want the same
tables and behaviour in Rust, as pluggable packages that other projects can use too.

Spatie has published official Rust ports of these packages for laravel-rust. This document
evaluates them (as of 2026-12-05) and decides what xitekit builds: **we adopt the spatie crates
and do not write our own**. xitekit only adds thin bridges so xitekit pages use them.

Tasks: XIT-130 (permission bridge), XIT-131 (media bridge). Translatable, tags and sluggable get
numbers when their bridge work starts.

## Evaluation

| Crate (crates.io) | Version, first release | License | laravel-rust | PHP compatibility |
| --- | --- | --- | --- | --- |
| `spatie-laravel-permission` ([repo](https://github.com/spatie/laravel-permission-rust)) | 0.1.3, 2026-12-01 | MIT | `>=0.1, <1.0`, lockfile 0.2.0 | Same tables and keys, teams, PHP cache format (`PhpPermissionCache`), PHP interop and PHP schema tests |
| `spatie-laravel-medialibrary` ([repo](https://github.com/spatie/laravel-medialibrary-rust)) | 0.1.6, 2026-12-01 | MIT | same | `use_php_media_model::<PhpMediaRecord>()` shares a PHP v11 `media` table and its files (ID paths, conversion flags, responsive images, custom properties); PHP tests |
| `spatie-laravel-translatable` ([repo](https://github.com/spatie/laravel-translatable-rust)) | 0.1.4, 2026-12-01 | MIT | same | JSON column per attribute, as in PHP |
| `spatie-laravel-tags` ([repo](https://github.com/spatie/laravel-tags-rust)) | 0.1.2, 2026-12-01 | MIT | same | Same `tags` / `taggables` tables; translatable names through the crate above |
| `spatie-laravel-sluggable` ([repo](https://github.com/spatie/laravel-sluggable-rust)) | 0.1.1, 2026-12-01 | MIT | same | Model hooks, per-locale slugs, self-healing route keys |

All five depend on `laravel-rust` with the `database` feature and on
`spatie-laravel-package-tools`, register through a service provider, ship migrations, and
require Rust 1.99, the same as this workspace.

What they cover, against what we planned to write ourselves:

- **Permission.** Roles, permissions, guards, direct and role permissions, `has_role`,
  `has_any_role`, `has_all_roles`, `has_exact_roles`, `has_permission_to`,
  `check_permission_to`, `sync_*`, wildcard permissions (`WildcardPermission`), the registrar
  cache, events, middleware (`PermissionMiddleware`, role / permission / role-or-permission),
  policies (`permission_to`), query scopes (users with a role), commands, custom models.
  **Teams:** `PermissionConfig { teams: true }`, `Registrar<TeamRole>`,
  `Subject::new(morph, id, guard).for_team(17)`, global roles with `team_id` NULL, team-specific
  roles preferred over global ones of the same name, assignments scoped to the current team.
  This is exactly how the PHP tenants worked. The application must check team membership
  before it builds the team context (spatie says so too).
- **Media.** Collections (single file, mime rules), named disks on laravel-rust storage (local,
  S3), image conversions in jobs (`spatie-image`, the `image` crate), optimizers, responsive
  images, temporary URLs, ordering, custom properties, downloads and zip archives, events,
  maintenance commands, temporary uploads with its own form components.
- **Translatable**, **tags**, **sluggable**: the PHP features, see each repository's docs.

Maturity: the crates are a few days old (0.1.x), with few downloads, but they come from the PHP
packages' authors, carry their test suites, and test against PHP. Their risk is lower than a new
crate of ours, and they follow laravel-rust upgrades. We pin minor versions and read each
changelog before bumping.

The earlier plan (our own `xitekit-permission` and `xitekit-media` crates) is dropped: it would
duplicate these crates feature for feature.

## What xitekit builds

One new crate, `crates/xitekit-spatie`, depending on `xitekit-core` and, behind one Cargo
feature each, on the spatie crate it bridges. An application enables only what it uses. The
adapter (`xitekit-laravel-rust`) does not depend on any spatie crate.

### XIT-130: `permission` feature

- `PermissionSet`: every permission name a subject holds in its current guard and team (direct
  and through roles), loaded once per request with `get_permission_names`, with wildcard
  matching when the registrar has wildcards on. It implements `xitekit_core::Permissions`, so
  `.can("admin.items.manage")` on menus, columns, commands and fields works with
  `authorize(&set)`.
- Role names for the shared page props, if a page needs them.
- Docs: install the spatie provider with teams, build the subject from the signed-in user and the
  current tenant after the membership check, then build the set.
- Tests with SQLite: direct, via role, wildcard, team isolation (a role in team A does not show
  in team B), global role.

### XIT-131: `media` feature

- Field values: map a model's collection to the value of a `file` field (one item) or a
  `media_gallery` field (ordered list): id, name, mime type, size, URL (temporary URL for a
  private disk), and a thumbnail conversion URL when one is named.
- Save: after D69 `Uploads::consume`, attach each consumed upload to the collection
  (`add_media` from the upload's disk and path, collection rules apply), keep the ids the form
  kept, delete the ones it removed, and apply the order of a gallery. This uses xitekit's
  uploads (bound to the form and field), not spatie's `temporary_uploads` table and components.
- Tests with SQLite and a fake disk.

### Later, numbers from the coordinator

- `translatable`: map spatie translations to xitekit's translatable fields (values per locale)
  and back.
- `tags`: map spatie tags to the `tags` field (D60 cleaning, suggestions from existing tags).
- Sluggable needs no bridge.

## Moving a downstream app

A downstream app moving from PHP keeps its database: permission with `teams: true` and the PHP
table names, media with `use_php_media_model`. Moving such an app onto these crates is a
separate task in that app, after the bridges land.

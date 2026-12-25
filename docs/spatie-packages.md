# Spatie packages for Rust: adopt, then bridge to xitekit

Applications that move from PHP Laravel use spatie's packages for roles (laravel-permission, with
teams as tenants), files (laravel-medialibrary), translations, tags and slugs. They want the same
tables and behaviour in Rust, as pluggable packages that other projects can use too.

Spatie has published official Rust ports of these packages for laravel-rust. This document
evaluates them (as of 2026-12-05) and decides what xitekit builds. **Decision: we adopt the
spatie crates and do not write our own.** They exist in PHP and in Rust with the same structure,
as xitekit does, so an application can move between the two stacks. xitekit adds only thin
bridges so that xitekit pages use them.

Tasks: XIT-130 covers this document and the permission bridge; XIT-131 covers the media bridge;
XIT-133 the translatable bridge; XIT-134 the tags bridge.

## Evaluation

| Crate (crates.io) | Version checked | License | PHP compatibility |
| --- | --- | --- | --- |
| `spatie-laravel-permission` ([repo](https://github.com/spatie/laravel-permission-rust)) | 0.1.8 | MIT | Same tables and keys, teams included; PHP interop and PHP schema tests; can invalidate PHP's permission cache after changes (`PhpPermissionCache`) |
| `spatie-laravel-medialibrary` ([repo](https://github.com/spatie/laravel-medialibrary-rust)) | 0.1.14 | MIT | `use_php_media_model::<PhpMediaRecord>()` shares a PHP v11 `media` table and its files: ID paths, conversion flags, responsive images, custom properties; PHP tests |
| `spatie-laravel-translatable` ([repo](https://github.com/spatie/laravel-translatable-rust)) | 0.1.6 | MIT | A JSON column per attribute, as in PHP |
| `spatie-laravel-tags` ([repo](https://github.com/spatie/laravel-tags-rust)) | 0.1.6 | MIT | Same `tags` / `taggables` tables; translatable names through the crate above |
| `spatie-laravel-activitylog` ([repo](https://github.com/spatie/laravel-activitylog-rust)) | 0.2.6 | MIT | The PHP package's v5 `activity_log` table; the change log ([`guide/change-log.md`](guide/change-log.md)) writes through it |
| `spatie-laravel-sluggable` ([repo](https://github.com/spatie/laravel-sluggable-rust)) | 0.1.2 | MIT | Model hooks, per-locale slugs, self-healing route keys |

These crates have in common:

- They depend on `laravel-rust` `<1.0` with the `database` feature; the versions above (the
  bridges' minimums) require `>=0.3.0`, and this workspace locks 0.5.0.
- They depend on `spatie-laravel-package-tools`; the bridged ones require 0.1.10, so they
  move together: a lower release of one does not build beside the others.
- They register through a service provider.
- They require Rust 1.99, the same as this workspace.

Permission, medialibrary and tags ship migrations. Translatable and sluggable work on the
application's own columns. The permission test suite passes locally on SQLite with Rust 1.100.

### What they cover

The crates cover everything we had planned to write ourselves.

**Permission** covers:

- roles, permissions and guards, with direct and role permissions;
- `has_role`, `has_any_role`, `has_all_roles`, `has_exact_roles`, `has_permission_to`,
  `check_permission_to`, `get_all_permissions` and the `sync_*` methods;
- wildcard permissions (`WildcardPermission`);
- a `before` callback (super admin, like `Gate::before`), events and middleware
  (`PermissionMiddleware`: role, permission, role-or-permission);
- policies (`permission_to`), query scopes, commands and custom models.

**Teams in permission** use the same data model and lookup rules as the PHP tenants:

- Turn teams on with `PermissionConfig { teams: true }`, then use `Registrar<TeamRole>` and
  `Subject::new(morph, id, guard).for_team(17)`.
- Global roles have a NULL `team_id`. A team role wins over a global role of the same name.
- Role assignments and direct permissions are scoped to the current team. Assigning anything
  needs a non-empty team, even for a global role.
- With teams on and no team selected, only assignments with a NULL team match.
- PHP keeps the team in global state (`setPermissionsTeamId`); Rust passes it explicitly on each
  subject.
- `Subject::for_team` is trusted: the application must check team membership before it builds
  the subject. Spatie's docs say so as well.

**Media** covers:

- collections (single file, mime rules);
- named disks on laravel-rust storage (local, S3);
- image conversions in jobs (`spatie-image`, on the `image` crate), optimizers and responsive
  images;
- URLs and temporary URLs, ordering and custom properties;
- downloads and zip archives, events and maintenance commands;
- session-bound temporary uploads, with their own `temporary_uploads` table and browser
  components. A PHP media table does not have that table. The bridge uses xitekit's D69 uploads
  instead.

**Translatable**, **tags** and **sluggable** port the PHP features; see each repository's docs.

### Maturity

The crates are young: version 0.1.x, released in the first days of December 2026, with few
downloads. Two things make them a lower risk than a new crate of ours:

- They come from the authors of the PHP packages, carry their test suites, and test against PHP.
- They follow laravel-rust upgrades.

We pin minor versions and read each changelog before a bump. The earlier plan, our own
`xitekit-permission` and `xitekit-media` crates, is dropped because it would duplicate these
crates feature for feature.

## What xitekit builds

The bridges live in the adapter, `xitekit-laravel-rust`, as optional Cargo features:

- `spatie-permission` adds module `spatie::permission`;
- `spatie-media` adds module `spatie::media`;
- `spatie-translatable` adds module `spatie::translatable`;
- `spatie-tags` adds module `spatie::tags`.

An application enables only what it uses. Without these features the adapter does not depend on
any spatie crate.

### XIT-130: permission bridge

`PermissionSet` holds the permission names a subject holds in its guard and team, direct and
through roles. It implements `xitekit_core::Permissions`, so `.can("admin.items.manage")` on
menus, columns, commands and fields works with `authorize(&set)`. How it works:

- **Loading.** `PermissionSet::load(&user)` takes a spatie `User` that the application has
  already built. The application builds the subject from the signed-in model and the tenant,
  after its membership check; the bridge never reads a team id from the request. Loading runs
  `get_all_permissions` once (two queries) and keeps each `grant_name()`.
- **Wildcards.** When the registrar has `enable_wildcard_permission` on, the set also keeps the
  registrar's wildcard matcher. `allows` asks `implies(held, requested)` for each held name. A
  malformed name is an error in spatie; here it denies, because `allows` returns a `bool`.
- **Without wildcards.** `allows` is an exact name match. An unknown name denies, as
  `check_permission_to` does.
- **`before`.** The registrar's `before` callback runs only inside `User::can`, the middleware
  and `permission_to`; the crate does not expose it on its own. So `load` does not apply it. An
  application with a super-admin rule uses `PermissionSet::allow_all()` when its own check
  passes, or `PermissionSet::load_checked(&user, codes)`. That variant asks `User::can` for each
  listed code, which applies `before`, at two queries per code.
- **Tests on SQLite:**
  - a direct permission, and one through a role;
  - a wildcard;
  - team isolation: a role in team A does not show in team B;
  - a global role;
  - no team selected while teams are on;
  - `allow_all` and `load_checked` with `before`.

### XIT-131: media bridge

`spatie::media::MediaField` (feature `spatie-media`) binds one owner's collection to a `file` or
`media_gallery` field.

**Field values** (`existing`):

- A `file` field gets one item and a `media_gallery` field gets an ordered list.
- Each item has the id, file name, mime type, size and URL.
- The thumbnail is the named conversion once it is generated, because conversions run in jobs.
  Until then an image shows itself and other files show no thumbnail.
- For a private disk the application asks for temporary URLs (`get_temporary_url`). They have a
  short lifetime, 5 minutes by default, because the URL lands in page props and browser
  history.
- The bridge builds URLs only for the owner and collection the application passes, after its own
  view check.
- Each URL must pass the spec's `href` check: at most 2048 characters and a safe scheme. An item
  whose URL does not pass is an error, not a broken link. A presigned S3 URL with a session
  token can be that long.

**Check** (before D69 `Uploads::consume`). Each new upload is checked as the library will check
it:

- the type is detected from the bytes with the library's own detector (`file-format`);
- `accepts_file`, the size limit, and disallowed and allowed extensions;
- the number of files an `only_keep_latest` / `single_file` collection keeps.

A refused file is a `422` under its item and loses no upload. The field's `accept` and
`maxSize` should mirror the collection's rules.

**Save** (in the owner's write transaction): `save` opens its own transaction, a savepoint inside the owner's, so a failed save changes nothing even when called bare (XIT-547). Detached media lose their files only after the outermost commit: the library's cleanup job goes through laravel's queue, which pushes it after the commit and drops it on rollback.

1. **Remove.** Unlisted media go through `clear_media_collection_except(owner, collection,
   kept)`, which is owner-checked, never a bare `delete_media(id)`. This comes first, because a
   collection with `only_keep_latest` trims its oldest media when one is attached, and those must
   be the ones the user dropped. Kept ids are integers (digit strings are accepted). The field's
   `existing` list must come from the same owner and collection, because `sent_files` checks
   kept ids only against it.
2. **Attach.** Each consumed upload is added with `add_media_from_disk(owner, disk, path)`:
   - the adapter's default disk resolves to its name;
   - `using_file_name` takes the upload's cleaned client name, and the media name follows from
     it;
   - the temporary file is deleted after commit.
   
   If the library still refuses a file at this point, the save is a `422` under that item and
   rolls back. Its tokens are spent, and originals already written for earlier items of the
   save stay until `media-library:clean`.
3. **Order.** When the stored order differs from the user's, `set_new_order(owner, ids, 1)`.

**Tests** run on SQLite with fake disks. They cover:

- order, kept and removed items;
- a single-file swap;
- `only_keep_latest` never dropping a kept file, and refusing too many;
- isolation from other owners and other collections;
- type, size and extension refusals before consume;
- signed URLs and their expiry;
- thumbnails.

#### Disks resolved at run time

One `media` table can hold files on disks the configuration does not name, such as a disk
each tenant connects. The application implements `spatie_medialibrary::DiskProvider` and gives
it to the library (`library.disk_provider(..)`); `MediaField` saves through it unchanged. What
the provider must keep to:

- **`pin(name)`** returns the name stored on a new row. Here the library's disk (`media`, say)
  becomes the current tenant's own, such as `tenant-7`. Take the tenant from the server's
  context of the request or job, never from a value the client sent.
- **`resolve(name)`** gets a stored name, also in queued jobs where no request exists, and
  must always lead to the same place. A tenant that changes its storage gets a new name; old
  rows keep theirs. Refuse a name it does not know.
- **Pass the configuration's disks through.** The save reads each temporary upload through the
  same provider, by the name of the uploads' disk (`local` by default): `resolve` must answer
  `storage::disk(name)` for it, or every save fails.
- The credentials of a tenant's disk are the application's to keep encrypted, and never belong
  in the row, a log or a payload. An endpoint a tenant types is an address the server will
  call: allow only public hosts over HTTPS.
- URLs: `MediaField::existing` asks the disk for each file's URL and fails when it has none. A
  disk built at run time on a local folder needs a custom `UrlGenerator`, a private one
  `temporary_urls` or its own generator. Private media go out through the application's own route
  ([`guide/files-and-media.md`](guide/files-and-media.md)), with `response_async`.

### XIT-133: translatable bridge

- Feature `spatie-translatable`, module `spatie::translatable`.
- Core reads the saved value (D71, since XIT-141): `sent_translations(&field, &values)` gives
  `Untouched` (field absent, readonly, disabled, masked, hidden or of a type D71 does not
  translate) or `Locales` (each listed locale the value names, with its cleaned value of the
  field type; other locales are ignored). Errors go under `name` (not an object) or
  `name.locale` (`name.locale.index` for list items).
- `translation_value(&translations, key, &field)`: every listed locale, with the stored
  translation when it is a valid value of the type, else the type's empty value; without
  spatie's fallback, so an untranslated locale shows empty instead of the fallback text, and
  saving the form does not copy the fallback into it.
- `apply_translations(&mut translations, key, &sent)`: a value sets the locale (any type's
  JSON value); an empty one (`""`, `[]`, `{}`, `null`) forgets it; locales the value leaves out
  keep theirs. Removals run before sets: spatie's
  `forget_translation` replays the remaining locales (with events, as in PHP), so setting last
  gives each set's event the true old value. The application saves the model afterwards and
  applies `required` per locale itself, plus trimming and length limits for text (lists are
  cleaned by D60 in core).

### XIT-134: tags bridge

- Feature `spatie-tags`, module `spatie::tags`, type `TagsField` (one namespace in one
  locale: `TagsField::new(&tags)` for untyped tags, `.of_type("topics")` for a namespace).
- A tag is shown when its name in the locale is a valid D60 label (trimmed, not empty, at most
  255 characters, no control characters), so saving the shown value gives the same names back.
- `value(&taggable)`: the shown names of the model's tags in the namespace, each once, in
  spatie's global tag order (spatie stores no per-model order, as in PHP, so the sent order is
  not kept).
- `suggestions(limit)`: shown names of the namespace's tags, for `Field::suggestions`. It reads
  the whole namespace.
- `save(&field, &values, &taggable)`, in one transaction:
  - cleans the value with `Field::string_list` (D60); a field with `only_suggestions` also
    accepts the names already attached;
  - a name matches the attached tags with that name first (all of them, so duplicate rows and a
    name equal to another tag's slug survive a resave), then spatie's lookup (name or slug in the
    locale), and an unknown name becomes a new tag in the locale (a name that exists only in
    another locale creates a second tag, as in PHP);
  - replaces the model's tags of that namespace (`sync_with_type`); other namespaces and attached
    tags that are not shown stay attached.
- An absent, readonly, disabled or hidden field writes nothing. `required` is the application's
  rule.

### Sluggable (XIT-135 not needed)

Sluggable needs no bridge: slugs are generated by the model's hooks on save, and a form shows a
slug as an ordinary `text` field (a per-locale JSON slug as a translatable one), readonly or
editable. An edited slug survives later saves only with spatie's `prevent_overwrite()` or
`do_not_generate_slugs_on_update()`. No xitekit type maps to it.

## Moving a downstream app off PHP

A downstream app keeps its database. Checklist:

- [ ] **Permission.** Turn on `teams: true` with the PHP table and column names. Use `TeamRole`,
  `Registrar<TeamRole>` and `PermissionMiddleware<_, TeamRole>` throughout. Use the exact PHP
  morph alias or class name for `model_type`; it is not inferred from a Rust type name. If PHP
  still runs on the same database, add `with_php_cache`.
- [ ] **Media.** Call `use_php_media_model::<PhpMediaRecord>()`, or `PhpStringMediaRecord` for
  uuid owners. Use the same morph names and the same disk names, and the same conversion
  definitions as the PHP app. Run the provider without its migrations, and add the queue
  tables, plus `temporary_uploads` if spatie's own uploads are used. If PHP workers still run,
  give the Rust workers separate queues.

Moving such an app onto these crates is a separate task in that app, after the bridges land.

# Changelog

## [Unreleased]

## [1.9.3] - 2027-01-01

On xitekit-spec 1.13.0 (`58d3733`, D254–D256), a patch by the version policy (laravel-rust stays 0.7) although it adds API.

- Added (XIT-600, spec D254): active sign-ins. `xitekit_laravel_rust::sign_ins::SignIns` is a registry of a user's sign-ins beside the sessions: a middleware body that refuses an ended sign-in before the handler runs, the `profile.sessions` form and its two calls (end one, end every other), with re-authentication by password, code or a fresh sign-in of this very browser. Stores: `RedisSignIns` (new feature `sign-ins-redis`) and `MemorySignIns`, or your own `SignInStore`. Ending a sign-in replaces the remember-me token, which the constructor asks for (`RememberMe::rotated_by` or `never`), as it asks who holds an impersonating session. `TwoFactor::sign_ins` takes sign-ins off the list when two-factor or a provider ends the other sessions. Core: `auth::profile_sessions(state)`, `auth::PROFILE_SESSIONS`, `SessionsState`, `SignIn`, `SignInClient`, `SessionsResponse`, `FormPreset::ProfileSessions`.
- Changed (XIT-600, D253 item 5 as amended by D254): failed current passwords are counted per actor and sign-in with the registry (5 a minute, 20 an hour) and have a ceiling of 60 an hour per actor; without the registry per actor, as before. New `confirm::PasswordAttempts::{of, reserve, passed}` for your own prompts.

- Added (XIT-603, spec D255): remembered browsers. `SignIns::remembered(Remembered::new(..))` turns the "remember me" tick into one token per browser, kept as a hash in the registry, replaced at every return, with a fixed end of at most 90 days; a secret used again after 60 seconds (once the answer with the next one went out) forgets the browser and ends its sign-in (`on_reused`). The list shows `rememberedUntil` and ends it. New: `SignIns::{remember, forget_on_sign_out, end_every_sign_in, session_settings}`, `sign_ins::only_session_over`, `SignIn::remembered_until`. Off by default; the framework's remember-me is then neither issued nor accepted.
- Added (XIT-606, spec D256): confirmation of a new browser. `new_browser::NewBrowser` asks an actor without two-factor who signs in from an unknown browser for a one-time code sent to their verified address (page `auth.browser`, its resend call); "Trust this device" trusts the browser for 30 days. `TwoFactor::{new_browser, confirm_browser, sign_in_after_code}` join it to the sign-in flow; `NewBrowser::{sign_in, sign_in_after_code, submit}` serve an application without two-factor. `issue_pass` makes an operator's pass for an actor who gets no mail, `reset_completed` lifts the limits after a reset. A provider sign-in that opens the step is the new `SocialEvent::NewBrowserOpened`. Off by default.

### Behaviour to adopt

- Optional: "Confirmation of a new browser" in `docs/guide/auth.md`; only with working mail.
- Optional: "Remembered browsers" in `docs/guide/auth.md`. A `SignInStore` of your own needs the five methods for browsers (`swap_browser` must be one atomic step).
- Optional: without `SignIns` in the middleware nothing changes. To use it follow "Active sign-ins" in `docs/guide/auth.md`, and send the page only to a renderer on a spec release with D254.
- Replace `confirm::reserve_password_attempt(&actor)` and `password_attempt_passed(&actor)` in your own prompts with `PasswordAttempts`, or a thief's wrong passwords there still use up the owner's tries.

## [1.9.2] - 2027-01-01

- Fixed (XIT-597): the D253 messages have Ukrainian lines (`This password is incorrect.`, `Password confirmation required.`), and the `423` message is sent in the request's language like the other refusals. 1.9.1 sent them in English only; its CI test `every_translated_literal_has_a_line` failed.

## [1.9.1] - 2026-12-31

On xitekit-spec 1.12.0 (`530ae86`, D253), a patch by the version policy (laravel-rust stays 0.7) although it adds API.

- Added (XIT-597, spec D253): password confirmation before a protected call. `xitekit_laravel_rust::confirm::RequirePassword` answers a plain-JSON call `423` with `X-Xitekit-Confirm: password` (before the route runs, whatever `Accept`) and an Inertia visit `303` to the confirmation page, remembering the visited `GET`, the D40 `return` on its `back_to` page or `home` (never `Referer`); an impersonated session gets `403` (the check is a required argument). `confirm::confirm_password` serves `POST /_xk/auth/confirm-password` (`204` / `303`, `422` under `password`, `429` or the throttle message). One failed-password counter per actor (`confirm::reserve_password_attempt` / `password_attempt_passed`, 5 a minute, reserved before the check) is shared with the two-factor settings' `current_password`. The confirmation is bound to the actor and the login secret and ends with `revoke_locked_states`. Core: `auth::confirm_password()` (`auth.confirm`, `FormPreset::Confirm`, refused when it asks for more than the current password or posts elsewhere), `auth::CONFIRM_PASSWORD`, `SharedProps::password_confirmation()` (signed-in `app` pages only; `false` is refused when read). Pinned to xitekit-spec 1.12.0 (`530ae86`); `xitekit_core::SPEC_VERSION` is `1.12.0`.

### Behaviour to adopt

- Use `confirm::RequirePassword` instead of laravel-rust's `RequirePassword` on xitekit routes, serve the endpoint with `confirm_password`, render `auth::confirm_password()` at the page, and send `password_confirmation()` only to renderers on a spec release with D253.
- Count failed current passwords of your own prompts (such as `profile.password`) on the shared counter: `confirm::reserve_password_attempt(&two_factor::actor_key(&user)?)` before the check and `password_attempt_passed` after a right one. The two-factor settings' `current_password` counter moved there: its old `xk2fa:reauth:*` cache keys are no longer read.

## [1.9.0] - 2026-12-27

On laravel-rust 0.7 (XIT-595; 0.6 was skipped), a minor by the version policy: the minor follows laravel-rust's (`docs/compatibility.md`). Also ships the changes below on xitekit-spec main `52af8cf` (D251 command icons, a breaking requirement, and D252 date formatting locale; version text 1.10.0). Read XIT-590 before upgrading: a command without an icon now fails the page.

- Build (XIT-595): `laravel-rust = "0.7"` and `laravel-rust-database = "0.7"` (core feature `laravel-rust-columns`); Cargo.lock on 0.7.0. The spatie crates already accept it (`>=0.3, <1.0`). The breaking changes of 0.6 and 0.7 (new English plural rules for default table names and resource parameters, `isolated_for`, `RelationAggregate<u64>`, new fields on `S3Disk`, `Mail`, `Anthropic`, `Cloud` and `App` (`asset_url`), new AI type fields, the `distinct` rule, the `token_can` and `two_factor` names of `#[derive(Authenticatable)]`) touch none of these crates: no model, migration, `ip_address` column or config literal of theirs is affected.
- Gaps 22 to 24 (`docs/laravel-rust-gaps.md`) still hold on 0.7; their workarounds and tests are unchanged. New gap 25: since 0.6, `Auth::validate` and `attempt` throttle logins themselves (five a minute per login and client network; `validate`'s limit is fixed) and answer a 429 validation error under the login field, not `TooManyAttempts`.
- Demo (XIT-595): the login checks the password itself (`credentials`: the provider's `find_for_login`, `hash::check`, one `hash::make` for a missing account or a hash that is not bcrypt, a rehash of a hash at other rounds) instead of `Auth::validate`, so the limit it declares (`auth.loginThrottle`, D178) is the only one and a case that lifts the limits is not refused by the framework's. `tests/login_throttle.rs` pins the framework's own throttled answers through `page_form_errors`.

From xitekit-spec main:

- Added (XIT-594, spec D252): `DatetimeSettings::locale(..)` sends `xk.datetime.locale`, the locale that formats dates and times apart from the interface language, and `DateStyle::Numeric` sends `dateStyle: "numeric"` (`26.12.2026` in `uk`). `is_locale_tag` checks `common.schema.json#/$defs/locale`; a bad tag fails serialization and reading. Additive: `DateStyle` and `DatetimeSettings` are `#[non_exhaustive]`, so a wildcard arm now also receives `Numeric`. Older renderers ignore `locale` and read `numeric` as `medium`.
- Behaviour (XIT-590, spec D251 on xitekit-spec main): every command needs an icon. Serializing a `Command` built with the builders and no `.icon(..)` now fails with `command `<key>`: every command needs an icon, set it with `.icon(..)` (D251)`, also for a command hidden by `.can(..)` or `.visible_if(..)`, so a page with such a command is not sent to anyone. An empty icon counts as none. A command read from a payload stays exempt (also after the application changes it), and conformance adapters that rebuild commands from case input take the case's icon with `Command::icon_from_payload` (hidden). Before upgrading, give every `Command` an icon; on a phone the renderer shows one or two commands as icon buttons (xitekit-vue XIT-588).

### Behaviour to adopt

- Applications move to laravel-rust 0.7 together with this release (one laravel-rust in the build) and apply its upgrade guide (`docs/upgrade.md` in the crate, v0.6.0 and v0.7.0): check default table names of irregular models, `ip_address(..)` columns (`inet` on PostgreSQL from a fresh migration, so a `String` field fails), `upsert` on MySQL and MariaDB (a conflict on another unique index now fails instead of updating that row), `ASSET_URL`.
- A login that calls `Auth::validate` before `TwoFactor::sign_in` is throttled by the framework now. Remove a counter of your own that applies the same five-a-minute limit, so attempts are not counted twice. Keep one, checked before `validate` and no looser, only when JSON clients must get D26's `429` with `Retry-After`, or for a stricter limit. A looser declared limit (D178) cannot go through `validate`, whose limit is fixed: it needs a password check of its own that pads and rehashes as `validate` does (`docs/guide/auth.md`, gap 25). Keep the framework's own two-factor and personal access tokens off next to xitekit's: no `two_factor` field or `token_can` method on a `#[derive(Authenticatable)]` user, no `PendingLogin::with_two_factor`, no `Auth::attempt` (it signs in without `TwoFactor::sign_in`).
- Give every `Command` an icon before upgrading (XIT-590, D251): a command built without `.icon(..)` fails the whole page, also when it is hidden.

## [1.8.3] - 2026-12-25

MCP agents that list other grant types connect again (XIT-585), and xitekit-spec 1.10.0 (pinned at 23ded45, D250, XIT-583). Still on laravel-rust 0.5: a patch by the version policy (`docs/compatibility.md`). An application that writes its own change-log events or named logs reads the XIT-583 lines first: names outside the pattern are now refused.

- Fixed (XIT-585): an MCP agent whose client metadata document lists a grant type this server does not have (such as `urn:ietf:params:oauth:grant-type:jwt-bearer`) beside `authorization_code` got a `400` page at `/oauth/authorize` and could not connect. `grant_types` now has to hold `authorization_code` and `response_types` `code`, when present; other types are ignored, neither stored nor served, and `/oauth/token` still answers `unsupported_grant_type` for such a grant.
- Behaviour (XIT-585): a client metadata document whose `grant_types` lacks `authorization_code` (only `refresh_token`, or an empty list) or whose `response_types` is empty is now refused; it was accepted before.
- Repin xitekit-spec 1.10.0 (XIT-583); `xitekit_core::SPEC_VERSION` is `1.10.0`. D250 takes up what 1.8.2 did beyond D249: own events, notes, named logs and the `log` filter are now in the spec, so the "Beyond the spec" note of 1.8.2 no longer applies.
- Behaviour (XIT-583): the declared logs of `ChangeLog::log` and the `log` filter compare `log_name` byte for byte (D250 item 6); on MySQL and MariaDB through `CAST(.. AS BINARY)`, so a case-insensitive collation no longer reads log `Orders` for `orders`.
- Feature (XIT-583): `xitekit_core::change_log_name` checks a name of an own event or a log against D250 (`^[a-z][a-z0-9_]{0,63}$`).
- Behaviour (XIT-583): `spatie::activitylog::record` refuses an own event whose name is not lower-case letters, digits and `_` starting with a letter (64 at most), and `record` and the model hook refuse a `ChangeLogged::LOG` of that kind; nothing is written and the write fails. `ChangeLog::event` and `ChangeLog::log` panic on such a name, a configuration error. An application that writes an event such as `"Put on sale"` or a log such as `price-list` renames it (`put_on_sale`, `price_list`) and declares the title with `ChangeLog::event` or `::log`. Rows already stored keep their old names: move them with an `UPDATE` of `activity_log.event` and `description`, or `log_name`, else an old log's rows drop out of a renamed `ChangeLog::log` and an old event shows its stored name.

## [1.8.2] - 2026-12-25

Media on disks resolved at run time and one activity log divided into named logs (XIT-581). Still on laravel-rust 0.5 and xitekit-spec 1.9.0. A patch by the version policy (`docs/compatibility.md`: the minor follows laravel-rust's, still 0.5). The Rust API is additive, but the new spatie releases and the change log behave differently in places: read "Behaviour to adopt" before upgrading.

- Build (XIT-581): the spatie bridges move to the releases on `spatie-laravel-package-tools` 0.1.10: `spatie-laravel-activitylog` `=0.2.6` (was `=0.2.5`) and the minimums `spatie-laravel-medialibrary` 0.1.14, `spatie-laravel-permission` 0.1.8, `spatie-laravel-translatable` 0.1.6 and `spatie-laravel-tags` 0.1.6. This ends the pin that kept an application with `spatie-activitylog` from medialibrary 0.1.13 and later.
- Media (XIT-581): medialibrary 0.1.14 brings `DiskProvider`, so one `media` table can hold files on disks an application resolves at run time, such as a disk per tenant. `MediaField` works with it unchanged; `crates/xitekit-laravel-rust/tests/spatie_media.rs` pins the save, the URLs, a changed disk and the removal. Docs: `docs/spatie-packages.md`, "Disks resolved at run time".
- Feature (XIT-581): `ChangeLog::log(name, title)` reads only the named logs (`log_name`), in the query of every surface; with two or more logs the list has a `log` filter.
- Feature (XIT-581): `ChangeLog::event(name, title)` names the application's own events. They show their title (undeclared ones their stored name) in the list, on the entry page and in the history, and declared ones are options of the `event` filter.
- Feature (XIT-581): `ChangeLog::reach(..)` narrows the entries by columns of the activity table itself, such as a tenant column, entries of unregistered types included.
- Feature (XIT-581): `ChangeLogged::LOG` sends a model's entries, and those of `record`, to a named log. `record` with an own event and empty `old` and `new` writes a note without changes.
- Beyond the spec (XIT-581): D249 item 2 and `change-log.schema.json` know only the events `created`, `updated` and `deleted`, item 8 has no `log` filter and item 9 always sends a `changes` block. Own events, the `log` filter and a note's entry page without that block appear only where an application declares logs or writes own events, and wait for a decision in the spec. Until then another backend reading the same table may not show own events.
- Testing (XIT-581): the leak scan (`assert_no_leak` and the case runner) skips an `X-Request-Id` that laravel-rust generated. Its 32 random hex digits held a short needle such as `1200` now and then and failed a sound case. An ID of any other shape is still scanned.

### Behaviour to adopt

- An application that names `spatie-laravel-activitylog` `=0.2.5` or a spatie crate below the minimums above in its own `Cargo.toml` moves it with this release. `spatie-laravel-sluggable`, which has no bridge, moves to 0.1.2 (0.1.1 does not build on package-tools 0.1.10). Code that names the type of `spatie_activitylog::service_provider()` or `spatie_medialibrary::service_provider()` writes `Package<Config>` (was `Package`); a package of the application's own on package-tools writes `Package::<MyPackage>::new(..)`.
- permission 0.1.8: with teams, a role check by name (any/all checks and the role middleware included) also matches an assigned global role when a team role has the same name, so it can allow what it refused before; the exact check of a single role refuses when both are assigned. Review role checks where a team role shares a global role's name.
- medialibrary: new file names lose invisible characters (0.1.9); `spatie-image` goes from 0.1 to 1.0, with typed validation errors instead of `InvalidArgument` (0.1.11); remote downloads use reqwest 0.13, which verifies TLS with the system's certificates, so a slim container needs them installed (0.1.12); a conversion that meets a media renamed or moved meanwhile fails with `Error::Conflict` and is retried, and the built-in repositories now lock the media row through the application's `media_query` in conversions, `save` and `set_new_order`, so on PostgreSQL a custom `media_query` must not use `DISTINCT`, aggregates or an outer join (0.1.14).
- Change log: an entry whose event is not `created`, `updated` or `deleted` was shown as "Updated"; its `event` cell now holds the stored name. Such an entry that stores changes is absent for an actor who sees none of its fields, as an update is (it was shown without fields).

## [1.8.1] - 2026-12-24

Server texts in the request's language (XIT-580); still on laravel-rust 0.5 and xitekit-spec 1.9.0. Additive: a patch by the version policy (`docs/compatibility.md`).

- Feature (XIT-580): the texts xitekit writes on the server follow the request's language. `xitekit_core::lang` (`text`, `choice`, `Template`, `Translator`, `set_translator`) fills `:name` placeholders as laravel-rust does and asks the translator an adapter installs; without one every text is the English as before. The adapter's `XitekitServiceProvider` (register it with `with_providers`) embeds `lang/uk.json` and installs a translator over laravel-rust's `lang::get!`/`lang::choice!` (English outside the application). Translated: list-of-text, nested group/repeater, translatable, upload and unique validation messages and the generated-value message; saved-view and export refusals; the filter `":label: invalid value."` message; 403/404 bodies (`forbidden`, `not_found`); the error page's generic message and the 429 JSON body; 2FA, phone and social sign-in messages and the social "Continue with …" button; stale record, page and child-form refusals; upload refusals; the throttle message; the MCP connection pages of the profile. The application's own `lang/<locale>.json` lines win. Protocol answers for malformed requests, the MCP JSON-RPC server, the development MCP server and console texts stay English. Docs: `docs/guide/app-chrome.md`, "Languages".
- Behaviour (XIT-580): the repeater row-count messages read "needs at least 1 row." and "has at most 1 row." for one (were "1 rows"). The message constants keep their English text.

## [1.8.0] - 2026-12-23

On laravel-rust 0.5 (XIT-579); conforms to xitekit-spec 1.9.0 as 1.7.3. A minor by the version policy: the minor follows laravel-rust's (`docs/compatibility.md`).

- Build (XIT-579): `laravel-rust = "0.5"` and `laravel-rust-database = "0.5"` (core feature `laravel-rust-columns`); Cargo.lock on 0.5.0. The spatie crates already accept it (`>=0.3, <1.0`). laravel-rust 0.5's breaking changes (a dispatch returns `Option<JobId>`, `retry_on_lost_connection` removed, `config::app::App` gains `locale` and `fallback_locale`) touch none of these crates.
- Behaviour (XIT-579): every throttle key built from the client's address now uses laravel-rust's `Request::ip_network()` (the IPv4 address, or the IPv6 `/64` network), as laravel-rust 0.5 does for guests and logins: the phone code limit per client (`xk_otp:client:`) and the social sign-in start, callback and failure limits (`xksoc:`) counted each IPv6 address apart before, so a client could rotate addresses inside its `/64`. The MCP bearer and OAuth failure keys already counted by `/64`; they now use the same helper, so their keys change spelling (`2001:db8::/64` instead of `2001:db8:0:0::/64`) and running counters start over once on upgrade.
- Gaps 22 to 24 (`docs/laravel-rust-gaps.md`) still hold on 0.5; their workarounds and tests are unchanged.
- Demo (XIT-579): its sign-in, sign-up and reset limits key by `ip_network()` too; `tests/mcp.rs` pins that failed bearer tokens from one IPv6 `/64` share a counter and another `/64` does not.

### Behaviour to adopt

- laravel-rust 0.5 retries a query once on a new connection when the connection drops, outside transactions only, writes included. The adapter's single-row writes outside a transaction (consent spend, token and client updates) fail closed when replayed: a retried committed `UPDATE` matches no row and answers as expired or changed. Application writes that must not repeat belong in a transaction or behind a unique index.
- Applications move to laravel-rust 0.5 together with this release (one laravel-rust in the build). laravel-rust 0.5 adds localization (`lang::get!`, `APP_LOCALE`, `APP_FALLBACK_LOCALE`); pass `lang::locale()` to `SharedProps::app` once an application translates.

## [1.7.3] - 2026-12-21

Fixed: the facade with its `laravel-rust` feature did not compile on its own (the 1.7.2 release check failed; 1.7.2 was never published). Since XIT-570 that feature enables the adapter's `typed`, which enables `laravel-rust/database`, and laravel-rust-database 0.4 does not compile without a driver. New features `database-sqlite`, `database-postgres` and `database-mysql` on the facade (and `database-sqlite` on `xitekit-laravel-rust`) enable the matching laravel-rust driver; none is a default, so `--all-features` (docs.rs) builds, and an application that uses `laravel-rust` picks one, or keeps enabling a driver on laravel-rust itself. CI now runs `cargo check -p xitekit --all-features --locked`. Behaviour to adopt: a facade consumer of `laravel-rust` without a driver of its own adds a `database-*` feature.

## [1.7.2] - 2026-12-21

Conforms to xitekit-spec 1.9.0 (pinned at 952394d, D248, D249). Additive. A patch by the version policy (`docs/compatibility.md`): laravel-rust is still 0.4.

- Feature (XIT-570): typed column references. `xitekit_core::ColumnRef` (strings, `String`, `Cow<str>`, `Box<str>`, `char`) is the parameter of every column, field, filter, sort-key, row-cell, detail-item and form-value name (it was `impl Into<String>`; every string call compiles unchanged, and a reference to any `ColumnRef` is one too; a generic helper that forwards `impl Into<String>` to these constructors needs the bound `impl ColumnRef` instead). Also the filter name of `Column::filterable_by`, the allowed sort keys of `Table::sort`, `FormStep::new` field names and `Cell::quick_filter`/`CellFilter::new`. Core feature `laravel-rust-columns` (optional `laravel-rust-database` 0.4 dependency, switched on by the adapter's `typed`) makes a laravel-rust model column (`Post::title`) a `ColumnRef`: its database name on the wire. Adapter feature `typed` (on in the facade's `laravel-rust` feature, which therefore enables `laravel-rust/database`): `typed::{Column, Field, Filter}` constructors over model columns (`Field::datetime` for date-and-time columns) that check the field type (`MoneyValue`, `NumberValue`, `BooleanValue`, `DateValue`, `DatetimeValue`, `TimeValue`, `DateLike`, each with a readable `on_unimplemented` message) and return the core builders. The demo's models table and category form name their columns through models. Docs: `docs/guide/tables.md` and `forms.md`, "Typed column references".
- Repin xitekit-spec 1.9.0 (XIT-573); `xitekit_core::SPEC_VERSION` is `1.9.0`.
- Feature (XIT-573, D249): the `changes` detail block. `ChangesBlock` (`ChangeEvent`, `ChangeItem::shown`/`masked`; at most `MAX_CHANGE_ITEMS` items, unique names, a shown value of a secret-like name fails the gate, values cut at `MAX_CHANGE_TEXT` by `change_log_text`), `change_log_secret` (the spec's name list) and `canonical_json`.
- Feature (XIT-573, D249): adapter feature `change-log`: the built-in change log over the spatie `activity_log` table. `ChangeLog` registers subjects (`ChangeLogSubject`: morph name, ability, scope `Reach`, `snapshot` for a deleted record, `ChangeLogField` with `see`, `sensitive`, `always_masked`, `secret`) and causers; `index` (table page and rows, filters by type, event, origin and subject), `show` (detail with an `entry` fields block and the `changes` block) and `history` (a record's entries for `ActivityPaging`). Visibility is one SQL condition applied before paging: a registered subject the actor may read, inside its reach (or a deleted one through its snapshot), and an update with at least one field the actor may see; every refusal and every unknown id is the same bare `403`/`404` with `no-store`. A subject or causer store without `reach` reaches nothing (`Reach::none()`; write `Reach::All` for the bypass), and an empty `Reach::Where` reaches nothing. Record keys and `subject_id` compare as text, so integer, string and PHP `nullableMorphs` columns all work on PostgreSQL. `Origin` (`ui`, `api`, `mcp`, `console`, `queue`, `system`) comes from the server only: `ChangeLogOrigin::ui()`/`::api()` middleware, `with_origin`, and the MCP server sets `mcp`.
- Feature (XIT-573, D249): adapter feature `spatie-activitylog` (on `spatie-laravel-activitylog` `=0.2.5`, pinned: 0.2.6 needs `laravel-package-tools` 0.1.10, which the medialibrary and translatable crates do not build against yet). `ChangeLogged` and `change_logged!` make a model log its changes inside the write transaction: secret attributes never stored (only their names in `properties.xitekit.secretChanged`), non-scalar attributes dropped unless declared in `JSON` (then canonical JSON without secret members, also when the value arrives as JSON text; text that does not parse is dropped), origin and scope snapshot in `properties.xitekit`; `record` for bulk writes.
- Testing (XIT-573): the case runner reads `changeLog` (registry, table page payload) and the demo runs `access/change-log`; `crates/xitekit-laravel-rust/tests/change_log.rs` pins the write side (no secret stored, rollback leaves no entry, origin, scope) and the bare `404`.
- Docs: `docs/guide/change-log.md`.
- Repin xitekit-spec 1.8.0 (XIT-565). The vendored spec now includes its `docs/` (`scripts/spec-lib.sh`), which the docs index is built from.
- Feature (XIT-565, D248): the development MCP server for coding agents, feature `dev-mcp` (never in `default`): `dev_mcp::register` adds the console command `xitekit:mcp` (rmcp over stdio, no route); tools `search-docs`, `read-doc`, `list-pages`, `describe-page`, `page-schema`, `doctor` from the spec's tool list. Locks: `XITEKIT_DEV_MCP=true` in the process environment and `APP_ENV` `local` or `testing`, read on every call. Applications implement `DevMcpApp` (`pages` with `DevPage::of`, `act_as`) and register it with `instance_as::<dyn DevMcpApp>`. Page runs are in-process GETs as the user with mail, queue, notifications, broadcasts, processes and the HTTP client faked, only on read-only connections and in-process cache and session stores (laravel-rust 0.4 starts requests outside the caller's transaction; D248 item 4 allows read-only). `page-schema` is `devSchema` of the payload and `props.xk` (`dev_mcp::redact_payload`); `render` records the page's elements during a run.
- Feature (XIT-565): `xitekit_core::describe(&PageSchema) -> Vec<Element>`: every declared column (stack children included), field (nested children included), filter, command, widget (embedded tables included), detail section, item and block, export and views store, with the first ability its `.can(..)` declared and whether the actor receives it; flags only for received elements. `Gate` keeps the declared abilities after `authorize`.
- Docs: `docs/guide/coding-agents.md`. Data under `crates/xitekit-laravel-rust/src/dev_mcp/data/` (tool list with resolved output schemas, redaction table, docs indexes of the spec and this repository) is golden: `XK_BLESS_DEV_MCP=1 cargo test -p xitekit-laravel-rust --features dev-mcp --test dev_mcp` after a repin or a docs change.
- Testing (XIT-565): `testing::dev_mcp_call`; the spec's `devSchema`, `devDocsPage` and `devDocsSearch` vectors; the demo's locks, per-user description, payload equality, write refusal and marker tests (SQLite and PostgreSQL).

### Behaviour to adopt

- Applications that want the server: enable `dev-mcp`, implement `DevMcpApp`, register it and the command, and give the agent's server entry `XITEKIT_DEV_MCP=true`, `APP_ENV=local`, a read-only `DATABASE_URL`, `CACHE_STORE=memory` and `SESSION_DRIVER=cookie` (`docs/guide/coding-agents.md`).
- Applications that want the log: enable `spatie-activitylog`, run the activitylog migration, give each logged model a morph name, implement `ChangeLogged` (declare `SECRET` and `JSON`) and `change_logged!`, observe it, register subjects with the same ability and scope as their tables, route `GET /change-log`, `/change-log/{id}` and the record histories, and wrap the web and API groups in `ChangeLogOrigin::ui()`/`::api()`.

## [1.7.1] - 2026-12-19

Conforms to xitekit-spec 1.7.0 (pinned at 9018021, D245–D247). Additive.

- Repin xitekit-spec 1.7.0 (XIT-558); `xitekit_core::SPEC_VERSION` is `1.7.0`.
- Feature (XIT-558, D245): table export to CSV and XLSX. `TableExport` (`formats`, `max_rows` 1 to 100000, default 10000, `delimiter`, `filename`, gated with `.can(ability)`: sent only to an actor with the export ability, never implied by the table's own; an export with no gate fails to serialize and builds no file unless `.open_to_table_viewers()` says so) on `Table::export`; `ExportFile` writes the rows of `TableData` through `Table::visible_data` (only sent columns, masked cells as their mask, a `sensitive` column as its `Column::sensitive_mask` for every actor, unmask holders included, and a table with an export refuses a sensitive column without one); CSV is UTF-8 with BOM, CRLF and RFC 4180 with the `'` formula guard; XLSX is a stored ZIP written by the crate (no new dependency) with inline strings, numbers, `yyyy-mm-dd` dates and nothing else (no formula, no `t="str"`, no defined name, `_xHHHH_` escapes). `ExportName` cleans the file name (ASCII `filename` and RFC 8187 `filename*`). Adapter: `export_request` / `export_request_limited` (`400` without `X-Xitekit`, `404` without `export`, `403` without the export ability, `400` for an unoffered format, `429` with `no-store` over `EXPORT_LIMIT`, 10 a minute per actor across every table (pass user type, id and tenant), `400` for a `selection` other than one `1`, then the query rules), `ExportRequest::check_count` (`422` under `export` over `maxRows`, before any byte), `ExportRequest::answer` (`attachment`, `no-store`, `nosniff`) and `ExportRequest::audit` (an `ExportAudit` for the application's log).
- Feature (XIT-558, D246): saved views. `TableViews` (`max` 1 to 50, default 20; `default_state` reduced for the actor), `TableView`, `TableViewList`, `ViewSaveRequest`, `ViewUpdateRequest`, `ViewSaveResponse`, `Table::reduce_view_state` (a hidden column's key `unknown`, a masked one `masked`, `page` `not_allowed`; a sort keeps each key only when it is valid alone and beside the keys kept before it). Adapter feature `table-views`: `views::views_answer` serves `GET`/`POST {endpoint}/views` and `GET`/`PUT`/`DELETE {endpoint}/views/{id}` over a `ViewStore` keyed by user, tenant and table (one bare `404` for anything else, `422` under `name` or `state`, a name taken by a racing save answered as `name_taken`, reads reporting one default at most, `no-store` on every answer), `views::DbViews` on the table `views::schema::migrate` creates (`xitekit_table_views`, binary collation on MySQL), `views::default_view_state`; `trim_strings()` leaves `state.*` untrimmed (`VIEW_STATE_FIELDS`) so a pair that ends in NUL is refused, not trimmed.
- Feature (XIT-558, D247): `TableQuery::order` (the sort keys with NULLs last in both directions, `Column::sort_nulls_first` to opt out, then the key ascending) and `OrderKey::sql` for PostgreSQL, MySQL and SQLite; `SearchSpec::fold_accents` and `xitekit_core::fold_accents` (NFD, drop combining marks after a Latin base, NFC; `й`, `ї`, `ё`, `ў` kept); the adapter's `sql` search condition refuses `foldAccents` (`500`, fail closed) until it builds per-dialect folding. New dependency `unicode-normalization`.
- Fix (XIT-556): `views::schema::migrate` names its two indexes (`xitekit_table_views_owner_name_unique`, `xitekit_table_views_owner_index`): the conventional name of the unique index is 66 characters, over MySQL's 64-character identifier limit, so the migration failed on MySQL and MariaDB.
- Behaviour (XIT-558): the `RequireXitekitHeader` refusal (`400`, D24) carries `Cache-Control: no-store` itself, as every export and views refusal must (it was `no-store, private` from `SecurityHeaders`).
- Testing (XIT-558): the case runner reads the `export` step (CSV with the table's delimiter; XLSX stored or deflated, exactly one worksheet, no formula, defined name, external link, data validation or conditional format; cells compared as `{s}`, `{n}` by decimal value, `null`), scans the decoded file for leaks, and honours `reissue` (a captured view id is no leak value). New optional dependency `flate2` for feature `testing`. The demo runs `access/table-export` and `access/table-views`, and sorts by D247.
- Tests (XIT-558): `crates/xitekit-laravel-rust/tests/export_views.rs` pins what the cases cannot: the table's ability beside the export ability, a view bound to its user, tenant and table (the same bare `404` on `GET`, `PUT`, `DELETE`), a hidden column's key never stored, and the selection read again through the scope at export time after an access change.

### Behaviour to adopt

- Applications with an export: route `GET {endpoint}/export`, check the table's own ability first, call `export_request`, count and read the rows with the same scope and query (`export.query.order(&table, key)`), `check_count`, push them into `export.file(&table)` and answer with `export.answer`; log `export.audit(..)`. Give every sensitive column a `sensitive_mask`.
- Applications with views: enable `table-views`, run `views::schema::migrate` in a migration, route the views paths through `views_answer` under the web middleware (CSRF), route other table ids to a bare `404` with `no-store`, fill `TableViews::default_state` from `default_view_state` on the page visit, and use `trim_strings()`.
- Every table data call and widget table: order by `TableQuery::order` (NULLs last, the key last).

## [1.7.0] - 2026-12-18

- Dependencies (XIT-553): laravel-rust 0.4 (`laravel-rust = "0.4"`, Cargo.lock 0.4.0). No code change was needed: the 0.4 breaking changes (`one_of`/`contains` take arrays in `#[validate]`, the lowercase `laravel::str::Ulid`, the new `load_where` model method, `TypesenseEngine::embedding_api_key`) touch nothing in the crates. The workarounds in `docs/laravel-rust-gaps.md` stay (CSRF `419`, gap 22, and the MySQL row count, gap 23, still hold on 0.4). Applications move to laravel-rust 0.4 with this release: follow laravel-rust's `docs/upgrade.md` (v0.4.0); "remember me" cookies from 0.3 carry no expiry, so those users sign in again when their session expires. Cargo.lock also moves `ulid` to 3 and `cronexpr` to 2 (through laravel-rust).

## [1.6.3] - 2026-12-15

Conforms to xitekit-spec 1.6.0 (pinned at b098b06, D244). Additive.

- Data integrity (XIT-547): `spatie::media::MediaField::save` runs in a transaction of its own (a savepoint inside the owner's), so a save called outside one no longer leaves the media it detached deleted when the library then refuses an upload. Tests show that a rolled-back save keeps the rows and files of the media it detached or that `only_keep_latest` trimmed, whether the owner's write or the save itself fails, and that a committed save removes them. The PHP port's finding (xitekit-php#45) does not apply otherwise: spatie-laravel-medialibrary removes files in its cleanup job, which laravel's queue pushes only after the outermost commit.

## [1.6.2] - 2026-12-13

Conforms to xitekit-spec 1.6.0 (pinned at b098b06, D244). Additive.

- Tests (XIT-546): `access_cases_carry_since` pins each later access case to the spec minor it first shipped in (1.4.0, `column-hidden-stack-child` 1.5.0) instead of `SPEC_VERSION`, so the 1.6.0 repin no longer fails it. No change to the published code.
- CI (XIT-545): `actions/checkout` moves from v4.3.1 (Node 20, deprecated) to v7.0.1 (Node 24) in `ci.yml`, `canary.yml` and `release.yml`, pinned by commit SHA as before; it needs runner 2.327.1 or later.
- Docs (XIT-545): `docs/compatibility.md` gains the laravel-rust versions, the version policy and a table of the xitekit packages by spec version; `CONTRIBUTING.md` sums up the version policy.
- Repin xitekit-spec 1.6.0 (`b098b06`, D244); `xitekit_core::SPEC_VERSION` is `1.6.0` (XIT-550).
- Feature (XIT-550, D244): the idle-session warning. `xitekit_core::SessionSettings` (`xk.session`, `idleSeconds` 900 to 86400, `warnSeconds` 30 to 600, checked when serialized and read; sent only with a signed-in user on an `app` page) and `SessionStatus` (`{remaining}`); `SharedProps::session`. Adapter: `IdleTimeout::session_settings()`, `.warn_before(..)`, `.protocol_prefix(..)`; handlers `session_status` (`GET /_xk/session`, passive, `no-store`) and `session_keep_alive` (`POST`, extends the window). **Behaviour to adopt:** `GET {prefix}/notifications`, `GET {prefix}/session` and the channel authorization `POST /broadcasting/auth` (`.channel_auth_path(..)`) never extend an idle session any more, whatever `passive_paths` lists (D244 item 5), and `notifications_answer` and `session_status` mark their answers passive; `POST {prefix}/session` always extends, even under a passive prefix; passive paths match with or without one trailing `/`; the session handlers answer `400` without `X-Xitekit`. An idle-ended session with a stale CSRF token gets `419` (CSRF runs before `IdleTimeout`), which the renderer treats like `401`; an application whose bell poll kept sessions alive now sees idle sign-outs, so send `xk.session` to warn first.
- Security (XIT-551): `IdleTimeout` tolerates a last-activity mark up to `clock_tolerance` (default `DEFAULT_CLOCK_TOLERANCE`, 60 seconds) in the future, so a clock that steps back a little or a replica whose clock runs ahead no longer signs sessions out at once; a mark further ahead still ends the session. `clock_tolerance` panics above `MAX_CLOCK_TOLERANCE` (five minutes) or at the window.

- Security (XIT-519): `xitekit_laravel_rust::new_run_id()` builds a run id from 128 bits of the operating system's CSPRNG (32 hex characters), as `docs/security.md` requires (D132); the `run_request` example and the demo use it, and `RunId`'s docs forbid ids from a counter or a time. `RunProgress` sets no invariant between its counts (only D19's safe-integer bound), so no valid progress answer is refused (checked against the PHP port's finding).

## [1.6.1] - 2026-12-13

- Security (XIT-526): an empty `200` to an Inertia submit behind `PageForm` becomes `303 See Other` to the form's page. Before, the Inertia layer turned it into a `302` to the request's `Referer` after `PageForm` ran, unchecked (D22; aligned with the PHP port).

## [1.6.0] - 2026-12-13

Known issue: the v1.6.0 release run (49135296218) published only `xitekit-core` 1.6.0 to crates.io. The step "Publish xitekit-mcp" failed with `403`, because the new crate `xitekit-mcp` had no trusted publisher yet, so `xitekit-mcp`, `xitekit-laravel-rust` and `xitekit` 1.6.0 were never published. All four crates shipped in 1.6.1; `xitekit-core` 1.6.0 is not yanked.

Conforms to xitekit-spec 1.5.0 (pinned at 8e54b0c): every required case of the 1.5 fixtures, D241–D243 and `access/column-hidden-stack-child`. Additive; `xitekit_core::SPEC_VERSION` is `1.5.0`. First release of the crate `xitekit-mcp` and of the adapter's `mcp` feature (an MCP server with OAuth 2.1, `docs/guide/mcp.md`).

- Repin xitekit-spec 1.5.0 (`8e54b0c`); `xitekit_core::SPEC_VERSION` is `1.5.0` (XIT-525).
- Security (XIT-525): `PageForm` checks the target of Inertia's `409` redirects too (`X-Inertia-Location` from `inertia::location`, `X-Inertia-Redirect` for a redirect with a fragment) and of a `201` with `Location` on an Inertia visit (Inertia follows it, and turns one with a fragment into a `409` outside the middleware): an off-site target or the endpoint itself becomes a `500`, like a `Location` (D22). Before, a handler's `inertia::location(..)` passed unchecked (aligned with the PHP port).

- Docs (XIT-524): `docs/guide/mcp.md`, the adoption guide for the MCP server with OAuth: levels
  and caps, tools, `McpApp` hooks, routes, lifecycle duties, the consent and profile pages,
  custom profile pages (a xitekit page with the preset forms, a Vue page with the exported
  blocks, or raw functions, which is discouraged), testing, moving from an older token scheme
  and a checklist before turning it on.

- Security (XIT-518): `SharedProps` sends `notifications` only with a signed-in `user`; a guest
  page, or one without `user`, never carries an actor's channel or poll settings (aligned with
  the PHP port). The case runner's leak scan reads JSON as it streams, so duplicate keys keep
  every value, integers count as digits, and keys with `\u0000` or an invalid UTF-8 byte inside
  a string (the body is read lossily) change nothing; it also reads objects and arrays embedded
  in an HTML page (`data-page`, `meta.ignored` left out as for a JSON visit) or followed by
  stray bytes. An answer declared JSON (`Content-Type` or `X-Inertia`) that does not parse
  fails the digit scan instead of skipping it.

- Docs (XIT-513): the README is a short entry point (2340 → about 70 lines). Its sections moved
  verbatim to `docs/guide/` (installation, first application, forms, tables, options, commands,
  dashboards and detail, app chrome, auth, files and media, testing), `docs/security.md`
  (permissions, masked values, secure defaults, headers, data scoping, ahead of the entry
  points), `docs/compatibility.md`, `docs/conformance.md`, `docs/limitations.md`,
  `docs/scope.md`, `examples/demo/README.md` and `CONTRIBUTING.md`; `docs/README.md` indexes
  them. The crate READMEs link the docs index. No code change.
- Docs (XIT-514): agent docs (`AGENTS.md`, `llms.txt`, `docs/agents/`) point at `docs/guide/`
  instead of README sections; `docs/agents/building-apps.md` installs through the crates.io
  facade and summarises files and media with a link to the guide; `scripts/check-agents.sh`
  holds the README to 120 lines; `docs/laravel-rust-gaps.md` header updated. No code change.

- Tests (XIT-516 follow-up): repin spec at 80edcd7 (fixtures
  `form/defs/resolveResponse/{invalid,valid}/{group,repeater}-phone-non-geographic-value`). A
  resolve answer already clears a stray non-geographic phone value inside a group or repeater
  child (`ResolveResponse::for_form`) and refuses one sent raw; a test now pins both.

- Security (XIT-522, part c): console commands `mcp:client:create NAME --redirect-uri URI…
  [--confidential]` (secret printed once), `mcp:client:disable CLIENT_ID` and `mcp:prune`,
  added with `mcp::console::register(commands)`; schedule `mcp:prune` hourly. New hook
  `McpApp::oauth_audit(&OAuthAudit)` (default: a `tracing` event) for `mcp.oauth.authorized`,
  `.denied`, `.connected`, `.connection_ended`, `.connection_level` and `.connection_revoked`,
  never carrying a token, code, `state` or redirect URI (`connection_ended` reasons
  `code_replay`, `refresh_reuse`, `refresh_foreign_client`, `client_revoked`). A refresh token
  presented by another client now tells the actor about the grant's own client. New hook
  `McpApp::redirect_hosts` (default `None`): when it lists hosts, an `https` redirect elsewhere
  is refused at authorization, on the consent page and at the decision (loopback stays
  allowed). The demo registers the commands and schedules pruning.

- Security (XIT-522, part b-2b): connected agents in `profile.mcp` (D242): one connection per
  live grant (client name, host and `verified` recomputed per load, no token, code or redirect
  URI), `connections/{id}/level` (a raise re-authenticates, clamps the grant to the new level's
  ceiling from consent and notifies with `McpEvent::ConnectionRaised`; the grant and its tokens
  change together, so it applies on the agent's next call) and `connections/{id}/revoke` (ends
  the grant). New `grants::{find_live, check_level, change_level}`; a raise also clamps the grant's unspent
  refresh tokens to the level's idle life, a lowering leaves narrower tokens narrow; the refresh
  grant locks the grant row before the token row. Grants keep the approved redirect URI (a new
  `redirect_uri` column in `schema::migrate`: the `mcp` feature is unreleased, so a database
  migrated from an earlier unreleased tree is migrated again).
- Security (XIT-522, part b-2a): the MCP authorization endpoint and consent page (D241) in the
  adapter: `McpServer::authorize` (client and exact redirect URI checked first, errors before
  trust a `400` page; client ID metadata documents fetched after sign-in through
  `McpApp::resolve`, every address public unicast, pinned connection, no proxy or redirects,
  3 s, 16 KB, cached by `Cache-Control`; the request stored server-side for 10 minutes, bound to
  the actor and the login session, 5 pending per session; `303` to `McpApp::consent_url`),
  `McpServer::consent_page` (`auth.consent` with `no-store`, `no-referrer`, `X-Frame-Options:
  DENY`) and `McpServer::consent_decision` (`409` for a spent or foreign request, `422` without
  spending it, `{redirect}` with a code or `access_denied`). New `McpApp` hooks: `account`
  (required), `consent_url`, `trusted_client_hosts`, `resolve`. The demo signs an agent in end to
  end (`tests_oauth.rs`). `tokens::prune` also drops metadata-document clients that never got a
  grant after a day.
- Security (XIT-522, part b-1): the MCP authorization server's back channel in the adapter
  (feature `mcp`, brief §5). `mcp::schema::migrate` now also creates `xk_mcp_clients`,
  `xk_mcp_grants`, `xk_mcp_codes` and `xk_mcp_requests`, and `xk_mcp_tokens.successor`.
  `mcp::clients` (lookup, `register` for pre-registered public or confidential clients with a
  secret shown once, `disable`); `mcp::grants` (`approve` creates a pending grant and a 60-second
  single-use code, checking the registered redirect, the `S256` challenge and the resource;
  `list`, `revoke`; ceilings 180/90/30 days). `McpServer::oauth_token` (`authorization_code`
  with PKCE and `refresh_token`, form-urlencoded, `no-store`): the code or refresh token row is
  locked and claimed in one transaction; a replayed code, a spent refresh token after its
  30-second leeway, one whose next pair was already used, or one presented by another client
  ends the whole grant and notifies the actor (`McpEvent::ConnectionEnded`); within the leeway
  the same client gets the same pair again (sealed with the application key on the spent row,
  cleared by `tokens::prune`). A refresh may narrow the scope, never widen it; refresh tokens
  slide 30/30/7 days and never outlive the grant; the cap is re-checked (lower narrows, `none`
  ends every grant). `McpServer::oauth_revoke` (RFC 7009: a token of the calling client ends its
  grant, anything else answers `200`). `authorization_server_metadata` and
  `protected_resource_metadata` (CORS `*`, cached an hour, URLs from configuration). Client
  authentication answers one `invalid_client` for unknown, disabled and wrongly authenticated
  clients; only refused requests count towards a per-address limit of 30 a minute. On `/mcp`,
  OAuth access tokens authenticate when their grant is live, their client enabled and their
  resource ours (`tokens::authenticate(presented, resource)`), at the lower of their own and
  the grant's level; `tokens::revoke_all` ends every grant too. `McpServer` canonicalises
  `mcp_url` and the new `McpApp::issuer` at boot (panics on a bad one), defaults
  `resource_metadata` to the path-inserted well-known URL, and the `401` challenge names
  `scope="mcp:read"`. New hooks `McpApp::issuer`, `grant_days`, `refresh_days`; new events
  `McpEvent::Connected` and `McpEvent::ConnectionEnded`. Behaviour to adopt: mount the token,
  revoke and well-known routes outside the `web` group, schedule `tokens::prune` hourly, and
  queue slow notifications. Next: the consent page and CIMD fetch (part b-2).

- Security (XIT-516): form checks reach into groups and repeaters and upload values. A
  non-geographic phone value a child does not accept (D114) refuses the form at any depth, is a
  save error under the child's own key (`Field::nested_errors`), and a nested phone child with
  `non_geographic()` refuses an `auth.*` or `profile.*` form; `Field::sendable_phone_value` on a
  group or repeater clears only the stray child values. The value a form or resolve patch sends
  for a `file` or `media_gallery` field (D69 items 6, 7, 9) is `null`, one item for a single
  file, or a list for a `multiple` file or a gallery (at most `maxFiles` and 1000 items), each
  item exactly `{id}` of `existing` or `{token}` of the token shape, none twice; `ResolveResponse`
  checks it and `for_form` leaves such a patch out. `.not_secret()` on a group or repeater child
  clears that child's value (a container child its whole value). A masked field with
  `confirmation` is refused (D113), so its `_confirmation` value never goes out raw. A field's
  `rules` emptied because they named a hidden field are omitted instead of `rules: []`. Repin
  spec (fixtures `form/invalid/upload-value-*`, nested phone values,
  `field/invalid/masked-confirmation`).
- Security (XIT-515): a table hides every query key of a column the actor may not see, stack
  children included. A gated child of a `stack`, or every child of a hidden stack, leaves
  `sort.allowed`, `filters` and `search`, and a query naming it is ignored as `unknown`. Dotted
  paths under a hidden key (`brand.title` under a hidden relation `brand`) go too, unless a
  visible column uses that exact key. Keys of masked columns, children and dotted paths under
  them included, are never sortable, filterable or searchable: a table that declares one fails
  when serialized for an actor who gets the column masked. Cells are keyed by leaf columns
  only, never by a stack's own name. Column names are unique across stacks and their children
  (a stack may share its name only with one of its own children), and `visible_data` and
  `row_confirm` check this too. Stack children get the same `dependsOnSensitive`, `filterable`,
  reveal and secret-sort-key handling as top-level columns. Repin spec at 3cc8af5 (required case
  `access/column-hidden-stack-child`); the demo runner builds stack columns.
- `profile.mcp` in the adapter (D242): `McpServer::profile_state`, `profile_form` (`None` while
  impersonated) and `profile_action` for `tokens`, `tokens/{id}/level` and
  `tokens/{id}/revoke`: plain-JSON calls only, `no-store`, the bare `404` for another actor's
  id, re-authentication by a two-factor code, else the current password, else a sign-in within
  5 minutes, before a create or a raise; the actor is notified of both (`McpEvent`). New
  `McpApp` hooks `mcp_url`, `impersonated`, `signed_in_at`, `limits`, `notify`. The demo serves
  `/mcp` and `/profile/mcp` (`DEMO_MCP`), and a password change or reset, or turning two-factor
  off, revokes every MCP token. `tokens::check_create` and `tokens::check_level` run the
  read-only checks before re-authentication; `tokens::change_level` takes the level the caller
  decided on and refuses with `Refused::Changed` (`409`) when the token moved meanwhile
  (XIT-521).
- Repin xitekit-spec at 3cb44b6 (D241–D243, MCP server with OAuth). `xitekit-core`:
  `ConsentState`, `McpClient`, `McpState`, `McpToken`, `McpConnection`, `McpLimits`,
  `ConsentResponse`, `McpResponse` (secret redacted in `Debug`), `auth::consent` and
  `auth::profile_mcp`, presets `FormPreset::AuthConsent` and `FormPreset::ProfileMcp`; every
  builder refuses what the spec's lib checks refuse (XIT-521).
- New crate `xitekit-mcp` (published from the next release; `release.yml` publishes it after
  the core): MCP levels and scopes, effective level under the
  actor's cap, prefixed 256-bit token secrets stored as SHA-256, audit redaction, tools with
  typed arguments (`read`, `write`, `destructive`, `two_step`, `whoami`) and their guards
  (dry run, idempotency key, confirm and reason, single-use confirm tokens bound to the
  principal and the preview; an error that may follow a write is replayed, not retried), and
  `Registry::decide` / `Registry::call` (run, step up, or one answer for unknown, not
  permitted and above the actor's cap); account-security tools only through
  `Registry::allowing`, by name, two-step (XIT-521).
- Adapter feature `mcp` (D243): `McpApp` (the application's tools and hooks: active actor, cap,
  permissions, context, audit, budget) and `McpServer` (bearer `401` with `invalid_token`,
  `413` over the body budget, `403 insufficient_scope` for a permitted tool above the token's
  level, rmcp 3.13 stateless Streamable HTTP with tool calls run in the request task); tables
  `xk_mcp_tokens` and `xk_mcp_idempotency` through `mcp::schema::migrate`; `mcp::tokens`
  (personal tokens stored as SHA-256: create within limits, re-level where a raise rotates the
  secret and never extends the life, revoke, `revoke_all` for password and second-factor
  changes); `LaravelGuards` (idempotency rows keyed with `APP_KEY`, confirm tokens sealed with
  `crypt` and spent once in the cache); budgets per principal and per actor, concurrency
  slots, a request budget for every method, failed authentications throttled per address,
  and one audit entry per throttled minute; a cap of `none` revokes every token of the actor;
  `tokens::prune` for the schedule; `McpServer::resource_metadata` for the RFC 9728
  challenge (XIT-521).

## [1.5.0] - 2026-12-13

Conforms to xitekit-spec 1.4.0 (pinned at 7dfabfd): every required case of the 1.4 fixtures, D185–D240. Additive; `xitekit_core::SPEC_VERSION` is `1.4.0`.

- Repin xitekit-spec 1.4.0 (`7dfabfd`); `xitekit_core::SPEC_VERSION` is `1.4.0` (XIT-509).
- Repin xitekit-spec at a72b99a (1.3.0 plus unreleased D185).
- D185: a detail header status over a column the actor sees masked is left out. `Detail::status`
  documents the duty (add `status_can(unmask)` over a sensitive column, no status when it has
  no unmask ability); the demo sends the
  status only for a plain column, and `Adapter::HeaderMaskedStatus` proves the grown
  `access/detail-blocks` case catches a masked status (XIT-381).
- Repin xitekit-spec at a21ae18 (D186): the include cap of 100 counts only related rows in the
  relation's scope. The demo already applied the scope in its query; `Included::many` documents
  the duty, and `Adapter::IncludeCapBeforeScope` proves the grown `access/include-scope` case
  catches a backend that caps first (XIT-383).
- Repin xitekit-spec at d957751 (D187): a reset with a wrong token for a pending email answers
  like one for an unknown email. The demo already gave one answer; `MailFault::PendingResetTold`
  proves the grown `access/sign-up-link` case catches a backend that tells a pending email
  apart (XIT-385).
- Repin xitekit-spec at 08c126a (D188): an Inertia partial reload with `include=` answers the
  props of a plain load and includes nothing. `table_query` already read `include=` only for a
  plain-JSON call; `Adapter::InertiaReadsInclude` proves the grown `access/include-scope` case
  catches a backend that reads it on a partial reload; `table_query` reads it
  under no `X-Inertia` header at all (XIT-387).
- Repin xitekit-spec at 28ce148 (D189): a full Inertia visit with `include=` answers the whole
  table page with no `included` anywhere. The demo already did; `Adapter::VisitReadsInclude`
  proves the grown case catches a backend that reads it on a full visit only (XIT-389).
- Repin xitekit-spec at 2c3c4ee (D190): a document request with `include=` reads nothing; the
  case declares the related item names as leaks of that step. The demo already did;
  `Adapter::DocumentReadsInclude` proves the leak scan of the HTML catches a backend that
  embeds them (XIT-392).
- Repin xitekit-spec at 0e239fa (D191, owner): a successful second-factor check clears the
  actor's failure count. `TwoFactor` now forgets the window count and the failures toward the
  next lockout on every accepted code (challenge, recovery code, `confirm`, `code`
  re-authentication); a lock in force and the lockouts already served stay, so the next
  lockout still lengthens (served lockouts are kept under a key of their own). Behaviour
  change: before, an accepted code gave back only its own attempt. The new required case
  `access/two-factor-shared-lock` passes; a demo control whose count survives a success fails
  it (XIT-394).
- Repin xitekit-spec at fc6494e (D192): `include=` names are trimmed of Unicode White_Space
  (U+00A0 and U+0085 included, U+FEFF kept). `read_includes` already trimmed with `str::trim`;
  `Adapter::AsciiTrimsInclude` proves the grown case catches an ASCII-only trim (XIT-396).
- Repin xitekit-spec at 11f91ac (D193): `included` holds related rows only for the parents of
  the answered page. `TableData` already refuses to serialize an entry that names no row;
  `Adapter::IncludeEveryParent` writes them into the JSON itself and fails the case (XIT-398).
- Repin xitekit-spec at a3c94f4 (D194): a to-one include answers the related row, or `null`
  when the record is outside the related scope exactly as when there is none. The demo now reads
  `belongs_to` includes (`Included::one`); `Adapter::ToOneUnscoped` proves the case catches a
  to-one read without the related scope (XIT-400).
- Repin xitekit-spec at 22b9544 (D195): `access/created-secret` loads a table over the created
  rows as plain JSON and as a full Inertia visit after the creates. The demo passes unchanged;
  `Adapter::SecretOnList` (a list showing each stored secret) fails it (XIT-411).
- Repin xitekit-spec at 945bb08 (D196): the auth case runner reads `headAs` and compares the
  challenge page visit's `props.xk.head` with the named login page visit's, `title` left out of
  both. The demo passes unchanged; a challenge page described after the account fails it
  (XIT-413).
- Repin xitekit-spec at d81a45e (D197): an Inertia submit of a form that creates a secret is
  `400` before the ability check and creates nothing. New `secret_save_refusal(&request)`
  answers that bare `400` to any client but plain JSON; call it before the ability check (a
  secret reaching `save_answer` on an Inertia visit is still a `500`, after the row exists). The
  demo's API key form uses it first (it failed such clients with `500` after the ability check);
  `Adapter::InertiaSavesSecret` (a save that redirects without showing the key) fails the case
  (XIT-415).
- Repin xitekit-spec at 147da59 (D198): `cell.v` is defined for `percent` (percent units),
  `time`, `boolean`, `email`, `uuid` (lowercase) and `id`, and `access/detail-blocks` lists each
  in a detail fields block. The demo builds them as their table cells (`Cell::new(..).format(..)`);
  `Adapter::PercentAsFraction` (a percent sent as a fraction of one) fails the case (XIT-417).
  Applications build these detail items as their table cells; the core does not check their
  `v` forms yet.
- Repin xitekit-spec at b2a792f (D199): the runner accepts `statusIn [200, 302, 303]` on a plain
  Inertia visit (a signed-in visit of a sign-in page) and compares only the status and the
  headers. The demo sends the actor home (`RedirectIfAuthenticated`) with the robots rule; a
  login page that refuses a signed-in visit fails the case (XIT-419).
- Repin xitekit-spec at 1f7787d (D200): `access/created-secret` visits the detail page of the
  writer's latest created row and of the peer's row after the creates (readonly gets a `404` for
  the former); the demo serves it from the stored columns, and a page titled with the stored key
  fails the case at both steps (XIT-421).
- Repin xitekit-spec at 70fd782 (D201): `access/child-handle` sends the child's edit save
  (`PUT {endpoint}/{key}`) with the live `create` handle, a forged one and without
  `X-Xitekit`. The demo serves the route through `resolve_parent(…, has_key: true, …)`, so a
  `create` handle gets the save's `422`; a resolved `edit` handle answers `404` until the edit
  ability is decided. Control `ChildEditSaveAsCreate` (XIT-423).
- Repin xitekit-spec at b559e61 (D202, a new rule): a child form's `edit` ref and handle need the
  child's edit ability (`child.editAbility`). The demo sends the `edit` ref only with it, refuses
  an `edit` handle in the parent check once the actor no longer holds it (`404` on loads and
  calls, the save's `422`), and serves the edit save `PUT {endpoint}/{key}` with it (`200`
  `updated`). Controls `ChildEditRefWithoutAbility` and `ChildEditWithoutAbility` (XIT-425).
- Repin xitekit-spec at 7a3f370 (D203): `access/child-handle` presents another actor's and an
  earlier login session's `edit` handle on the child's edit save, and moves every refused edit
  save to row 20. The demo passes unchanged: `resolve_parent` opens the handle with a key sealed
  to the actor and the login session, so both answer the save's `422`. The case cannot
  isolate the actor from the session (an `as` step runs in the other actor's own session), so
  the library test `the_edit_save_binds_the_edit_handle_to_its_actor_and_session` pins each
  alone on a `PUT` edit save (XIT-427).
- Repin xitekit-spec at 3a84861 (D204): `access/child-handle`, whose child declares no parent
  scoping (D73 item 6), pins the whole bodies of the child calls and requires the same body for
  the same request with a later live handle. The demo
  passes unchanged; control `ChildOptionsFromParent` (the options call lists the parent record)
  fails the case (XIT-429).
- Repin xitekit-spec at e413698 (D205): `child.scope` gives the child resource its own scope;
  an `edit` handle loading or saving a row outside it gets the bare `404`. The demo reads the
  child's rows through `child.scope` on the keyed load and the edit save (the update too, so
  nothing outside the scope is written); control `ChildEditUnscoped` fails at the load of the
  row the parent record itself points at, where the demo's own binding of the key to the parent
  value does not help (XIT-431).
- Repin xitekit-spec at 4c2c312 (D206): an `enum` cell carries the stored value in `v` and its
  declared label in `text` (`Cell::new(v).text(label).format(TextFormat::Enum)`); a masked one
  is the mask alone. The demo builds enum items of `access/detail-blocks` from the column's
  `labels`; control `EnumValueAsLabel` fails the case, and `EnumMaskedWithLabel` shows the
  library refuses a masked cell that carries `text` before it is sent (XIT-433).
- Repin xitekit-spec at 877e716 (D207): enum cells in table rows are checked. The demo table sends
  an enum cell as the stored value with its declared label (`Cell::new(v).text(label)`, the
  column carries the format) and the mask alone when masked; control `TableEnumWithoutLabel` fails
  `access/masked-sort-blocked`, and `TableEnumMaskedWithLabel` shows the library refuses a masked
  table cell that carries `text` (XIT-435).
- Repin xitekit-spec at 9de3e4a (D208): sorting, filtering and column searches on a masked
  column are checked on every table step, rows and totals included. The library already ignored
  them; control `SortsMasked` (a sort applied by the raw masked value, meta left sound) fails
  `access/masked-sort-blocked` at the new `tier` step (XIT-437).
- Repin xitekit-spec at c6fa0b6 (D209): a global search term listing or counting a row only a
  masked column matches fails the case. The library already searched only the actor's unmasked
  fields; control `SearchesMasked` (the term matched against the declared fields) fails
  `access/masked-sort-blocked` at the new `search` step (XIT-439).
- Repin xitekit-spec at 406d79d (D210): new required case `access/signed-media-cells`, signed
  URLs in table media cells. The demo signs each row's media per actor and login session with
  `SignedMedia` and sends the rows `no-store`; controls `CellsUnsigned`, `RowsStored` and
  `BlocksUnfiltered` (a cell for an actor without `media.see`) fail the case (XIT-441).
- Repin xitekit-spec at 036c64c (D211): new required case `access/signed-media-blocks`, signed
  URLs in detail media blocks. The demo signs a media block's items per actor and login session
  and sends the page through `SignedMedia::answer` (`no-store`); controls `BlocksUnsigned`,
  `SignedCacheable` and `BlocksUnfiltered` fail the case (XIT-443).
- Repin xitekit-spec at 1166d19 (D212): new required case `access/detail-sections`, the header
  status and meta and the values of a detail page in the sections layout. The demo builds a
  case's `detail.sections` as `DetailSection`s from the same column filter as fields blocks;
  controls `BlocksUnfiltered`, `HeaderUnfiltered` and `HeaderMaskedStatus` fail the case
  (XIT-445).
- Repin xitekit-spec at 2e84580 (D213): `access/created-secret` adds keyed loads of the secret
  form. The demo's secret form ignores the key (the unkeyed form); control `SecretOnKeyedLoad`
  (the latest key sent back on a keyed load) fails the case (XIT-447).
- Repin xitekit-spec at fb6377e (D214): a served `Range` on the media endpoint. New
  `media_range_answer` answers one satisfiable `bytes=<start>-<end>` with `206` and
  `Content-Range` (the whole file otherwise), after the access decision; the runner accepts
  `statusIn [200, 206]` with `file.range` (whole file without `Content-Range`, or the part with
  it). Controls `RangeSkipsAccess` and `RangeTellsSize` fail `access/media-access` (XIT-449).
- Repin xitekit-spec at 190ac35 (D215): sign-in through an external identity provider.
  Core: `AuthProvider` and `Form::providers` (only on `auth.login`), the preset
  `profile.social` (`auth::profile_social`, `profile_social_with_code`) with `SocialState`,
  `SocialProvider`, `SocialAction`, and the answer `SocialResponse`; every rule of the schema is
  checked when serialized and read (closed objects, unique ids, an `account` that is not digits
  only, a URL or a token, start hrefs without a query or fragment outside `/_xk/`). Adapter: new
  module `social` over laravel-rust's `auth::social`: `SocialAuth` (`start`, `callback`,
  `action` for link and unlink, `providers`, `state`, `settings_form`), the application's
  `SocialAccounts` (links keyed by `(provider, subject)` only), `SocialProviderConfig::google`
  (`prompt=select_account`, claim checks `check_claims`: `iss`, `aud`/`azp`, `exp`, `iat`,
  `sub`), a single-use flow record bound to the session (required under `social::fake()`
  too), one answer for every refusal, the found actor through `TwoFactor::sign_in`, link
  intents bound to the login session (by a keyed hash of the session id), throttles per
  address and failed callbacks per provider and address (every refusal counts), and
  `SocialAuth::forget_links` (`SocialAccounts::unlink_all`) for resets. `SocialAccounts::active`
  has no default. New `TwoFactor::end_other_sessions`: a session generation per actor that the
  guard requires of every session and remember-me cookie (the session that made it keeps its
  place even for a parallel request with the old cookie; a session holding a generation the
  store lost is signed out). `TwoFactorStore::session_generation` and `set_session_generation`
  keep it, by default in the cache: keep it in a column (behaviour to adopt). Link and unlink
  use it. Behaviour to adopt: route
  `/auth/{provider}/redirect` and `/callback`, set an absolute `GOOGLE_REDIRECT_URI`, keep the
  session cookie `SameSite=Lax`, store links with both unique keys, unlink in one locked
  transaction, call `forget_links` on a password reset and an administrator's two-factor
  reset. Telegram follows separately (its token endpoint needs HTTP Basic). Not yet: a
  `social.sign_in` event after a passed challenge (the challenge does not carry the provider)
  (XIT-404).
- Repin xitekit-spec at 932a065 (D216): a `Range` past the end of a media file. The runner
  accepts `statusIn [200, 416]` with such a `file.range`: the whole file, or `416` with no body,
  `Cache-Control: no-store` and `Content-Range: bytes */<size>`. `media_range_answer` already
  answered the whole file. Controls: `RangePastEnd416` passes; `RangePastEndBeforeAccess` (a
  `416` with the size before the access decision), `RangePastEndNoSize`, `RangePastEndWrongSize`,
  `RangePastEndWithBody`, `RangePastEndCacheable`, `RangePastEndCors` and `RangePastEndPart` (a
  `206`, reported as a status instead of a runner panic) fail `access/media-access` (XIT-451).
- Repin xitekit-spec at 9e3b1d7 (D217): a served `Range` on a signed media URL, and ranged
  refusals for every signed-URL check. New
  `signed_media_range_answer` (`media_range_answer` plus `Referrer-Policy: no-referrer`);
  `signed_media_answer` is that without a range. Call it only after `SignedMedia::verified`; in
  redirect mode a `Range` gets the same `302`. Controls: `SignedRangeNoReferrer` and
  `RangeWrongTotal`, `SignedRangeSkipsChecks` and `SignedRangePastEndBeforeVerify` (a `416`
  with the size before the signature) fail `access/signed-media`, `SignedRangeServedLocally` (the bytes instead of
  the `302`) fails `access/signed-media-redirect` (XIT-453).
- Repin xitekit-spec at ce44514 (D218): a reversed `Range` and one running past the end of a
  media file. `media_range_answer` (and `signed_media_range_answer`) now end a range whose end
  runs past the file at its last byte (`bytes=60-1000` of 70 bytes is `206` `bytes 60-69/70`;
  before, the whole file); a reversed range still gets the whole file. The runner accepts a
  reversed `file.range` with `statusIn [200, 416]` and clamps the `206` part of a tail range.
  Controls: `RangeTailUnclamped`, `RangeTail416`, `RangeReversedPart`, `RangeTailBeforeAccess`
  and `RangeReversedBeforeAccess` fail `access/media-access` (XIT-455).
- Repin xitekit-spec at db030ab (D219): the D218 range shapes on a signed media URL.
  `signed_media_range_answer` already served them as `media_range_answer`; the demo passes
  unchanged. Controls: `SignedRangeTailBeforeVerify` (a part before the signature check), and
  `RangeReversedPart` and `RangeTailUnclamped` fail `access/signed-media` too (XIT-457).
- Repin xitekit-spec at c6f8c07 (D220): suffix, open-ended and multi-range requests and
  `If-Range` on media. `media_range_answer` (and `signed_media_range_answer`) now serve an
  open-ended `bytes=<start>-` and a suffix `bytes=-<n>` as one part (`206`, the last `n` bytes,
  the whole file when `n` is larger); before, the whole file. A multi-range, a zero-byte
  suffix and a `Range` with `If-Range` still get the whole file. The runner checks `file.range`
  against the bytes a suffix or open-ended header computes to and refuses it under `If-Range`.
  Controls: `RangeIfRangeHonoured`, `RangeMultiFirstPart`, `RangeSuffixAsHead`,
  `RangeShapedBeforeAccess` and `MediaEtag` fail `access/media-access` (XIT-459).
- Repin xitekit-spec at b9d8ea5 (D221): the D220 forms on a signed media URL.
  `signed_media_range_answer` already answered them as `media_range_answer`; the demo passes
  unchanged. Controls: `SignedShapedBeforeVerify` (a suffix or open-ended part before the
  signature check), and `RangeIfRangeHonoured`, `RangeMultiFirstPart`, `RangeSuffixAsHead` and
  `MediaEtag` fail `access/signed-media` too (XIT-461).
- Repin xitekit-spec at 96b1e23 (D222): an Inertia sign-up in the mail case. The demo runs
  one sign-up path for JSON and Inertia submits and passes unchanged. Controls:
  `MailFault::InertiaNoMail` (no link for an Inertia sign-up) and `MailFault::InertiaSentHome`
  fail `access/sign-up-link`; signing in after a sign-up and a reusable link stay guarded by the
  path-independent controls of D107 and D158 (XIT-463).
- Repin xitekit-spec at 5f6748a (D223): a child's resolve and validate read a `key` in their body
  through the child scope, and only with an `edit` handle. The grown `access/child-handle` case
  caught the demo answering them without looking at the key; `child_call` now refuses a key
  outside the child scope, of no row, or sent with a `create` handle with the bare `404`.
  New `ParentContext::allows_key` (only an `edit` handle carries a child key); the
  `resolve_parent_call` docs and `docs/security.md` say what applications serving child forms
  do in their resolve and validate handlers. Control: `ChildCallKeyIgnored` (XIT-465).
- Repin xitekit-spec at bb85b00 (D224): a child's generate reads a `key` in its body through the
  child scope too. The grown `access/child-handle` case caught the demo serving a keyed generate
  for any row; `child_call` now checks the key on generate as on resolve and validate.
  Control: `ChildGenerateKeyIgnored` (XIT-467).
- Repin xitekit-spec at d5a4bc5 (D225): CSRF enforced in the access cases. The runner sends a `csrf` step
  with the session's cookies, `Sec-Fetch-Site: cross-site` and no token (`absent`) or the token
  `xitekit-wrong-csrf-token` in `X-XSRF-TOKEN` and `X-CSRF-TOKEN` (`wrong`), takes the answer's
  cookies as on any step, and accepts `419` empty or exactly `{message}`. The runner still sends
  no real token on other steps (laravel-rust accepts the test client's `Sec-Fetch-Site:
  same-origin`), so the positive control proves same-origin acceptance, not the token check. The demo passes unchanged
  (`SessionBeforeCsrf` keeps laravel-rust's `PreventRequestForgery`). Controls: `Adapter::XkWithoutCsrf`
  (`access/security-headers`) and the auth backend `LoginWithoutCsrf` (`access/two-factor-challenge`),
  each a `PreventRequestForgery` with `except` passed through `SessionBeforeCsrf::forgery`
  (XIT-469).
- Repin xitekit-spec at 21e8843 (D226): CSRF on the two-factor challenge, sign-up and reset submits. The
  demo passes unchanged. The controls now take the path that skips the check
  (`DemoOptions::csrf_except`, the auth backend `WithoutCsrf(path)`, `Mailing::without_csrf`):
  without CSRF on the challenge, sign-up or reset submit each fails its case (XIT-471).
- Repin xitekit-spec at 9ea1c43 (D227): CSRF on the forgot submit and the phone code request. The demo
  passes unchanged; `WithoutCsrf` now forwards the effects, sender and account hooks to `Demo`,
  and without CSRF on `_xk/auth/forgot-password` or `_xk/auth/login-code` the enumeration cases
  fail. The auth runner reads the sender fake right before and after each `csrf` step of a
  phone case: a refused step that recorded a code fails the case (control `CODE_BEFORE_CSRF`,
  with `FakeOtpSender::record_code`, new) (XIT-473).
- Repin xitekit-spec at 6c1bb00 (D228): a generic detail block `flow` and a chart kind
  `waterfall`. New `FlowBlock`, `FlowLane`, `FlowNode`, `FlowEdge`, `FlowValue`, `FlowDrawer`,
  `FlowState`, `FlowDirection` (a `DetailBlock::Flow`): a node gates with `.can(..)` /
  `.visible_if(..)`, a hidden node goes out with none of its edges and a lane left without a
  visible node is not sent; a graph with no visible node is left out; ids, lanes, edges, caps
  (200 nodes, 400 edges, 20 lanes, 1000 drawer rows) and link-or-drawer are checked when sent
  and read, and an edge naming no declared node fails. `ChartKind::Waterfall`,
  `ChartData::waterfall` with `WaterfallStep::{change, total}` (totals computed exactly),
  `ChartData::totals`, `Widget::waterfall`; totals are checked on every read, lazy answers
  included (XIT-491).
- Repin xitekit-spec at 5ca183d (D229): CSRF on a form save `PUT`. The demo passes unchanged
  (`PreventRequestForgery` refuses every method but `GET`, `HEAD` and `OPTIONS`, before the
  save ability); with `Adapter::XkWithoutCsrf` the grown `access/form-readonly` case fails
  (XIT-475).
- Repin xitekit-spec at bbc4ec2 (D230): CSRF on the sign-out. Behaviour change:
  `csrf_errors` now answers a `TokenMismatch` on an Inertia request (any `X-Inertia` header)
  with `419`, `X-CSRF-Error: token-mismatch` and `{message}` instead of the framework's HTML
  error page, as every refused CSRF step of the cases expects; it registers a renderer, so an
  application's own `errors.render::<TokenMismatch>` must come after `csrf_errors`. The demo
  keeps both sign-out endpoints under the CSRF check (tested); `Adapter::SignOutWithoutCsrf` proves the grown `access/security-headers` case
  catches a sign-out that skips it (XIT-477).
- Repin xitekit-spec at 0dbd6eb (D231): CSRF on the phone code submit. The demo passes
  unchanged; with `WithoutCsrf("_xk/auth/code")` the grown `access/phone-enumeration` case
  fails (XIT-479).
- Repin xitekit-spec at 3687574 (D232): CSRF on the code reset submit. The demo passes
  unchanged; with `WithoutCsrf("_xk/auth/reset-password")` the grown `access/phone-enumeration`
  case fails (XIT-481).
- Repin xitekit-spec at d23d015 (D233): a code page visited before any request redirects.
  `PhoneAuth::code_page` and `reset_page` already answered `303` without a pending request of
  their purpose; the demo control `CodePageUnrequested` (`DemoOptions::code_page_unrequested`)
  proves the grown `access/phone-enumeration` case catches a code page served unrequested
  (XIT-483).
- Repin xitekit-spec at 6dfa144 (D234): a wrong code after a phone sign-up answers alike for a taken and a new number; `PhoneAuth::verify` already keeps a shadow pending sign-up for a taken number. A test-only control that names the taken number fails `access/phone-enumeration` (XIT-485).
- Repin xitekit-spec at fdaece6 (D235): a repeated sign-up to one new number answers like the first while its sign-up is pending, held back by the resend interval. A test-only control that refuses the repeat fails `access/phone-enumeration` (XIT-487).
- **D236:** `password_changed(&Request)`: after a password change, end the login session's tokens and handles (`revoke_locked_states`) and clear the browser history, so the next page starts a fresh one (a password change is an actor change). The testing crate reads `auth.password`. Repin xitekit-spec at 07fb5db: the new required case `access/password-change` (XIT-489).
- Repin xitekit-spec at 7c3acc1 (D237): a Range on the signed URLs of table cells and detail blocks is refused for altered values, no session and a new session; the library already answers it through the signed media path. The test-only control `SignedRangeSkipsChecks` fails `access/signed-media-cells` and `access/signed-media-blocks` at `range-values` and `range-new-session`; it cannot serve a guest, so the session-less refusal has no control (XIT-501).
- Repin xitekit-spec at a66e348 (D238): a Range on a spliced, peer or expired signed URL of a table cell or detail block is a bare `404` with `Content-Range` absent; `SignedMedia::verified` already refuses all three, and the demo calls it before `signed_media_range_answer`. The test-only control `SignedRangeSkipsChecks` fails `access/signed-media-cells` and `access/signed-media-blocks` at `range-spliced`, `range-peer` and `range-expired` (XIT-503).
- Repin xitekit-spec at 8f9e770 (D239): the tail, reversed, suffix, open-ended, multi-range and `If-Range` forms on a live signed URL of an earlier login session or past its lifetime are each a bare `404` with `Content-Range` absent; `SignedMedia::verified` refuses them, and the demo calls it before `signed_media_range_answer`. The test-only controls `SignedRangeTailBeforeVerify` and `SignedShapedBeforeVerify` fail `access/signed-media` at the tail, suffix and open-ended steps, and `SignedRangeSkipsChecks` at every one of the twelve new steps (XIT-505).
- Repin xitekit-spec at 071dda2 (D240): ranges on a signed URL after a sign-out and after an access change (the ranged steps after losing see now come before the plain `signed-stripped`), and a range past the end on an earlier-session and an expired URL, are each a bare `404` with `Content-Range` absent; the demo resolves the session and re-checks the media's see and the record's scope (`examples/demo/src/tests_access/media.rs`, `show`) before `signed_media_range_answer`. A sample of test-only controls fails `access/signed-media`: `RangeSkipsAccess` (`range-stripped`, `range-tail-moved`, `range-multi-stripped`) and `SignedRangePastEndBeforeVerify`, whose 416 precedes both the signature and the access re-check (`range-past-new-session`, `range-past-expired`, `range-past-moved`, `range-past-stripped`). No control covers the signed-out steps (no demo adapter keeps a signed-out session) or `If-Range` after an access change (the demo drops a range under `If-Range`) (XIT-507).
- Telegram sign-in for D215 (`SocialProviderConfig::telegram`): this crate's own OpenID
  Connect client, since laravel-rust's drivers send the client secret in the body and Telegram's
  token endpoint takes HTTP Basic. Fixed endpoints at `oauth.telegram.org` (no discovery, no
  key URL from a token header), scopes `openid profile` only, state and the PKCE S256 verifier
  kept in the single-use flow record, the code exchanged with HTTP Basic (the secret never in
  the body), the ID token's signature checked against Telegram's JWKS (RS256 or ES256 only;
  `none`, HS*, EdDSA and a `crit` header refused; keys kept an hour, refetched at most once a
  minute for an unknown `kid`) before the D215 item 3 claims (`iss`
  `https://oauth.telegram.org`, `aud` the bot id). Two-factor is required for sign-in and
  linking. Signature and claim failures are refused as `RefusalReason::Claims` (Google's too).
  The callback compares `state` before it reads `error` and refuses repeated parameters;
  Telegram is off (`404`) without an absolute `TELEGRAM_REDIRECT_URI` (`https://`, `http://`
  only in `local`/`testing`). **Breaking:** `SocialProviderConfig::parameter` now panics, for
  every provider, on a parameter the flow sets itself or one that changes how the answer comes
  back (`scope`, `state`, `nonce`, `response_mode`, `redirect_uri`, ...; any case). Behaviour to
  adopt: set `TELEGRAM_CLIENT_ID` (the bot id), `TELEGRAM_CLIENT_SECRET` and an absolute
  `TELEGRAM_REDIRECT_URI` registered in BotFather; no `app.social().extend(..)` (XIT-406).

## [1.4.0] - 2026-12-11

The spec 1.3 set (D173–D184) released together. Development snapshots 1.4.0 to 1.14.0 in `main`
before this release were never tagged; this entry replaces them.

- Repin xitekit-spec 1.3.0 (`4313b3d`, D173–D184); `SPEC_VERSION` is `1.3.0`. Every required case
  of the 1.3 fixtures passes, and the optional `access/login-throttle` (README, Conformance).

### D173: two-factor counts, locks and the challenge document (XIT-357)

- Runner: a challenge submit with `jarFrom` (after the challenge's cap) is sent with the cookies
  from before the named submit, changes neither jar, and fails on a snapshot without a cookie
  other than `XSRF-TOKEN`; any other non-`GET` `jarFrom` in an `auth` case panics. The sign-in
  rotation check of D135 stays on page visits.
- **Behaviour to adopt.** For applications on `TwoFactor`, only the caching rule already in the
  README (Two-factor, Caching): `NoStore` outermost on the challenge page and endpoints, so the
  challenge page's full document load answers exactly `no-store` (`SecurityHeaders` alone gives
  `no-store, private`). `TwoFactor` already keeps the attempt count and the lock on the server,
  answers the lock's `429` with `Retry-After`, and accepts confirm codes one step either side;
  a new `enable` drops the earlier setup, so its codes are wrong codes of the pending one.
  Applications with their own two-factor code must do the same.

### D174: sign-in page head, robots and twin cookie names (XIT-359)

- Runner: D106 pair visits also compare `props.xk.head`; every `sameAs` pair (D106 submits and
  visits, D156 notifications twins, D172 device pairs) also compares
  `testing::cases::twin_cookie_names` of the two answers' `Set-Cookie` lines: each name, with
  `; cleared` when the line clears its cookie, sorted, duplicates kept (vectors
  `fixtures/cookies/twin-names`). A past `Expires` that only a lenient parser reads (dashes, a
  wrong weekday) still counts as cleared there.
- **Behaviour to adopt.** Applications send `X-Robots-Tag: noindex, nofollow` on every sign-in
  page, document loads included (`DocumentHead` does), the same head and the same cookie names,
  set or cleared, whatever the account; they renew the session and CSRF cookies on every refused
  login whatever the session's state (laravel-rust's session and `XSRF-TOKEN` cookies do, unless
  `PreventRequestForgery` runs `origin_only`) and
  never clear a remember-device cookie on a refused password (`TwoFactor` does not).

### D175: an activity block that becomes unseen (XIT-361)

- Runner: `sameAs` goes in `detail` cases too, on a `GET` of an unknown activity block whose
  twin is an earlier call of another block of the same record with the same query and headers
  (the twin may carry `becomes`); the two answers are compared like notifications twins (status,
  headers as D159, `twin_cookie_names`, body bytes); both expect `404`, each known call has one
  twin, and only pair steps of a detail case join the D159 request-id freshness check.
- Demo controls: a cursor trusted after its block became unseen, and an unseen block's `404`
  with one header more than an unknown block's, both fail `access/detail-activity`.
- **Behaviour to adopt.** Check the block's `see` on every activity call whatever its cursor
  (`activity_paging` seals the cursor to the block, but only the application knows the `see`),
  and answer an unseen and an unknown block from one path (`bare_refusal(404)`).

### D176: media refusals pin `no-store` (XIT-363)

- **Behaviour to adopt.** Answer every refusal of the media endpoint (unknown id, outside the
  scope, without `see`, without a session; `GET`, `HEAD` and `Range`) with the bare `404` and
  `Cache-Control: no-store`, and check the session before any range handling. The demo's
  media route does both.

### D177: the two-factor challenge page's title and `X-Robots-Tag` on redirects from sign-in pages (XIT-365)

- The runner reads the expected key `pageTitle`: each source of the page's own title
  (`props.xk.head.title`, the last title of `props.xk.page.breadcrumbs`, of
  `props.schema.breadcrumbs` and of `props.schema.page.breadcrumbs`, `props.schema.title`)
  that is non-empty after `head_text` must equal it; a page without one conforms. A control
  (`a_challenge_page_titled_after_the_account_fails_d177`) titles the challenge page after the
  account and fails the case.
- **Behaviour to adopt.** Give the two-factor challenge page no title of its own, or the preset
  title, and keep its application name, template and description the same as on the other
  sign-in pages;
  send `X-Robots-Tag` on every answer of a sign-in page, redirects included (`DocumentHead`
  does). The demo needed no change.

### D178: the login submit limit as an optional case (XIT-367)

- The runner reads `input.json` `auth.loginThrottle` into `AuthFlow::login_throttle`
  (`FlowLoginThrottle { max_attempts, decay_seconds }`); a backend's test adapter sets its login
  limit from it. A case that declares it lifts no limit.
- The demo's login limit is `DemoOptions::login_limit` (default 5 a minute per email and IP),
  taken atomically before the password (`rate_limit::attempt`, no longer `check` then `hit`),
  so parallel guesses cannot pass one check together. Controls: a login that checks the
  password before the limit fails the case, and so does a limit other than the declared one.
- **Behaviour to adopt.** None required by the spec. Applications with a login limit: take an
  attempt atomically before the password, so a locked email refuses the correct one too and
  parallel requests cannot all pass one check; never count refused attempts; clear it on a
  sign-in; keep it on the server (never in the session).

### D179: every refusal cause on every child call (XIT-369)

- Controls: a child call (options, resolve, validate, generate, upload) that checks the handle's
  seal but not the parent again fails the case, and so does one that re-checks the parent form's
  abilities but not the parent record's scope.
- **Behaviour to adopt.** Applications: resolve every child call through
  `resolve_parent_call` with the same parent re-check as the load, count refused handles toward
  the throttle, and load the edited child by `key` through the child's scope, a key with no row
  being the bare `404` (the demo reaches only the row the parent points at).

### D180: a created secret after a replayed create and in a new login session (XIT-371)

- Control: a key that is a digest of the submitted body (so a replayed create gets it again)
  fails the case.
- **Behaviour to adopt.** Applications: generate every secret afresh on each create, whatever the
  body, and never answer it again in any login session.

### D181: money and phone columns in a detail fields block (XIT-373)

- The demo's detail fields blocks build a money or phone item as the table cell of its column
  (`Cell::money` with `formatted`, the phone cell), reading the column's `source`; masked items
  stay `Cell::masked`, empty ones `Cell::null()`. Control: plain-text items fail the case.
- **Behaviour to adopt.** Applications: build a detail item's value with the same cell builder
  as the table column, masked first, and an empty one as `{v: null}` without `format`.

### D182: date, datetime and number columns in a detail fields block (XIT-375)

- The demo's detail fields blocks build a date, datetime or number item as the table cell of its
  column: `format` set and the canonical value in `v` (a number through `Decimal`, so a whole
  number is a JSON number and a fraction its decimal string); masked items stay `Cell::masked`,
  empty ones `Cell::null()`. The plain-text control now covers these formats too.
- **Behaviour to adopt.** Applications: build date, datetime and number detail items with the
  same cell builder as the table column, `format` included.

### D183: the detail header `status` and `meta` (XIT-377)

- The demo builds header `meta` items with the same item builder as its fields blocks (hidden
  columns left out, masked ones masked, formats as D181 and D182) and the `status` badge from the
  reached record only behind its `see` and the column's. Control: a status that ignores its
  `see` fails the case.
- **Behaviour to adopt.** Applications: gate `Detail::status` with `status_can` (or
  `status_visible_if`) and the column's visibility (the demo checks `see` itself), and build
  `meta` items like the record's other items; `meta` is left out when no item is left.

### D184: bracketed include forms and a masked empty related cell (XIT-379)

- The demo passes the grown `access/include-scope` unchanged: it reads only the plain `include`
  parameter and sends an empty masked related cell as `{v: null}`.
- **Behaviour to adopt.** Applications: read only `include`, never `include[]` or
  `include[name]`, and mask related cells with the same cell builder as table cells.

## [1.3.0] - 2026-12-10

### Spec 1.2.0 (XIT-355)

- Repin xitekit-spec 1.2.0 (`33389fe`, D172, remember-device validity, actor binding and
  revocations); `SPEC_VERSION` is `1.2.0`. Every required case of the 1.2 fixtures passes
  (README, Conformance).
- Runner: a `deviceOf` step earns the named other actor's remember-device cookie in a jar of
  its own (its password, then its TOTP code with `remember_device`), signs that actor in from a
  fresh jar holding only the cookie and requires the skip, then sends the step with the cookie
  in place of the running actor's. An `account` step calls the new
  `CaseBackend::change_account(actor, &AccountChange)` after its restart
  (`AccountChange::Password(new)`, `AccountChange::OtherSessions`; non-exhaustive, the default
  panics), and a new password joins the case's leak values. A `sameAs` device pair (a
  wrong-password login sent with a token in the jar, twin sent before any token) compares the
  whole answers; it carries no `deviceOf`, `account` or `jarFrom`.
- **Behaviour to adopt.** Bind the remember-device token to its actor, answer a wrong password
  the same with or without a token (valid or revoked), and revoke every token on a password
  change and on "log out other sessions": call `TwoFactor::revoke_devices(&user,
  DeviceRevocation::PasswordChanged)` (or `PasswordReplaced`) and `revoke_devices(&user,
  DeviceRevocation::OtherSessionsEnded)` from those paths. Case backends implement
  `change_account` through the application's own paths (the demo shares
  `pages::password_changed` with its password form; it has no "log out other sessions" page,
  so its backend makes that page's revocation).

## [1.2.0] - 2026-12-09

### Spec 1.1.0 (XIT-352)

- Repin xitekit-spec 1.1.0 (`83eedf3`, D168–D171, the first 1.1 batch); `SPEC_VERSION` is
  `1.1.0`. Every required case of the 1.1 fixtures passes (README, Conformance).
- New `SessionBeforeCsrf` (D169): replaces laravel-rust's `PreventRequestForgery` in the `web`
  group (`SessionBeforeCsrf::under("/_xk/").install(web)`, first in the group). A plain-JSON
  call under the prefix that needs a signed-in actor answers `401 {"message":
  "Unauthenticated."}` without one, before CSRF; guest endpoints under `{prefix}/auth/` (and
  `guest(..)` prefixes), Inertia visits, form posts and paths outside the prefix keep CSRF
  first. A call that passes the session check still needs its token. `session_key(..)` reads
  "signed in" from a session key for apps without laravel-rust auth (or with several guards).
  `install` removes the group's own `PreventRequestForgery`: pass a customised one through
  `.forgery(..)`. Every guest endpoint under the prefix outside `{prefix}/auth/` needs
  `.guest(prefix)`, else a guest's plain-JSON call to it answers `401`.
- Runner: an `anonymous` step carries no CSRF token either (`Sec-Fetch-Site: cross-site`, D169);
  `statusIn` also goes on a `POST` with `Origin: null` (D169); `notifications.page` is read
  (D170). `testing::unclamped_signed_media` builds the D171 negative control (a signer past
  the clamp, for conformance suites only); `SignedMedia::minutes` already clamped to 15.
- **Behaviour to adopt.** Install `SessionBeforeCsrf` first in the `web` group (D169), with
  `.guest(..)` for every guest endpoint under `/_xk/` outside `/_xk/auth/`; keep
  `Authenticate` on every app page with a server-side session driver (not the cookie driver,
  whose replayed cookie stays signed in), so a page of an ended session is the bare `302` to
  the sign-in page with the security headers (D168); share `props.xk.notifications` through
  `notification_channel` with the same actor key the channel authorization checks (D170);
  configure `SignedMedia::minutes` with any lifetime, it serves at most 15 minutes (D171).

## [1.1.0] - 2026-12-09

### laravel-rust 0.3 (XIT-329)

- **Breaking for applications on 1.0.0.** `xitekit-laravel-rust` requires `laravel-rust` 0.3
  (was 0.2). Its public API names laravel-rust types (`Request`, `laravel::Error`,
  `inertia::Page`, `Errors`, the database `Row` in `ModelOptions`, `TestDatabase`), so an
  application moves to laravel-rust 0.3 together with this release: its own `Cargo.toml`
  requirement and laravel-rust's upgrade guide (`laravel::db::Any*` became `Connection`,
  `Transaction`, `Row`, `db::sqlx` is gone, migrations take `&mut Transaction<'_>`). Released
  as the minor 1.1.0 (not 2.0.0) by the owner's choice (2026-12-09); an application that stays on laravel-rust 0.2
  pins `xitekit-laravel-rust = "=1.0.0"`.
- The adapter and the demo use `laravel::db::Row`, `Transaction` and `AssertSqlSafe` instead of
  the removed `AnyRow`, `AnyTransaction` and `db::sqlx::AssertSqlSafe`.
- The spatie bridges require the releases on laravel-rust 0.3: `spatie-laravel-permission`
  0.1.5, `spatie-laravel-medialibrary` 0.1.8, `spatie-laravel-translatable` 0.1.5,
  `spatie-laravel-tags` 0.1.4.
- **Behaviour to adopt.** laravel-rust 0.3 answers a missing or stale CSRF token with `403` and
  `X-CSRF-Error: token-mismatch`; the contract says `419`, which a renderer hands to session
  expiry (a `403` reads as a refused ability). Register `xitekit_laravel_rust::csrf_errors` in
  `with_errors` (anywhere: it sets a status): it answers `419` with the framework's JSON
  `message` and header (an HTML answer reads "419 Error", since 0.3 dropped `Page Expired`).
  The demo does (`docs/laravel-rust-gaps.md`, gap 22).
- **Behaviour to adopt (MySQL).** laravel-rust 0.3's MySQL driver counts changed rows, not
  matched ones (as PHP's PDO; sqlx counted matched rows): an `update` that writes the values a
  row already holds returns 0. An optimistic-lock save (D67) that reads 0 as a conflict then
  refuses a save that changed nothing. The demo's form save checks the row is still at the
  lock before calling 0 a conflict (gap 23).

### Facade crate `xitekit` (XIT-328)

- New workspace member `crates/xitekit`, published as `xitekit` (the name held the placeholder
  `0.0.0`): `pub use xitekit_core::*`, and with the feature `laravel-rust` the adapter as
  `xitekit::laravel_rust` (a module, not a glob: the core and the adapter share module names
  such as `scope`, `options` and `upload`). No code of its own; docs.rs builds it with every
  feature.
- The workspace dependency `xitekit-laravel-rust` names its exact version (`=1.1.0`), as
  `xitekit-core` does, so the facade is publishable. The workspace is 1.1.0: the facade
  cannot be 1.0.0 (`v1.0.0` was tagged without it), and with laravel-rust 0.3 the release is a
  minor one.
- README and `docs/consumer-setup.md` lead with `cargo add xitekit`, then the crates on their
  own, then git.

### Release workflow (XIT-328)

- `.github/workflows/release.yml` publishes `xitekit-core`, then `xitekit-laravel-rust`, to
  crates.io when a `v*` tag is pushed: a `check` job (tag = workspace version, exact
  `xitekit-core` requirement, dated CHANGELOG heading through `scripts/check-release.sh`,
  package contents, `cargo publish --workspace --dry-run`) and a `publish` job in the
  `crates-io` environment that waits for the owner's approval and uses crates.io trusted
  publishing (OIDC, a 30-minute token, no stored secret). A version already on crates.io is
  skipped. `v1.0.0` predates the workflow: 1.0.0 is published by hand (`docs/release.md`).
  From 1.1.0 it publishes `xitekit-core`, `xitekit-laravel-rust`, then `xitekit`, waiting for
  each in the index (`scripts/wait-for-index.sh`).

## [1.0.0] - 2026-12-09

The first stable release of `xitekit-core` and `xitekit-laravel-rust`, conforming to
xitekit-spec 1.0 (every required case passes in the demo). The crates are publishable on
crates.io; the demo stays unpublished. Later versions follow semver independently of the spec;
the README conformance table maps each one to the spec 1.x minor it conforms to.

### CI in containers (XIT-312)

- Every CI job runs in a Docker container pinned by digest (`rust:1.99-bookworm`), the
  database jobs against `postgres:17` and `mysql:8.4` service containers pinned the same way;
  `scripts/ci-tools.sh` installs ripgrep, jq, cargo-deny and gitleaks inside the container
  from sha256-checked release binaries. The runner host needs only Docker (`docs/ci.md`).

### Spec 1.0.0 (XIT-312)

- Spec repinned to `1.0.0` (`996c87f`): the cases and schemas of `0.8.0-alpha.24` with the
  stable version in `SPEC_VERSION` and every schema `$id`, and the `access/dashboard-widgets`
  description corrected to `no-store` (D167, as the adapter already answers);
  `xitekit_core::SPEC_VERSION` is `1.0.0`. The demo passes every required case, so `main`
  conforms to spec 1.0.

### The frozen 1.0 set of access cases (XIT-312)

- Spec repinned to `0.8.0-alpha.24` (D162–D167: `signOut`, `HEAD` media steps, `anonymous`
  media steps, `detail.blocks`, media cells, grown child forms; the required cases
  `access/detail-blocks`, `access/media-cells` and `access/child-depth`).
- Adapter: **behaviour change**: `signed_out` answers every visit `303` to the sign-in page
  (D162) instead of the `409` full load; the page after it still clears the history. The
  target must be an Inertia route. `Clear-Site-Data: "cache"` covers HTTP caches only: the
  renderer drops its own client caches and channel subscriptions, and the D162 refusals of
  the ended session's channels and signed URLs need a server-side session store.
- Adapter: **behaviour change**: `chart_answer`, `stat_answer`, `list_answer` and
  `progress_answer` answer exactly `Cache-Control: no-store` (D167); `refresh` no longer sets
  a private `max-age`.
- Adapter: `DocumentHead` marks every redirect and error that is not a page `noindex,
  nofollow` (D163) unless the app set `X-Robots-Tag` itself; `MediaRedirect::answer` redirects `HEAD` as `GET` (D164);
  `resolve_parent_call` accepts a field's `create` or `edit` handle on a child form's
  options, resolve, validate, generate and upload calls (D166); the handle authorizes the
  parent side only, so a keyed call still reaches the child record through its own scope.
- Adapter: `ScopedUnique` now needs the `model-options` feature (it reads the database), and
  the crate builds again without features.
- Testing: the runner sends `HEAD` steps, `jarFrom` steps after a sign-out (refused, never
  `2xx`), `anonymous` media endpoint steps and `statusIn` on a foreign-origin `POST`, fails a
  CSP nonce two answers share, and follows the amended D160 item 3 (containment from four
  characters; the divergence note is gone).
- Demo: passes the frozen set, with controls for each new rule.

### Cursor and idle-session lifetimes in the access cases (XIT-313)

- Spec repinned to `0.8.0-alpha.23` (D161: `detail.cursorMinutes`, `palette.cursorMinutes`,
  `idleSession`, the required case `access/idle-session`; `detail-activity` and
  `palette-scope` grown).
- Adapter: `CursorLifetime` (1 to 1440 minutes, default 60); activity and palette cursors
  carry their issue time under the MAC and open only within it (`ActivityPaging::
  cursor_lifetime`, `palette_request_within`). **Breaking:** cursors sealed before this
  release no longer open (they end the list, as an expired one does).
- Adapter: **behaviour change**: `IdleTimeout` answers an ended session's Inertia visit with
  a redirect to the login page (`302`, `303` after a write) and `Clear-Site-Data: "cache"`,
  clearing the history on the next page, instead of the `409` full load (D161). The login
  page must be an Inertia route. Activity and palette cursors accept an issue time up to
  `CLOCK_SKEW_SECONDS` (30) ahead, for servers whose clocks differ.
- Adapter: `TwoFactor::revoke_devices(user, DeviceRevocation)` for a password change or reset,
  "log out other sessions" and an administrator's reset (`PasswordChanged` also lifts the
  lockout, only for a change that proved the actor; `PasswordReplaced` keeps it);
  `DeviceTokenHash::of` is public; `ScopedUnique` checks a `unique`
  rule over the actor's scope only. Both carry SEC-5 compensating tests.
- Testing: in an `idleSession` case the jar keeps a cookie that a line clears, so only the
  server can end the session; `AuthCase::lifts_submit_limits` (enumeration pairs or recorded
  mail, D161 item 3) replaces the demo's own mail-case workaround.
- Demo: passes `access/idle-session` with `IdleTimeout` (refreshing widget URLs passive) and
  the grown cursor cases; controls fail them for cursors that never expire, no idle sign-out
  and widget loads that extend the session.

### A created secret in the access cases (XIT-312)

- Spec repinned to `0.8.0-alpha.22` (D160: form `secret` in case inputs and the required case
  `access/created-secret`).
- Testing: a value captured from `/secret/value` is a leak value of later answers whatever its
  length, and fails when it is not a string, is shorter than `MIN_CREATED_SECRET` (16), sits
  in a header of its own answer, comes without `/model/key`, equals an earlier created secret
  of the case or holds one another with it, or holds a submitted value or the created key
  (ASCII case ignored, containment from four characters, the leak-value floor);
  `secret_capture_problems` is public for backends' own tests.
- Demo: the `api-keys.create` form answers a bare `403` without `keys.create` on the load and
  every create, `422` for a blank name, and a hashed, random key once through `save_answer`;
  a client that is not JSON fails before a key is made; controls fail the case for a storable
  answer, a key sent back on a load or in a `422`, a create for readonly, a reused key and a
  key built from the name.

### Fresh request ids and CSP nonces in read twins (XIT-312)

- Spec repinned to `0.8.0-alpha.21` (D159 amends the D156 twin comparison).
- Testing: read twins (and the refused-read and `404` groups) compare header lines per name,
  names case-insensitively and values trimmed, the order across names free. `X-Request-Id`
  and `X-Trace-Id` pass only as one fresh value each, 1 to 128 characters of
  `[A-Za-z0-9._:-]`, of the same length and skeleton in both answers (or absent from both); a
  CSP `'nonce-…'` source passes against a nonce of the same length at the same position. The
  runner's D156 divergence (dropping `X-Request-Id`, every nonce) ends: an equal or misshapen
  id, a duplicate line, a nonce of another length, prefix or padding, or a nonce outside a
  source list now fails, and so does a request id that two compared answers share. The
  refused-read and `404` groups compare the same way. Other per-request headers stay compared.
- Demo: a control fails the notifications case with a request id whose shape tells owned ids.

### Recorded mail and the sign-up link in the access cases (XIT-313)

- Spec repinned to `0.8.0-alpha.20` (D158: `effects.mail`, `auth.register.linkMinutes` and the
  required case `access/sign-up-link`).
- Adapter: `mail_link(local)` builds a mailed link from `APP_URL`, never the request's host;
  `link_page_answer(response)` answers the page a link opens with exactly
  `Cache-Control: no-store` and `Referrer-Policy: no-referrer`.
- Testing: `CaseBackend::sent_mail` (`SentMail`, `MailPurpose`) reports the mail fake. In a case
  with `effects.mail` the runner compares each step's mails, captures each link as a
  `localHref`, fails a link off the backend's origin and any answer that carries a mailed link
  or a link page's token, and compares sign-up and reset-request answers whole. `RegisterFlow`
  gains `link_minutes`; a mail case no longer needs `effects.db`.
- Demo: sign-up and reset requests mail one link (`AccountLink`) to `/reset-password/{token}?email=`;
  a pending sign-up finishes there with the latest link only, once, for its email and within
  `linkMinutes`, taking the password entered there and the latest name; no reset mail for a
  pending email; reset tokens expire after an hour; a mail that fails to send is logged, never
  answered; an invalid reset input returns to the link page with its email. Controls fail the case for links from the
  forwarded host, replaced links that still work, links without expiry, a reset mail for a
  pending email and an answer that repeats the link.

### Activity block re-checks in the access case (XIT-312)

- Spec repinned to `0.8.0-alpha.19` (D157: `access/detail-activity` gains the page ability
  `items.view`, a second block `notes` behind `items.notes.view` and the actor `outsider`).
- Adapter: new `bare_refusal(status)`: an empty body, no `Content-Type` and `Cache-Control:
  no-store`. **Breaking** (behaviour): `ActivityPaging::answer` answers a hidden block with
  `Ok(bare_refusal(404))` instead of the `{message}` error; answer an unknown block the same.
- Testing: in a detail case that declares `detail.ability`, every `403` and `404` must be bare.
- Demo: the detail page and every activity call check the page ability (bare `403`, before the
  record), then the record (bare `404`), then the block's `see` (bare `404`, like an unknown
  block); one route serves every block under the activity prefix. Controls fail the case for
  the ability after the record, a block served without its `see`, a cursor of another block,
  a refusal with a body and an unknown block answered with one.

### Notifications pages and one 404 in the access case (XIT-312)

- Spec repinned to `0.8.0-alpha.18` (D156: `access/notifications-scope` pages two rows at a
  time, refuses malformed pages and pairs the unknown-id read with another actor's).
- Core: `notifications_page(query)` reads `GET /_xk/notifications?page=`: `1` without `page`,
  else a decimal from 1 without leading zeros (percent-decoded); `None` for `0`, `02`, `-1`,
  `two`, an empty or a repeated `page`. Adapter: `notifications_page(&request)` answers those
  with a bare `400`.
- Testing: `CaseNotifications::per_page` (`notifications.perPage`). In a notifications case a
  `sameAs` read must answer what its twin answered: status, headers but `Date`, `Set-Cookie` and
  `X-Request-Id` (CSP nonces written alike), and body bytes. `sameAs` there
  goes only on a read of another id than its earlier twin's.
- Demo: the inbox pages with `perPage`, counts unread over every own row and sends the menu
  badges on every page; controls fail the case for a loosely read page, a page off by one row
  and a per-request value in a refused read.

### Two-factor setup with the server's own secret in the access cases (XIT-313)

- Spec repinned to `0.8.0-alpha.17` (D155: request `factor.uri`; new required case
  `access/two-factor-setup`).
- Testing: a `totp` factor with `uri` names a value captured from `/setup/otpauthUri`; the
  runner replaces every body value that is exactly `TOTP` with the RFC 6238 code of that
  URI's secret (its `algorithm` and `digits`) at step `floor(time / 30) + offset`. The step
  fails when the name was never captured from `/setup/otpauthUri` (no `vars` fallback), the
  URI's `secret` differs from `/setup/secret` of the same answer or is not base32, it names a
  `period` other than 30, an unknown `algorithm` or `digits` other than 6 and 8, or the body
  holds no marker.
- Two-factor: a pending setup now also ends at the actor's next sign-in in any session
  (`TwoFactor::sign_in` and the challenge mark each sign-in; `confirm` answers `409` for a
  setup issued before the latest one). Setups pending across an upgrade answer `409` once.
- Demo: passes `access/two-factor-setup`; controls fail the case for a URI that was never
  captured and for the code of a replaced setup.

### Upload caps, twin form and list values in the access case (XIT-312)

- Spec repinned to `0.8.0-alpha.16` (D154: `access/upload-token` gains `photo.maxSize`, a twin
  form, a capped `multiple` gallery with stored media and a hidden `contract` field).
- Adapter: `Uploads::max_pending(most)` sets the pending cap per actor, login session, form
  and field (at most `MAX_PENDING_UPLOADS`, the default).
- Demo: file fields read `maxSize`, `multiple` and `maxFiles`; uploads use the field's
  `maxPending`; the twin form's uploads are bound to the twin's own id; a save offers the
  record's own stored media of the field as the only keepable ids. Controls fail the case
  for an uncapped field and for kept ids of any record or field.

### A change of the running actor's access in the access cases (XIT-313)

- Spec repinned to `0.8.0-alpha.15` (D153: request step key `becomes`; profiles `moved`,
  `kept` and a lost-ability one in `access/dashboard-widgets`, `signed-media`,
  `signed-media-redirect`, `child-handle` and `search-engine-scope`).
- Testing: new `ResourceCaseBackend::change_access(app, case, actor, profile)` (default
  panics). `run_resource_case` calls it before a `becomes` step; the running actor keeps its
  login session, cookies and CSRF token. A `becomes` in an `auth` case, naming a running
  actor or one `as` steps send as, or with `as`, `restart`, `at`, `jarFrom`, `tamper`,
  `queryFrom`, `anonymous`, `factor` or `sameAs` breaks the case.
- Demo: the case application reads the actor's access from a user store on every request
  (no session copy); `change_access` writes that store only. Runner self-tests change the
  admin's access to the manager's and the viewer's in one session; controls fail the cases
  for access kept from sign-in and for a change left unapplied.

### Engine-backed options in the access case (XIT-312)

- Spec repinned to `0.8.0-alpha.14` (D152: `access/search-engine-scope` gains a form whose
  `related_id` picker searches through the engine).
- Adapter: `ModelOptions::engine_hits(keys)` backs a non-empty term with the engine's
  candidates: only those whose current row is inside the source's scope are offered,
  labelled from the row; no or a blank term stays the SQL list.
- Testing: `CaseSource::engine` reads `source.engine`.
- Demo: the picker asks its engine for the label only, in the actor's scope attributes, and
  answers through `engine_hits`. Controls fail the case for candidates answered without the
  scope re-check and for a picker matching every indexed field.

### Values obtained by another actor in the access cases (XIT-313)

- Spec repinned to `0.8.0-alpha.13` (D151: request step key `as`; a `peer` actor in
  `access/upload-token`, `child-handle`, `action-per-row-policy`, `signed-media`,
  `signed-media-redirect`, `detail-activity` and `palette-scope`).
- Testing: `run_resource_case` sends an `as` step as that other actor of `actor.json` in a
  login session of its own (`ResourceCaseBackend::sign_in` before its first `as` step, its own
  cookie jar, never restarted, set up afresh for each running actor, at the current case
  time). Its captures go into the running actor's placeholder store; a step that would send
  the `vars` fallback of such a name fails; its answer skips the leak scan and the
  same-bytes refusal groups. An `as` step in an `auth` case, naming a running actor, with a
  name both it and the running actor capture, or with `restart`, `at`, `jarFrom`, `tamper`,
  `queryFrom`, `anonymous`, `factor` or `sameAs` breaks the case up front; an unknown actor
  breaks it at the step. A sign-in that gives no session cookie of its own fails the step.
  Runner self-tests in the demo send a value a manager `as` step captured and refuse the
  fallback when it captured nothing.
- Demo: passes the grown cases with no backend change (tokens, handles, run ids, signed URLs
  and cursors were already bound to the actor and login session).

### Options dependency values in the access case (XIT-312)

- Spec repinned to `0.8.0-alpha.12` (D150: `access/options-scope` grows `same_status_id` and
  `same_code_id` pickers over a readonly `status` select and a hidden `internal_code`).
- Core: `OptionsRequest::for_field(&form, field, record)` gives the request to answer a
  field's options with: only its own dependencies, a `select` value only when offered, a
  seen readonly one from the record when a key reached one, an unseen one never.
  `values_for_options` now also drops a value its `select` dependency does not offer
  (behaviour change: such a value used to pass through).
- Testing: `CaseSource::filter` reads `source.filter`.
- Demo: options filter by `source.filter` through `ModelOptions::depends_on` on the request
  `for_field` returns. Controls fail the case for ignored dependencies and sent values
  trusted as they came.

### Options search and record key in the access case (XIT-312)

- Spec repinned to `0.8.0-alpha.11` (D149: `access/options-scope` grows `search`, `key`, a
  `viewer` without the form ability and a `replacement_id` picker).
- Testing: `CaseSource::exclude_self` reads `source.excludeSelf`.
- Demo: options search the label column only and, under `excludeSelf`, leave the record the
  key reached out with the existing `ModelOptions::exclude`. Controls fail the case for an
  ignored search, a search of a hidden column, the record kept under `excludeSelf` and the
  ability checked before the key. `ModelOptions::exclude` docs: a tree needs
  `exclude_subtree` to leave the record out entirely. The D126 runner
  tests keep playing the D101 steps only.

### Real palette cursors in the access case (XIT-312)

- Spec repinned to `0.8.0-alpha.10` (D148: `access/palette-scope` pages with real cursors).
- Testing: `CasePalette::page_size` reads `palette.pageSize` (1 to 50).
- Demo: palette modules answer `pageSize` results and, when more remain inside the scope, a
  cursor sealed by `PaletteSearch::next_page` holding the last key; a next page runs the
  scoped, unmasked search again after that key. Controls fail the case for an ignored
  `pageSize`, a cursor counted over rows outside the scope, a next page not scoped again and
  a next page matching masked columns. Servers adopt the same paging (D148).

### Owner re-check on every owner-scoped form call (XIT-312)

- Spec repinned to `0.8.0-alpha.9` (D147: the required case `access/owner-form-calls`).
- Demo: the dashboard's owner-scoped invitation form serves options, resolve, validate,
  generate, upload and the save under `<base>/<owner>`, each through the load's owner check
  (bare `404` for an owner out of scope, unknown or not canonical, then bare `403`, then the
  body); the save inserts into `owner.store` with the owner from the path and answers exactly
  `{status: "created"}`. Controls fail the case for an owner checked on the load only (on each
  of the six calls), an owner taken from the saved values and a non-canonical owner id; the
  existing `AbilityFirst` control fails it too. Behaviour to adopt.

### Generator 422 and scoped uniqueness suffix (XIT-312)

- Spec repinned to `0.8.0-alpha.8` (D146: `access/generate-scope` grows an editor, blank
  calls and a unique generator).
- Core: `GenerateRequest::input(&form, &values, from)` reads the generator's input only from
  a field the actor sees in clear (sent when the save writes it, stored otherwise) and gives
  a `422` under it with `"{label} is required."` when it is missing, blank or not seen; `unique_value(base, taken)` adds the
  first free `-2`, `-3` suffix.
- Adapter: `generate_invalid(input, &errors)` answers that `422` as exactly `{errors}`,
  `no-store`.
- Demo: the case adapter counts taken values only on rows inside the actor's scope, the
  record left out. Controls fail the case for a blank call answered `200`, a suffix over
  hidden rows and a suffix counting the record's own value. Behaviour to adopt.

### Relation lists and single relations in the access cases (XIT-312)

- Spec repinned to `0.8.0-alpha.7` (D145: `access/relation-counts` grows a many relation and
  a single relation).
- Demo: a many relation lists the first `limit` related rows inside the relation's scope by
  key (`CellItem` with `id`, and `href` for actors with `item.see`), counts the rest in
  `more`, and links the related table in list form (`filter[x][]=`) with each defaulted
  filter sent blank, on every row. A single relation is `{id, v, href?}` only when the
  related record is inside the actor's scope, and no cell at all otherwise. Controls fail
  the case for a neutral cell on a hidden relation and a link without its list form.
- Docs: `Cell::relation` and `Cell::relation_outside_scope` say to send no cell for a related
  record outside the scope (D145). Behaviour to adopt.

### Detail widget reorder access case (XIT-312)

- Spec repinned to `0.8.0-alpha.6` (D144: the required case `access/detail-widget-reorder`).
- Demo: a detail page's table widgets come from `detail.widgets` (`detail.activity` is now
  optional). The widget's `POST {endpoint}/reorder` runs `reorder_request` with a `Scope` of
  the reached record's rows inside the actor's scope (none when the record is out of reach,
  so the call is the same bare `404`), then the widget's `see` and the reorder ability
  (`403`); `up` and `down` swap among the record's rows in the scope. Behaviour to adopt:
  narrow a record-scoped widget's reorder rows to that record, the record reached first.
  The record is reached again in the transaction that moves its rows (`move_rows` takes an
  optional record guard). A widgets-only detail page renders without an activity block.
  Controls fail the case for rows of any record, a record taken from the URL unchecked,
  neighbours taken outside the record, the ability checked before the `404`s, an unscoped
  call and an ungated widget. Not yet: the widget's own lazy list (`GET {endpoint}`), which
  must narrow to the record and scope the same way when it is added.

### Signed media through a media library redirect (XIT-311)

- Spec repinned to `0.8.0-alpha.5` (D143: signed media streamed through the media library or
  redirected to its temporary URL; the required case `access/signed-media-redirect`).
- New: `MediaRedirect::seconds(n).answer(&request, &verified, mime, name, issue)`, the
  `302` of D143 item 3 to the temporary URL `issue` gets from the storage, with the
  `TemporaryOverrides` it must sign. The expiry is clamped to 60 seconds from now and to a
  second before the signed URL's; the answer has no body, `no-store` and `no-referrer`; a
  URL that is not `https`, is on the app's host, carries userinfo or a fragment, or repeats
  a value of the request's query (raw or decoded) is an error, as is a failed `issue`
  (with a fixed message). `None` for any method but `GET`: stream.
- New: `SignedMedia::verified`, a `VerifiedMedia` proof (with its expiry) that only a
  verified signed URL gives; `verify` is unchanged.
- Runner: the expected step key `temporaryLocation` (origin, path, expiry window,
  disposition override, no request query value, canonical expiry, names as sent) and an
  empty `302` body; `check_step` reads the step's case time.
- Demo: passes `access/signed-media-redirect` with a fake storage on the case's origin.
  Controls fail the case for a redirect outliving the signed URL, a dropped attachment
  override, a redirected refusal, a forwarded grant, another file and a cacheable `302`; a
  storage URL carrying the grant is refused by `MediaRedirect`.
- Docs: `spatie::media::MediaField::temporary_urls` puts storage URLs in payloads, which
  D134 item 5 and D143 item 1 forbid for private media; prefer D134 URLs and `MediaRedirect`.

### Nested form access case (XIT-302)

- Spec repinned to `0.8.0-alpha.4` (D142: the required case `access/form-nested-scope`).
- Runner: an `effects.db` column that the case form declares as a `repeater` is compared as
  parsed JSON, not as text.
- Demo: passes the case. A group child is stored in column `<group>_<child>`, a repeater as
  JSON text. A child with `see` is gated (absent from the template and the values); a group
  child the actor may not update is readonly; a repeater is readonly unless the actor sees and
  updates every child, and its children carry no readonly of their own. The save substitutes
  stored values for readonly and absent children before the rules run, drops unknown row keys,
  and answers a `422` under dotted keys (`address.city`, `lines.0.sku`); a group sent as no
  object or a repeater sent as no list is a `422` under the field's name. Only written group
  children are written back. Controls fail the case for a repeater or a group child left
  editable, for children sent without their gate and for an unscoped form.

### Search engine and include access cases (XIT-300)

- Spec repinned to `0.8.0-alpha.3` (D140: the required case `access/search-engine-scope`;
  D141: the required case `access/include-scope`).
- Demo: passes `access/include-scope`. Each `include` is offered gated by its `see`; the
  related rows of each applied name are read inside the relation's own scope, ordered by key,
  and built with `RelatedRow::for_table` against the related columns authorized for the actor
  (hidden ones dropped, sensitive ones masked). Controls fail the case for related rows read
  without their scope and for an ungated include.
- Demo: passes the case with an in-memory engine. The index is built from the seed by the
  demo's indexer and the case's stale documents are written over it; the engine query is
  filtered by the actor's scope; candidates go through `search::rank` and are kept only when
  the SQL read with the full scope holds them; cells and `meta.total` come from that read. Only
  search fields that are columns without `see` or `sensitive` are engine fields (and the only
  searchable columns of an engine table), whoever asks. Controls fail the case for an unscoped
  engine query, an index of hidden columns, and candidates answered without the re-check.
- New: `Column::sensitive()`, a server-side marker (never sent) for a column that holds a
  sensitive value, also when the actor may see it unmasked. An `engine` search refuses a
  marked column: a mask is per actor, so before this a table built for an actor who may
  unmask a column passed the D124 item 4 check. Behaviour to adopt: mark every sensitive
  column `.sensitive()` for every actor.

### Case DSL frozen, runner profile, conformance statement (XIT-299)

- Spec repinned to `0.8.0-alpha.1` (D139: the case DSL is frozen at version 1, with a runner
  profile).
- Case runner: `run_resource_case` and `run_auth_case` validate every case file against its
  schema before any request (`case.json`, `input.json`, `actor.json`, `request.json`, each
  `expected.<actor>.protocol.json`), so an unknown key fails the case instead of being
  ignored; an expected file for an actor `case.json` does not list fails too, and the steps
  must align by `id`. The backend's `validate` must refuse an unknown key against each case
  schema, or every case fails (a validator that accepts what it does not know would make the
  check vacuous).
- Case runner: `effects.audit` is compared as the complete ordered list through the new
  `ResourceCaseBackend::audit_entries` (default panics). An auth case listing it fails, and so
  does a resource case listing `effects.sms`.
- Case runner: a failure report names the case's `since` and the spec version the runner runs
  (`xitekit_core::SPEC_VERSION`).
- Demo: runs every case under `fixtures/access` through the runner (`reorder-policy`,
  `reorder-invalid`, `reveal-audit`, `rate-limited-submit` and `locked-selection` were only
  replayed by the adapter's own tests), with a test that fails when a case has no sound run
  and one that checks the `unknown-*` negative controls are refused.
- README: a "Conformance" section with the package ↔ spec table (RS-48).

### Notifications channel outside the run namespace (XIT-297)

- Spec repinned to `0.8.0-alpha.0` (D137 amended, breaking in the spec).
- Breaking: `NotificationSettings::channel` now fails to serialize and to read a
  `private-xk.run.…` (the D132 run channels) or `private-encrypted-…` name, the schema's
  `^private-(?!encrypted-|xk\.run\.)[a-z0-9_.-]+$` checked without lookaround. Names built
  from the actor key (`private-xk.notifications.{key}`) are unaffected.
- The golden tests now read the `notifications#/$defs/settings` fixtures through the type,
  the two new invalid ones included.

### SEC-1 deferred cases: widget reorder, notifications channel, remember-device (XIT-294)

- Spec repinned to `0.7.0-alpha.35` (D136, D137, D138). The demo passes
  `access/widget-reorder`, `access/notifications-scope` with its channel steps, and
  `access/two-factor-remember-device`.
- Breaking: `testing::cases::set_cookies_strict_problems` takes a third argument, the
  remember-device cookie name, which never counts as the live session cookie (D138).
- Case runner: `auth.rememberDevice` (`AuthFlow::remember_device`), expected `rememberDevice`
  checked with the new `testing::cases::remember_device_problems` (vectors
  `fixtures/cookies/remember-device`); the jar keeps the last issued device cookie until the
  case ends, past its expiry and every clear, so revocation must happen on the server.
- Behaviour change: the remember-device cookie is now `__Host-xk_2fa_device` (was
  `xk_2fa_device`; devices remembered under the old name meet the challenge once).
  `TwoFactor::device_cookie(name)` names another.
- Behaviour change: `ChannelAuthNoStore` answers the framework's `400` at the channel auth
  endpoint (a name it cannot read, a missing `socket_id`) with the same bare `403
  {"message":"Forbidden"}` as a refused name (D137).
- `trim_strings()` (and `trim_strings_for`, `trim_strings_except`) leaves `channel_name` and
  `socket_id` untrimmed (`CHANNEL_AUTH_FIELDS`): `private-xk.notifications.1 ` is refused,
  not trimmed into the actor's own channel.
- Behaviour to adopt: route `{widget.endpoint}/reorder` of a reorderable table widget through
  `reorder_request` with the widget's table, then the widget's `see` and the reorder ability
  (D136); authorize `xk.notifications.{id}` only for exactly the actor's key and install
  `trim_strings()` (D137); call `forget_devices` on a password change or reset (D138).

### Strict session cookies and sign-in history clearing (XIT-292)

- Spec repinned to `0.7.0-alpha.32` (D135). Every SEC-3 case passes.
- Case runner: `setCookies: "strict"` checks each `Set-Cookie` line with the new
  `testing::cases::set_cookies_strict_problems` (vectors `fixtures/cookies/strict`); request
  steps with `jarFrom` replay the cookies from before a sign-in and keep the answer's out of
  the jar.
- Behaviour change: `TwoFactor::guard` binds a session that `TwoFactor::sign_in` never bound
  (a remember-me cookie after a browser restart) only when Inertia's middleware ran before it,
  and then marks the next page to clear the history and ends the session's locked-state
  tokens, as `signed_in` does; until then the session is re-checked on every request. A stale
  binding (two-factor changed on another device) is rebound as before.
- Behaviour change: `save_answer` sends a JSON answer carrying `SaveResponse::secret` with
  exactly `Cache-Control: no-store`.
- Behaviour to adopt: serve over HTTPS (`APP_URL=https://...` or `SESSION_SECURE_COOKIE=true`),
  no `SESSION_DOMAIN`, `SESSION_PATH=/`, `SameSite` `lax` or `strict`. The demo's case backend
  now runs with `APP_URL=https://localhost`.

### crates.io readiness, nothing published (XIT-291)

- Both library crates gain a README, a `LICENSE` copy (kept identical by
  `scripts/check-license.sh`), `keywords`, `categories` and `include` (sources, README and
  licence only). The `xitekit-core` dependency names an exact version next to its path.
  `publish = false` stays.
- New `scripts/check-package.sh` (in `check-all.sh`) checks what each package would hold and
  builds `xitekit-core` from its package; `docs/release.md` lists the release steps and the
  owner's decisions.

### Demo as a copy-safe example (XIT-290)

- No library change. The demo installs `SecurityHeaders::new().strengthen()` and
  `ChannelAuthNoStore::at("/broadcasting/auth")`, and registers the items table's run channel
  with `authorize_run_channel`.
- Bulk runs get a random 32-character id bound to the actor and login session (`bind_run`);
  the poll checks `run_is_bound` first and answers exactly `no-store`, another session gets
  the same bare `404` as an unknown run. The fixed `protocol::RUN` id is gone.
- An item's detail page links the item's manual through a signed URL (D134) and goes out
  exactly `no-store` (`SignedMedia::answer`); `/media/item-manuals/{id}` verifies the
  signature, then the policy and the scope, and answers `signed_media_answer` or the same
  bare `404` for every refusal it makes, a guest's included. The run channel's re-check
  includes the table's ability; run progress is kept by actor and run id.
- The agent docs drop their caveat about the demo and point at these handlers.

### Agent docs through D134 (XIT-276)

- Docs only, no API change. `docs/agents/building-apps.md` covers what landed since XIT-163:
  the global middleware order (`SecurityHeaders::strengthen`, `ChannelAuthNoStore`,
  `DocumentHead`, `RequireXitekitHeader`), `ErrorPages` and the 404 fallback, list and
  progress widgets, groups, repeaters and wizard steps, uploads, media and signed media URLs,
  child-form handles and run polls in the scope table, the answers that must be exactly
  `no-store`, and the spec access cases to replay. The security checklist gains caching,
  per-login state, uploads, media, signed media, child forms, runs, error pages and nested
  fields; `AGENTS.md`, `llms.txt` and the field how-to follow.

### Spec 0.7.0-alpha.29, SEC-3 part 2: signed media URLs (XIT-275)

- Repinned to spec 0.7.0-alpha.29 (D134).
- New `SignedMedia` (`minutes(n)` clamped to 1 to 15, `url(&request, actor, path)`,
  `verify(&request, actor)`, `SignedMedia::answer(..)` for exactly `no-store`) and
  `signed_media_answer(bytes, mime, name)` (the D130 answer plus `Referrer-Policy:
  no-referrer`). The signature is HMAC-SHA-256 over the host with its port, the raw path and
  `expires` under a key derived from `APP_KEY`, the actor and the login session's secret; a
  query that is not exactly `expires` then `signature`, an expired URL, another actor, another
  login session and a request without the session cookie are refused.
- **Behaviour change:** `Form::field` gives a `file` or `media_gallery` field no initial value
  (was `[]`/`null`): without one the client keeps the field's `existing` media (D69 item 7).
- Case runner: request steps `tamper` (`values`, `truncate`, `append`, `repeat`, every altered
  form must get the expected answer and passes the leak scan), `queryFrom` and `anonymous` (no
  cookies, the session kept for later steps). In a case with `media.signed`, every refused
  signed URL must be a bare `404` and all of them alike. Captured values are leak needles as
  whole strings only, not by their digits, so a re-issued signed URL with a close timestamp
  is no leak.
- The demo case adapter passes `access/signed-media`; denial adapters skip the signature
  check, keep URLs alive 15 minutes, drop `no-referrer`, answer a refusal with the error page,
  or let the load that carries the URLs be stored. A direct test refuses a padded `expires`, a
  percent-encoded path, another host and a request without the session cookie.
- **Behaviour to adopt:** serve media that need a URL grant through `SignedMedia` as above,
  re-check scope and ability after `verify`, answer every refusal with
  `Ok(media_not_found())`, and keep the media query out of every log.

### Spec 0.7.0-alpha.28, SEC-3 part 1: security headers and CORS (XIT-275)

- Repinned to spec 0.7.0-alpha.28 (D133).
- Case runner: `headersLike` (a regex over the whole value, case-insensitive, repeated
  headers joined with `, `, a missing header fails), `csp: "strict"` (new
  `testing::cases::csp_strict_problems`, checked against `fixtures/csp/strict`),
  `document: true` (a full page load whose HTML is not compared), `bodyValues` (pointer to
  exact value) and `statusIn` (an `OPTIONS` preflight answering any listed status).
- Case runner: exact `headers` compare every value of a repeated header and a `null` header
  must be absent; `headersLike` fails on a non-ASCII value; `document` steps must answer
  `text/html`; misplaced `bodyValues` and `statusIn` keys fail the case.
- `testing::assert_no_leak` searches a `Permissions-Policy` without its feature names
  (`microphone=()` is not a leaked `phone`) and a CSP without its nonce.
- **Behaviour change:** `SecurityHeaders::cache_control(..)` panics at start-up on a value
  without `no-store`.
- The demo case adapter passes `access/security-headers` with `SecurityHeaders` and
  `DocumentHead` installed globally: the headers on pages, full loads, `/_xk/` answers and the
  `400` without `X-Xitekit`, a strict CSP, `encryptHistory`, no CORS grant and empty
  preflights for a foreign or `null` origin. Denial adapters drop `SecurityHeaders` or
  `DocumentHead`, put them behind `RequireXitekitHeader`, allow inline scripts, or grant CORS
  to the asking origin on every answer or on preflights only.
- **Behaviour to adopt:** append `SecurityHeaders` (preferably `.strengthen()`, default CSP
  or one that stays strict) and `DocumentHead` as global middleware before
  `RequireXitekitHeader`, so the `400` and error answers carry the headers too; keep pages,
  `/_xk/` and media out of `cors.paths` (the framework's default is `api/*`): never echo
  `Origin` or send `Access-Control-Allow-Credentials` there.
- The demo's test uploads are no longer tracked (they were committed by mistake in XIT-274).

### SEC-2 batch 4: child-form handles (XIT-274)

- New `ChildCallNoStore`: global middleware that makes every answer to a call carrying
  `X-Xitekit-Parent` exactly `Cache-Control: no-store`, refusals included (D73 item 5, D131).
- **Behaviour change:** `SecurityHeaders` now sends exactly `no-store` (was `no-store,
  private`) on child calls, as the case expects.
- The demo case adapter passes `access/child-handle`: the `create` ref only for actors who
  may write the field and hold the child ability, `403` before the handle, the child load
  and save for a handle of this login session, and the bare `404` / `422` for forged,
  malformed, keyed, other-form and earlier-session handles; denial adapters offer the ref to
  every actor or read the handle before the ability.
- **Behaviour to adopt:** `prepend` `ChildCallNoStore` (before `RequireXitekitHeader`) or
  install `SecurityHeaders`; detect `key` with `LoadRequest::sent_key`; a form that is
  nobody's child refuses any handle (`refuse_parent_load()` on loads,
  `refuse_parent_save(form_id)` on the save); a parent save validates the child field's value
  against its options.

### SEC-2 batch 3: media access (XIT-274)

- New `media_answer(bytes, mime, name)`, `media_not_found()`, `content_disposition(name)` and
  `INLINE_MEDIA_TYPES` (D130): the headers of a served file (stored type, `nosniff`,
  `no-store`, `sandbox` CSP, `CORP: same-origin`, no ACAO, `attachment` for anything but a
  raster image, the name sanitized with `filename*` for non-ASCII) and the bare `404` every
  refusal shares.
- Case runner: expected `file {kind}` steps compare the body with the synthetic file;
  `testing::cases::synthetic_file` is public, so a test adapter stores seeded media rows as
  their `kind`.
- Case runner: in a `media` case every `404` must be bare (no body, no `Content-Type`) and the
  refusals of one actor must answer alike.
- The demo case adapter passes `access/media-access` (unknown, out of scope and no ability run
  the same queries; only canonical ids; `HEAD` tested), with denial adapters that skip the
  scope, skip the ability, drop the attachment disposition, or answer an unknown id unlike a
  refused one.
- **Behaviour to adopt:** route media through one checked endpoint answering
  `media_answer`, and every refusal with `Ok(media_not_found())`.

### SEC-2 batch 2: upload tokens (XIT-274)

- **Breaking:** `Uploads::receive(&request, &form, name, may_save)` takes the actor's save
  ability and answers a `Response`: `404` for an unknown or hidden field comes before the
  `403` without the ability (D128), and the `201` carries `Cache-Control: no-store` exactly.
  Callers that checked the ability before `receive` remove that check and pass the same gate's
  answer (`request.can(..)`), never a literal `true`; an actor who may not load the form at
  all is still refused before `receive`.
- `UPLOAD_REFUSED_MESSAGE` is now "The uploaded file is no longer available. Upload it again.",
  the `en` text of the catalog key `form.validation.upload_invalid` (D128).
- The demo case adapter passes `access/upload-token` (save attaches a token once; reused,
  forged, malformed and earlier-session tokens all get the same `422`; a readonly file field
  ignores its value), with denial adapters that check the ability before the field or never
  take the token. The demo save takes its tokens inside the write's transaction, after the
  guarded `UPDATE`, so a conflict consumes nothing; it now always moves the lock, also when
  only media changed or nothing did, as the case expects.

### Spec 0.7.0-alpha.27, SEC-2 batch 1: runs and channels (XIT-274)

- Repinned to spec `0.7.0-alpha.27` (`8a0bc18`); `SPEC_VERSION` follows. D129 needs nothing
  here (rs bundles no catalog).
- New `ChannelAuthNoStore::at(path)`: global middleware that makes every answer of the channel
  authorization endpoint `Cache-Control: no-store` exactly (D132; the framework sends
  `no-store, private`), with or without a trailing `/` on the path or the request.
- New `run_is_bound(&request, actor, &run)`: whether this actor bound the run in this login
  session (`bind_run`); a run poll checks it before the lookup (D132). `authorize_run_channel`
  uses the same check.
- The demo case adapter passes the D132 steps of `access/action-per-row-policy` (run poll and
  `private-xk.run.{runId}` only for the actor and login session that started the run, random
  128-bit run ids bound with `bind_run`) and its new leak declarations, with a denial adapter
  that keeps runs by id alone and one that grants the run channel to whoever names a run; a
  second sign-in on the same cookie loses the earlier run. `access/hidden-not-saved` now sends the loaded lock, so the
  demo save compares the lock on every update (D67).

### XIT-264 follow-up: older SEC-1 cases, form batch

- New `SaveRequest::values_to_write(&form, &stored)`: the values a save writes, only fields
  sent to the actor that are visible and neither readonly, disabled nor masked, and that the
  body sends (unknown names dropped), merged like `values_for_rules`. New
  `SaveRequest::values_for_rules(&form, &stored)` and `Field::is_written()`: run the rules of
  every written field over those values, so a required field the body leaves out is still
  required.
- Behaviour to adopt: `LoadRequest::fill_for` now accepts a `phone` field (its number as a
  string; the spec's `access/fill-ignores-masked` fills `fill[phone]=+12025550177` for an
  actor who gets the phone unmasked). Parse it into a phone value before putting it in
  `values`; masked, readonly and money fields stay refused.
- `run_resource_case` compares `effects.db` on the listed rows (as `case-protocol.schema.json`
  says: rows matched by `id`, listed columns compared), and every row the case does not list
  must still hold its seeded values on those columns, with no row the seed did not have.
  `run_auth_case` is unchanged.
- The demo case adapter passes `access/form-readonly`, `access/fill-ignores-masked`,
  `access/hidden-not-saved` and `access/page-form-errors`: modal load through `form_load`
  (stored values, masks, accepted fills, `can.save`, `model`), save through `reach_param`
  (404), the save ability (403), the lock (409, `SaveRequest::conflicts` on every update since
  spec alpha.27), the rules of every written field (422), and
  `values_to_write` in one `UPDATE` that also re-checks the scope and the lock; the `profile.password` page form behind `PageForm` with
  `page_form_errors`. Sensitive form fields carry `sensitive`, and `revealable` for actors
  with the reveal ability. Denial adapters: readonly field saved, field without `see`, masked
  field overwritten, hidden field saved, an error that echoes a password.

### XIT-264 follow-up: older SEC-1 cases, table batch

- The demo case adapter passes `access/column-hidden`, `access/table-query-rules`,
  `access/filter-invalid-422` and `access/action-per-row-policy`, with denial adapters (a
  column without its `see` gate, a row action without its row policy or scope). Columns and
  filters with `see` are gated with `.can`; filters read stored columns the table does not
  show (`date_range` over `updated_at`), `prefix` text, `default` values and `perPageOptions`;
  an Inertia visit with an invalid filter value renders the page with
  `Page::query_errors`; the plain-JSON `422` needs `table_query_errors` in `with_errors`.
  Row and bulk actions follow the order the cases pin: the row through the scope (`404`), then
  the ability and the row policy (`403`); a bulk run reaches the stored selection again and
  counts policy refusals as `failed`. The case pages share `xk.user` and the `app` layout for
  the signed-in actor.
- `run_resource_case` compares an Inertia page body (`page.schema.json`) without Inertia's
  own page-object keys the expected body leaves out (`encryptHistory`, `sharedProps`, ...),
  and its table `props.schema` with the table defaults written out.

### SEC-1 cases batch 4: `access/detail-activity` (XIT-264)

- **Behaviour change:** the activity "load more" answer (`ActivityPaging::answer`) sends
  `Cache-Control: no-store` exactly (was `no-store, private`), as the case pins it.
- The runner captures a page step's pointers (`capture`) on the payload it compares
  (`props.schema`).
- The demo case adapter (`tests_access/detail.rs`) builds the case detail page on `Detail` with
  an activity block paged by `activity_paging`: the record reached inside the scope (`404`
  outside, `400` first through `activity_page_request`), entries about hidden or masked columns
  kept in the loader only when about a declared, readable column (embedded and older pages),
  the cursor bound to actor, login session, record and block. The case sign-in mints the
  per-login secret (`revoke_locked_states`). It passes the case, with unmasked, no-`see`,
  no-scope, any-record-cursor and no-login-secret adapters failing it; a direct test pins that
  a record out of reach answers the page and the activity endpoint like an unknown one. Every case of the
  XIT-264 duty list now passes (RS-55 done).

### SEC-1 cases batch 3: `access/dashboard-widgets` (XIT-264)

- `run_resource_case` compares the page step of a dashboard or detail case (an Inertia visit
  naming `dashboard.schema.json` or `detail.schema.json`) on the page's `props.schema`, and a
  lazy table widget's `table` with the table defaults written out.
  The whole visit must also be a valid `page.schema.json` page (no other props), and in a
  dashboard or detail case the `404`s of URLs that differ only in their last segment (an owner
  out of reach and an unknown one) must answer the same bytes.
- The demo case adapter (`tests_access/dashboard.rs`) builds the case dashboard on
  `Dashboard` per actor (gated widgets and page commands absent, embedded figures inside the
  scope, lazy stat and chart without figures), serves the lazy widgets (`404` unknown, `403`
  without `see`, figures inside the scope; `400` first through `RequireXitekitHeader`) and the
  owner-scoped invite form (`404` for an owner out of reach, unknown or not in its canonical
  form, then `403`; scoped answers `no-store`; another dashboard's widget URL `404`), and passes
  the case, with no-`see`, no-scope, ability-first and owner-telling adapters failing it.

### SEC-1 cases batch 2: table cases (XIT-264)

- `run_resource_case` runs `subject: "table"` cases: a `GET` of `table.url` without headers
  is the plain-JSON table data call, and after the steps each actor's Inertia visit of the
  page must carry `props.schema` equal to `expected.<actor>.schema.json` (with the table
  defaults written out: absent `actions`, `buttons` lists and `filters` are empty, absent
  `selectable` and column `sortable` / `filterable` / `searchable` are `false`), when the case
  has that file. The visit runs before the steps and is leak-scanned too.
- Leak scan of both runners, as spec `docs/fixtures.md` says: the `ignored` list of any `meta`
  object is skipped (it echoes the client's input), and a leak value of 7 or more digits also
  matches when any 7 consecutive of its digits occur in the digits of one string of a JSON
  answer (`+1 202 555 0143` leaks `+12025550143`; a mask's 4-digit tail does not).
- The demo case adapter builds the case table on `Table` per actor (masked columns left out
  of sort, filters and search, as the core requires; counters inside the related scope, with
  the link only for actors with its `see`) and passes `access/scoping`,
  `access/masked-sort-blocked` and `access/relation-counts`, with denial adapters for each
  (no scope, no `see`, unmasked, revealable for all, a masked filter applied to raw values).
  The global search term reads the actor's own `SearchSpec`, so it never matches a masked
  column; a request that is not a plain-JSON call gets the page, never the bare data.

### Spec 0.7.0-alpha.20, SEC-1 cases batch 1: two-factor `no-store` (XIT-264)

- Repinned to spec `0.7.0-alpha.20` (`10cb1f8`); `SPEC_VERSION` follows.
- `NoStore` is also at the crate root (`xitekit_laravel_rust::NoStore`); its doc names the
  two-factor routes. **Behaviour to adopt (D76 item 8):** put it outermost on the challenge page,
  the challenge endpoint, the settings page and `/_xk/profile/two-factor/*` (outside
  `Authenticate` / `RedirectIfAuthenticated`), so their answers, redirects and refusals
  included, are exactly `Cache-Control: no-store` (the `access/two-factor-*` cases pin it;
  `SecurityHeaders`' `no-store, private` fails them). The two-factor guard's sign-out and
  confinement answers are now `no-store` too. The demo does so.

### Spec 0.7.0-alpha.19, D127 error pages and `access/generate-scope` (XIT-269)

- Repinned to spec `0.7.0-alpha.19` (`c1f7984`); `SPEC_VERSION` follows.
- `ErrorProps` (`page.schema.json#/$defs/errorProps`): `status` 400 to 599, non-empty plain-text
  `message`, `retryAfter` (1 to 86400) on `429` / `503` only, `reference` matching
  `^[A-Za-z0-9][A-Za-z0-9._:-]{0,63}$`, `xk`, `errors`; checked on serialize and read.
  `generic_error_message(status)`, `is_error_reference`.
- Adapter `ErrorPages` (register last in `with_errors`): HTTP errors of page `GET`s become the
  `XitekitError` page with a generic or app-given message (never the error's text),
  `retryAfter` from `Retry-After`, and an optional support id. `DropHeadProp` and
  `CheckPageUrl` cover `XitekitError` pages too. Works around `docs/laravel-rust-gaps.md`
  gaps 1 and 2 for applications that register it; unknown URLs need a web
  `route.fallback(..)` answering `not_found()`, and a `405` keeps the framework's page.
- **Behaviour change:** `generate_answer` sends `Cache-Control: no-store` exactly (was
  `no-store, private`), as `access/generate-scope` pins it. The demo's case adapter passes that
  case. The other cases of spec alpha.12 to alpha.18 (XIT-251: dashboard widgets, detail
  activity, relation counts, masked-sort row confirms, reorder `404`) are not run yet (XIT-264).

### Spec 0.7.0-alpha.11, D126 case DSL in the runners (XIT-263)

- Repinned to spec `0.7.0-alpha.11` (`943834f`); `SPEC_VERSION` follows.
- `run_auth_case` and `run_resource_case` read the D126 steps: `vars` and `{{name}}`
  placeholders (one pass; `encodeURIComponent` in URLs; a whole-URL placeholder must be a page
  link outside `/_xk/`; a whole-string body placeholder keeps the captured JSON type),
  `capture` on expected steps (body pointer or `header:<Name>`; captured values of 4+
  characters are leak values of later answers), `multipart` bodies with the synthetic files,
  `OPTIONS` preflights (exact headers, no body, no cookie), and in resource cases `restart`
  dropping every cookie and (outside guest cases) calling `ResourceCaseBackend::sign_in`
  again. Statuses 401, 405, 413 and 415 are accepted, with an empty body or exactly
  `{message}` (as `400`, `403` and `404`).
  Nothing changes for applications; a case file with a literal `{{` that is no declared
  placeholder now fails instead of being sent as text.

### Fixed: the first visit kept no `<title>` (XIT-267)

- `DocumentHead` drops `data-inertia` from the root `<title>` it rewrites (any case, quoted,
  unquoted or bare; other attributes stay). Inertia's head manager removed that element right
  after the client set the title, so a first visit ended with no `<title>`. The `data-xk-head`
  tags it adds never carry `data-inertia`. Downstream root template tests that expected
  `data-xk-default="…" data-inertia="title"` now see `data-xk-default="…"` alone.

### Spec 0.7.0-alpha.10, D124 external search engines (XIT-262)

- Repinned to spec `0.7.0-alpha.10` (`c9ff1f2`); `SPEC_VERSION` follows.
- **Breaking:** `SearchSpec::driver` is `Option<SearchDriver>` (`Sql`, `Engine`), no longer a
  string; an unknown driver fails to read. `SearchSpec` checks itself on serialize and read:
  `engine` searches in hybrid mode over `fields` and `relations` only (no `exact`,
  `allowlist`, `keyExact`, `normalize`, `strategy`, `splitByComma`, `strictToggle` or other
  mode), and needs one of them while enabled. Builders `SearchSpec::engine`, `min_length`,
  `disabled`; `is_engine`, `applies(term)`.
- A table with an `engine` search refuses (for every actor) a searched field or relation that
  is not a declared column, or whose column is gated (`.can`, `visible_if`, itself or through
  its stack), masked, revealable or derived from sensitive columns: the index is shared by
  every actor of the table.
- `TableQuery::sort_chosen` and `TableQuery::rank_order(&table)`: rank order only for an
  engine term without an explicit `sort=`; while ranked the applied sort is empty, so
  `meta.sort` is `""`.
- Adapter `search` module: `rank` (the two-phase query: scoped engine candidates, SQL re-check
  `WHERE key IN (…) AND scope AND filters`, the cap filled after the re-check by paging the
  engine, `MAX_ENGINE_CAP` 1000), `RankedKeys` (`keys`, `total`, `page`, `in_rank_order`),
  `engine_term` (an error for a table without an engine search); `sql_condition` /
  `sql_problem` (feature `model-options`): the `sql` condition over root columns, moved out of
  `ModelOptions`; `rank_models` + `EngineScope` over laravel-rust's model search (feature
  `search-engine`: Meilisearch, Typesense, Turbopuffer or a custom engine). `ModelOptions`
  refuses an `engine` spec (options search through SQL).

**Behaviour to adopt.** Filter the engine query by the actor's scope (per-tenant index or a
filterable scope attribute). Re-check every candidate through SQL with the scope, the applied
filters, `EXISTS` with scope for each searched relation, and no held rows; hold a row in the
transaction that masks, hides or redacts a searched value (laravel-rust does not de-index
synchronously, gap 20). Answer `meta.total` = `RankedKeys::total`, never the rank or engine
snippets, and raise engine hit caps (Meilisearch `maxTotalHits`) to `MAX_ENGINE_WINDOW`.

### Spec 0.7.0-alpha.9, D121 groups, D122 repeaters, D123 wizards (XIT-260)

- Repinned to spec `0.7.0-alpha.9` (`4493bff`); `SPEC_VERSION` follows.
- `FieldType::Group` / `Repeater`, `Field::group`, `Field::repeater` with `min_rows`,
  `max_rows`, `sortable_rows`, `add_row_label`, and `Field::fields` (children). The D121 rules
  (allowlisted child types and keys, unique names, 1 to 50 children, depth 3, no repeater in a
  repeater, no secret-looking child name, row bounds, an editable repeater without readonly,
  disabled or invisible children) fail the render and the read; bulk command fields refuse
  both types.
- Per actor: hidden children and their values are left out, a group without children is not
  sent, and a repeater the actor cannot fully see or edit goes out `readonly` (and is not
  written by `values_for_rules`). Form values must fit the template.
- `Field::nested_errors` (dotted keys), and `values_for_rules` / resolve merging a group per
  child and taking a writable repeater's list whole.
- `Form::step` / `FormStep` (2 to 10 steps naming every top-level field once; not on presets);
  steps follow the fields sent to the actor.

**Behaviour to adopt.** Send groups, repeaters and steps only to a renderer pinned on a spec
that has D121–D123. Validate every row in full on save, and resolve record keys carried in
rows through the actor's scope.

### Spec 0.7.0-alpha.8, D120 relation loading and `include=` (XIT-258)

- Repinned to spec `0.7.0-alpha.8` (`573f427`); `SPEC_VERSION` follows.
- Item 1: `Table::relations()` names the relations the declared columns read; the demo's
  models table loads them per page and a test checks that 1 and `perPage` rows run the same
  number of queries.
- `Table::include(..)` / `TableInclude` (gated per actor, at most 10 sent, unique names),
  `TableQuery::parse_json` / `from_json_pairs` read `include=` (the adapter's `table_query`
  does for a plain-JSON client, the widget readers always), with refused names in
  `meta.ignored` in query-string order. `TableData::include`, `Included`, `RelatedRow` and
  `RelatedRow::for_table`; `TableData` checks the `included` rules (an entry per row, one
  shape per name, key order, at most 100, no applied name also ignored) both ways, and
  `Table::visible_data` drops names not offered to the actor.

**Behaviour to adopt.** Eager-load relation columns per page. Offer `includes` only for
relations the actor may see, and build related records with `RelatedRow::for_table` over the
related resource's scope. Renderers ignore `included` (D115), so no renderer pin is needed.

### Spec 0.7.0-alpha.7, D119 list and progress widgets (XIT-256)

- Repinned to spec `0.7.0-alpha.7` (`f876593`, D115–D119); `SPEC_VERSION` follows.
- `Widget::list` / `lazy_list` with `ListItem` rows (label, description, a stat value, icon,
  link; `.can(..)` per row; at most 50 sent) and `Widget::progress` / `lazy_progress` with
  `ProgressReading` (`value <= max` exactly, `max > 0`, non-negative, D68 encoding,
  `valueText`, `tone`); `refresh_every` as D110. Lazy answers `ListWidgetResponse` /
  `ProgressWidgetResponse` through the adapter's `list_answer` / `progress_answer`. A detail
  page refuses them as `blocks` (only `widgets`).
- `Widget::icon` now applies to lists and progress bars and `Widget::href` to progress bars;
  `href` on a list, `title` on a progress bar, `value_text` / `tone` on another kind or a
  lazy bar fail the render.
- D115: a test reads the spec's consumer fixtures (refused as is, read without the added
  keys); this crate stays a strict producer. D116: `AuthCase::since` / `ResourceCase::since`.
  D117, D118: process only, nothing to change here.

**Behaviour to adopt.** Send list and progress widgets only to renderers pinned on a spec
that has D119 (D115 item 4). The demo does not show them yet for that reason.

### Documentation for coding agents (XIT-163)

- `AGENTS.md` and `llms.txt` at the root; `docs/agents/` with `building-apps.md` (building an
  application on the crates: setup, handlers, scopes, security defaults, auth flows, tests,
  traps), `contract-map.md` (one row per decision D35+ of the pinned spec: schema, Rust types,
  tests), `howto-add-field.md`, `howto-add-filter.md`, `howto-add-widget.md`, `commands.md`
  and `security-checklist.md` (the pre-push list moved from `docs/backlog.md`, plus one for
  application screens).
- `scripts/check-agents.sh` (in `check-all.sh` and the CI `repo` job): the paths those files
  name exist, `AGENTS.md` stays within 200 lines, and the contract map has exactly the
  decisions of the pinned spec.

### PostgreSQL and MySQL tests (XIT-235)

- The database tests (`ModelOptions` and its search, the demo's access cases and catalog) run on
  SQLite, PostgreSQL and MySQL: `scripts/test-db.sh postgres|mysql` starts a throwaway server
  (or uses `XK_TEST_DATABASE_URL`) and runs them with the new pass-through features
  `database-postgres` / `database-mysql`.
- `xitekit_laravel_rust::testing::{TestDatabase, TestEngine, TEST_DATABASE_URL}`: one database
  per test on the engine of the matrix.
- CI: manual jobs `db-postgres` (PostgreSQL 17) and `db-mysql` (MySQL 8.4) from the runner
  image's binaries, no Docker.
- Engine differences written down in `docs/ci.md`: search case folding outside ASCII (SQLite
  folds ASCII only), `=` on text under MySQL `_ci` collations, where NULL sorts (largest on
  PostgreSQL), collation requirements (UTF-8 ctype on PostgreSQL, `utf8mb4` `_ci` on MySQL,
  `_bin` where exactness matters). No library change was needed.

### Spec 0.7.0-alpha.3, D125 document head (XIT-248)

- Repinned to spec `0.7.0-alpha.3` (`7f79f0b`); `SPEC_VERSION` follows.
- `Head` (`shared.xk.head`): title, application name, title template, description, theme
  colour (one or a light/dark pair) and robots, checked when serialized and read. Set the
  app-wide fields with `SharedProps::head` and a page's with `Page::head`; `render` sends a
  page's fields as `xk.head.*` page props, so the shared ones it leaves unset stay.
  `robots: index` fails without a `guest` layout and on `auth.*` / `profile.*` pages.
- `document_title`, `page_title`, `application_name`, `head_text`, `title_key`,
  `dictionary_title` (en/uk preset and dashboard titles) and `TitleSources`: the D125 title
  chain, run against the 20 vectors of `fixtures/head/title`.
- `xitekit_laravel_rust::DocumentHead` middleware (`DocumentHead::under(prefix)`): marks the first visit's `<title>` with
  `data-xk-default`, writes the document title and the head's tags (`data-xk-head`) into the
  HTML, and sends `X-Robots-Tag: noindex, nofollow` on `app` and `auth` pages, `guest` pages
  with `robots: noindex` and every `/_xk/` answer; a page with a broken head answers `500`.
- **Breaking (Rust API):** `SharedProps` and `Page` have a new public field `head`.
- The demo sets an app name, theme colours and a dashboard title and description.

### Repository hygiene (XIT-234)

- `SECURITY.md` (private vulnerability reporting through GitHub, scope, response times) and
  `CONTRIBUTING.md` (checks, code and commit rules).
- README status is "alpha, pre-1.0"; "Not covered yet" no longer lists fractional number
  bounds (D68) or D77 detail blocks (XIT-169), which are done, and `Field::problem`'s rustdoc no
  longer says fractional bounds have no encoding. The backlog's current state,
  task workflow (sequential work on `main`) and follow-ups are up to date.

### CI on self-hosted runners (XIT-233)

- `rust-toolchain.toml` pins the toolchain to 1.99 (the MSRV) for local checks and CI.
- `.github/workflows/ci.yml` and `canary.yml` run on `[self-hosted, linux, x64]`, started by
  hand only (`workflow_dispatch`); actions are pinned by commit SHA, every job has a timeout,
  and tools missing on the runner fail with a clear message instead of `sudo apt-get`. A
  `stable` job is informational.
- `scripts/check-all.sh` runs the same checks locally, plus `check-license.sh`,
  `check-links.sh` and a trailer check; runbook in `docs/ci.md`.
- `deny.toml` allows NCSA (libfuzzer-sys, through the `spatie-media` image stack).

### Spec 0.7.0-alpha.2, D114 (XIT-229)

- Repinned to spec `0.7.0-alpha.2` (`509603b`); `SPEC_VERSION` follows.
- **Breaking (Rust API):** `Phone::country` is `Option<String>` (`None` = `country: null`, a
  non-geographic number). Struct literals need `Some(..)`; `Phone::new(number, country)` and
  `Phone::non_geographic(number)` build values.
- **Breaking (behaviour), checked `Phone`:** serializing and reading a `Phone` now fail unless
  it has the `phone.schema.json` shape (canonical E.164, `^[A-Z]{2}$`, `country` present) and
  pairs its country with its calling code. A stored lax value (spaces, a lowercase region) or a
  +800 number stored with a guessed region now fails the whole table, reveal or diff response:
  migrate such rows (non-geographic numbers to `country: None`).
- **Breaking (behaviour), phone accounts:** a stored `PhoneNumber` that is not canonical E.164
  with a region, or that is non-geographic, no longer reads; a pending code request cached
  before the upgrade with such a number fails until it expires.
- **Added:** `Field::non_geographic()` (`nonGeographic: true`, phone fields only),
  `Field::accepts_non_geographic()`, `Field::phone_value_problem(&value)` (`non_geographic` for
  a submitted value the field refuses: answer a `422` under the field),
  `Field::sendable_phone_value(value)` (`null` for a stored value the field no longer takes), `is_non_geographic(number)`,
  `NON_GEOGRAPHIC_CALLING_CODES`, `Phone::{is_non_geographic, problem}`,
  `Form::is_profile_preset()`, `ResolveResponse::problem()`.
- **Checks:** an `auth.*` or `profile.*` form never sets `nonGeographic`; a form value or a
  resolve patch of a phone field without the option never carries a regionless number
  (`phoneValueProblems`), written and read; `ResolveResponse::for_form` sends such a patch as
  `null`.
- **Phone accounts:** `PhoneNumber::parse` refuses non-geographic numbers (the usual `422` under
  `phone`); a non-geographic number takes the unknown number's path (no code, no budget), and
  the sender is never called for one.
- The spec's phone parse vectors still do not run here (no libphonenumber).

### Spec 0.7.0-alpha.1, D113 (XIT-226)

- Repinned to spec `0.7.0-alpha.1` (`ebb633a`); `SPEC_VERSION` follows. Additive on the
  schema, but **breaking in behaviour** for downstream apps: the phone tail and shape checks
  below turn a hand-formatted mask string into a failed render (a 500, not a compile error).
- **Added:** `Mask::full()` (always `••••••••`, no `keep`) and `Mask::partial(keep)` (`keep`
  1..=4: `•••• ` plus an ASCII tail of a long enough value trimmed of White_Space, else the full
  mask), `MaskKind::{Full, Partial}`, `Mask::apply(&value)` (the mask string, `None` for null),
  `Mask::cell(&value)`, `Mask::fits(&str)` and `Mask::problem()`. They pass
  `fixtures/mask/apply/case.json`. A mask whose `keep` does not fit its kind fails to serialize
  and to read. Send `full` and `partial` only to renderers on 0.7.0-alpha.1 or later.
- **Phone mask (narrows N8):** `Mask::apply` gives `•••• ••` (no trailing space) and adds the
  last `keep` digits only when `keep` ≥ 1 and the number is E.164 with at least `keep + 7`
  digits.
- **Breaking (behaviour), checked shape:** a cell of a masked column is exactly `{v: null}` or
  a masked cell whose string has the shape of the column's mask (checked when the table data is
  sent: serialize and partial reloads), and a masked field's form value is `null` or such a
  string (checked when serialized and read). A hand-formatted string such as `"•••• 4567"`,
  `"+38050•••2233"` or `""` now fails. A masked column now accepts `{v: null}`, which was
  refused before; a null cell with `class`, `color` or `icon` is still refused (stricter than
  the spec). A masked field added by `Form::field` starts with `null` instead of its type's empty
  value. A mask whose `keep` does not fit its kind keeps nothing in `apply` and fits no string.
  Downstream: build masked cells and values with `Mask::cell` / `Mask::apply`.
- **Breaking (behaviour), phone tail:** a number with fewer than `keep + 7` digits loses its
  tail, for example a 10-digit number under `Mask::phone(4)`.

### Breaking: spec 0.7.0-alpha.0, D112 (XIT-224)

- Repinned to spec `0.7.0-alpha.0` (`21b983d`), the breaking batch before 1.0; `SPEC_VERSION`
  follows. Every item below fails a payload or builder that worked before.
- **Removed:** the public fields `Table::create_form` and `Table::edit_form` (D80), so code
  that sets or reads them no longer compiles, and a table read with `createForm` or `editForm`
  fails. Use `Command::global_modal(..)` for create and a `row` modal command for edit.
- **`current_password`:** the password input named `current_password` must send
  `autocomplete: "current-password"` in every form and in command `fields`, written and read.
  `Field::password("current_password")` now sets it. `auth::dictionary_labels` no longer labels
  a `current_password` without the token. A bare field and a `/resolve` answer are not checked.
- **`auth.twofactor`:** a sent `code` must send `autocomplete: "one-time-code"` and
  `recovery_code` `"off"` (`auth::two_factor()` does).
- **`dependsOn`:** a one-time input of an `auth.*` / `profile.*` preset is refused as a source,
  like password, masked and sensitive fields already were. Command `fields` are now also
  checked when read.
- **`tags` `suggestions`:** unique, not empty, at most 255 characters each (no trimming is
  checked).
- **History widget ids** `filter`, `search`, `sort`, `page`, `strict` are now also refused when
  read.
- **Cell names (D90, D112 item 9):** a stack's own name no longer counts as a cell name (only
  its children do), as the spec says; this accepts tables refused before.
- **Preset field labels (D29):** a non-blank `auth.field.<name>` row in the page's own
  `xk.i18n` now labels a preset field, when the `Page` carries its shared props
  (`Page::shared`). Through the adapter's `render`, where the middleware adds `xk`, and on a
  bare form, such a field still needs `label`: stricter than the spec.
- Already enforced before and now spec rules too: reorder keys unique by `String(key)`, unique
  cell names, secret `dependsOn` sources in forms.

Downstream repin, in one step with the renderer (`@xitedev/xitekit` on 0.7.0-alpha.0):

- drop every `create_form` / `edit_form` use and serve create and edit as modal commands;
  `can.create` / `can.update` hide nothing by themselves, only `can.<command key>` does (D80);
- give every `current_password` input `autocomplete: "current-password"` (or build it with
  `Field::password`);
- custom `auth.twofactor` forms: `code` sends `one-time-code`, `recovery_code` sends `off`;
- drop secret and one-time fields from `dependsOn`; resolve on a non-secret field;
- make tag suggestions unique, non-empty and at most 255 characters;
- rename duplicate columns and history widgets named after the page query's keys;
- give application fields of preset forms a `label`;
- stored JSON (snapshots, test fixtures) with `createForm` / `editForm` or token-less
  `current_password` inputs no longer reads.

### Added: spec 0.6.0-alpha.32, D111 phone-enumeration case (XIT-215 follow-up)

- Repinned to spec `0.6.0-alpha.32` (`36d3daa`); `SPEC_VERSION` follows.
- **Changed (D111 amends D109 item 4):** the per-number daily cap of `PhoneAuth` counts the
  codes of the last 24 hours (a rolling window) instead of a day from the first code, and the
  interval and the cap count only requests that may send a code: requests that send nothing
  (a sign-up with a taken number, an unknown number) run a shadow schedule with the same
  rules, so they no longer block the number's codes. A cap refusal no longer takes the
  interval. New cache keys (`xk_otp:interval:*`, `xk_otp:window:*`); the old `xk_otp:sent:*`
  and `xk_otp:day:*` expire on their own. Codes are never all zeros.
- Auth case runner: phone cases (`AuthFlow::{identifier, code_login, code, codes}`,
  `AuthFlow::is_phone`, `AuthFlow::otp_limits`, `CaseActor::phone`), pairs named by
  `values.phone.number`, code twins without an account, and `effects.sms` through the new
  `CaseBackend::sent_codes` (`FakeOtpSender::codes`).
- Demo: passes `access/phone-enumeration` with `DemoOptions::phone_only` (the phone forms in
  place of the email ones). The sign-in-by-code page moved to `/login/code-request` and the code
  page to `/login/code`, as in the case.

### Added: spec 0.6.0-alpha.31, D110 live lazy stats (XIT-221)

- Repinned to spec `0.6.0-alpha.31` (`e397e4c`); `SPEC_VERSION` follows.
- `Widget::refresh_every` now also takes a lazy stat (`refreshMs`, 15 s to one hour, whole
  milliseconds); an embedded stat refuses it. `StatWidget::refresh`; the stat refuses
  `refreshMs` without `url`, out of bounds, fractional or `null` both ways.
- `xitekit_laravel_rust::stat_answer(&answer, refresh)`: a lazy stat's answer, passive like
  `chart_answer`. **Changed:** the argument of both is the refresh interval, not the cache
  time: they cache for one second less (`max-age` below `refreshMs`, D110), and answer
  `no-store` at one second or less. List live stat URLs in `IdleTimeout::passive_paths` like
  live chart URLs. Send `refreshMs` on stats only to renderers on alpha.31 or later. The demo's
  item views stat answers through `stat_answer`; it stays non-live until the demo's renderer
  supports D110.

### Added: D109 phone account flows (XIT-215, part 2)

- `xitekit_laravel_rust::phone`: `PhoneAuth` over the application's `PhoneAccounts` (find,
  create, reset password, change number) and a pluggable `OtpSender`; `testing::FakeOtpSender`
  records messages (feature `testing` only, and it fails every send under `APP_ENV=production`).
- Flows: `request_code` (sign-in by code, phone sign-up with the application's fields, reset
  request), `code_page` / `reset_page` (`303` back to the number form without a pending
  request), `verify` (`Verified::SignIn` for the two-factor `sign_in`, `Verified::SignUp`),
  `reset` (never signs in, ends at the login page, voids the number's codes),
  `request_change` / `confirm_change` (after re-authentication; a taken number answers like a
  free one; a notice to the old number).
- Code rules (D109 item 3): CSPRNG digits (6, 8 for a reset), 10 minutes, single-use under
  concurrent submits, HMAC under `APP_KEY` bound to number, purpose and the session's pending
  request, 3 tries per code, a per-number failure budget across sessions and purposes
  (10 per 15 minutes, escalating locks up to an hour), per-prefix and global failure budgets
  with operator alerts (`PhoneEvent`). Every accepted request stores a pending request of the
  same shape; a silently refused re-request keeps the existing one. Sending limits: one code a
  minute and 5 a day per number, per-prefix and global budgets (silent), 3 numbers per guest
  session and a per-client cap (throttle under `phone`, or `429`). Every answer is `no-store`.
- `phone::NoStore` route middleware marks every answer of the phone routes `no-store`
  (validation errors and code pages included). Numbers and client addresses appear in cache
  keys only as an HMAC under `APP_KEY`; sender errors are logged without their text.
- The demo offers password sign-in by phone (`/login/phone`, `auth.failed` under `phone`),
  sign-in by code (`/login/code`), phone sign-up (`/register/phone`), reset by code
  (`/forgot-password/phone`) and number change (`/_xk/profile/phone`), with end-to-end tests.

### Added: spec 0.6.0-alpha.30, D109 phone forms and the code page (XIT-215, part 1)

- Repinned to spec `0.6.0-alpha.30` (`5ae4367`); `SPEC_VERSION` follows.
- `FormPreset::Otp` (`auth.otp`) and the phone builders: `auth::phone_input(countries)`,
  `login_phone`, `login_code` (own endpoint `LOGIN_CODE`), `register_phone_with` (no
  password), `forgot_phone`, `reset_code` (code and new password, no token or identifier),
  `otp` and `otp_sign_up` (code page, endpoint `OTP`, with the new password for a sign-up).
  `phone` is a dictionary-labelled field.
- `Form` refuses, on serialize and on read, the D109 identifier rules
  (`authIdentifierProblems`): `email` and `phone` together on `auth.login`, `auth.forgot` or
  a phone sign-up, a `phone` that is no phone field, a password on a phone sign-up, a
  `one-time-code` input on a number form, a code page without a `one-time-code` `code` text
  input or with an identifier. Every `one-time-code` input of an `auth.*` or `profile.*` form
  (and `code` on `auth.otp`) is a never-echoed one-time input, also in `Debug`.
- The code flows, the sender and the limits follow in part 2.

### Added: spec 0.6.0-alpha.29, D108 chart value axis (XIT-211)

- Repinned to spec `0.6.0-alpha.29` (`496597e`); `SPEC_VERSION` follows.
- `Widget::y_scale(YScale::{Auto, Zero})`, `Widget::y_min(..)` and `Widget::y_max(..)` on
  unstacked `line` and `scatter` charts, eager or lazy, on dashboards and detail blocks. The
  widget refuses them on other kinds and stacked lines, `yMin` not below `yMax`, and `zero`
  with a `yMin` or a `yMax` at or below zero, both when it serializes and when it reads JSON.

### Added: spec 0.6.0-alpha.28, D107 enumeration-safe registration (XIT-209)

- Repinned to spec `0.6.0-alpha.28` (`a163b31`); `SPEC_VERSION` follows.
- `testing::cases`: `AuthFlow::register` (`RegisterFlow`: page, endpoint, optional `done`);
  `CaseBackend::table_rows` (default panics) so the auth runner checks `effects.db` (the
  actor's row after the sign-ups); a pair visit's exact message now covers every error key
  of its JSON pair (`password` for a refused sign-up) and is read from the JSON pair that
  sends the same values, so one endpoint may have several pairs.
- The demo gets sign-up: `GET /register` and `POST /_xk/auth/register` never sign in; an
  email that has an account changes nothing and answers like a new one
  (`{redirect: "/login", message: auth.register.sent}` to a JSON client, nothing flashed;
  `303` to `/login` with a `success` toast to an Inertia visit); a new email becomes a pending
  sign-up that cannot sign in (the demo sends no mail and has no link page); a differing
  confirmation is `New password confirmation does not match.` under `password` for every
  email. It passes the register pairs of `access/account-enumeration`.

### Added: spec 0.6.0-alpha.27, D106 SEC-1 account-enumeration case (XIT-208, RS-33)

- Repinned to spec `0.6.0-alpha.27` (`896cc42`); `SPEC_VERSION` follows. The palette already
  trims Unicode White_Space, as D106 item 6 confirms (`palette-scope` step `unicode-padded`).
- `testing::cases`: `AuthFlow::forgot` (the reset-link page and endpoint); the auth runner
  compares each `sameAs` step with its known twin after replacing the unknown email by the
  known one (submits: status, `Location`, whole body; visits: status, `component`, `url`,
  `props.errors`, `props.schema`, `props.xk.notify` without toast ids), requires a pair visit
  to carry exactly the preset's message, and compares a pair's auth response with its
  `message`. `check_pairs` refuses malformed pairs when the case loads (a twin of a later
  step or of a twin, another method, URL, header or value than the email, the known email,
  `at`/`restart`/`factor`, a twin visit not right after its twin submit), and a pair visit
  whose message no JSON pair names. `AuthCase::has_pairs()` tells the backend to lift its
  submit limits (D26) for the case.
- The demo passes `access/account-enumeration`: a reset-link request answers every
  well-formed email alike (`{redirect: "/forgot-password", message}` to a JSON client with
  nothing flashed; `303` back to `/forgot-password` with a `success` toast to an Inertia
  visit), and a reset with a wrong token goes back to `/reset-password` (new token-less page)
  for every account and token, under `email` with the catalog's `auth.reset.invalid` text;
  invalid input (a weak password) still goes back to `/reset-password/{token}`. The demo's
  adapter no longer requires `challenge` and `settings`, and turns off the login and reset
  limits (`DemoOptions::submit_limits`) for a case with pairs.

### Added: spec 0.6.0-alpha.26, D105 SEC-1 palette-scope case (XIT-208, RS-33)

- Repinned to spec `0.6.0-alpha.26` (`b9b5d93`); `SPEC_VERSION` follows.
- Changed: `palette_answer` and `PaletteSearch::answer` send `Cache-Control: no-store`
  exactly (was `no-store, private`), as the case expects; `SecurityHeaders` keeps it (it
  still forces `no-store, private` on a call carrying `X-Xitekit-Parent`).
- Changed: on the paths it guards, `RequireXitekitHeader` reads a call that carries
  `X-Xitekit: 1` (`Client::Json`) as a plain-JSON client whatever its `Accept` (D50): when
  `Accept` does not prefer JSON it becomes `application/json` before the handler runs. A
  refusal the handler raises (`abort_with(403, ..)`) then answers `{"message": ..}` instead of
  an HTML error page; an unauthenticated call gets the framework's JSON `401` instead of a
  redirect to the login page, invalid input a `422` instead of a redirect back; client-error
  bodies carry their message; handlers under the prefix see the JSON `Accept`.
- `testing::cases`: `ResourceCase::palette` (`CasePalette`, `CasePaletteModule`,
  `CasePaletteColumn`), only with the subject `palette`.
- The demo's test adapter serves `GET /_xk/palette` through `palette_request` and
  `PaletteSearch::answer` (the palette ability, then per module the `see` gate, the case
  scope and only the columns the actor may match unmasked, with `contains`) and passes
  `access/palette-scope`; broken adapters (no scope, no `see` gate, masked columns searched,
  the term as a `LIKE` pattern, no palette ability, a cacheable answer) fail it.

### Added: spec 0.6.0-alpha.25, D104 SEC-1 notifications-scope case (XIT-208, RS-33)

- Repinned to spec `0.6.0-alpha.25` (`241e70b`); `SPEC_VERSION` follows.
- `notifications_answer(&page)`: the inbox answer with `Cache-Control: no-store` (D75 item 4).
- `testing::cases`: `ResourceCase::notifications` (`CaseNotifications`, `CaseBadge`,
  `CaseBadgeWhere`); the runner checks an expected file's `effects.db` after the replay through
  the new `ResourceCaseBackend::table_rows` (rows matched by `id`, each on its own columns; a
  notifications case must list exactly its table), and requires every refused inbox read to
  answer the same status, `Content-Type` and body (D104 security note).
- The demo's test adapter serves the inbox (list, read, read-all) and badges counted in the
  case scope, limited with `for_menu`, and passes `access/notifications-scope`; broken
  adapters (every inbox, badges outside the scope, badges the menu lacks, read-all of other
  inboxes) fail it, and another actor's id answers the same bytes as an unknown one.

### Added: spec 0.6.0-alpha.24, D103 SEC-1 resolve-scope case (XIT-208, RS-33)

- Repinned to spec `0.6.0-alpha.24` (`f6ff50d`); `SPEC_VERSION` follows.
- `ResolveRequest::answer(&form, dependents)` with `ResolveDependent::new(name)
  .patch(value).display_if(input, visible)` (D103): empty for a change the actor cannot
  write; only dependents of the change (its `dependsOn`, or a declared `displayIf` input) whose
  other inputs the actor reads; a `displayIf` dependent of the change with its visibility,
  patched only to `null`; others without `visible`; patches only of listed fields.
  `ResolveRequest::reads(&form, name)` (seen unmasked, not hidden by `displayIf`).
- Fixed: `ResolveResponse::for_form` sent fields unstripped, so a dependent's `dependsOn`,
  rules or `fillFrom` could name a field the actor is not sent; it now strips them, and drops
  `fillFrom` sources hidden by `displayIf`, as the form does (D103 security note). A
  `dependsOn` emptied by the strip is no longer sent as `[]`, nor its
  `disableUntilDependenciesSet` (load, resolve and command forms).
- The demo's test adapter serves `POST {endpoint}/resolve` (scope, then save ability, then
  `changed_field`, `values_for_rules`, `ResolveResponse::for_form`) with the case's
  `dependsOn` and `visibleWhen` fields, and passes `access/resolve-scope`; broken adapters (no
  scope, re-evaluating unwritable changes, no visibility, ability first) fail it.

### Added: spec 0.6.0-alpha.23, D102 SEC-1 validate-scope case (XIT-208, RS-33)

- Repinned to spec `0.6.0-alpha.23` (`658e8d0`); `SPEC_VERSION` follows.
- D102 withdraws the "may skip the load" of D70 item 4 and D94 item 5: a form that can edit a
  record reaches every sent `key` through the scope. `validate_request`, `resolve_request` and
  `field_options_request` already did; their docs now say the key-ignoring variants are only
  for forms that cannot edit a record.
- `validate_answer(field, &errors)`: `200` `{errors: {}}` or `422` with exactly `{errors}` for
  that field, no top-level `message` (D102), `no-store`; empty messages are dropped, a broken
  bag is `500`.
- `Scope` docs: an integer key column reads a string key through `Key::from_url` (D102).
- Demo: the category edit form's options reach the path record and any sent `key` (which must
  be the same record) before the ability, then the options name.
- `testing::cases`: a live validation step's `422` must carry no `message` (the Laravel
  leniency no longer applies on `/validate`).
- The demo's test adapter reaches options `key` through the scope too (D102).
- The demo's test adapter serves `POST {endpoint}/validate` (scope, then save ability, then
  `ValidateRequest::target`) and passes `access/validate-scope`; five deliberately broken
  adapters (no scope, no mask, no `update` gate, ability before the scope, ability only with a
  key) fail it.

### Added: spec 0.6.0-alpha.22, D101 SEC-1 options-scope case (XIT-208, RS-33)

- Repinned to spec `0.6.0-alpha.22` (`a95c1e8`); `SPEC_VERSION` follows.
- `testing::cases`: `run_resource_case`, `ResourceCaseBackend`, `ResourceCase`, `CaseForm`,
  `CaseField`, `CaseSource`, `CaseResource`, `CaseScope`, `CaseScopeWhere`;
  `CaseActor::attributes`. The sign-in runner shares the step replay unchanged.
- The demo passes `access/options-scope` through a test adapter on `ModelOptions`.

### Added: spec 0.6.0-alpha.21, D100 dashboard page commands (XIT-206, RS-32)

- Repinned to spec `0.6.0-alpha.21` (`196f793`); `SPEC_VERSION` follows.
- `Dashboard::button` (field `buttons`), `MAX_DASHBOARD_BUTTONS`: global `link` (with `href`) and
  `modal` (with its form) commands only, titled, without bulk keys (D95 `keyless` allowed),
  checked when serialized and read, hidden ones included; at most 50 built, unique sent keys;
  `Dashboard::authorize` resolves their `.can(..)`.

### Added: spec 0.6.0-alpha.20, D99 activity "load more" (XIT-204, RS-31)

- Repinned to spec `0.6.0-alpha.20` (`6f7fb92`, through D97 and D98, which change no
  behaviour); `SPEC_VERSION` follows.
- Core: `ActivityBlock::older(url, cursor)` and `ActivityMore` (`url` and `cursor` together,
  checked both ways); `ActivityPage` (`activityPage`, checked both ways); `ActivityEntry::authorize`
  and `is_sent`; `activity_cursor`, `is_activity_cursor`, `is_widget_url`. A block with a cursor
  refuses more than 100 visible entries instead of dropping the ones its cursor would skip.
- Adapter: `activity_paging` / `ActivityPaging::{page_size, block, answer}`,
  `activity_page_request`, `ActivityCursor`, `ACTIVITY_PAGE_SIZE`, `MAX_ACTIVITY_LOADS`: sealed
  cursors bound to actor, login session, record, block and URL; `answer` refuses a hidden block
  with `404`; filtering before the page is cut; lenient empty end; `no-store`.

### Added: spec 0.6.0-alpha.18, D96 row-specific confirmation text (XIT-202, RS-30)

- Repinned to spec `0.6.0-alpha.18` (`b90182d`); `SPEC_VERSION` follows.
- `Row::confirms()` (read-only), `RowConfirm`, `MAX_ROW_CONFIRMS`; `Table::row_confirm` with
  `RowNames` (row key and sent unmasked cell texts only, recorded and re-checked when the row is
  sent); `visible_data` drops confirms of commands the actor or the row does not get, or that
  show no confirmation.
- `ConfirmDialog::new`, `title`, `labels`, `danger`.

### Added: spec 0.6.0-alpha.17, D95 keyless modal create forms (XIT-200, RS-29; spec XIT-196)

- Repinned to spec `0.6.0-alpha.17` (`85e4266`); `SPEC_VERSION` follows.
- `FormRef::keyless` / `is_keyless`, `Command::global_modal`.
- Behaviour change: `Command` now checks itself when serialized and read
  (`Command::problem`), so a command alone can fail: `keyless` only on a global `modal`
  command. `keyless` is also refused on column, table (`createForm` / `editForm`) and field
  (`create` / `edit`) refs.
- Behaviour change: a `Table` now refuses a command in the wrong list (`buttons.global` only
  global, `buttons.row` only row, `actions` only bulk), and `Table` and `Detail` check every
  command, hidden ones included.

### Added: spec 0.6.0-alpha.16, D94 record of resolve and options calls (XIT-200, RS-29)

- Repinned to spec `0.6.0-alpha.16` (`6baaae6`); `SPEC_VERSION` follows.
- `OptionsRequest::key`, `key_refused`, `without_key`: one valid `key=` (a repeated, bracketed
  or malformed one is refused, also past the pair cap).
- `ResolveRequest` (`read` is the wire entry point; `read_ignoring_key`, `changed_field`,
  `values_for_rules`) and `ResolveResponse` (`empty`, `for_form`).
- `OptionsRequest::values_for_options` (D94 item 4 dependency values).
- Adapter: `field_options_request` + `FieldOptions` (record, then ability, then field),
  `resolve_request` + `FormResolve`, `resolve_create_request`; `filter_options` and
  `field_options` now drop `key`. Downstream: edit forms whose options depend on the record
  move to `field_options_request` (the demo's edit forms still answer as without `key`).

### Changed: spec 0.6.0-alpha.15, D93 page-table reorder in the default order (XIT-193, RS-28)

- Repinned to spec `0.6.0-alpha.15` (`3022088`); `SPEC_VERSION` follows.
- `Table::sortable_rows_by(order_column)` and `Table::order_column`: a reorderable table whose
  default sort is not its order column, one plain key ascending, no longer sends
  `sortableRows`, computes no `reorder` target, and its `reorder_request` answers `404` to every
  actor (including those who got `403`). `position,id` defaults are refused too (stricter than
  the spec: the key tiebreak belongs in the query).
- Deprecated `Table::sortable_rows()`: it names no order column.
- Downstream: `.sortable_rows_by("position").sort("position", [..])` on every reorderable table.

### Added: spec 0.6.0-alpha.14, D92 widget reorder (XIT-192, RS-27)

- Repinned to spec `0.6.0-alpha.14` (`8ec30ce`); `SPEC_VERSION` follows.
- `TableFeatures::reorder` and `TableFeatures::reorder_for(&table, order_column)`: sent only when
  the table has `sortableRows`, a visible drag handle, a declared default sort that is exactly
  the order column and usable for the actor, and no filter default; `Table::reorder_problem` says why not.
- `Column::drag_handle`.
- An embedded table widget with `reorder` fails to serialize.

### Added: spec 0.6.0-alpha.13, D91 sign-in case runner (XIT-190, RS-26)

- Repinned to spec `0.6.0-alpha.13` (`4bc859d`); `SPEC_VERSION` follows.
- `two_factor::TwoFactorLimits` and `TwoFactor::limits` (lifetime, tries, per-actor throttle;
  never looser than D76).
- `two_factor::NewEnrollment::existing` (import a secret, recovery codes and last step).
- `testing::cases`: `AuthCase`, `AuthFlow`, `CaseActor`, `CaseBackend` (the backend test
  adapter) and `run_auth_case`; the demo passes the seven `access/two-factor-*` cases.
- Demo: the challenge page is `/two-factor-challenge`; password reset works for provisioned
  users (token, new hash ends pending challenges, devices and lockout cleared).

### Added: D82 realtime helpers (XIT-188, RS-25)

- `broadcast_run_progress`, `broadcast_notifications_changed` (payload `{}`),
  `notification_channel`, `is_channel_actor`.
- `bind_run` / `unbind_run` (run ids of at least `MIN_CHANNEL_RUN_ID` = 22 characters, bound to
  the actor and login session), `authorize_run_channel` (that actor and session plus the
  application's re-check), `authorize_notifications_channel` (own actor key only);
  `revoke_locked_states` forgets bound runs.

### Added: spec 0.6.0-alpha.10 to 0.6.0-alpha.12 builders (XIT-186, RS-24, D79–D90)

- Repinned to spec `0.6.0-alpha.12` (`1e2c542`); `SPEC_VERSION` follows.
- D90 `BadgeVariant`, `Column::variant`, `relation_display` (`MediaDisplay::{Chips, Text}`),
  `relation_count`, `as_row`; `Cell::{relation, relation_outside_scope, count, items,
  quick_filter}`, `CellItem` builders, `CellFilter::new`; `Table::related_href`;
  `Filter::{takes_one_value, takes_list, accepts}`; `cell.filter` dropped on send unless the
  column's `quick_filter` names a sent, non-range, non-boolean filter.
- D85 `PageChrome::tabs` with `PageTab` (gated, 2–12, unique ids, one active, `localHref`).
- D86 `SharedProps::user_menu` with `UserMenu`, `UserMenuItem`, dividers (gated, ≤ 20).
- D87 `Confirm::Off` / `Command::no_confirm()` (`confirm: false`; `true` refused).
- D88 `SharedProps::datetime` with `DatetimeSettings`, `HourCycle`, `DateStyle`.
- D89 `Brand.version` / `Layout::brand_version`, app layouts only.
- D79 palette: core `PaletteSettings`, `PaletteRequest`, `PaletteResponse`, `PaletteModule`,
  `PaletteResult`; adapter `palette_request` (sealed, actor-, session-, module- and term-bound
  cursors), `PaletteSearch`, `palette_answer` (`no-store`).
- D81 generators: core `GenerateRequest` (`target`, `values_for_generator`),
  `GenerateResponse`; adapter `generate_request` (scoped key), `Generation`, `generate_answer`.
- D82 `RunId::channel`, `RUN_PROGRESS_EVENT`, `NOTIFICATIONS_CHANGED_EVENT`,
  `NotificationsChanged`.
- D84 only vocabulary client rules are sent (`is_client_rule`); revealing rules fail, malformed
  vocabulary parameters fail.
- D80 the `Table::create_form` / `edit_form` fields are `#[deprecated]` (use modal commands).
- `SharedProps` leaves out `user_menu`, `palette` and `brand.version` unless signed in on an
  `app` layout; `NotificationSettings.channel` is checked.
- Field `generator` checked (name pattern, `text` only).
- **Behaviour change:** non-vocabulary rules (`same:`, `required_with:`, ...) are no longer
  sent in `rules` / `rulesClient`.

### Added: idle-session window (XIT-184, RS-23, D78 item 7)

- `IdleTimeout::new(window)` (`.login_page(..)`, `.passive_paths(..)`, `.keep_remember_me()`): `web` group middleware
  that keeps a last-activity mark (`IDLE_SESSION_KEY`) in the session, moved by every active
  request of a signed-in session, and signs the session out once it is older than the window:
  `401` `errorBody` for plain-JSON calls, the `signed_out` full load for Inertia visits, a
  redirect for documents. Only this session ends; remember-me cookies are removed unless kept.
- Passive requests never move the mark and cannot start one (a remember-me sign-in on a passive
  request gets `401`): paths listed in `passive_paths` (decided before the route runs, every
  answer included), and as a backstop answers of the `Passive` route middleware and of
  `chart_answer`. With `IdleTimeout` installed and refreshed chart URLs listed, a refreshed chart
  never extends the idle window (gap 19 worked around). Opt-in: the demo does not install it.
- Limits (documented): a remember-me cookie outlives a session that expires on its own, and is
  not rotated on an idle sign-out; Inertia polling counts as activity unless its path is passive.
- `docs/laravel-rust-gaps.md` gap 19: upstream request (not filed) for a route opt-out of the
  session write-back and a public `USER_ID_KEY`.

### Added: detail page blocks (XIT-169, D77)

- `Detail::block(..)` / `blocks(..)`: the D77 layout, typed blocks in display order on the
  grid, never together with sections or widgets. `DetailBlock` is a `FieldsBlock` (a section
  as a block with a `span`), a dashboard `Widget` (stat, table, chart; unchanged), a
  `MediaBlock`, an `ActivityBlock` of `ActivityEntry`s (`href` to the full history) or a
  `ComponentBlock` (registered renderer component, JSON props).
- Header: `Detail::status(Badge)` (gated with `status_can` / `status_visible_if`) and
  `Detail::meta(DetailItem)` (1 to 6 visible items, no `span`), in both layouts.
- Access: every block and activity entry gates with `.can(..)` / `.visible_if(..)` and is
  resolved by `Detail::authorize`; a hidden block is absent, and a block with nothing visible
  left (fields without an item, media without a file, activity without an entry, an embedded
  chart without data) is left out. At most 100 visible activity entries go out.
- Rules checked when sent and read: unique block ids (stat, table and chart blocks included)
  and table ids, item names unique across meta, sections and fields blocks, spans within
  `grid.cols` and a block's `columns`, unique media ids per block, at most 100 blocks, activity
  instants, icon and color tokens, `localHref` history links.
- Secure defaults (XIT-154): a component prop key that looks like a secret or names a handle,
  cookie or signature, at any depth, fails the render unless its path is cleared with
  `ComponentBlock::not_secret("usage.token_count")`; props carry safe integers and decimal
  strings only; media `mime` and `name` are checked; secret-looking meta and fields item names
  are refused unless masked. Reading refuses `null` for any detail, block or entry key.
- `Detail::revealable_item(name)`: the masked item a reveal may target, only in `meta`, a
  section or a visible fields block.
- The vendored D77 fixtures now round-trip (no `DEFERRED` entries left).
- Demo: the item page is built from blocks (status, meta, fields, stats, a price chart, a
  history with an entry nobody may see).

### Added: escalating two-factor lockout (XIT-173)

- Repeated lockouts of the per-actor two-factor throttle lengthen the lock (D76 SHOULD): on
  top of the 10-per-15-minutes window, every 10th failed code of the actor locks for 15
  minutes, then 30 minutes, 1, 2 and at most 4 hours (`LOCKOUT_MAX_SECONDS`) from the failure
  that caused it. Failures are forgotten 24 hours after the last one
  (`LOCKOUT_MEMORY_SECONDS`), so no lock is permanent, and an accepted code does not give
  them back. A locked check is refused before evaluation and not counted; the login step is
  unchanged.
- `TwoFactor::reset_lockout(&user)` lifts the window, the lock and the level; call it after a
  password change or reset and on an administrator's two-factor reset (the demo does on a
  password change).
- `TwoFactorEvent::LockedOut` now fires once per lockout, not once per racing failure.

### Added: chart widget and data builder, repin onto spec 0.6.0-alpha.9 (XIT-166)

- Pin `0.6.0-alpha.9` (`3f78b3c`, D77 detail blocks and D78 chart widget). D77 came later
  (RS-22, XIT-169).
- `Widget::chart(id, title, kind, data)` and typed shortcuts for the ten kinds: `line`,
  `area`, `bar`, `bar_horizontal`, `radar`, `pie`, `donut`, `funnel`, `scatter`, `gauge`;
  `Widget::lazy_chart(id, title, kind, url)` with `refresh_every(Duration)` (15 s to 1 h) and
  `time_axis(XType, XUnit)`; `description`, `stacked`, `axis_labels`, `y_label`, `height`,
  `legend`, `value_format(ValueFormat::{number, percent, money})`. Charts gate with `.can(..)`
  like every widget and work in detail page `widgets`.
- `ChartData`, the backend data builder over already scoped aggregates: `categories` +
  `values` / `series_by_label` (missing labels become `null`), `over(TimeAxis)` +
  `series_at` (figures go into their date or hour bucket, missing buckets `null`; out of range
  or two figures in one bucket is an error, the builder never sums), `parts` (pie, donut,
  funnel), `scatter` + `points`, `gauge`, `none`, `color` (tokens only), `is_empty`.
- `TimeAxis::{days, weeks (ISO, Monday), months, quarters, years, hours}`: evenly spaced
  buckets, at most 1000.
- Figures are `Figure`s (safe integers or canonical decimal strings), compared exactly at any
  length; integers past 2^53 − 1 fail. Serializing and reading check the schema and the
  `chartProblems` rules (per-kind data, unique keys and labels, ascending date and instant
  labels, gauge bounds, axis keys per kind, `refreshMs` only with `url`).
- `ChartWidgetResponse::for_widget(&widget, data)` (or `::new(kind, data)`) for the lazy
  endpoint checks the widget's kind and `xType`; chart builders called on the wrong widget, or
  `refresh_every` on an embedded chart, fail on serialize; adapter `chart_answer(&answer, cache)` answers it with
  `Cache-Control: private, max-age` and `Vary: Cookie`.
- Demo: a bar chart for everyone and a live price chart behind `admin.items.manage`; tests for
  absence without access and 403/401 on every refresh.
- Known gap (closed by XIT-184, `IdleTimeout`): laravel-rust extends the session on every request, so a chart refresh keeps an
  idle session alive (gap 19, RS-23).

### Added: two-factor flows in the adapter (XIT-171, part 2)

- `two_factor::TwoFactorStore<U>`: the application keeps the encrypted secret, hashed recovery
  codes and device tokens, the accepted step, and the policy (`required`,
  `remember_device_for`), and hears `TwoFactorEvent`s.
- `two_factor::TwoFactor`: `sign_in` (instead of `signed_in` after the password), the challenge
  (`challenge_page`, `challenge`), the settings actions (`settings_form`, `action`: enable,
  confirm, recovery-codes, disable), and the `guard` middleware that signs out sessions not
  bound to the actor's current two-factor credentials and confines actors who must enroll.
- Primitives: `TotpSecret`, `Totp` (RFC 6238), `RecoveryCodes`, `DeviceTokenHash`,
  `actor_key`.
- Demo: in-memory store, `/two-factor` and `/profile/two-factor`, `DEMO_REQUIRE_2FA`,
  `DEMO_REMEMBER_DEVICE`; feature tests with two actors and the denial cases.

### Added: two-factor wire types, repin onto spec 0.6.0-alpha.7 (XIT-171, part 1)

- Pin `0.6.0-alpha.7` (`fcccae4`, D76 two-factor authentication).
- `FormPreset::ProfileTwoFactor` (`profile.twofactor`) and `Form::two_factor`
  (`twoFactor`): `TwoFactorState {status, actions, recoveryCodesLeft}` with
  `TwoFactorState::disabled()` / `enabled(left, may_disable)`; only on, and always on, a
  `profile.twofactor` form, whose endpoint is under `/_xk/profile/` and which needs a
  current-password input (or a `code` field while enabled).
- `TwoFactorResponse` (`Setup`, `RecoveryCodes`, `Disabled`) and `TwoFactorSetup` with the
  `check:schema` rules (whole base32 secret, `otpauth://totp/` parameters percent-decoded and
  limited, `secret` equal; 8 to 16 recovery codes with letters and digits, unique after
  `normalize_recovery_code`). Both redact their `Debug` output.
- Builders `auth::two_factor()` (challenge: `code`, `recovery_code`), `Form::remember_device()`,
  `auth::profile_two_factor(state)` and `auth::profile_two_factor_with_code(state)`; endpoints
  `auth::TWO_FACTOR`, `auth::PROFILE_TWO_FACTOR`; dictionary names `recovery_code`,
  `remember_device`.
- A two-factor preset form never carries a value for `code`, `recovery_code` or a
  `one-time-code` input (serializing and reading fail, the value is not quoted).

### Added: secure headers for downstream apps (XIT-154, XIT-158 follow-up)

- `SecurityHeaders::strengthen()`: replace a weaker header already set instead of keeping it;
  a CSP already set gets this policy next to it; `nosniff` always.
- `SecurityHeaders::static_paths([..])` (default `DEFAULT_STATIC_PATHS`: `/build/assets/`,
  `/vendor/`), `static_cache_control(..)` (default `DEFAULT_STATIC_CACHE_CONTROL`) and
  `without_static_cache_control()`: static files are no longer `no-store`.
- README "Scope and non-goals": what belongs in xitekit and what in a product.

### Fixed

- `testing::assert_same_answer` masks the per-response CSP nonce in the headers and the body,
  so it passes with `SecurityHeaders` on.

### Added: model options, part 2 (XIT-162)

- Nested-set trees on `ModelOptions`: `tree(NestedSet::new(table, lft, rgt).scope([..]))`,
  `depth` from in-scope ancestors (`MAX_TREE_DEPTH` = 32, `depth_column` opt-in), search with
  context ancestors sent once (`ancestors(Context::Disabled)`), `exclude_subtree`,
  `label_path`. `assert_field_source` checks `tree`; `assert_filter_source` refuses a tree.
- Demo: SQLite catalog (`migrate`), `/admin/catalog` (brands, models `multiple` depending on
  the brand) and `/admin/categories/{id}/edit` (tree parent picker).

### Added: model options, part 1 (XIT-162)

- `options::ModelOptions` (feature `model-options`): an `OptionsScope` over a table with
  `scoped` / `unscoped` constructors, typed values (`ValueType`), label, description, icon,
  color and `disabled` from columns or closures (`OptionRow`), SearchSpec `hybrid` search,
  `min_search`, `order`, `depends_on`, `depends_on_scoped`, `optional`, `exclude`, an offset
  cursor capped at `MAX_OPTIONS_OFFSET`, and scope-only labels.
- `testing::assert_field_source`, `testing::assert_filter_source`.

### Added: data scoping, part 2 (XIT-158)

- `xitekit_core::OptionsScope` (`options`, `labels`), `options`, `selected`, `Selected`,
  `MAX_SELECTED`; adapter `options_answer` and `selected`.
- `spatie::tags::TagScope` (`None` by default, `Namespace`, `AttachedTo`).
- Two-actor tests for options, selected labels, tag suggestions and a scoped uniqueness rule.

### Changed (breaking, XIT-158 part 2)

- `Field::selected` takes a `Selected` (from `selected(&options_scope, &value)`), not option
  items.
- `TagsField::suggestions(scope, limit)`: `TagScope::None` offers nothing; the old behaviour
  (every tag of the namespace) is `TagScope::Namespace`.
- `MediaField::new(library, owner, collection)` takes `Reached<&ModelRef>`.

Migration: implement an `OptionsScope` per option source, answer options with
`options_answer(&scope, &query)`, build labels with `selected(&scope, &value)`; choose a
`TagScope` for each tag field (`TagScope` is `#[non_exhaustive]`), and give each tenant its own
tag namespace; reach the media owner through the resource's `Scope` and pass `owner.as_ref()`.
`selected` matches values exactly as JSON: convert a stored `"10"` to `10` when the option
values are integers, or it shows no label.

Not done as the brief wrote it: `Uploads::consume` takes no scope, because a token is bound to
actor, login session, form and field before any record is named; the media owner is the
record check (`docs/security.md`).

### Added: data scoping, part 1 (XIT-158)

- `xitekit_core::Scope` (`reach`, `reach_many`), `Reached<R>`, `NoRecords`, `reach`,
  `reach_each`, and `Key::from_url`.
- Adapter: `reach`, `reach_param` (a server error when the route has no such parameter),
  `reach_all`, `reach_present`, `reach_selected` (a bulk run's stored rows, "select all"
  included); `FormLoad`, `LiveValidation`, `Reorder`. `Scope::reach_many` answers
  `(key, record)` pairs in any order and is never called with no keys.
- `testing::assert_no_leak` (searches decoded JSON, HTML and percent-encoded text too) and
  `testing::assert_same_answer` (status, body and every non-volatile header), and two-actor denial tests for
  every helper that takes a client key.
- `docs/security.md`: every entry point that takes client input or answers application data,
  its scope owner and its guard.

### Changed (breaking, XIT-158)

- `form_load(&request, &scope)` is async and returns `FormLoad` (`record()`, `fill_for`), not
  `LoadRequest`; a key outside the scope is `404`.
- `validate_request(&mut request, &scope)` returns `LiveValidation` (`record()`, `request()`).
- `button_request(.., page, &scope)`: `Button::row()` (a `Reached` record) replaces
  `Button::row_key()`; a row outside the scope is `404`. `Button` and `Reveal` take the record
  type as a parameter (default `()`).
- `reveal_request(&mut request, &table, &scope)`: `Reveal::row()`; a row outside the scope is
  `404`.
- `reorder_request(&mut request, &table, &scope)` returns `Reorder` (`request()`, `rows()`); one
  key outside the scope is `404` for the whole call.
- `selection_request(&mut request, &table, &scope)` returns the request with only the keys the
  scope reaches.

Migration: implement `Scope` per resource (scoped by tenant or owner in the query), pass it to
the helpers above, replace `button.row_key()` lookups with `button.row()`, `reveal.request().key`
lookups with `reveal.row()`, `load.key` with `load.record()`, `live.key` with `live.record()`,
and route-key lookups with `reach_param`. Delete the handler's own scope checks after these
helpers: they now answer `404` first.

### Added: spec 0.6.0-alpha.6, D72 to D75 (XIT-156)

- Repinned to spec `0.6.0-alpha.6` (`5339fc0`); `SPEC_VERSION` follows.
- D72: `TableFeatures::history` (lazy widgets only; a history widget's id is never `filter`,
  `search`, `sort`, `page` or `strict`, checked when serialized) and
  `xitekit_core::widget_query::{read, write, serialize}`, passing the spec's widget query
  vectors.
- D73: `FormRef::fill_from` / `parent` (`ParentHandle`), checked placement (only the
  `create` / `edit` refs of `async_select` fields) and key-like sources; gated sources drop
  out of `fillFrom`. `FormPage::confirm_dirty_leave`. Adapter: sealed parent handles
  (`issue_parent_handles`, `resolve_parent`, `ParentCheck`, `ParentContext`, `ParentOf`,
  `ChildRef`, `MAX_CHILD_DEPTH`, `PARENT_HEADER`, `refuse_parent_load`, `refuse_parent_save`,
  `child_saved`).
- D74: `SaveResponse::secret` with `CreatedSecret` (checked both ways, redacted `Debug`);
  `untrusted_file` and `UNTRUSTED_FILE_CSP`; `signed_in`.
- D75: `NotificationsPage` and `Notification`, with `menu_badge` and `for_menu`
  (`MAX_MENU_BADGES`).
- `Badge` colors are checked as color tokens both ways.

### Changed (XIT-156)

- `signed_out` returns a full page load (`409` + `X-Inertia-Location` for an Inertia visit, a
  redirect otherwise) with `Clear-Site-Data: "cache"`, instead of a `303` `Redirect`.
- `SecurityHeaders`: `Referrer-Policy: same-origin` by default; `no-store` on every answer to a
  call with `X-Xitekit-Parent`; `Vary: Cookie` on answers cached `private` with `max-age`.
- `revoke_locked_states` also ends the child-form handles of the login session.
- Serializing refuses a `fillFrom` source or child name that looks like a secret.
- Demo: sign-in through `signed_in`, sign-out with the new `signed_out`.
- A form sends only the values of fields it sends: a value under a name no field has (a
  model put whole into `values`) is dropped.
- `NotificationsPage` with `menuBadges` fails to serialize until `for_menu` limited the badges
  to the actor's menu as sent.
- `SecurityHeaders::referrer_policy` refuses values weaker than
  `strict-origin-when-cross-origin`; `Vary: Cookie` goes on every answer cached with `max-age`
  that is not `public` or `no-store`.
- `save_answer` fails closed (`500`) when a created secret would go to an Inertia visit.
- A `fillFrom` source hidden by displayIf (`visible: false`) is dropped when sent.

### Added: breadcrumbs registry (XIT-155)

- `Breadcrumbs` (`define`, `has`, `generate`, `trail`, `chrome`), `Trail` (`parent`, `push`,
  `push_title`, `crumbs`), `RouteParams` (`get`, `segment`), `BreadcrumbError`, limits
  `MAX_BREADCRUMB_DEPTH`, `MAX_BREADCRUMBS`, `MAX_BREADCRUMB_CALLS`, `MAX_BREADCRUMB_TITLE`, in
  the style of PHP `tabuna/breadcrumbs`; links checked as `localHref` when the trail is built.
- Adapter: `route_params(&request)` and `current_breadcrumbs(&breadcrumbs, &request)` (the
  definition named after the route's URI pattern).
- Demo: the registry in the container; the items table and item detail pages use it.

### Security: secure builder defaults (XIT-154)

#### Added

- `Secret<T>`: never serializes, `Debug` / `Display` print `[redacted]`, `expose()` /
  `into_inner()`; reading it is transparent.
- `looks_secret(name)` (words, stems, pairs, final `*_key`; splits acronyms and digits) and
  `.not_secret()` / `is_secret_name()` on `Column`, `Filter`, `Field` and `DetailItem`.
- Adapter: `SecurityHeaders` middleware (CSP with a per-request nonce for the views,
  `no-store`, `X-Frame-Options: DENY`, `nosniff`, `Referrer-Policy`, COOP,
  `Permissions-Policy`, HSTS; handler headers win; `.allow(directive, source)`; values checked
  when set) and `signed_out(to)` (clear history + `303` to a checked `LocalHref`).

#### Changed

- Serializing refuses, as a server error: an unmasked column (stack children too), a detail
  item whose cell is neither masked nor empty, a filter, a search or sort key, or a modal
  `fill` key whose name looks like a secret; a form value under such a name, or holding such a
  nested object key, that is neither empty nor masked (the `auth.*` reset `token` passes); a
  sent form or command field whose `dependsOn` names a password input, a masked or `sensitive`
  field or a secret-looking field. Reading payloads is unchanged.
- `render` sets `encryptHistory: true` on every xitekit page.
- Demo: `SecurityHeaders` as the first global middleware, `csp-nonce` meta tag in the root
  view, logout through `signed_out`.

### Added (spec 0.6.0-alpha.2, D70, D71)

- Pinned to spec `0.6.0-alpha.2` (`eb4d02b`). Additive.
- D70: `ValidateRequest` (`values`, `field`, optional `key`; `read` tells a malformed body from
  a key that breaks the key rule, `ValidateRefusal`), `target` (only a field the save would
  write), `values_for_rules` (stored values for fields the actor cannot change, so validation
  is no oracle; translatable values merge per locale), `ValidateResponse` (`valid`,
  `for_field`), `read_ignoring_key`. Adapter: `validate_request` (`400` / `404` in D70's
  order) and `validate_create_request` (forms that cannot edit a record ignore any `key`).
- D71: translatable values of every listed type. `translates`, `translations_value` (every
  listed locale; a stored value of the type's shape is shown as stored, else the type's empty
  value), `is_empty_translation`.

### Changed (D71)

- `sent_translations` reads each locale as a value of the field type (`SentTranslations::Locales`
  now holds JSON values): text, D60-cleaned lists (items under `name.locale.index`),
  `key_value` objects, option values. Locales the field does not list are ignored (no longer a
  `422`), and a `null` value is now a `422` like any non-object. A text locale sent as `null`
  reads as `""`. `masked` fields and types D71 does not translate are `Untouched` (they were read
  as text). The `422` summary is the first error's message. `TRANSLATIONS_LOCALE_MESSAGE` is
  gone; `TRANSLATION_PAIRS_MESSAGE` and `TRANSLATION_OPTION_MESSAGE` are new.
- `Field::problem` refuses `translatable` on a type D71 does not translate (`translates`), so
  such a field no longer serializes or deserializes (D71 says servers SHOULD NOT send it).
- `spatie::translatable::translation_value` takes the field instead of a locale list and
  answers every listed locale; `apply_translations` stores any type's value.

### Added (spatie bridges)

- `docs/spatie-packages.md`: xitekit adopts spatie's Rust packages (permission, medialibrary,
  translatable, tags, sluggable) and bridges them through optional adapter features.
- Adapter feature `spatie-permission`: `spatie::permission::PermissionSet` implements
  `xitekit_core::Permissions` for a spatie-laravel-permission subject (guard, team, direct and
  role permissions, wildcards when the registrar has them on; a malformed code denies, in
  `load` and `load_checked`). `is_allow_all` tells a super-admin set apart.
  `load_checked` applies the registrar's `before`; `allow_all` and `none` for super admins and
  guests.
- Adapter feature `spatie-media`: `spatie::media::MediaField` backs a `file` / `media_gallery`
  field with a spatie-laravel-medialibrary collection: `existing` items (URL or signed temporary
  URL with `TEMPORARY_URL_TTL`, generated thumbnail conversion, name, mime, size), `check` of new
  uploads against the collection's rules before `Uploads::consume`, and `save`, which attaches
  consumed uploads under the client's cleaned file name, detaches unlisted media
  (owner-checked) and stores the user's order.
- Core: `Field::translatable(locales)` and `sent_translations`, which reads a translatable
  field's saved `{locale: text}` value (`SentTranslations::{Untouched, Locales}`; `422` under
  `name` or `name.locale`; control characters get `TRANSLATION_CONTROL_MESSAGE`). Shape only:
  `required`, trimming and length stay the application's rules.
- Adapter feature `spatie-translatable`: `spatie::translatable::translation_value` (stored
  translations in the field's locales, no fallback) and `apply_translations` (set, forget, or
  leave each locale through spatie-laravel-translatable's `Translations`; removals before sets,
  so set events carry the true old value).
- Adapter feature `spatie-tags`: `spatie::tags::TagsField` backs a `tags` field with one
  spatie-laravel-tags namespace in one locale: `value`, `suggestions` and `save` (D60
  cleaning, then one transaction that matches attached tags by name first, resolves or creates
  the rest and syncs the namespace, keeping tags the form did not show; a closed field also
  accepts the attached names).

### Added (spec 0.6.0-alpha.1, D69)

- Pinned to spec `0.6.0-alpha.1` (`4e3a079`). Additive.
- Core: `UploadResponse` (the `201` of `POST {endpoint}/upload/{name}`, checked both ways, token
  left out of `Debug`), `UploadToken`, `FileItem` (`{id}` / `{token}`), `FileValue` (with
  `FileValue::existing`, the value a client starts from), `upload_file_name`,
  `is_upload_token`, `is_upload_file_name`, `is_upload_mime`.
- Core: `sent_files` reads a saved `file` / `media_gallery` value: `Untouched` when the field is
  absent from the values or readonly / disabled; `422` under `name.index` for a malformed item
  or an id outside `existing`, under `name` for `null` or one item on a list, a list on a single
  file, too many items (`maxFiles`, at most 1000), a repeated item (`{"id": 7}` and
  `{"id": "7"}` are the same) or a `required` field without a file. Tokens stay unresolved.
- Field: `max_files`, `max_size`, `sortable` builders; `maxFiles` on a `file` (with
  `multiple`) as well as a `media_gallery`. Refused: `maxFiles` on other types, `masked` /
  `mask` on upload fields, more than one `existing` on a single `file`.
- Adapter: `Uploads` (`receive`, `sent`, `consume`), `ResolvedFile`, `PendingUpload`,
  `prune_uploads` and the `UPLOAD_*` constants. An upload is stored under a random name in
  `xitekit-uploads/` and answered with a token `{id}.{secret}` bound to actor, login session,
  form and field, kept in the cache; every unresolvable token gets one refusal; consume takes
  each token once (`cache::forget`) and puts back what it took when one is gone.
  `revoke_locked_states` now ends upload tokens too.
- `Form::upload_field`: the upload field the actor is sent (hidden, gated and `visible: false`
  fields answer 404 on upload and are untouched on save). A `Form` whose `values` name an id
  outside a field's `existing`, a command with an upload field among its parameter `fields`,
  and a `FileValue` with a repeated item fail to serialize (D69 items 7, 12).
- Upload secrets are kept in the cache as SHA-256 digests; concurrent first uploads of a
  session agree on one login session through `cache::add`; `consume` takes the files of every
  upload field of a save in one call and puts back what it took on any failure.
- Demo: the new-item form has a `manual` upload field (`POST /_xk/form/admin.item/upload/{name}`).

### Breaking (spec 0.6.0-alpha.0, D68)

- Pinned to spec `0.6.0-alpha.0` (`3114223`).
- Links: `Back::href`, `Breadcrumb::href`, `Brand::href` and the stat card `href` are
  `LocalHref` (`Back::new`, `Back::parse`, `Breadcrumb::link`, `Layout::brand` and
  `Widget::href` take one; `Back::parse` returns `InvalidLocalHref`). A `MenuItem` whose
  `href` is not a same-origin target must be `MenuItem::external()`, and an external item
  cannot use `post`; both are checked when serialized and read.
- `PartialProps::errors` returns `&PageErrors`: a partial reload always carries `errors`, and
  one without it no longer reads.
- Text field `min`, `max` and `step` take a canonical decimal string for a fraction
  (`impl From<Decimal> for Bound`); a step is positive. They no longer fail as "open question
  10".
- `MenuItem` has hand-written `Serialize` / `Deserialize` and a new `MenuItem::problem`. A
  `"#"` placeholder item now fails: make it a `MenuGroup`.
- A filter `default` that does not fit the filter is refused when read too, not only when
  sent, and a present `options` list is authoritative whatever the filter type (D36, D68).
- Field `min` / `max` / `step` exist on `text`, `money` and `datetime` fields only.
- Already enforced here and now machine-checked by the spec: safe-integer wire numbers, unique
  input, filter and command names, at most 500 reorder keys. Decimal strings longer than 28
  significant digits do not fit `Decimal` and are refused.

### Added (spec 0.5.0-alpha.8 to 0.5.0-alpha.10, D65–D67)

- Pinned to spec `0.5.0-alpha.10` (`1345302`).
- D67: `FormModel::version` and `SavedModel::version` (with `FormModel::updated_at`), the
  `SaveRequest` body with `SaveRequest::conflicts` (a stored `version` is the lock, a missing
  one conflicts; else `updatedAt`), `ConflictResponse` (`{conflict: true, message?, updatedAt?,
  version?}`) and `is_lock_version`. The adapter's `save_conflict` answers `409` to a JSON client
  and the D20 `303` to an Inertia visit; `save_lock` reads the lock of a save, and
  `FormValues` keeps it aside under `_xk_lock` so a field of the same name cannot replace it.
- `RunRequest::state` and `SaveRequest::locked` read the handle with `LockedState::read`: a
  malformed one no longer fails the body (`400`) but fails to resolve, like an unknown one.
- D66: the adapter issues and checks `lockedState` tokens (`issue_locked_state`,
  `check_locked_state`, `revoke_locked_states`, `refuse_locked_state`, `LockScope`): random
  handles kept in the session, bound to actor, login session, table or form, use and record,
  with rotation grace, per-scope caps and expiry.
- D65 (layout without `shared.xk.layout` is `guest`) is renderer-side; `SharedProps::new` says
  so.

### Changed (spec 0.5.0-alpha.9)

- `LockedState` is checked both ways (a token of 16 to 1024 characters of `[A-Za-z0-9._~-]`,
  `expiresAt` a UTC instant), gains `LockedState::new` / `expires_at`, and its `Debug` no longer
  prints the token.

### Added (spec 0.5.0-alpha.7, D63–D64)

- Pinned to spec `0.5.0-alpha.7` (`5ef95eb`).
- D64: `StatDelta::label` (and the `label` field) for the comparison period, checked both
  ways (1 to 60 code points, not blank, no control character or line separator). Send it only
  to renderers on 0.5.0-alpha.7 or later: the delta object is closed.
- D63 (`attrs` on `select` / `async_select`) is renderer-side; nothing changes here.

### Changed (spec 0.5.0-alpha.7)

- `StatDelta` is no longer `Copy` (it now holds a `String`); clone it instead.

### Changed (spec 0.5.0-alpha.5, D61–D62)

- Pinned to spec `0.5.0-alpha.5` (`a60d884`).
- D62 (default widget `span`) is renderer-side: a widget without `span` stays without one on
  the wire; the docs of `Widget::span` name the default.
- D61: `Filter::nullable` is documented as the spec now defines it on every filter type:
  no wire value and no option, the `exact` / `prefix` / `in` / `range` strategies never match
  NULL, and a "not set" choice is a declared option with `strategy: "custom"`. The library
  already behaved this way (a blank parameter is "not applied", never NULL); tests now cover
  the D61 fixtures.

### Added (spec 0.5.0-alpha.3, D60)

- Pinned to spec `0.5.0-alpha.3` (`2d2743e`).
- Field types `tags` and `text_list` (`Field::tags`, `Field::text_list`, `suggestions`,
  `only_suggestions`, `max_items`); `suggestions` and `allowCreate` are refused on other
  types, `maxItems` outside these two.
- `Field::string_list(value)` cleans a submitted value as D60 says (trim, drop empty items,
  `tags` dedupe, `null` as `[]`) or gives the 422 errors under `<name>` and `<name>.<index>`;
  `MAX_STRING_LIST_ITEMS`, `MAX_STRING_LIST_ITEM`.

### Changed (spec 0.5.0-alpha.2, D58–D59)

- Pinned to spec `0.5.0-alpha.2` (`11b4324`).
- D58: `OptionsRequest::parse` reads lists as `values[name][]=..` (one item each), and
  `OptionsRequest::value`, `list` and `flag` read single values, lists and `1` / `0` booleans;
  an empty value reads as none. A dependency value with a control character, longer than 255
  characters, or a list longer than 100 items is now invalid (left out and reported by
  `OptionsRequest::has_invalid_values`: answer empty items) instead of being cleaned.
- D59: `FormRef::endpoint` and `FormRef::load_endpoint` (`/_xk/form/{form}` without one);
  `LoadRequest` (`form.schema.json#/$defs/loadRequest`) with `parse`, `sent_key` and the fill
  allowlist `fill_for`; `FillValue`. Adapter: `form_load` (400 without the header, 404 for a
  broken key) and `form_answer` (the bare form). The demo serves the new-item form's modal load.

### Added (RS-8, part 2)

- Column types `relation`, `media`, `stack` and `component` (`Column::relation`,
  `relation_many`, `media`, `stack`, `component`), `MediaDisplay` and `ColumnCount`. Stack
  children are gated one by one; their cells are keyed by child name.
- Field types `rich_text`, `markdown`, `key_value`, `file`, `media_gallery` and `component`
  (`Field::rich_text`, `markdown`, `key_value`, `file`, `media_gallery`, `component`),
  `MarkdownEditType`, `MarkdownPreview`, and `Media::new`.
- The spec fixtures `table/valid/full.json` and the new column and field fixtures round-trip.

### Added (RS-8)

- Field types `async_select`, `datetime`, `time`, `money` and `phone` (`Field::async_select`,
  `Field::date`, `Field::time`, `Field::money`, `Field::phone` and their keys), `DateMode`,
  and `Bound` for `min` / `max` / `step` in the encoding of each type.
- `Form::options_field` and the adapter's `field_options` for a form's
  `GET {endpoint}/options/{name}`; dependency values come as `values[name]=..`.
- A form's model `updatedAt` must be a UTC instant (checked both ways).

### Changed (RS-8)

- `Field::min`, `max` and `step` hold a `Bound` (was `Figure`); integer arguments work as
  before.

### Changed (spec 0.5.0-alpha.0, D54–D57)

- Pinned to spec `0.5.0-alpha.0` (`0ba3a22`). D57 (integer keys within the safe range) needed
  no change: `Key` already sends an integer beyond ±(2^53 − 1) as a string key and refuses such
  a number when read; tests cover it.
- `StatWidget` holds a `source` (`StatSource::Embedded(StatContent)` or `StatSource::Lazy`)
  instead of `value` and `delta`. `Widget::stat(..)` and `.delta(..)` build number stats as
  before.

### Added (spec 0.4.0-alpha.0)

- Detail pages (D54): `Detail`, `DetailSection`, `DetailItem`, `DetailModel`,
  `Page::detail`, `Detail::button_call`; adapter `detail_button_request`. The demo serves
  `/admin/items/{id}` with an `archive` action and a lazy stat.
- Stat value types (D55): `StatContent` (number with delta, text, date, datetime, badge,
  link, or none), `StatLink`, `StatValueType`, `Widget::stat_content`.
- Lazy stats (D56): `Widget::lazy_stat` with `.value_type(..)`, `StatWidgetResponse`.

### Changed (spec 0.3.0-alpha.2, D35–D53)

- Spec pin: `spec.lock` and `vendor/xitekit-spec/` now xitekit-spec `0.3.0-alpha.2` at
  `9603f1f` (D35–D53); `SPEC_VERSION` follows.
- **Breaking (D42):** a `perPage` the table does not offer still falls back to the table's
  size and is now listed in `meta.ignored` as `not_allowed` with its value; on a table without
  `perPageOptions` every `perPage`, the table's own size included, is `disabled`.
- **Breaking (D48):** `table_query` answers invalid filter values with `422` only for
  plain-JSON clients (`X-Xitekit: 1`). An Inertia visit (full or partial) or a document request
  gets the query with the invalid filter dropped; render the page and add
  `Page::query_errors(&query)`, which puts the messages in `props.errors` (200 instead of 422).
  New: `Client` (`Client::of`), `InvalidFilters::query`, `TableQuery::invalid`,
  `TableQuery::page_errors` / `page_errors_with`, `Page::query_errors`. `InvalidFilters` and
  `WidgetQueryError` no longer implement `Eq`.
- **Breaking (D36):** a filter `default` is applied when the query has no parameter for it,
  and reported in `meta.filters`; a blank parameter clears it. A table whose filter `default`
  is not a valid value of the filter (exactly as typed) fails to serialize.
- **Breaking (D37):** a blank parameter of a shape the filter does not take (`filter[flag][]=`
  on a boolean, `filter[status][from]=` on a select) is no value instead of a `422`.
- **Breaking (D42):** the options request's `limit` above 100 is 100 (was the default 20).
- **Breaking (D52):** `reorder_request` reads the body before the `sortableRows` check (a
  broken body on a table without `sortableRows` is `400`, not `404`), and reads it from the
  bytes as sent, so input transforms never change a string key.
- **Breaking (D51):** `ui.password.current` labels only the password input named
  `current_password` (with `autocomplete: "current-password"` or none); `currentPassword` needs
  a `label`. A `current_password` password input with another `autocomplete` fails to
  serialize on a preset form.
- **Breaking (D39):** command keys must be unique within each of `buttons.global`,
  `buttons.row` and `actions` (checked when the table is serialized).
- Error bag and validation-error keys accept `-` in the first segment (`mark-paid`, D40).

### Added (spec 0.3.0-alpha.2)

- Row and global actions (D39, D40): `CommandRequest` (`buttonRequest`), `GlobalCommandRequest`
  (`globalButtonRequest`), `Table::button_call` (`ButtonCall`, `ButtonRefusal`), `landing`
  (the `Location` of a `303` from `return`, never the `Referer`). Adapter: `button_request` and
  `Button` with `answer`, `refuse`, `conflict`, `throttled`, `forbidden`, `not_found`, per
  client; `From<laravel::Error> for Answer` (`403` / `404` as `{message}` for every client).
  The demo serves its row `archive` and a global `recount` on one `buttons/{key}` route.
- `json_call_errors` (D50): a rate-limited plain-JSON call (`X-Xitekit: 1`) outside a page
  form gets `429` with `Retry-After` and exactly `{message}`, whatever its `Accept`. The demo
  registers it.
- `IgnoreErrorBag` middleware (D51): a client's `X-Inertia-Error-Bag` never nests `errors`.
- Tests replay the spec cases `access/table-query-rules` (`tests/query_rules.rs`) and
  `access/reorder-invalid` and `access/rate-limited-submit`; the new unit fixtures round-trip.

### Added

- Selection, bulk runs and reveal (RS-7): `SelectionRequest`, `SelectedRows` (the stored
  selection per table and actor), `RunRequest` (`from_body` drops forged keys), `RunStarted`,
  `RunProgress`, `RunId`, `RevealRequest`, `RevealResponse`, `RevealValue`, `AuditEntry`, all
  checked both ways; `Table::selectable`, `has_selection`, `bulk_action`, `revealable_column`.
  Adapter: `selection_request`, `run_request`, `run_id`, `reveal_request` and `Reveal::answer`,
  which writes the audit entry through an application hook before the value goes out (a hook
  error is a `500` without the value). The demo serves all three on its items table; the
  adapter tests replay `access/locked-selection` and `access/reveal-audit`.
- `xitekit-core` re-exports `rust_decimal` and `Decimal` (`use xitekit_core::Decimal`), so an
  application names the decimal of money, figures, stat values and number filters without its
  own `rust_decimal` dependency. The demo uses the re-export.
- `PageForm::command(back)`: a row or global command route whose handler only redirects
  answers a JSON client with `buttonResponse` (`{"redirect"}`), an Inertia visit with `303`; an
  off-site target is a `500`.
- `FilterEnum`, `Filter::select_enum::<E>(name)`, `TableQuery::choice` / `choices` and
  `UnknownChoice`: a select filter's options from a Rust enum, and the applied value read back
  as a variant. An enum without variants or with two variants that share a URL value panics
  when the filter is declared. `Scalar::to_query`, `From<Scalar> for serde_json::Value`. The
  demo's items `status` filter uses it.
- `TableQuery::parse_widget_sorted` and `table_widget_query_sorted`: a lazy widget with a fixed
  sort, client `sort` ignored as `disabled`, an illegal pin refused (`InvalidSort`,
  `WidgetQueryError`; `500` from the adapter). The demo's top-items widget uses it.
- Docs: `PageForm::on_throttle`, `THROTTLE_FIELD`, the README and `docs/laravel-rust-gaps.md`
  state the D27 key rule (`email` on `auth.*`, a field the form shows elsewhere, the form-level
  alert for a key no field shows).
- `docs/backlog.md`: planned work after the 0.3.0-alpha.1 pin, as self-sufficient briefs (launch helpers, D35+ repin, deferred protocol helpers).
- Spec pin: `spec.lock` (xitekit-spec 0.3.0-alpha.1 at `2e3f09e` on the spec's `main`; first pinned
  at 0.2.0-alpha.0, then 0.3.0-alpha.0 at `0ed35ec`), `vendor/xitekit-spec/` (schema, fixtures, `SPEC_VERSION`),
  `scripts/sync-spec.sh` and `scripts/check-spec.sh`.
- `xitekit-core`: serde types and builders for forms (text, textarea, boolean, select,
  checkbox, radio fields), auth presets (login, forgot/reset password, profile, profile
  password), tables and table data, commands, menu, layout, shared props (incl. toasts),
  error bodies, money (`rust_decimal`) and phone values.
- Permission gating: `.can(..)`, `.visible_if(..)`, `.disabled_unless(..)`, resolved
  server-side with `authorize`; unresolved permissions fail serialization.
- Dashboards (`kind: dashboard`): stat widgets (safe integer, decimal string or money values;
  deltas with direction, tone and unit) and table widgets (embedded or lazy under `/_xk/`),
  gated per widget; unique widget and table ids enforced.
- `auth` layout: `Page::layout_kind`, `SharedProps::for_page`, and `render` in
  `xitekit-laravel-rust` force it for `auth.*` presets.
- Safe-integer numbers on the wire (`xitekit_core::number`).
- `xitekit-laravel-rust`: `render` through laravel-rust's Inertia middleware, `share` for the
  `xk` prop, `forbidden` / `not_found` / `invalid` errors, `FormValues` middleware.
- `examples/demo`: session-guard login (rate limited), logout, forgot/reset, profile pages, a
  dashboard with stat cards and table widgets, a policy-gated table page and row action;
  synthetic users.
- Tests: builders validated against the vendored schemas (`jsonschema`), fixture roundtrips,
  invalid fixtures rejected; a deferred-fixture list.
- CI: fmt, clippy, test, MSRV 1.99, cargo-deny (licenses), check-spec, scrub.
- Docs: `docs/laravel-rust-gaps.md`.

### Changed (review round 1 of PR #1)

- Re-pinned to spec `1327f63` and followed D16–D19: page props `schema`, `data` (table rows,
  was `table`), `xk`, `errors`, validated against `page.schema.json`; `auth.*` pages in the
  `auth` layout (`Layout::for_auth`), `profile.*` pages in `app`; one encoding per figure
  (`number::Figure`, `figure`); non-empty dashboard titles and labels, `span` within
  `grid.cols`, table widget `features`.
- Auth `links: {forgot?, register?}` per `form.schema.json`; the `provisional-auth-links`
  feature is removed.
- `xitekit-laravel-rust::render` merges only `xk.layout.kind` into the shared `xk` instead of
  replacing `xk.layout`; `SharedProps::for_page` keeps brand and switches the same way.
- Money amounts at the currency's ISO 4217 minor unit (embedded table, `ISO_4217_EDITION`);
  `Currency::new` rejects unknown and N.A. codes; `Money::new` is fallible, `Money::round`
  rounds half to even.
- Text field `min`, `max` and `step` are `Figure`s: fractions as canonical decimal strings.
- Wire enums and the builder-made structs are `#[non_exhaustive]`; `TableWidgetResponse::new`.
- `ValidationError` with no errors, a bracket key or an empty message fails to serialize.
- CI: the MSRV job checks all targets.

### Fixed

- A column hidden by `.can()` / `.visible_if()` is removed from every row's cells,
  `sort.allowed` / `sort.default` and `search` (table pages, table widgets, lazy widget
  responses); a table without visible columns fails to serialize.
- `.can()` / `.visible_if()` on fields inside commands are enforced (`Command::authorize`).
- Passwords posted as `{values: {password}}` are no longer trimmed:
  `xitekit_laravel_rust::trim_strings()` replaces the global `TrimStrings`.
- Every href is checked against the spec's href rule (`Href`, `check_href`) and fails closed;
  lazy widget URLs and form and table endpoints are checked segment by segment (no `.`, `..`,
  empty or percent-encoded segments).
- Menu groups without visible entries are hidden even when built empty.
- Demo: server-side (memory) sessions, working "remember me", the forgot-password message as a
  toast, and the Items stat links to `/admin/items` only for users who may open it.

### Added (review round 1)

- `xitekit-laravel-rust`: `trim_strings`, `trim_strings_except`, `PASSWORD_VALUES`,
  `LAYOUT_KIND_PROP`; adapter integration tests (password trimming, dotted `xk` merge,
  403/404/422 bodies, 500 for an unresolved gate).
- `xitekit-core`: `Href`, `InvalidHref`, `check_href`, `ErrorMessages`, `TableFeatures`,
  `DEFAULT_GRID_COLS`, `MoneyErrorKind`, `ISO_4217_EDITION`, `ValidationError::problem`.

### Changed (review round 1b)

- Re-pinned to spec `f954398`: same-origin action URLs and D20.
- `LocalHref` for every navigation target of an action (auth, save and command redirects,
  `redirectAfterSave`, command `href`, client action `url`, row links, the Xitekit page `url`);
  display links keep `Href`.
- A string `Key` is never `.` or `..`; command keys and field names are checked plain segments.
- A form never carries a value for a password input (D20); `Form`'s `Debug` redacts them.
- A password input with `trim: true` fails to serialize and to read (`Field::problem`).
- Hidden fields and columns are not named in `rulesClient`, `dependsOn` or
  `dependsOnSensitive`.

### Added (review round 1b)

- `xitekit-core`: `LocalHref`, `InvalidLocalHref`, `check_local_href`, `is_endpoint`, `is_name`,
  `is_command_key`, `path_segment`, `SaveResponse` / `SaveStatus` / `SavedModel`,
  `CommandResponse`, `Row::link`, `Form::password_inputs`, `Form::without_password_values`.
- `xitekit-laravel-rust`: `PageForm` and `page_form_errors` (303 to the form page for failed
  page-form submits, D20), `RequireXitekitHeader` (400 without `X-Xitekit: 1`),
  `intended_page` (the page a guest asked for, only as a same-origin `localHref`; replaces
  `Redirect::intended` in the demo's login).
- Demo: page forms behind `PageForm`, the lazy widget behind `RequireXitekitHeader`, and tests
  against the app (403 on every protected endpoint, D20, the widget header).
- `.gitleaks.toml` (one narrow allowlist for the synthetic D20 values of two vendored fixtures)
  and `.gitleaksignore`; the CI gitleaks job verifies its download and scans the tree too.

### Changed (review round 2)

- Masked cells are `{v: mask}` plus at most `class`, `color`, `icon`; masked columns need a
  `mask` and are never sortable, filterable, searchable or decorated with `copy`, `link` or
  `quick_filter`; a revealable column is masked. Table data fails for a raw cell of a masked
  column and for a meta sort, filter or search by it. Masked fields need `mask` and
  `readonly: true`. Checked in both directions.
- Command fields no longer name hidden fields in `dependsOn` or rule parameters (forms too,
  and `rulesClient` rules); `meta.ignored` reports a hidden column as `unknown`.
- Field `attrs` reject `on*` and `style` keys, non-scalar values and `value` on password inputs;
  every `class` is checked against `cssClass`.
- Fractional field `min`/`max`/`step` fail closed until the spec types them (open question 10).
- Names in queries and cell lookups are checked (column, filter, sort and search keys, cell
  keys, row buttons, meta), and `Form`, `Table` and `Envelope` run their checks when read too.
- Row `links` are kept only for visible row commands of kind `link`.
- Form, table, dashboard, widget, menu and topbar ids and `FormRef.form` are identifiers
  (`is_identifier`), both directions.
- A hidden column's relation path leaves `search.relations` (a relation left empty goes).
- `Money::round` returns `Result`; `Money::with_precision` takes minor unit..=8; `Money::parse`
  rejects more than 8 fraction digits; a money cell needs `formatted`.
- `Table::visible_data` returns `InvalidTableData`.
- `xitekit-laravel-rust`: `RequireXitekitHeader` is a struct; `RequireXitekitHeader::under`
  checks the header as global middleware, before routing.
- Demo: the lazy widget header is checked before routing; the row action reads `{rowKey}` and
  answers with a `CommandResponse`.

### Added (review round 2)

- `xitekit-core`: `Column::masked`, `Column::revealable`, `Field::masked`, `Field::attr`,
  `Mask::phone`, `Cell::icon`, `Cell::class`, `Cell::problem`, `Column::problem`,
  `TableData::problem`, `IgnoredParam::new`, `Command::row_link`, `SearchRelation::new`,
  `SearchSpec::relation`, `SearchSpec::allowlist`, `is_attr_name`, `is_css_class`,
  `is_identifier`, `is_path`, `is_sort_expression`, `MAX_PRECISION`,
  `MoneyErrorKind::InvalidPrecision`.
- `xitekit-laravel-rust`: `trim_strings_for(&[&form])` spares the password inputs of the given
  forms whatever their names.
- Tests: `SCHEMA_ONLY` pins the invalid fixtures the types leave to the schema; every other
  covered invalid fixture must be rejected.

### Changed (spec 372ed21, review round 2b)

- Re-pinned to spec `372ed21` (D21–D25).
- A string `Key` never contains `/` or `\`.
- Auth `links` are `NavHref` (D21): a same-origin path or an `https://` URL without userinfo;
  `http:` and other schemes fail both ways.
- `Page.errors` is `PageErrors`, one non-empty message per key (D23); `ErrorMessages` is
  removed. Several messages are joined with a space (`ValidationError::page_errors`).
- An `auth.*` page that carries `xk` needs `xk.layout` (D18 is now in the schema).
- Forms and tables check the URLs the client computes from their endpoint (D25), length
  included.
- `xitekit-laravel-rust`: `PageForm` answers a successful submit with `303` for Inertia visits
  and `{redirect}` for JSON clients (D22), refuses off-site and endpoint targets with a `500`,
  and flashes one message per key into the default bag (D23). `RequireXitekitHeader` lets
  Inertia visits through and is meant for the whole `/_xk/` prefix (D24).
- Demo: `/_xk/` is guarded as a whole; the row action's Inertia answer and logout are `303`.

### Added (spec 372ed21, review round 2b)

- `xitekit-core`: `NavHref`, `InvalidNavHref`, `check_nav_href`, `encode_uri_component`,
  `computed_target`, `target_problem`, `PageErrors`, `join_messages`,
  `ValidationError::page_errors`, `PartialProps`, `Page::partial`, `InvalidPage`,
  `FormModel::new`.
- Tests: the adapter and demo answers are validated against the vendored schemas; D25 and
  page fixtures are checked to fail for their own rule.

### Changed (review round 3)

- Demo: `FormValues` and `PageForm` are the outermost middleware of every page-form submit,
  with `RedirectIfAuthenticated` / `Authenticate` inside, so a guard's redirect is a `303` to
  a `localHref` for Inertia visits and `{redirect}` for JSON clients (D22). Logout
  (`/_xk/auth/logout`, `/logout`) is wrapped in `PageForm::new("/login")`, so JSON clients get
  `{"redirect": "/login"}`.
- `PageForm` docs and the README state the ordering rule.
- Demo: the items table page applies its query (`page`, the allowed `sort` keys, `search` and
  the allowlisted `search[name]`) and lists every dropped table parameter in `meta.ignored`,
  in query-string order.
  Dropped keys of masked columns are `masked`. The lazy `top-items` widget, which enables no
  `features`, reports every table parameter on its URL as `disabled`.

### Added (review round 3)

- `xitekit-laravel-rust`: `DropHeadProp` middleware (and `FRAMEWORK_HEAD_PROP`) removes
  laravel-rust's `head` prop from `Xitekit` pages, in Inertia JSON and in the page data of the
  first visit's HTML document, so they follow `page.schema.json` as sent. The demo installs it;
  the adapter and demo tests validate the unmodified page objects.

### Fixed (review round 4)

- `TableMeta::paginate` caps `page`, `perPage` and `total` at `MAX_SAFE_INTEGER` (`lastPage`
  follows), so a page number taken from a query always serializes; it no longer fails at
  render time above 2^53 − 1.
- Demo: the items table reads `page` and `perPage` as decimal digits from 1 to 2^53 − 1; a
  larger page number is unusable like `abc` (page 1) instead of a 500.
- Demo: the lazy `top-items` widget reports the legacy `filter` string as `unknown`, as the
  table page does (decisions S9), not `disabled`.
- Docs: `DropHeadProp`'s first-visit rewrite covers client-side rendering only; with an SSR
  gateway the page reaches the gateway, `head` included, before the middleware runs.

### Fixed (review round 5)

- `xitekit-core`: `encode_local_href` percent-encodes what `localHref` refuses but encoding can
  fix (a backslash, whitespace or control character in the query; a non-`pchar` byte in the
  path) and leaves the rest for `check_local_href` to refuse.
- `xitekit-laravel-rust`: `page_url` / `local_page_urls(config)` make the Inertia page `url` a
  `localHref` where encoding can, and the `CheckPageUrl` middleware answers 404 instead of a
  `Xitekit` page whose `url` still is not one (`/reset-password/..`, `%2f`, a backslash in the
  path). The demo installs both. Gap 12 no longer says there is no hook.
- `xitekit-core`: `SharedProps.i18n` follows `i18n.schema.json` when serialized and
  deserialized (keys in the `ui`, `table`, `form`, `auth` namespaces; values of 1 to 500
  characters without `<` or `>`), so markup in a dictionary fails closed; `is_i18n_key`,
  `is_i18n_value` and `i18n_problem` are public. The `i18n` fixtures run against it.
- `xitekit-core`: `Envelope` fails to serialize when `extra` holds `component`, `props`, `url`
  or `version`, which would write the key twice and replace the checked `url`.
- `xitekit-core`: on a form page, `Page::errors` and `Page::partial` drop the error-bag keys of
  fields that are not sent (hidden or not granted) and of their `_confirmation` inputs.
- `xitekit-core`: a menu group without a sent entry (all hidden, only dividers, or none) is
  left out when serialized, with or without `authorize`.
- `xitekit-core`: checked when serialized and read: `pollMs` at least 1000, toast `id` 1-64 and
  badge `text` 1-32 characters, `size` 1-12 on fields and commands, `dependsOn` entries
  (names, each once), `FormRef.fill` keys (names), and `uniqueItems` on row `buttons`,
  `sort.allowed` and the SearchSpec key lists (a relation names at least one field). The README
  lists the string rules still left to the schema.
- Docs: the README no longer lists row-command endpoints among those to wrap in `FormValues`;
  they post `{rowKey}`.
- `xitekit-core`: a `meta.ignored` entry without its query key (`param: ""`) fails both ways.

### Added (R2b, feedback from a downstream app)

- `xitekit-core`: preset fields are the application's to choose: `auth::profile_edit_with`
  (any fields before the email input, such as first and last name instead of `name`),
  `auth::register` / `auth::register_with` (the spec's `auth.register` fixture, or other
  fields before email and password), and `Form::without_field`. The preset's own email and
  password inputs keep the autocomplete the spec's `presetRules` require.
- `xitekit-core`: `Form::without_remember()` leaves the "remember me" checkbox out of
  `auth::login()`; the demo hides it with `DEMO_REMEMBER_ME=false` and then never logs in
  with a remember cookie.
- `xitekit-laravel-rust`: `WithoutRememberTokens<P>`, a `UserProvider` adaptor for user
  tables without a remember-token column: `Auth::logout` (which always stores a new token)
  works for users without one; a user who has a token still needs it replaced (gap 14).
- `xitekit-laravel-rust`: a throttled submit (`TooManyAttempts` from `rate_limit`) under
  `PageForm` answers an Inertia visit with `303` back and the message on a form field
  (`email` by default, `PageForm::on_throttle`), and other clients with `429`,
  `Retry-After` and an `errorBody` (`{"message": "Too Many Attempts."}`) instead of a bare
  429 page (gap 5). The demo's login uses it.
- `xitekit-laravel-rust`, feature `testing`: `AssertXitekit::assert_xitekit()` (component
  `Xitekit` without a page file in `resources/js/pages`, plus `kind`, `preset`, `id`
  assertions) and `inertia_visit(request, version)`.
- Demo: a minijinja root view, `resources/views/app.html`, that loads only
  `resources/js/app.ts` through Vite (no eager page imports), instead of the inline HTML.
- Docs: `docs/consumer-setup.md` (`CARGO_NET_GIT_FETCH_WITH_CLI`, the renderer as a
  `git+https` npm dependency, bundling `i-heroicons-*` icons, laravel-rust from git), and gaps
  14 to 16: `Auth::logout` and remember tokens, the `409` of an Inertia `GET` without
  `X-Inertia-Version` once there is a build (protocol behaviour, documented and tested), and
  the `E0308` of two `laravel` crates when an application takes laravel-rust from git
  (`[patch.crates-io]`).
- CI: `canary (laravel-rust 0.x)` (`scripts/canary.sh`, informational) builds and tests the
  workspace against laravel-rust's `0.x` branch on pull requests and on a schedule, without
  changing `Cargo.lock`.

### Fixed (R2b)

- `xitekit-core`: checked when serialized and read: `perPage` and `perPageOptions` entries
  from 1 to 500, `perPageOptions` non-empty and unique, `dependsOnSensitive` entries unique,
  `translatable` non-empty and unique, and the input names of a form unique (a confirmation
  field also owns `<name>_confirmation`). The README's "left to the schema" list no longer
  names them (review round 6).
- `xitekit-laravel-rust`: the `303` of an Inertia page-form answer no longer carries a
  `Retry-After` header.
- Demo: runs from `examples/demo` (its `.env`), and keeps the framework's default asset version
  (the build manifest's hash) and root view.

### Fixed (R2c: R2b review nits)

- `xitekit-core`: a preset form fails to serialize and to read when an email or password text
  input that is sent has no `autocomplete`, the application's inputs included
  (`form.schema.json#/$defs/presetRules`); before, `profile_edit_with`, `register_with` and
  `Form::field` on a preset could emit a form the schema rejects. The three "preset
  autocomplete" fixtures leave `SCHEMA_ONLY`.
- Tests: an empty remember token (`Some("")`) counts as none for `WithoutRememberTokens`
  (logout through the adaptor never stores a token), and a throttled submit's `Retry-After`
  and message round the wait up to whole seconds, in step with `X-RateLimit-Reset` (review N2).
- CI: the canary's "Cargo.lock is unchanged" step runs also when the canary fails
  (`if: always()`, review N3).

### Added (R2c, gaps reported by a downstream app)

- `xitekit-core`: table filters (`filter.schema.json`): `Filter` with a constructor per type
  (`text`, `number`, `boolean`, `select`, `async_select`, `date`, `date_range`,
  `number_range`) and builders (`options` / `option`, `multiple`, `state`, `strategy`, `size`,
  `searchable`, `nullable`, `fill_on_create`, `source`, `reset_on_change`, `default_value`),
  `FilterType`, `FilterState`, `FilterStrategy`, `FilterShape`, `OptionsSource`;
  `Table::filter`, `Column::filterable` / `filterable_by` / `searchable`. Checked both ways
  like columns: a hidden filter (gated, or of a hidden column) is absent everywhere, a masked
  column cannot carry one, names are unique, range types are ranges, async filters name their
  source and add `{endpoint}/options/{name}` to the D25 target checks. The spec's
  `page/valid/table.json`, every `filter/` fixture and `table/valid/minimal.json` round-trip.
- `xitekit-core`: `TableQuery`, the framework-free table query parser (the renderer's
  Spatie-style query: `page`, `perPage`, `sort`, `search`, `search[field]`, `strict`,
  `filter[x]`, `filter[x][]`, `filter[x][from|to]`, boolean `1` / `0` per D32) against the
  table as the actor sees it: typed values (`FilterInput`, `Date`, `SortKey`), dropped
  parameters in `ignored` with the Q13 reasons, invalid filter values as `InvalidFilters`
  (422, Q7 keys `filter.x`, `filter.x.from`, `filter.x.to`; spec S9), `meta(total)` for
  `TableMeta`; bounded (`MAX_QUERY_PAIRS`, `MAX_VALUE_CHARS`, `MAX_LIST_ITEMS`, `MAX_IGNORED`)
  and panic-free on hostile input. `TableQuery::parse_widget` for lazy widgets. No value it
  hands to the application holds a control character (U+0000 to U+001F, U+007F to U+009F): one
  in a text, async-select or text-range filter value is a 422, and a `search` / `search[key]`
  term has it replaced by a space. An empty or whitespace-only value is no value in every
  filter shape; text values (text filters, text-range bounds) are trimmed.
- `xitekit-core`: `Table::per_page_options`, `Table::pagination`, `Pagination::new` with
  `options` and `mode`.
- `xitekit-core`: async filter options (`options.schema.json`, Q6): `OptionsRequest::parse`
  (bounded `search`, `limit` 1 to 100, `cursor`, `values[name]`; control characters become
  spaces in `search` and `values[name]`, a cursor with one is dropped), `OptionsResponse::page` /
  `last`, `Table::options_filter`.
- `xitekit-core`: `Menu::activate_prefix`: the item of the current section (whole path
  segments, longest match, query and fragment ignored, root only exact); `activate` is
  unchanged.
- `xitekit-core`: `Back::new` / `Back::parse`; builders for `PageChrome` and `FormPage`;
  `Form::back` / `Form::no_back`; `Page::chrome` sets breadcrumbs and back link (`xk.page`) on
  any page, tables and dashboards included; `SavedModel::updated_at`.
- `xitekit-laravel-rust`: `table_query`, `table_widget_query`, `table_query_errors` (the 422
  body for Inertia visits too), `InvalidTableQuery`, `filter_options` (400 without
  `X-Xitekit`, 404 for an unknown or hidden options name); `render` sends a page's chrome as
  `xk.page` (`PAGE_CHROME_PROP`).
- `xitekit-laravel-rust`: `save_answer` and `command_answer` (`Answer`, with `flash`): a JSON
  client gets the whole `saveResponse` / `buttonResponse`, an Inertia visit a `303`;
  `PageForm::saves(status)` answers a handler's redirect with `{"status", "redirect"}` instead
  of the auth presets' `{"redirect"}` (gap 11).
- Demo: the items table has filters (status, price range, an async item filter with its options
  endpoint) and page sizes and uses `TableQuery` (its private parser is gone); a new-item form
  without a preset (`/admin/items/new`, `saveResponse`), the row command through
  `command_answer`, a back link on the items page, section menu activation.
- Docs: `docs/consumer-setup.md`: the order of steps for laravel-rust from git (the patch before
  `cargo add`) and the "failed to select a version for `inertia-laravel-rust`" symptom; the
  renderer's install now points to its README. Gap 17 in `docs/laravel-rust-gaps.md`.

### Changed (R2c)

- `xitekit-core`: `FilterValue` is checked both ways: an empty list, an empty range or a range
  bound that is not a string or safe integer fails to serialize and to read (the schema rejects
  them).
- `xitekit-core`: `SaveResponse` is checked both ways: `message` and the model `label` at most
  4000 characters, `updatedAt` a UTC instant, a valid model key.
- `xitekit-core`: `Table::per_page` keeps the page-size choices and mode set before (it
  replaced the whole `pagination`).

### Fixed (R2c self-review)

- `xitekit-core`: in strict mode a relation search key (`search[brand.name]`) is dropped as
  `disabled` instead of applied (spec S5, `search/strict-relation-key`), wherever `strict=1`
  stands in the query.
- `xitekit-core`: an ignored parameter of a hidden filter named by a key of a visible column
  (its name or its `filterable_by` key) keeps that key's `not_allowed` (rewriting it to
  `unknown` told that the hidden filter exists); a
  table whose filters are all hidden sends no `filters` key instead of `[]`.
- `xitekit-core`: a boolean filter is always one value (`multiple` no longer makes it a list),
  as the renderer reads it; an empty `filter[x]=` on a range filter is no filter (it was a
  422); `TableQuery::offset` saturates for a `page` set to 0 by hand; a `SaveResponse`
  `updatedAt` must name a real UTC time: a day that exists in its month (no `02-31`, leap
  years counted), hours to 23, minutes to 59, a leap second `:60` only at `23:59`.
- Demo: the row command checks the policy before it validates the body (403 before 422).

### Fixed (R2c review round 1)

- `xitekit-core`: `Table::visible_data` keeps an ignored parameter's `disabled` reason when it
  names a hidden column or filter (it was rewritten to `unknown`, which told a hidden key from
  a missing one on widgets and tables without search).
- `xitekit-core`: `Menu::activate` and `activate_prefix` never mark a hidden item or group
  active and do not look at its children (a visible child of a hidden item made the enclosing
  group active).
- `xitekit-core`: a `number` / `number_range` filter value that is integral but not a safe
  integer is a 422 (`filter.x`, `filter.x.from`, `filter.x.to`) instead of being echoed as a
  string (D19).
- `xitekit-laravel-rust`: `InvalidTableQuery` is `#[non_exhaustive]` (new in R2c; `.0` stays
  readable).

### Changed (XIT-076: spec 0.3.0-alpha.1)

- Spec repinned from 0.3.0-alpha.0 (`0ed35ec`) to 0.3.0-alpha.1 (`2e3f09e`, decisions D26–D34):
  `spec.lock` (version, commit, `schemaSha256`), `vendor/xitekit-spec/` re-synced with
  `scripts/sync-spec.sh`, `xitekit_core::SPEC_VERSION` is `0.3.0-alpha.1`. D32 (boolean filter
  `1` / `0`) is now in the pinned spec; the docs no longer call it pending.
- `xitekit-core`: `Page::partial` sends `errors` (`{}` without errors) whatever `only` names
  (D33), so `partial(&["data"])` gives `data` and `errors`; an empty `only`, or only `data` on a
  page without rows, is still refused (next to `errors`, `data` there is still left out).
- `xitekit-laravel-rust`: `render` sends a bag set with `Page::errors` as an always-prop
  (`ERRORS_PROP`), so a partial reload with `only: ["data"]` keeps it (D33;
  `docs/laravel-rust-gaps.md`, gap 18). Pages without their own bag keep the middleware's
  always-prop `errors` (the flashed bag, or `{}`).
- Docs: D26/D27 (throttled submits), D30 (asset version) and D33 in the README and
  `docs/laravel-rust-gaps.md` (gaps 5, 15, 18; gap 17 states when `expects_json` is false);
  the D32 boolean filter values with and without `options`.
- Tests: the adapter's Inertia `GET`s send `X-Inertia-Version` (D30), as the demo's already did.

### Added (XIT-076: spec 0.3.0-alpha.1)

- `xitekit-core`: `ReorderRequest` (`table.schema.json#/$defs/reorderRequest`, D34) with
  `keys()` and `op()`, checked both ways: common keys, `order` with 2 to `MAX_REORDER_KEYS`
  (500) keys, none twice (`1` and `"1"` count as one). `Table::sortable_rows()`.
- `xitekit-laravel-rust`: `reorder_request(&mut request, &table)`: `400` without
  `X-Xitekit: 1`, `404` for a table without `sortableRows`, `400` `{message}` for a body that is
  not a reorder request (a number the framework's input cannot hold, such as `1e400`,
  included); the scope (404), ability (403) and `204` stay the application's (S9). The table
  passed carries `sortableRows` as declared for the resource, never derived from the actor's
  reorder ability, so an actor without it gets the handler's 403.
- `xitekit-core`: `auth::dictionary_labels` and `auth::DICTIONARY_FIELD_NAMES` (D29).
- Tests: every fixture added in 0.3.0-alpha.1 round-trips (or, for the case-protocol one, is
  refused by its schema); builder tests reproduce `auth/valid/login-without-remember.json`,
  `auth/valid/profile-edit-application-field.json`, `page/valid/auth-login-throttled.json`,
  `page/valid/partial-data-with-errors.json`, `filter/valid/{boolean,boolean-options}.json` and
  `common/defs/errorBody/valid/too-many-attempts.json`; adapter tests for D26, D33 and D34
  (`crates/*/tests/decisions.rs`).

### Breaking (XIT-076: spec 0.3.0-alpha.1)

- D29: a preset form (`auth.*`, `profile.*`) with a rendered field that the dictionaries do not
  label and that has no non-empty `label` (such as `Field::text("first_name")` added to
  `profile.edit`, or `Field::checkbox("terms")` on `auth.login`) now fails to serialize and to
  deserialize. Give such fields a `label`; `auth::dictionary_labels` tells which need none.
  The spec's schema still accepts such forms (D29 is not machine-checked there); this crate
  enforces the server's MUST on both sides, as it does for D28.
- D28: repeated input names (a field and another's `<name>_confirmation` included) were already
  refused since R2b; the error now cites D28. No newly refused form.
- D33: `Page::partial(&["data"])` now also carries `errors` (an output change; both shapes are
  valid `partialProps`).


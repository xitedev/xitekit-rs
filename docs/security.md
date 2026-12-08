# Data scoping: what reaches the JSON (XIT-158)

xitekit pages may serve untrusted users, such as the customers of a client cabinet. Every page
prop, JSON answer and header can hold data the actor has no right to see. This document lists
every entry point of this library that takes input from the client or answers with application
data, who chooses the scope of that data, and what guards it.

## The split

**The core filters what a page declares**, once it is built with `authorize` (an unresolved
gate fails serialization):

- gated columns, fields, filters, commands, widgets and menu entries are absent;
- table cells are an allowlist of the columns that are sent;
- masked cells and secret-looking names are refused when serialized (XIT-154);
- detail items carry gate and secret-name checks;
- form `values` are an allowlist of the fields that are sent (XIT-156);
- `Notification` rejects unknown fields and links only as `LocalHref`;
- menu badges are limited to the actor's menu through `NotificationsPage::for_menu`.

**The core reaches records through a scope.** These adapter helpers take a key from the
client only through the resource's `xitekit_core::Scope` and hand the handler a `Reached`
record, never the raw key: `reach_param` (route parameters), `form_load`, `validate_request`,
`button_request`, `reveal_request`, `reorder_request`, `selection_request`, and
`reach_selected` for the stored rows of a bulk run. A key outside the scope gets the answer of a
key that does not exist: `404` with the shared not-found body, byte for byte. Keys that break the
key rule never reach the scope.

This is a guard by convention, not a proof: a scope that reaches everything, or
`Reached::map` to unrelated data, still type-checks. Keep one scope per resource and review it
like the query it is.

**Not yet type-enforced.** These still hand raw client values to application code, which must
reach them itself:

- the framework's `Params` extractor and `route_params` (use `reach_param` instead);
- `current_breadcrumbs`, whose definitions get raw route values;
- the `ParentContext` of `resolve_parent`'s `reach` callback (the callback answers a `bool`);
- `ResolvedFile::Kept` ids of an upload value (checked against the field's `existing`);
- `LockScope::form(.., Some(&key))`, which binds a token to a key the handler gives;
- the `pub selected` field of `Field` (the builder `Field::selected` takes only a `Selected`
  from an options scope), and handlers that answer options without `options_answer`.

**Options and labels share one scope.** An `xitekit_core::OptionsScope` serves both the options
endpoint (`options_answer`: empty items for invalid dependency values, cut to `limit`, checked
against the schema) and the labels of a stored or filled value (`selected`): a label shows only
for a value the scope lists, so another tenant's key labels like a key that names nothing. The
dependent-field `POST {endpoint}/resolve` (`resolve_request`, D94, D103) uses the same scope.

**The application writes the scope.** The library cannot write the query that says which rows
an actor owns. Implement `Scope` once per resource, scoping by tenant or owner in the query
itself (`WHERE id = ? AND team_id = ?`), never by loading the record and comparing afterwards.

## Entry points

"Scope owner" says who decides which records come back. "Guard" says what the library does.

### Pages and widgets

| Entry point | Client input | Data returned | Scope owner | Guard |
| --- | --- | --- | --- | --- |
| Page table, `table_query` | filters, sort, search, page | rows and cells | application (the row query) | only allowed filter, sort and search keys parse; cells are an allowlist of sent columns; masked and secret-looking cells refused |
| Engine search (D124), `search::rank`, `rank_models` | `search=` term | candidate keys, `meta.total` | application: the engine query's scope filter (`EngineScope`, required) and the SQL re-check | the table refuses an engine search over an undeclared column or one that is gated, masked, revealable, marked `Column::sensitive` or derived from sensitive columns (one index for every actor: masks are per actor, so mark sensitive columns `.sensitive()` for every actor, including those who may unmask them); every candidate is re-read `WHERE key IN (…) AND scope AND filters AND (fk IS NULL OR EXISTS related-in-scope) AND NOT held` and a key the re-check does not return is dropped; the cap (≤ 1000) is filled after the re-check, `total` ≤ cap; rank order only without `sort=` (`meta.sort` `""`), the rank never sent; a row is held in the transaction that hides a searched value, since laravel-rust does not de-index synchronously (gap 20); `ModelOptions` refuses engine specs; `engine_term` fails for a non-engine table |
| Lazy table widget, `table_widget_query(_sorted)` | widget query | rows and cells | application | as page tables; pinned sort cannot be overridden by the client |
| `include=` (D120), `TableQuery::parse_json`, `TableData::include` | relation names (plain-JSON calls and lazy widget URLs only) | related records per row | application (the related resource's scope); `RelatedRow::for_table` for its visibility and masks | only names in the actor's `includes` apply, the rest are reported like unknown ones; `visible_data` fails when `included` differs from the names the query applied and drops names the actor is not offered; related records only through `RelatedRow::for_table`; to-one outside the scope is `null` exactly as missing, to-many leaves it out and the 100 cap counts only records in scope |
| History widget (D72), `widget_query` | widget state in the page URL | rows | application | `widget_query::read` is injection-safe; ids never collide with page keys |
| Stats, lazy stats (D56) | route of the widget URL | one value | application; `reach_param` for a record's stat | the URL is not a grant: check the ability again |
| Lists and progress bars, lazy ones (D119) | route of the widget URL | rows / one reading | application; `reach_param` for a record's widget | check the ability again; rows gated with `.can` and resolved by `ListWidgetResponse::authorize`; values never masked (leave the row out) |
| Charts (D78), `ChartData`, `chart_answer` | route of the chart URL (lazy, refreshed) | labels and figures | application: aggregates come in already scoped; `ChartData` never queries | the URL is not a grant: check ability and scope on every request, refreshes included; gated charts are absent; colors are tokens, labels plain text, figures exact; `chart_answer` caches privately per actor; list refreshed chart URLs in `IdleTimeout::passive_paths` so no refresh extends the idle window, failed ones included (D78 item 7) |
| Detail page (D54) | route key | items, commands, widgets | `reach_param(&request, "id", &scope)` | `404` outside the scope; items gated, secret names refused |
| Activity "load more" (D99), `activity_paging`, `activity_page_request` | route of the activity URL, `cursor` | older entries | `reach_param` for the record; the loader queries only the actor's entries | `400` first without `X-Xitekit` or with `X-Inertia`; then the page ability `403` (before the record, so outside the scope too), record `404`, a block the actor may not see now `404` like an unknown one, each a `bare_refusal` (no body, no type, `no-store`, D157), then the cursor; the cursor is the loader's keyset sealed with AES-256-GCM under a key from the actor and the per-login secret, with record, block and URL as associated data, so another actor, login, record or block gets the empty end, as do malformed, too long or forged ones (`200 {items: [], cursor: null}`, timing as a MAC failure); `answer(.., block_visible, ..)` answers a hidden block's bare `404` itself; entries hidden after loading are skipped and more loaded before the page is cut (filter in the query: each extra load is time); past `MAX_ACTIVITY_LOADS` a short page carries a cursor after the last scanned entry, never a count; unresolved `.can(..)` is a `500`; `no-store` |
| Dashboard page commands (D100), `Dashboard::button` | none | commands for the page header | the modal form's endpoint and the link target | global `link` / `modal` only, checked for every actor (an `action`, row or bulk command fails the render even when hidden); gated with `.can(..)`; unique sent keys, at most 50; no grant: the form endpoint authorizes every call (D59, D95) |
| Detail button, `detail_button_request` | route key, `return` | `buttonResponse` | `reach_param` before building the detail | `404` outside the scope; `return` kept only for the page's own path |
| Breadcrumbs, `current_breadcrumbs` | route parameters | crumb titles | the definition | definitions get raw route values: build the trail from the reached record (`trail(name, &record)`), or reach it in the definition, never look a title up by the raw parameter |
| Shared props, `share` | none | user, toasts | application | typed `SharedProps`; put only the actor's own data there |
| Idle window, `IdleTimeout`, `Passive` | any request of a signed-in session | none | the application picks the window and lists its timer-driven URLs in `passive_paths` (`Passive` and `chart_answer` are backstops for successful answers) | a last-activity mark in the session moved only by active requests; past the window the session is invalidated before the route runs (`401` JSON, login full load for Inertia, redirect for documents) and remember-me cookies removed; a passive request never moves or starts the mark; a future mark counts as expired. Limits: remember-me outlives a session that expires on its own; Inertia polling is activity unless passive |

### Options and selected labels

| Entry point | Client input | Data returned | Scope owner | Guard |
| --- | --- | --- | --- | --- |
| `filter_options`, `field_options` + `options_answer` | name, search, cursor, `values[name]` | option items | `OptionsScope::options` | `404` for a name the actor is not sent; bounded `limit`, `search`, `cursor`; empty items for invalid dependency values; items cut to `limit`; dependency values are untrusted (re-check on save) |
| `Field::selected` via `selected` | the stored or filled value | labels of `async_select` values | `OptionsScope::labels` | a label only for a value the scope lists, each once, in value order; non-scalar values never reach the scope |
| `options::ModelOptions` (XIT-162) | search, cursor, `values[name]`; stored values | option items and labels | `ModelOptions::scoped` (no request) or the explicit `unscoped` | every query starts from the scope, `depends_on_scoped` subqueries included; term, cursor and dependency values are bound and typed; plain-identifier columns, secret-looking columns refused; offset cursor capped at 5000, never row data; repeated values are an error; labels apply only the scope; trees: every subquery (descendant `EXISTS`, ancestors for depth and paths, subtree exclusion) uses aliased copies limited to the scope by the table-unique row key (`NestedSet::key`), so an out-of-scope row is never sent, counted or named in a path |

### Forms

| Entry point | Client input | Data returned | Scope owner | Guard |
| --- | --- | --- | --- | --- |
| `form_load` (D59) | `key`, `fill[name]` | the bare form | `Scope` | `404` outside the scope or for a broken key; `NoRecords` for a form that only creates; `fill_for` allowlist; fills never carry secrets |
| Row confirms (D96) | none | `rows[].confirms` text | `Table::row_confirm`; the application for anything its closure captures | `RowNames` hands out only the row's key and its sent unmasked cells, recorded and checked again at send (changed, masked or unsent sources drop the entry); `confirms` is written only by `row_confirm` and JSON; entries for hidden, unshown or unconfirmed commands dropped by `visible_data`; blank or oversized text refused both ways; rewording only, the server re-checks every call |
| Keyless create forms (D95) | owner in the endpoint, `fill[name]` | the bare form | `reach_param` on the owner, then `NoRecords` | `FormRef::keyless` only on global command modals (refused on row, bulk, column, table and field refs, both ways); the owner reached and the create ability checked on every call of the form (load, options, resolve, validate, generate, upload, save), before the body is read and never because the page was visible; only a canonical id names the owner (an integer-keyed owner's `Scope` refuses every `Key::Str`, since `reach_param` passes `010` on as text); the save stores the owner from the path, never from values or the query (D147, checked by `access/owner-form-calls`); a stray `key` is `404` |
| `validate_request` (D70) | `key`, values, field | the field's errors | `Scope` | `404` outside the scope; `validate_create_request` ignores `key` |
| `resolve_request` (D94) | `key`, values, changed | changed fields, value patches | `Scope` | `404` outside the scope or for a malformed key, before any rule; `values_for_rules` holds no value the actor cannot see; `ResolveRequest::answer` (D103) answers nothing for an unwritable change and moves no dependent with an unseen input, `ResolveResponse::for_form` patches only seen fields; `resolve_create_request` ignores `key`; the handler checks the ability, recomputes `displayIf` and takes locked values from the stored state; a malformed key is refused before any query (a timing difference from an unknown key, as for D70) |
| `field_options_request` (D94) | `key`, name, search, cursor, `values[name]` | option items | `Scope`, then `OptionsScope` | `404` for an unreached, malformed, repeated or bracketed key before the ability and the field; `values_for_options` drops dependencies the actor cannot see and uses stored values for readonly ones; the handler checks the ability before `field` and narrows options by the record, never widening them; `filter_options` and `field_options` ignore `key` |
| Save with a key (`PUT {endpoint}/{key}`) | route key, values, lock | `saveResponse` | `reach_param` | `404` outside the scope; values allowlist; `save_conflict` sends the lock, never the values |
| `save_lock` | `updatedAt`, `version`, `locked` | none | none | reads no key |
| `child_saved` (D73) | none | `model` key and label | application | the child record is the actor's own new record |
| `resolve_parent` (D73) | `X-Xitekit-Parent` | the parent context | the `reach` callback | sealed, actor- and session-bound handle; the callback re-checks the parent record on every call; every answer to a call carrying the header is exactly `no-store` (`ChildCallNoStore` or `SecurityHeaders`, D131); the application checks the child ability before calling it (D131) |
| `generate_request` (D81) | `key`, values, generator name | one generated value, `no-store` | `Scope` | `404` outside the scope, on `auth.*` presets and for a field the save would not write (readonly, masked, hidden, not visible, no generator); `values_for_generator` keeps only values the actor sees in clear (sent for written fields, stored for readonly ones; never masked, sensitive, password, hidden or not visible values); a missing or blank input is `422` under it after these checks (`GenerateRequest::input`, `generate_invalid`, D146); the value fits `maxLength`; secrets from a CSPRNG, never logged; a uniqueness suffix (`unique_value`) counts only rows inside the actor's scope other than the record (D146, checked by `access/generate-scope`), and a save's `unique` rule must count the same rows |
| `rules_client` (D84) | none | rule strings | application | only the D84 vocabulary is sent; `in`, `not_in`, `regex`, `not_regex`, `unique`, `exists` (any case) fail; vocabulary parameters checked |

Validation oracles: a rule that looks at other records (a unique SKU, a unique e-mail) tells the
actor that a value exists somewhere. Scope such a rule to the actor's tenant, or answer a
message that does not say the value exists elsewhere. Never quote another record in a message.
The adapter test `a_uniqueness_rule_scoped_to_the_team_is_no_oracle` shows the scoped form:
another team's number answers exactly as a free one.

Uploads: a token is bound to actor, login session, form and field, not to a record (the upload
call comes before the save names one), so `Uploads::consume` takes no scope: this is a
deliberate deviation from the RS-17 brief. Another actor's token gets the one refusal every
unresolvable token gets (`tests/upload.rs`: `every_unresolvable_token_gets_the_same_refusal`
and the bindings test). What keeps a save from touching another record's media is the owner:
`MediaField` takes only a reached record, and kept ids come only from the field's `existing`,
built for that owner; another owner's media id is a `422` (`tests/spatie_media.rs`).

### Commands and selections

| Entry point | Client input | Data returned | Scope owner | Guard |
| --- | --- | --- | --- | --- |
| `button_request`, `Button::row` | `rowKey`, `return` | `buttonResponse` | `Scope` | `404` outside the scope, the same body as a key that names no row |
| `reorder_request` (D34, D52, D93) | keys | `204` | `Scope` (`reach_all`) | one key outside the scope is `404` for the whole call; nothing moves; a table whose default sort is not its named order column, one plain key ascending (`Table::order_column`), is `404` for every actor and sends no `sortableRows` |
| Widget reorder (D92) | keys | `204` | application: the widget's scope (a detail page's record scope) | `reorder_for` sends `features.reorder` only for the order column's default order without filter defaults, never on embedded widgets; the application passes the widget rows' scope to `reorder_request` and keeps order values distinct |
| `selection_request` | keys | `{count, showSelected}` | `Scope` (`reach_present`) | keys outside the scope are dropped silently |
| `run_request`, `run_id` | fields, run id | progress | stored selection, `reach_selected` | runs never read keys from the request; `reach_selected` reaches the stored keys (or, after "select all", the application's candidate rows minus the ones taken out) again; a row no longer in scope is left out, never `failed` (a `failed` count would say it exists); a run id of another actor is `404`; the poll answers `no-store` only after `run_is_bound` (this actor, this login session, D132), every miss the same bare `404` |
| `reveal_request` (§8.16) | key, column | the raw value | `Scope` | `404` outside the scope; the audit entry is written before the value goes out |
| Locked state (D66) | token | none | session | bound to actor, login session, table or form, and record |

### Uploads and spatie bridges

| Entry point | Client input | Data returned | Scope owner | Guard |
| --- | --- | --- | --- | --- |
| Signed media URLs, `SignedMedia`, `signed_media_answer` (D134) | `expires`, `signature` in the query | the stored file | adapter (signature, lifetime ≤ 15 min, login session) + application (scope, `see` on every request) | issued only in `no-store` answers (`SignedMedia::answer`) to actors who may see the media; HMAC-SHA-256 over host (with port), raw path and `expires` under a key derived from `APP_KEY` (domain-separated, not a separate key), the actor key and the per-login secret, refused unless exactly `expires` then `signature`, live, for the same actor and in the issuing session (`signed_in` / `revoke_locked_states` renew the secret); every refusal is `media_not_found()`; the `200` adds `Referrer-Policy: no-referrer`; the application keeps the query out of every log |
| Media library redirect, `MediaRedirect`, `TemporaryOverrides` (D143) | the storage's temporary URL in the `Location` of a `302` | the stored file, for at most 60 s | adapter (lifetime, headers, URL shape) + application (storage setup, scope, `see`) | only after `verified` and the scope and `see` re-check, only for `GET`; lifetime the shorter of 60 s and what the signed URL has left (a second less); `no-store`, `no-referrer`, no body, no `Access-Control-Allow-Origin`; the URL must be `https`, not on the app's own host (another registrable domain is the application's to ensure), without userinfo, fragment or any value of the request's query, raw or decoded; a failed issue is `media_not_found()`; overrides (type, `no-store`, `attachment` but for raster images) signed by the storage; within its lifetime a bearer link (D143 item 5); the application keeps the `Location` out of every log and the URL out of payloads |
| Media endpoint, `media_answer` (D130) | media id | the stored file | application (record scope, `see` ability) | the handler checks session, scope and ability on every request (`media_answer` checks nothing); every failure after that, storage included, is `media_not_found()`; unknown, out of scope and no ability are the same `media_not_found()` (bare `404`, `no-store`); the `200` carries the stored type, `nosniff`, `no-store`, `sandbox` CSP, `CORP: same-origin`, no ACAO, and `attachment` for anything but a raster image, with a sanitized name |
| `Uploads::receive` (D69, D128) | one file | an upload token, `no-store` | token store | `404` unknown or hidden field, then `403` without the save ability or for a readonly field, then the type detected from the content; the token is bound to actor, login session, form and field, single use; every unusable token on a save is the same `422` under the field |
| `Uploads::sent`, `consume` | tokens, kept ids | none | token store; kept ids from the field's `existing` | tokens of another actor, session, form or field do not resolve; kept ids only from `existing`, which the handler builds for the reached record |
| `spatie::media::MediaField::existing`, `save` | none (owner from the handler) | media URLs | `MediaField::new` takes a `Reached<&ModelRef>` | the owner went through the actor's scope; `save` detaches only the owner's media |
| `spatie::tags::TagsField::suggestions` | none | tag names of a type | `TagScope` | `TagScope::None` (default) offers nothing; `Namespace` only for a namespace the actor may read whole (one per tenant); `AttachedTo` the tags of reached records |
| `spatie::tags::TagsField::value`, `save` | typed names (save) | the record's tag names | the handler's `Taggable`; the namespace | take the `Taggable` of a reached record; `save` matches a typed name or slug against the whole namespace, so a namespace several tenants write into is an oracle: one namespace per tenant is the only isolation |

### Two-factor (D76)

| Entry point | Client input | Data returned | Scope owner | Guard |
| --- | --- | --- | --- | --- |
| `TwoFactor::sign_in` | none (after the password check) | a redirect | the store (`enrollment`, `device_remembered`) | no sign-in with two-factor on; the challenge id is opaque and server-side; the same answer whether or not the actor is locked |
| `TwoFactor::challenge` | `code` or `recovery_code`, `remember_device` | a redirect or `422`/`429` | the challenge in the cache (actor id, credentials version) | 5 tries per challenge, 10 per actor per 15 min, every 10th failure of the actor locks (15 min doubling to 4 h; failures forgotten 24 h after the last one, never given back by an accepted code), attempts reserved before the check and not counted while locked; a challenge older than an enable, confirm or disable is refused; step replay refused; recovery codes consumed once |
| `TwoFactor::action` | `current_password` or `code`; `code` for confirm | `twoFactorResponse`, `no-store` | the signed-in actor | plain JSON only; `403` for actions the state does not offer; password re-auth 5/min; a setup is bound to the actor, the session and the actor's latest sign-in (a later sign-in in any session ends it, D155), `409` otherwise; wrong confirm codes count toward the setup's cap and the per-actor throttle (`429` under the lock, a valid code included); a refused action changes nothing; devices revoked and other sessions signed out on confirm, devices revoked on disable |
| `TwoFactor::guard` | the session, `xk_2fa_remember` | none | the store | a session not bound to the actor's current credentials is signed out (that session only); the remember-me companion is bound to the enrollment and the remember token; a required actor is confined to the settings page |

The application's duties for two-factor: keep the secret encrypted and codes and device tokens hashed; make `accept_step` and `consume_recovery_code` atomic (one conditional update or delete); call `forget_devices` on a password change or reset and on "log out other sessions"; call `TwoFactor::reset_lockout` only after a change that proved the actor (a password change asking for the current password in a session that passed the second factor, a reset through the actor's mailbox) and on an administrator's two-factor reset; route every login through `TwoFactor::sign_in` (the guard signs out what skips it).

Conformance (D101, D149, SEC-1, SEC-4): `access/options-scope` runs through `testing::cases::run_resource_case` (`examples/demo/src/tests_access.rs`): options only from rows in the actor's scope, in key order, whole body compared; a field the actor may not see and an unknown name both `404`; out-of-scope labels and the hidden column's values are leak values. Since D149 the case also sends `search` and `key`: `field_options_request` reaches the key through the scope first (one bare `404` for an unknown, padded, junk, `..`, repeated, bracketed or out-of-scope key, also for an actor without the form ability), then the form ability (`403`), then the field (`404`); `ModelOptions::search` on the label column only, with the D41-cleaned term, inside the scope also with a key (a multi-word term matches each word, a superset of D149's whole-term substring that stays inside the label and the scope; D149 does not check it yet); `ModelOptions::exclude` with the reached record's key (never one from the request) where the picker must not offer the record itself. Dependency values (D150): answer with `options.query().for_field(&form, field, record)`, which keeps only the field's own `dependsOn` names, drops a value its `select` does not offer, reads a seen readonly dependency from the record when a key reached one, and never uses an unseen one (sent or stored); every such value then gives empty items, never a `422`. Adapters that drop the scope or the `see` gate, ignore the search or the dependencies, trust sent dependency values, search another column, keep the record under `excludeSelf` or check the ability before the key fail the case (tests).

Conformance (D102, SEC-1): `access/validate-scope` runs the same way. A sent `key` is reached through the actor's scope (`404` outside it, unknown or malformed, a string `"1"` read as `1`) before the save ability (`403`, with or without a key); a field the actor's save would not write (hidden, masked without `unmask`, readonly without its `update` ability, unknown) answers `{errors: {}}` whatever was sent, a right guess included. On a form that can edit a record, always use `validate_request`, `resolve_request` and `field_options_request`, even without record-aware rules; `validate_create_request`, `resolve_create_request` and `field_options` are for forms that cannot edit one. Answer with `validate_answer`: `200` `{errors: {}}`, or `422` with exactly `{errors}` for the field and no top-level `message` (the runner compares it strictly on `/validate` steps). Adapters that drop the scope, skip the mask or the `update` gate, check the ability first or only with a key fail the case (tests). The case cannot tell a hidden text field without rules from a shown one, so the demo checks that a hidden field is never a `target` directly.

Conformance (D103, SEC-1): `access/resolve-scope` runs the same way, with the key and ability order of D102. A change of a field the actor cannot write (absent, masked without `unmask`, readonly without `update`, unknown) answers exactly `{fields: [], values: {}}` (`ResolveRequest::changed_field` is `None`), a right and a wrong guess of a hidden value alike. `ResolveRequest::answer` (with `ResolveDependent` declarations, including a server-side `displayIf` input) enforces this whatever the handler computed: a dependent that does not depend on the change never moves, and a `displayIf` dependent of the change is patched only to `null`. A writable change lists only dependents the actor is sent whose other inputs it reads (`ResolveRequest::reads`: seen unmasked; a readonly input is the stored value), each `displayIf` dependent of the change with the visibility the sent value gives it, cleared to `null`; the answer is stateless. `ResolveResponse::for_form` strips `dependsOn`, rules and `fillFrom` of names the actor is not sent (and `fillFrom` sources hidden by `displayIf`), so no field spec names a hidden field; an emptied `dependsOn` (and its `disableUntilDependenciesSet`) is not sent. The case has no dependent with a second input, so the demo checks that rule directly; whether a readonly input is read from the stored record cannot be observed through the case DSL.

Conformance (D104, SEC-1): `access/notifications-scope` runs the same way. The inbox lists only the actor's own rows (filter by owner in the query), newest first; a read of another actor's id answers the same `404` as an unknown id (same bytes, tested), and read-all touches only the actor's rows (the runner compares every row's read state in `effects.db`). `menuBadges` counts rows inside the actor's scope (`0` sends no badge) and names only entries the actor's menu shows (`NotificationsPage::for_menu`, which serialization requires). Answer with `notifications_answer`, which sets `Cache-Control: no-store`. Pages (D156): read `page` with `notifications_page` (a bare `400` for `0`, `02`, `-1`, `two`, an empty or a repeated one), take `perPage + 1` own rows from `(page - 1) * perPage` in the same order to set `hasMore`, count `unreadCount` over every own row, send the badges on every page and answer a page past the end empty. Every refused read answers the same bytes and headers (no message or trace id that differs per id or request); D159 lets only a fresh `X-Request-Id` or `X-Trace-Id` of one shape and CSP nonces of one length differ, the runner applies the same rule to its refused-read and `404` groups (a divergence: D159 names the twins only) and fails a request id two answers share, so turn other per-request headers (`Server-Timing`, `X-Runtime`, `traceparent`, `X-Correlation-Id`, rate-limit counters, `ETag`, `Age`) off on these answers. Adapters that drop the owner, the scope or the menu gate, or read-all every inbox, read `page` loosely, shift a page or put a per-request value in a refused read fail the case (tests).

Conformance (D105, SEC-1): `access/palette-scope` runs the same way against `GET /_xk/palette`. After the header check (`400`, `RequireXitekitHeader` before routing), check the palette ability (`403`), then answer every request `palette_request` refuses with `palette_answer(&PaletteResponse::empty())`. Each module is gated by its own ability, lists only rows inside the actor's scope, and matches only columns the actor sees unmasked (a masked column must not be an oracle); match with `col(..).contains(q)`, which escapes `%` and `_`, never with the term as a `LIKE` pattern. The answer is `Cache-Control: no-store`. A call with `X-Xitekit: 1` is answered as JSON whatever its `Accept` (`RequireXitekitHeader`), so a refusal is `{message}`, not an HTML page. Pages (D148): fetch `pageSize + 1` rows inside the scope by key after the cursor's key, so whether more remain is decided inside the scope (a last page followed only by rows out of reach carries no cursor), and seal the last key with `PaletteSearch::next_page`; every next page runs the same scoped, unmasked search again. Adapters that drop the scope, the module gate, the mask, the escaping, the ability or `no-store`, ignore `pageSize`, count rows outside the scope for the cursor or skip the scope on a next page fail the case (tests).

Conformance (D91): the seven `access/two-factor-*` cases run through `testing::cases::run_auth_case` (`examples/demo/src/tests_cases.rs`): challenge window and replay, recovery codes once, lifetime, attempt cap, per-actor throttle across challenges, no bypass through a reset or remember-me, settings actions and the enrollment guard; every credential, secret, recovery code and submitted code is a leak value of every answer. `TwoFactor::limits` refuses limits looser than D76. Still review-only (D91): device cookie attributes, concurrent recovery-code use, `Retry-After`. Since D155 `access/two-factor-setup` runs a setup with the server's own secret: the runner computes each code from the captured `otpauthUri` (`factor.uri`); `confirm` without a live setup (none, capped, expired, issued before the actor's latest sign-in) `409`, under the lock `429`, a code of another setup `422`; the confirm's time step refused at the challenge; a refused `enable` or `disable` changes nothing; `disable` and the next `confirm` revoke remembered devices.

Conformance (D106, SEC-1): `access/account-enumeration` runs through `run_auth_case`. Login, reset-link and reset must answer an unknown email exactly as a known one, the echo of the email aside: login `422` / `303` with the `auth.failed` text under `email`; a reset-link request `200` `{redirect: <forgot page>, message: auth.forgot.sent}` to a JSON client (nothing flashed) and `303` back with one `success` toast to an Inertia visit, whether or not the account exists (send the mail only when it does; a per-account resend limit must answer like a success); a reset with a wrong token `422` / `303` to the one reset page with the `auth.reset.invalid` text under `email` (the demo keeps `PageForm::resolve`'s `/reset-password/{token}` only for invalid input, so a wrong token is never echoed in a URL). The runner compares each twin answer with its known twin and checks the preset's catalog text. Lift the submit limits in the test adapter. Still review-only: timing (hash a dummy password for an unknown login), `Set-Cookie`, the mail content (registration: D107 below).

Conformance (D107, SEC-1): `access/account-enumeration` also pairs sign-ups. An accepted sign-up never signs in and answers every email alike: `200` `{redirect: <done page>, message: auth.register.sent}` to a JSON client (nothing flashed), `303` to the done page with one `success` toast to an Inertia visit. An email that has an account changes nothing (send its owner a notice); a new email is a pending account that cannot sign in (its login answers `auth.failed`) until the emailed link page sets its password, so a password sent with a sign-up never becomes active. A refused sign-up answers the same errors for every email and never says the email is taken. The runner also checks `effects.db` (the actor's row unchanged) through `CaseBackend::table_rows`. The link (single-use, expiring, bound to its email) and the mail stay review-only.

Conformance (D158, SEC-5): `access/sign-up-link` runs through `run_auth_case` with the demo's mail recorded (`CaseBackend::sent_mail`). A new email's sign-up mails one link to the reset page (`mail_link`: built from `APP_URL`, never the request's host); only the latest link of a pending email works, once, for that email only and for `linkMinutes`; its submit sets the password entered there and the latest sign-up's name and ends signed out at the login page; the sign-up password never works; a reset request for a pending email mails nothing; a reset link is single-use. The link page is exactly `no-store` with `Referrer-Policy: no-referrer` (`link_page_answer`). The runner compares each step's mails, requires every link on the application's origin (also under a forged `X-Forwarded-Host`) and fails any answer that echoes a mailed link or a link page's token. The demo trusts no proxy, so a forged `X-Forwarded-Host` never reaches it; `crates/xitekit-laravel-rust/tests/mail_link.rs` proves `mail_link` ignores it with every proxy trusted, and an application runs the case with its production proxy trust. Review items stay as D158 lists them: the notice to a taken email's owner, mail text, a per-email sign-up throttle and the timing of the sign-up answer.

Conformance (D111, SEC-1): `access/phone-enumeration` runs through `run_auth_case` with phone accounts only. Password login, sign-in by code, reset-code request and phone sign-up answer the actor's number and a number without an account alike (`auth.failed` under `phone`; `auth.otp.sent` to the code or reset page), and a wrong code on the code and reset pages is `auth.otp.invalid` under `code` for both. `effects.sms` checks that sign-in and reset codes go only to the actor's number, sign-up codes only to new numbers, at most one per number per interval and the daily cap per number over the last 24 hours. The code and reset pages never show the number. The adapter lifts per-session and per-client caps and keeps the per-number limits. Still review-only: timing, the per-prefix and global budgets, number changes, the SMS text and the session binding of a pending request.

### Other

| Entry point | Client input | Data returned | Scope owner | Guard |
| --- | --- | --- | --- | --- |
| Palette search (D79), `palette_request`, `palette_answer` | `q`, `module`, `cursor` | module titles and result links | application: modules the actor may open, results in the actor's scope | `400` without `X-Xitekit` or with `X-Inertia`; every other bad request and every cursor that does not open is `{modules: []}`; cursors sealed with AES-256-GCM, bound to actor, login session, module and term (`PaletteSearch::answer` refuses any cursor it did not seal and keeps only the asked module on a next page), so they never carry an offset or keyset in clear and never widen the scope; pages of `pageSize` decide whether more remain inside the scope (`pageSize + 1` scoped rows) and run the scoped, unmasked search again on every page (D148); binding to the login session is stricter than D148 (a cursor dies at sign-out, read as the end of the list); cross-actor cursors, expiry and paging past 50 are not yet checked by a case; the palette never mints the per-login secret; match only values the actor sees unmasked; `no-store`; throttle per actor, keep `q` out of logs |
| Relation cells, counters, quick filters (D90) | none | related labels, counts, links | application: counts and items inside the actor's scope of the related resource | `Table::related_href` only for a filter the related page's table sends to the actor with a valid key, never depending on whether rows exist; send no cell for a single relation whose record is outside the scope or missing, so both answer alike (D145, checked by `access/relation-counts`); many-relation items and `more` inside the related scope; `cell.filter` dropped unless a visible unmasked column's `quick_filter` names a sent non-range non-boolean filter |
| Page tabs, user menu (D85, D86) | none | titles, `localHref` links | application | gated entries absent; tabs and menu entries re-authorize on visit |
| Realtime (D82) | none | run progress, `{}` for notifications | adapter (`authorize_run_channel`, `authorize_notifications_channel`) + application (re-check, actor key) | a run channel only for the actor and login session `bind_run` tied the run to (id ≥ 128 bits) and while the application's re-check confirms; the notifications channel only for the signed-in actor's own key; a new sign-in or another actor's bind forgets bound runs; an existing socket is not closed on sign-out (no framework hook), and with the cookie session driver a replayed older cookie still carries its bound runs; the notifications event carries nothing, the renderer reloads through the scoped inbox; `ChannelAuthNoStore` makes every answer of the auth endpoint exactly `no-store` (D132); a syntactically invalid channel name gets the framework's `400`, independent of any run (gap 21) |
| Brand version (D89) | none | the build string | application | app layouts only; leave out where the build should stay private |
| Notifications (D75) | none | title, message, href, badges | application | closed shape, `LocalHref` only, badges via `for_menu`; content is the application's: never another tenant's names in a title |
| Error pages (D127), `ErrorPages` | none | status, message, retry wait, support id | adapter | message generic or app-given, never the error's text (debug builds included); `reference` only as an opaque id the server or a trusted proxy sets; closed props (`ErrorProps`) |
| Custom page props | any | any | application | the core does not see them |

## What a downstream app still does

- Implement a `Scope` per resource, scoping by tenant or owner in the query.
- Implement an `OptionsScope` per option source and answer options with `options_answer`;
  build `Field::selected` from `selected`.
- Pick a `TagScope` for tag suggestions, and pass a reached owner to `MediaField`.
- Use the scoped helpers: `reach_param` for routes, and the scope argument of `form_load`,
  `validate_request`, `button_request`, `reveal_request`, `reorder_request` and
  `selection_request`; `reach_selected` for the rows of a run.
- Scope uniqueness rules and notification content.
- Compute chart figures in the actor's scope (like `meta.total`) and leave out a chart whose
  figures derive from values the actor sees masked or not at all.
- Check custom page props.
- Cap pending uploads per field with `Uploads::max_pending` where the default is too high,
  declare `maxSize` and `maxFiles`, and list on a save only the record's own stored media of
  that field as `existing`, so a kept `{id}` of another record or field is refused (D154).
- Re-check ability and scope on every lazy widget load, signed media request (after the
  signature), child-form call (parent form abilities and parent record) and engine search,
  and cache no authorization decision across requests (D153): the access cases change the
  actor's roles or team mid-session and expect the next call to follow. Flush a permission
  cache from the application's own change events, never from the test adapter.
- Back an engine-searched picker with `ModelOptions::engine_hits` (D152): ask the engine for
  the label column only, inside the actor's scope attributes, pass every candidate, and let
  the source re-check each against its current row in the scope and label it from the row;
  never answer from engine documents, and keep no or a blank term and `key` lookups in SQL.
- Bind every upload token, child-form handle, run id, signed media URL and activity or
  palette cursor to the actor and login session that obtained it (D151): the access cases
  now present a peer's value on the same team and expect the refusal, then the peer's own use
  to succeed. The adapter's token store, handles, `bind_run`, `SignedMedia`,
  `activity_paging` and `PaletteSearch::next_page` do this when given the actor's key.
- Install `SecurityHeaders` (preferably `.strengthen()`) and `DocumentHead` as global
  middleware before `RequireXitekitHeader`, keep any custom CSP strict, and keep pages,
  `/_xk/` and media out of `cors.paths` (D133): no `Access-Control-Allow-*` header for any
  origin.
- Add two-actor denial tests per resource: actor A asks for B's key, and the answer equals the
  answer for an unknown key (`testing::assert_same_answer`) with none of B's data in the body
  or headers (`testing::assert_no_leak`).

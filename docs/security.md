# Security

How the crates keep data and secrets on the server: permissions, masked values, the secure defaults, response headers and CORS, data scoping, and every entry point with its scope owner and guard. The contract's model is xitekit-spec `docs/security.md`.

## Permissions

Entries take `.can("admin.items.manage")`, `.visible_if(bool)` (and fields also
`.disabled_unless(bool)` / `.readonly_unless(bool)`). Call `.authorize(&perms)` with anything
that implements `xitekit_core::Permissions` (your user, a set of codes, a closure) before
rendering. Hidden entries are removed; serializing an unresolved `.can` fails instead of
leaking the entry. A hidden column is gone from the rows' cells, `sort` and `search` too, and
gated fields inside commands are resolved with the command. Nothing that is sent names a
hidden entry: not another field's `dependsOn` or rule parameters (`same:secret`), not
`rulesClient`, not a column's `dependsOnSensitive`, and a dropped query parameter that names a
hidden column is reported in `meta.ignored` as `unknown`, like a column that does not exist,
and a hidden column's relation path (`brand.name`) leaves the SearchSpec's `relations`.
This only shapes the UI: endpoints must still check policies.

With [spatie-laravel-permission](https://github.com/spatie/laravel-permission-rust) (roles,
guards, teams, wildcards; the PHP package's tables), enable the adapter feature
`spatie-permission` and pass a `xitekit_laravel_rust::spatie::permission::PermissionSet`:
`PermissionSet::load(&registrar, subject).await?` loads the subject's direct and role permissions
in its guard and team with one spatie call; build it once per request. The application enables a
laravel-rust database driver feature, as for any database code. Build the `Subject` from the signed-in model and a
tenant whose membership you have checked; the bridge trusts the team it is given. The
registrar's `before` callback is not applied by `load`: use `PermissionSet::allow_all()` after
your own super-admin check, or `load_checked(&registrar, subject, codes)`, which asks spatie's
`User::can` per code (so list only the codes the page gates on). See [`docs/spatie-packages.md`](spatie-packages.md).

A translatable field (`Field::text("title").translatable(["en", "uk"])`, D71) holds
`{locale: value}`, each locale a value of the field type: text for `text`, `textarea`,
`rich_text` and `markdown`, a string list for `tags` and `text_list`, an object for
`key_value`, option values for `select`, `radio` and `checkbox` (`xitekit_core::translates`;
`Field::problem` refuses other types). `xitekit_core::translations_value(&field, &stored)`
builds the sent value with every listed locale (the type's empty value where none is stored).
`sent_translations(&field, &values)` reads a saved value: `Untouched` when the field was
absent, readonly, disabled, masked or hidden; a non-object is a `422` under `title`; locales
the field does not list are ignored; each locale is checked for its type (D60 cleaning for
lists, items under `title.en.0`), and an empty value (`""`, `[]`, `{}`, `null`) is a removal.
`required` per locale stays the application's rule. With
[spatie-laravel-translatable](https://github.com/spatie/laravel-translatable-rust), enable the
adapter feature `spatie-translatable`: `spatie::translatable::translation_value` builds the
field's value from the stored translations (no fallback locale, so an untranslated locale shows
empty), and `apply_translations` sets and forgets locales through spatie's `Translations`
before the model is saved.

Live validation (`POST {endpoint}/validate`, D70) reads its body with
`xitekit_laravel_rust::validate_request` (`400` without the header or for a malformed body,
`404` for a `key` that is not a key). With a `key`, load the record through the actor's scope
(`404`) and check the ability (`403`) before any rule runs; then
`ValidateRequest::target(&form)` is the field to validate (`None` for a field the save would
not write: answer `ValidateResponse::valid()`), `values_for_rules(&form, &stored)` replaces the
values of fields the actor cannot change with the stored ones, and
`ValidateResponse::for_field` keeps only the field's errors.

Dependent fields (`POST {endpoint}/resolve`, D94) read their body with
`xitekit_laravel_rust::resolve_request(&mut request, &scope)` in the same order (`404` for a
`key` that is not a key or that the scope does not reach, then the ability, `403`), or with
`resolve_create_request` for a form that cannot edit a record (`key` ignored). Then
`ResolveRequest::changed_field(&form)` (`None`: answer `ResolveResponse::empty()`),
`values_for_rules(&form, &stored)` (sent values of editable fields, stored values of `readonly`
ones, and nothing for a field the actor cannot see, so a rule that needs one keeps the outcome
the load sent; a field hidden by `displayIf` keeps its sent value, so recompute `displayIf`
from these values and let a field it hides feed no other rule), and
`resolve.answer(&form, dependents)` (D103) with each dependent the handler computed as
`ResolveDependent::new(name).patch(value)`, plus `.display_if(input, visible)` for a
server-side `displayIf`: empty for a change the actor cannot write; only dependents of the
change whose other inputs the actor reads (`ResolveRequest::reads`); a `displayIf` dependent of
the change with its visibility on every call, patched only to `null`; others without
`visible`; patches only of listed fields. `ResolveResponse::for_form` is the
lower-level answer: it drops patches of fields the actor cannot see and strips hidden names
from the specs. Still the handler's: locked values (D66) from the stored state for the record
(rules that depend on an ambiguous state skipped), never consuming an upload token, and in a
child form the child ability and parent first (D73).

A `tags` field over [spatie-laravel-tags](https://github.com/spatie/laravel-tags-rust) (adapter
feature `spatie-tags`) goes through `spatie::tags::TagsField`, one namespace in one locale:
`value(&taggable)` and `suggestions(limit)` build the field, and `save(&field, &values,
&taggable)` cleans the value as D60 says and replaces the model's tags of that namespace in one
transaction. Unknown names become tags; other namespaces and tags whose name in the locale is
not a valid label (so the form did not show them) stay attached, and resaving the shown value
changes nothing. `required` stays the application's rule.

## Data scoping (XIT-158)

The core filters what a page declares; it cannot know which records an actor may see. Every
helper that takes a key from the client therefore takes the resource's
`xitekit_core::Scope` and hands back a `Reached` record, never the raw key:

```rust
use xitekit_core::{Key, Scope};

struct TeamInvoices { team_id: i64 }

impl Scope for TeamInvoices {
    type Record = Invoice;
    type Error = laravel::Error;

    async fn reach(&self, key: &Key) -> laravel::Result<Option<Invoice>> {
        let Key::Int(id) = key else { return Ok(None) };
        // WHERE id = ? AND team_id = ?: the scope is in the query
        Invoice::find_for_team(id.get(), self.team_id).await
    }
}
```

`reach_param(&request, "id", &scope)` reaches a route key (detail pages, updates, destroys,
detail buttons, lazy stats of a record). `form_load`, `validate_request`, `button_request`,
`reveal_request`, `reorder_request` and `selection_request` take the scope as their last
argument. `reach_selected` reaches the stored rows of a bulk run. Override `Scope::reach_many`
with one query for selections and reorders: it returns `(key, record)` pairs in any order,
misses left out, and is never called with no keys.

A key outside the scope is answered exactly as a key that does not exist (`404`, the shared
body); selections drop it silently; runs leave it out, never count it `failed`. Keys that break
the key rule never reach the scope. `NoRecords` is the scope of a form that only creates.
This is a guard by convention: a scope that reaches everything still type-checks, so keep one
scope per resource. `docs/security.md` lists what is not type-enforced yet (the framework's
`Params`, breadcrumb definitions, parent callbacks, upload kept ids, the `pub selected` field of
`Field`, and handlers that answer options without `options_answer`).

Option lists and selected labels go through one `OptionsScope` (`options_answer`,
`selected`); tag suggestions through a `TagScope`; media through a reached owner. What stays the
application's: the scope queries, uniqueness rules (scope them to the tenant, or answer a message that does not say the value exists),
notification content and custom page props. `docs/security.md` lists every entry point, its
scope owner and its guard. Test each resource with two actors: `testing::assert_same_answer`
(out of scope equals unknown, byte for byte) and `testing::assert_no_leak` (none of the other
actor's markers in the body or headers).

## Masked values

The server masks a value before it leaves (§6a.3, D113); the raw value never travels. Three
masks exist, each with a constant prefix so the length does not leak:

- `Mask::phone(keep)` (`keep` 0..=8): `•••• ••`, followed by a space and the last `keep` digits
  only when `keep` ≥ 1 and the number is E.164 with at least `keep + 7` digits.
- `Mask::full()`: always `••••••••`. The right kind for secrets, tokens and document numbers.
- `Mask::partial(keep)` (`keep` 1..=4): `•••• ` plus the last `keep` code points of the value
  trimmed of white space when it has at least `2 × keep + 4` of them and they are all ASCII
  letters or digits, else `••••••••`. For IBANs, card and account numbers.

`Mask::apply(&value)` turns the value an unmasked actor would receive (a phone value by its
`number`) into the mask string, `None` for null; `Mask::cell(&value)` builds the cell. Send
`full` and `partial` only to renderers pinned on spec 0.7.0-alpha.1 or later.

A masked column (`Column::masked(Mask::phone(4))`) is never sortable, filterable or
searchable, takes no `copy`, `link` or `quick_filter` decoration, and stays out of the table's
`sort` and `search`. Each of its cells is `{v: null}` or a `Cell::masked(mask)` whose string
has the shape its column's mask produces: `{v: mask}` plus at most `class`, `color` and
`icon`, because any other key could carry or rebuild the raw value. `Page::table`, table
widgets and lazy widget responses fail instead of sending a raw cell, or a string of another
shape, for a masked column, or a `meta` that sorts, filters or searches by it (cells are checked
when the data is sent, not when a page is read). A masked field (`Field::masked`) is
read-only; its form value is `null` (the default) or a string of its mask's shape, checked when
serialized and when read.

## Secure defaults (XIT-154)

xitekit pages may serve untrusted users (a client cabinet). Inertia keeps page props in the
browser history, filter, sort, search and modal `fill` values travel in GET queries, and
`dependsOn` values go to `/resolve` and options URLs. So the builders refuse to send secrets,
without any setup:

- `xitekit_core::Secret<T>` never serializes (a page, a cell or a form value holding one fails
  the render) and prints `[redacted]` in `Debug` / `Display`. `expose()` gives the value to
  server-side code. Keep API keys, tokens and hashes in it. It does not zero its memory on drop,
  and its `PartialEq` is not constant-time: compare secrets with a constant-time check.
- `xitekit_core::looks_secret(name)` splits a name into words (at `_`, `.`, `-`, brackets,
  digits and camelCase humps, so `APIToken` is `api` + `token`) and flags secret words
  (`password`, `pass`, `pin`, `secret`, `token`, `jwt`, `otp`, `salt`, `ssn`, ...), words
  containing a secret stem (`accesstoken`, `SECRETKEY`; not `tokenizer`, `secretary`), pairs
  (`api_key`, `private_key`, `session_id`, `recovery_codes`, `verification_code`,
  `card_number`, ...) and a final `key` after anything but an ordinary word (`stripe_key`;
  not `sort_key`, `public_key`, `idempotency_key`).
- Such a name fails the render as an unmasked column (stack children included), a detail item
  whose cell is neither masked nor empty, a filter, a search or sort key, a modal `fill` key,
  or a form value that is not empty and whose field is not masked. Object and list form values
  (`key_value`) are walked: a nested secret-looking key with a value fails too. The hidden
  `token` of an `auth.*` preset (the reset link's token) passes.
- A password input, a masked or `sensitive` field, or a field whose name looks like a secret is
  never another field's `dependsOn` target, in forms and in command parameter fields.
- Flag-style names are refused as well until marked: `has_password`, `otp_enabled`,
  `token_type`, `password_changed_at`, `api_key_prefix`. Mark such an entry `.not_secret()`
  (columns, filters, fields, detail items); the opt-out is per entry, never global. A masked
  field's value is trusted to be the mask string, as a masked cell's is.
- `render` sets Inertia's `encryptHistory` on every xitekit page; `render(page)
  .encrypt_history(false)` opts one out. `signed_out("/login")` (after `auth.logout()`)
  clears the history and answers every visit `303` to a checked `LocalHref` (D162;
  `{"redirect"}` behind `PageForm`); `signed_in(&request, target)` (after `auth.login(..)` or
  an impersonation change) clears it and ends in a full page load (D74; an Inertia visit gets
  `409` + `X-Inertia-Location`, other clients a redirect). `signed_in` also ends the locked-state tokens, upload tokens and child-form handles of the
  previous login session; `signed_out` sends `Clear-Site-Data: "cache"`. After a password
  change, call `password_changed(&request)` before the form's redirect (D236): it ends the same
  tokens and handles and clears the history, and the actor stays signed in. The sign-in target
  must be an Inertia route, the renderer drops its client caches and channel subscriptions,
  and refusing the ended session's channels and signed URLs needs a server-side session store.
- `SecurityHeaders` (a global middleware, first) sends a CSP with a per-request nonce (handed to
  `vite(..)` and `{{ csp_nonce() }}`; add `<meta property="csp-nonce" nonce="{{ csp_nonce() }}">`
  to the root view for Vite's later chunks), `Cache-Control: no-store, private`,
  `X-Frame-Options: DENY`, `nosniff`, `Referrer-Policy: same-origin`,
  `Cross-Origin-Opener-Policy`, `Permissions-Policy` and HSTS (`includeSubDomains`). Scripts
  need the nonce; styles allow inline (`<style>` from the progress bar and components); images
  any HTTPS origin. A header the handler set is kept; `.strengthen()` instead replaces a weaker
  one (`Cache-Control` without `no-store` unless `private` with `max-age`, a looser framing,
  referrer, opener or HSTS rule, a `Permissions-Policy` missing one of its directives), sends its CSP next to one
  already set (the browser enforces both) and always sends `nosniff`. Static files
  (`/build/assets/` and `/vendor/` by default, `.static_paths([..])`) are not `no-store`: a
  successful or `304` `GET`/`HEAD` there that looks like a file (`Last-Modified` or `ETag`, no
  cookie, not HTML or JSON) keeps its own `Cache-Control` or gets
  `public, max-age=31536000, immutable`
  (`.static_cache_control(..)`); a path with `..`, `//`, `\` or `%` is never static.
  `.allow("connect-src", ..)` adds a source, `.csp(..)`, `.hsts(..)`, `.without_hsts()` and the
  other setters change a rule for the application, and invalid values panic at start-up.
  `testing::assert_same_answer` masks each response's CSP nonce (header and page) before
  comparing.

Since spec 0.6.0-alpha.6 (D72–D75, XIT-156):

- `SecurityHeaders` forces `Cache-Control: no-store` (exactly, since XIT-274) on every answer
  to a call that carries `X-Xitekit-Parent` (a child form), and adds `Vary: Cookie` to an answer the handler
  cached `private` with `max-age` (a lazy stat, D56).
- `untrusted_file(headers)` marks a served upload `nosniff` with
  `Content-Security-Policy: sandbox; default-src 'none'` (`UNTRUSTED_FILE_CSP`).
- `SaveResponse::secret(CreatedSecret::new(label, value))` sends a created secret once, in the
  JSON answer of a modal or drawer save only; `CreatedSecret` checks the value (1 to 4096
  printable ASCII characters, no spaces) and its `Debug` leaves the value out.
- A `fillFrom` source is never a secret-looking field (D74), and a `fillFrom` child name never
  looks like a secret.

- A form sends only the values of the fields it sends (an allowlist): a value under a name no
  field has, such as the rest of a model put whole into `values`, is dropped. Table cells of
  columns that are not sent are dropped the same way, and menu badges need `for_menu`.

These checks run when a page is serialized, not when one is read. What stays the
application's: authorization on every endpoint, a server-side session driver,
`SESSION_ENCRYPT`, `Secure` / `HttpOnly` / `SameSite` cookies, and masks for every value an
actor may not see raw (see the renderer's "Security model").

## Security headers and CORS (D133)

Every page, full page load, `/_xk/` answer and refusal carries `no-store`, `nosniff`, a strict
referrer rule, `X-Robots-Tag: noindex, nofollow` and a strict CSP; the case runner checks it
(`access/security-headers`).

- Append `SecurityHeaders` and `DocumentHead` as global middleware **before**
  `RequireXitekitHeader` (and outside any compression layer), so its `400` and every error
  answer go out with the headers too. `SecurityHeaders::new()` keeps a header a handler set;
  `.strengthen()` replaces a weaker one, so prefer it when handlers set their own headers.
- Keep the CSP strict (`testing::cases::csp_strict_problems` states the rule): `default-src`
  holds `'self'` (or is `'none'`); no wildcard, scheme source or `unsafe-*` keyword in
  `default-src` or `script-src`(`-elem`/`-attr`); `object-src 'none'` (or inherited from
  `default-src 'none'`); `base-uri` and `frame-ancestors` `'self'` or `'none'`;
  `form-action` holds `'self'` with no wildcard or scheme. `.csp(..)`,
  `.allow("script-src", ..)` and `.without_csp()` can each break it.
- `.cache_control(..)` must keep `no-store` (it panics at start-up otherwise).
- No CORS for pages, `/_xk/` or media: never put them under the framework's `cors.paths`
  (default `api/*`; with credentials and any origin it mirrors `Origin`). A preflight from a
  foreign or `null` origin gets no `Access-Control-Allow-*` header.

## Entry points: what reaches the JSON (XIT-158)

xitekit pages may serve untrusted users, such as the customers of a client cabinet. Every page
prop, JSON answer and header can hold data the actor has no right to see. This section lists
every entry point of this library that takes input from the client or answers with application
data, who chooses the scope of that data, and what guards it.

### The split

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

### Entry points

"Scope owner" says who decides which records come back. "Guard" says what the library does.

#### Pages and widgets

| Entry point | Client input | Data returned | Scope owner | Guard |
| --- | --- | --- | --- | --- |
| Page table, `table_query` | filters, sort, search, page | rows and cells | application (the row query) | only allowed filter, sort and search keys parse; cells are an allowlist of sent columns; masked and secret-looking cells refused |
| Engine search (D124), `search::rank`, `rank_models` | `search=` term | candidate keys, `meta.total` | application: the engine query's scope filter (`EngineScope`, required) and the SQL re-check | the table refuses an engine search over an undeclared column or one that is gated, masked, revealable, marked `Column::sensitive` or derived from sensitive columns (one index for every actor: masks are per actor, so mark sensitive columns `.sensitive()` for every actor, including those who may unmask them); every candidate is re-read `WHERE key IN (…) AND scope AND filters AND (fk IS NULL OR EXISTS related-in-scope) AND NOT held` and a key the re-check does not return is dropped; the cap (≤ 1000) is filled after the re-check, `total` ≤ cap; rank order only without `sort=` (`meta.sort` `""`), the rank never sent; a row is held in the transaction that hides a searched value, since laravel-rust does not de-index synchronously (gap 20); `ModelOptions` refuses engine specs; `engine_term` fails for a non-engine table |
| Table export (D245), `export_request`, `ExportRequest` | `format`, `selection`, the table query | a CSV or XLSX file | application (the row query and the table's own ability, checked first) | `400` without `X-Xitekit`, `404` without `export`, `403` without the export ability (never implied by `see`), `429` over 10 a minute; only sent columns, masks, `sensitive` columns masked for everyone, formula guard, `422` over `maxRows` before any byte, `attachment`, `no-store`, `nosniff`; read selected keys again through the scope |
| Saved views (D246), `views::views_answer` | view id, `name`, `state` | the actor's own views | the store, keyed by user, tenant and table (`ViewStore`) | one bare `404` for every foreign or unknown id, before the body is read; pairs checked and reduced on save and on every answer, so no hidden column's name is stored or returned; CSRF on writes (web middleware); `no-store` |
| Lazy table widget, `table_widget_query(_sorted)` | widget query | rows and cells | application | as page tables; pinned sort cannot be overridden by the client |
| `include=` (D120, D188–D190), `TableQuery::parse_json`, `TableData::include` | relation names, trimmed of Unicode White_Space as `str::trim` does (D192) (plain-JSON calls without `X-Inertia` and lazy widget URLs only; a visit, partial or full, or a document request of a table page reads none, D188–D190; lazy widget URLs still read it under any client class, to be closed with their case) | related records per row of the answered page only (D193) | application (the related resource's scope); `RelatedRow::for_table` for its visibility and masks | only names in the actor's `includes` apply, the rest are reported like unknown ones; `visible_data` fails when `included` differs from the names the query applied and drops names the actor is not offered; related records only through `RelatedRow::for_table`; to-one outside the scope is `null` exactly as missing (D194), to-many leaves it out and the 100 cap counts only records in scope |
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
| Idle window, `IdleTimeout`, `Passive` | any request of a signed-in session | none | the application picks the window and lists its timer-driven URLs in `passive_paths` (`Passive` and `chart_answer` are backstops for successful answers) | a last-activity mark in the session moved only by active requests; past the window the session is invalidated before the route runs (`401` JSON, a `302` redirect to the login page for a page visit, Inertia or not, `303` after a write, D161) and remember-me cookies removed; a passive request never moves or starts the mark (`GET /_xk/notifications` and `GET /_xk/session` always passive, D244); a mark more than `clock_tolerance` (default 60 s) in the future counts as expired (XIT-551). `session_status` answers only the caller's own remaining seconds, `session_keep_alive` extends only on a CSRF-checked `POST`. Limits: remember-me outlives a session that expires on its own; Inertia polling is activity unless passive |

#### Options and selected labels

| Entry point | Client input | Data returned | Scope owner | Guard |
| --- | --- | --- | --- | --- |
| `filter_options`, `field_options` + `options_answer` | name, search, cursor, `values[name]` | option items | `OptionsScope::options` | `404` for a name the actor is not sent; bounded `limit`, `search`, `cursor`; empty items for invalid dependency values; items cut to `limit`; dependency values are untrusted (re-check on save) |
| `Field::selected` via `selected` | the stored or filled value | labels of `async_select` values | `OptionsScope::labels` | a label only for a value the scope lists, each once, in value order; non-scalar values never reach the scope |
| `options::ModelOptions` (XIT-162) | search, cursor, `values[name]`; stored values | option items and labels | `ModelOptions::scoped` (no request) or the explicit `unscoped` | every query starts from the scope, `depends_on_scoped` subqueries included; term, cursor and dependency values are bound and typed; plain-identifier columns, secret-looking columns refused; offset cursor capped at 5000, never row data; repeated values are an error; labels apply only the scope; trees: every subquery (descendant `EXISTS`, ancestors for depth and paths, subtree exclusion) uses aliased copies limited to the scope by the table-unique row key (`NestedSet::key`), so an out-of-scope row is never sent, counted or named in a path |

#### Forms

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
| `resolve_parent_call` with a child `key` (D223, D224) | `X-Xitekit-Parent`, body `key` | the child form's own answer | `ParentContext::allows_key`, then the child's own scope | `404` for a `create` handle with a key, a key outside the child scope or of no row |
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

#### Commands and selections

| Entry point | Client input | Data returned | Scope owner | Guard |
| --- | --- | --- | --- | --- |
| `button_request`, `Button::row` | `rowKey`, `return` | `buttonResponse` | `Scope` | `404` outside the scope, the same body as a key that names no row |
| `reorder_request` (D34, D52, D93) | keys | `204` | `Scope` (`reach_all`) | one key outside the scope is `404` for the whole call; nothing moves; a table whose default sort is not its named order column, one plain key ascending (`Table::order_column`), is `404` for every actor and sends no `sortableRows` |
| Widget reorder (D92) | keys | `204` | application: the widget's scope (a detail page's record scope) | `reorder_for` sends `features.reorder` only for the order column's default order without filter defaults, never on embedded widgets; the application passes the widget rows' scope to `reorder_request` and keeps order values distinct |
| `selection_request` | keys | `{count, showSelected}` | `Scope` (`reach_present`) | keys outside the scope are dropped silently |
| `run_request`, `run_id` | fields, run id | progress | stored selection, `reach_selected` | runs never read keys from the request; `reach_selected` reaches the stored keys (or, after "select all", the application's candidate rows minus the ones taken out) again; a row no longer in scope is left out, never `failed` (a `failed` count would say it exists); a run id of another actor is `404`; the poll answers `no-store` only after `run_is_bound` (this actor, this login session, D132), every miss the same bare `404` |
| `reveal_request` (§8.16) | key, column | the raw value | `Scope` | `404` outside the scope; the audit entry is written before the value goes out |
| Locked state (D66) | token | none | session | bound to actor, login session, table or form, and record |

#### Uploads and spatie bridges

| Entry point | Client input | Data returned | Scope owner | Guard |
| --- | --- | --- | --- | --- |
| Signed media URLs, `SignedMedia`, `signed_media_answer`, `signed_media_range_answer` (D134, D217) | `expires`, `signature` in the query | the stored file | adapter (signature, lifetime ≤ 15 min, login session) + application (scope, `see` on every request) | issued only in `no-store` answers (`SignedMedia::answer`) to actors who may see the media; HMAC-SHA-256 over host (with port), raw path and `expires` under a key derived from `APP_KEY` (domain-separated, not a separate key), the actor key and the per-login secret, refused unless exactly `expires` then `signature`, live, for the same actor and in the issuing session (`signed_in` / `revoke_locked_states` renew the secret); every refusal is `media_not_found()`; the `200` adds `Referrer-Policy: no-referrer`; a `Range` is handled only after the URL verified, by `signed_media_range_answer` (the media endpoint's ranges plus that header), and a redirect-mode URL redirects it unchanged (D217); the application keeps the query out of every log |
| Media library redirect, `MediaRedirect`, `TemporaryOverrides` (D143) | the storage's temporary URL in the `Location` of a `302` | the stored file, for at most 60 s | adapter (lifetime, headers, URL shape) + application (storage setup, scope, `see`) | only after `verified` and the scope and `see` re-check, only for `GET`; lifetime the shorter of 60 s and what the signed URL has left (a second less); `no-store`, `no-referrer`, no body, no `Access-Control-Allow-Origin`; the URL must be `https`, not on the app's own host (another registrable domain is the application's to ensure), without userinfo, fragment or any value of the request's query, raw or decoded; a failed issue is `media_not_found()`; overrides (type, `no-store`, `attachment` but for raster images) signed by the storage; within its lifetime a bearer link (D143 item 5); the application keeps the `Location` out of every log and the URL out of payloads |
| Media endpoint, `media_answer` (D130) | media id | the stored file | application (record scope, `see` ability) | the handler checks session, scope and ability on every request (`media_answer` checks nothing); every failure after that, storage included, is `media_not_found()`; unknown, out of scope and no ability are the same `media_not_found()` (bare `404`, `no-store`); the `200` carries the stored type, `nosniff`, `no-store`, `sandbox` CSP, `CORP: same-origin`, no ACAO, and `attachment` for anything but a raster image, with a sanitized name; `media_range_answer` (D214) serves one satisfiable `bytes=<start>-<end>` of a `GET` as `206` with `Content-Range` and the same headers, only after that decision (a refusal never carries `Content-Range` or a `416`); a range past the end of a served file gets the whole file (a `416` with `bytes */<size>` also conforms, D216); a range running past the end is served up to the last byte and a reversed one gets the whole file (D218) |
| `Uploads::receive` (D69, D128) | one file | an upload token, `no-store` | token store | `404` unknown or hidden field, then `403` without the save ability or for a readonly field, then the type detected from the content; the token is bound to actor, login session, form and field, single use; every unusable token on a save is the same `422` under the field |
| `Uploads::sent`, `consume` | tokens, kept ids | none | token store; kept ids from the field's `existing` | tokens of another actor, session, form or field do not resolve; kept ids only from `existing`, which the handler builds for the reached record |
| `spatie::media::MediaField::existing`, `save` | none (owner from the handler) | media URLs | `MediaField::new` takes a `Reached<&ModelRef>` | the owner went through the actor's scope; `save` detaches only the owner's media |
| `spatie::tags::TagsField::suggestions` | none | tag names of a type | `TagScope` | `TagScope::None` (default) offers nothing; `Namespace` only for a namespace the actor may read whole (one per tenant); `AttachedTo` the tags of reached records |
| `spatie::tags::TagsField::value`, `save` | typed names (save) | the record's tag names | the handler's `Taggable`; the namespace | take the `Taggable` of a reached record; `save` matches a typed name or slug against the whole namespace, so a namespace several tenants write into is an oracle: one namespace per tenant is the only isolation |

#### Two-factor (D76)

| Entry point | Client input | Data returned | Scope owner | Guard |
| --- | --- | --- | --- | --- |
| `TwoFactor::sign_in` | none (after the password check) | a redirect | the store (`enrollment`, `device_remembered`) | no sign-in with two-factor on; the challenge id is opaque and server-side; the same answer whether or not the actor is locked |
| `TwoFactor::challenge` | `code` or `recovery_code`, `remember_device` | a redirect or `422`/`429` | the challenge in the cache (actor id, credentials version) | 5 tries per challenge, 10 per actor per 15 min, every 10th failure of the actor locks (15 min doubling to 4 h; failures forgotten 24 h after the last one; an accepted code clears the window count and the failures toward the next lockout but keeps served lockouts, D191), attempts reserved before the check and not counted while locked; a challenge older than an enable, confirm or disable is refused; step replay refused; recovery codes consumed once |
| `TwoFactor::action` | `current_password` or `code`; `code` for confirm | `twoFactorResponse`, `no-store` | the signed-in actor | plain JSON only; `403` for actions the state does not offer; password re-auth 5/min; a setup is bound to the actor, the session and the actor's latest sign-in (a later sign-in in any session ends it, D155), `409` otherwise; wrong confirm codes count toward the setup's cap and the per-actor throttle (`429` under the lock, a valid code included); a refused action changes nothing; devices revoked and other sessions signed out on confirm, devices revoked on disable |
| `TwoFactor::guard` | the session, `xk_2fa_remember` | none | the store | a session not bound to the actor's current credentials is signed out (that session only); the remember-me companion is bound to the enrollment and the remember token; a required actor is confined to the settings page |

#### Active sign-ins (D254)

| Entry point | Client input | Data returned | Scope owner | Guard |
| --- | --- | --- | --- | --- |
| `SignIns::handle` | the session | none | the store | no entry, an unreadable one or one of another actor ends the session before the handler runs; a store that does not answer fails the request; an ended entry is never written again (create only if absent, update only if present, a marker for handles made from a session id); the `cookie` session driver is refused |
| `SignIns::form`, `state` | none | the actor's own sign-ins: known product names, the address, times, a random id | the signed-in actor | `form` is `None` for an impersonated session (answer `403`); no session id, handle or user agent; an impersonating session is in its impersonator's list only |
| `TwoFactor::guard` with the registry | the session | none | the registry | an impersonating session is ended with its impersonator's sign-in, not by a new generation of the impersonated user |
| `SignIns::action` | an id in the path, `current_password` or `code` | `sessionsResponse`, `no-store` | the signed-in actor | plain JSON only; `403` while impersonated; re-authentication before the id is looked at; the id is looked up among the actor's own, `404` alike for a foreign, unknown or ended one; the remember token is replaced and remembered devices are forgotten |
| `SignIns::handle` with `remembered` (D255) | the cookie `__Host-xk_browser_…` (name and secret) | a new session and the next secret, `no-store` | the store's record of the browser | only a page visit of a guest without a pending sign-in step, never an excepted route; secret compared in constant time by its hash; replaced by one compare-and-set, the last one accepted for 60 s, and longer only while no answer with the new one went out; any other forgets the browser and ends its sign-in; the actor is read again through the application's lookup, with the same password and two-factor state; the marker of an end is looked for after the sign-in is written; unproved; a hard end of at most 90 days; refused over plain HTTP; nothing of the cookie in a log, an answer or the list |
| `SignIns::forget_on_sign_out` | the same cookie | none | the store's record of the browser | `POST` to the sign-out path from the same origin only (`Origin`, `Sec-Fetch-Site`); runs before the CSRF check and can only end the presented browser; always removes the cookie |
| `NewBrowser` through `TwoFactor::sign_in` (D256) | none (after the password or the provider) | a redirect | the application's lookup, the store's records of known browsers | an unknown browser gets a new session id and nobody signed in; cookies are looked at only after the first factor; the redirect is the same when locked, over a limit or without an address |
| `NewBrowser::page`, `resend` | the session's attempt; `resend` is plain JSON with `X-Xitekit: 1` | `auth.browser`; `{status: "sent"}`; `409` without an attempt; `no-store` | the attempt in the cache | nothing of the account, no masked address; the mail goes after the answer to the address as verified now; 1 a minute, 10 an hour, 3 resends; a resend that sends nothing keeps the code |
| `TwoFactor::confirm_browser`, `NewBrowser::submit` | `code`, `remember_device` | a redirect, or one `422` for wrong, used, expired and replaced; `429` while locked; `no-store` | the attempt in the cache | 8 digits from a CSPRNG, kept as a keyed hash bound to attempt and actor, compared in constant time; tries counted before the comparison, 5 per attempt, 10 in 15 minutes per actor with a growing lock; one sign-in per attempt by an atomic add; over when the password, a block or two-factor changed; a new session id |
| The trusted browser of D256 | the cookie `__Host-xk_trusted_…` | none | the store's record | `HttpOnly`, `Secure`; only its hash is stored; per actor, 90 days at most; it skips this step alone, never a two-factor challenge |
| `NewBrowser::issue_pass` | none: a console call of the application | a code shown once | the operator | 65 bits, 15 minutes, one sign-in; refused for an actor with two-factor; needs the password too; compared while the actor is locked; earns no trust; its log line holds no code |
| `confirm::PasswordAttempts` | none | none | the actor and the sign-in | 5 a minute and 20 an hour per sign-in, 60 an hour per actor, reserved before the check; the key is a digest of the handle, which a new session id does not change |

#### External providers (D215)

| Entry point | Client input | Data returned | Scope owner | Guard |
| --- | --- | --- | --- | --- |
| `SocialAuth::start` | none (the query is ignored) | a redirect to the provider, `no-store`, `no-referrer` | the session (link intent) | `404` for a provider not offered or not configured; 10 a minute per address (`429`); a link only through a live intent of this actor and login session, otherwise a `sign_in` record for a guest; a signed-in actor without an intent goes home |
| `SocialAuth::callback` | `code`, `state` (read by laravel-rust; for Telegram by this crate, `state` compared in constant time with the flow record's) | a `303`, `no-store`, `no-referrer` | the flow record in the cache (mode, provider, actor, login session; single use, 10 min) | no record, another provider's, an expired or reused one, a provider error, failed claims, an unknown identity, a blocked actor, a provider needing two-factor without it, an actor signed in by then, throttles: one answer (login page with `PROVIDER_FAILED` under `email`, or the settings page with a `failed` toast); a found actor goes through `TwoFactor::sign_in`; the provider's text only in the log |
| `SocialAuth::action` (`link`, `unlink`) | `provider`, `current_password` or `code` | `socialResponse`, `no-store` | the signed-in actor | plain JSON only; `422` under `provider` for one not offered; `403` for an action the state does not offer; re-authentication as `TwoFactor::action`; unlink in the application's locked transaction; link and unlink end the actor's other sessions (`TwoFactor::end_other_sessions`) |

The application's duties for external providers: store links with unique `(provider, subject)` and `(actor, provider)` and answer a unique-key race as `Taken`; never find an actor by email; unlink in one transaction that locks the actor and checks another way to sign in is left; delete an actor's links on a password reset, an administrator's two-factor reset and with the actor; audit through `SocialAccounts::on_event`; keep the session cookie `SameSite=Lax` and the cache shared.

Telegram (`SocialProviderConfig::telegram`): the code is exchanged with HTTP Basic at the fixed token endpoint and the ID token is verified against Telegram's fixed JWKS URL (RS256 or ES256 only, a `crit` header refused, `jku`/`x5u`/`jwk` never read), then its claims; the scopes are `openid profile` (never `phone`); `preferred_username` is display text only; two-factor is required for sign-in and linking. Token and key answers over 64 KiB are refused (after reading: the client reads whole bodies within its 10 s timeout), the client follows no redirects and never retries; the callback compares `state` before it reads `error`, and refuses a repeated `state`, `code` or `error`; `TELEGRAM_REDIRECT_URI` must be absolute (`https://`, plain `http://` only in `local` and `testing`), otherwise the provider is off (`404`), so `redirect_uri` never comes from the request's host. The client honours the process's `HTTPS_PROXY`: an application that sets one trusts it with the Basic credentials.

The application's duties for two-factor: keep the secret encrypted and codes and device tokens hashed; make `accept_step` and `consume_recovery_code` atomic (one conditional update or delete); call `TwoFactor::revoke_devices` on a password change or reset, on "log out other sessions" and on an administrator's reset (`PasswordChanged` lifts the lockout, so only for a proved change; `PasswordReplaced` for a reset by mail or phone code or a password an administrator set); call `TwoFactor::reset_lockout` only after a change that proved the actor (a password change asking for the current password in a session that passed the second factor, a reset through the actor's mailbox) and on an administrator's two-factor reset; route every login through `TwoFactor::sign_in` (the guard signs out what skips it).

Conformance (D101, D149, SEC-1, SEC-4): `access/options-scope` runs through `testing::cases::run_resource_case` (`examples/demo/src/tests_access.rs`): options only from rows in the actor's scope, in key order, whole body compared; a field the actor may not see and an unknown name both `404`; out-of-scope labels and the hidden column's values are leak values. Since D149 the case also sends `search` and `key`: `field_options_request` reaches the key through the scope first (one bare `404` for an unknown, padded, junk, `..`, repeated, bracketed or out-of-scope key, also for an actor without the form ability), then the form ability (`403`), then the field (`404`); `ModelOptions::search` on the label column only, with the D41-cleaned term, inside the scope also with a key (a multi-word term matches each word, a superset of D149's whole-term substring that stays inside the label and the scope; D149 does not check it yet); `ModelOptions::exclude` with the reached record's key (never one from the request) where the picker must not offer the record itself. Dependency values (D150): answer with `options.query().for_field(&form, field, record)`, which keeps only the field's own `dependsOn` names, drops a value its `select` does not offer, reads a seen readonly dependency from the record when a key reached one, and never uses an unseen one (sent or stored); every such value then gives empty items, never a `422`. Adapters that drop the scope or the `see` gate, ignore the search or the dependencies, trust sent dependency values, search another column, keep the record under `excludeSelf` or check the ability before the key fail the case (tests).

Conformance (D102, SEC-1): `access/validate-scope` runs the same way. A sent `key` is reached through the actor's scope (`404` outside it, unknown or malformed, a string `"1"` read as `1`) before the save ability (`403`, with or without a key); a field the actor's save would not write (hidden, masked without `unmask`, readonly without its `update` ability, unknown) answers `{errors: {}}` whatever was sent, a right guess included. On a form that can edit a record, always use `validate_request`, `resolve_request` and `field_options_request`, even without record-aware rules; `validate_create_request`, `resolve_create_request` and `field_options` are for forms that cannot edit one. Answer with `validate_answer`: `200` `{errors: {}}`, or `422` with exactly `{errors}` for the field and no top-level `message` (the runner compares it strictly on `/validate` steps). Adapters that drop the scope, skip the mask or the `update` gate, check the ability first or only with a key fail the case (tests). The case cannot tell a hidden text field without rules from a shown one, so the demo checks that a hidden field is never a `target` directly.

Conformance (D103, SEC-1): `access/resolve-scope` runs the same way, with the key and ability order of D102. A change of a field the actor cannot write (absent, masked without `unmask`, readonly without `update`, unknown) answers exactly `{fields: [], values: {}}` (`ResolveRequest::changed_field` is `None`), a right and a wrong guess of a hidden value alike. `ResolveRequest::answer` (with `ResolveDependent` declarations, including a server-side `displayIf` input) enforces this whatever the handler computed: a dependent that does not depend on the change never moves, and a `displayIf` dependent of the change is patched only to `null`. A writable change lists only dependents the actor is sent whose other inputs it reads (`ResolveRequest::reads`: seen unmasked; a readonly input is the stored value), each `displayIf` dependent of the change with the visibility the sent value gives it, cleared to `null`; the answer is stateless. `ResolveResponse::for_form` strips `dependsOn`, rules and `fillFrom` of names the actor is not sent (and `fillFrom` sources hidden by `displayIf`), so no field spec names a hidden field; an emptied `dependsOn` (and its `disableUntilDependenciesSet`) is not sent. The case has no dependent with a second input, so the demo checks that rule directly; whether a readonly input is read from the stored record cannot be observed through the case DSL.

Conformance (D104, SEC-1): `access/notifications-scope` runs the same way. The inbox lists only the actor's own rows (filter by owner in the query), newest first; a read of another actor's id answers the same `404` as an unknown id (same bytes, tested), and read-all touches only the actor's rows (the runner compares every row's read state in `effects.db`). `menuBadges` counts rows inside the actor's scope (`0` sends no badge) and names only entries the actor's menu shows (`NotificationsPage::for_menu`, which serialization requires). Answer with `notifications_answer`, which sets `Cache-Control: no-store`. Pages (D156): read `page` with `notifications_page` (a bare `400` for `0`, `02`, `-1`, `two`, an empty or a repeated one), take `perPage + 1` own rows from `(page - 1) * perPage` in the same order to set `hasMore`, count `unreadCount` over every own row, send the badges on every page and answer a page past the end empty. Every refused read answers the same bytes and headers (no message or trace id that differs per id or request); D159 lets only a fresh `X-Request-Id` or `X-Trace-Id` of one shape and CSP nonces of one length differ, the runner applies the same rule to its refused-read and `404` groups (a divergence: D159 names the twins only) and fails a request id two answers share, so turn other per-request headers (`Server-Timing`, `X-Runtime`, `traceparent`, `X-Correlation-Id`, rate-limit counters, `ETag`, `Age`) off on these answers. Adapters that drop the owner, the scope or the menu gate, or read-all every inbox, read `page` loosely, shift a page or put a per-request value in a refused read fail the case (tests).

Conformance (D105, SEC-1): `access/palette-scope` runs the same way against `GET /_xk/palette`. After the header check (`400`, `RequireXitekitHeader` before routing), check the palette ability (`403`), then answer every request `palette_request` refuses with `palette_answer(&PaletteResponse::empty())`. Each module is gated by its own ability, lists only rows inside the actor's scope, and matches only columns the actor sees unmasked (a masked column must not be an oracle); match with `col(..).contains(q)`, which escapes `%` and `_`, never with the term as a `LIKE` pattern. The answer is `Cache-Control: no-store`. A call with `X-Xitekit: 1` is answered as JSON whatever its `Accept` (`RequireXitekitHeader`), so a refusal is `{message}`, not an HTML page. Pages (D148): fetch `pageSize + 1` rows inside the scope by key after the cursor's key, so whether more remain is decided inside the scope (a last page followed only by rows out of reach carries no cursor), and seal the last key with `PaletteSearch::next_page`; every next page runs the same scoped, unmasked search again. Adapters that drop the scope, the module gate, the mask, the escaping, the ability or `no-store`, ignore `pageSize`, count rows outside the scope for the cursor or skip the scope on a next page fail the case (tests).

Conformance (D91): the seven `access/two-factor-*` cases run through `testing::cases::run_auth_case` (`examples/demo/src/tests_cases.rs`): challenge window and replay, recovery codes once, lifetime, attempt cap, per-actor throttle across challenges, no bypass through a reset or remember-me, settings actions and the enrollment guard; every credential, secret, recovery code and submitted code is a leak value of every answer. `TwoFactor::limits` refuses limits looser than D76. Still review-only (D91): device cookie attributes, concurrent recovery-code use, `Retry-After`. Since D155 `access/two-factor-setup` runs a setup with the server's own secret: the runner computes each code from the captured `otpauthUri` (`factor.uri`); `confirm` without a live setup (none, capped, expired, issued before the actor's latest sign-in) `409`, under the lock `429`, a code of another setup `422`; the confirm's time step refused at the challenge; a refused `enable` or `disable` changes nothing; `disable` and the next `confirm` revoke remembered devices.

Conformance (D106, SEC-1): `access/account-enumeration` runs through `run_auth_case`. Login, reset-link and reset must answer an unknown email exactly as a known one, the echo of the email aside: login `422` / `303` with the `auth.failed` text under `email`; a reset-link request `200` `{redirect: <forgot page>, message: auth.forgot.sent}` to a JSON client (nothing flashed) and `303` back with one `success` toast to an Inertia visit, whether or not the account exists (send the mail only when it does; a per-account resend limit must answer like a success); a reset with a wrong token `422` / `303` to the one reset page with the `auth.reset.invalid` text under `email` (the demo keeps `PageForm::resolve`'s `/reset-password/{token}` only for invalid input, so a wrong token is never echoed in a URL). The runner compares each twin answer with its known twin, the head of pair visits and the `Set-Cookie` names of every pair, set or cleared (D174), and checks the preset's catalog text. Lift the submit limits in the test adapter. Still review-only: timing (hash a dummy password for an unknown login), other `Set-Cookie` attributes, the mail content (registration: D107 below).

Conformance (D107, SEC-1): `access/account-enumeration` also pairs sign-ups. An accepted sign-up never signs in and answers every email alike: `200` `{redirect: <done page>, message: auth.register.sent}` to a JSON client (nothing flashed), `303` to the done page with one `success` toast to an Inertia visit. An email that has an account changes nothing (send its owner a notice); a new email is a pending account that cannot sign in (its login answers `auth.failed`) until the emailed link page sets its password, so a password sent with a sign-up never becomes active. A refused sign-up answers the same errors for every email and never says the email is taken. The runner also checks `effects.db` (the actor's row unchanged) through `CaseBackend::table_rows`. The link (single-use, expiring, bound to its email) and the mail stay review-only.

Conformance (D161, SEC-5): `access/idle-session`, and the grown `access/detail-activity` and `access/palette-scope`, run through `run_resource_case`. Activity and palette cursors carry their issue time under the MAC (`CursorLifetime`, default 60 minutes, 1 to 1440): set it with `ActivityPaging::cursor_lifetime` (on the page and the endpoint) and `palette_request_within`; an expired cursor is the end of the list or an empty palette page, like a forged one, and a cursor may be used again within its lifetime. `IdleTimeout` ends idle sessions on the server: list every refreshing widget URL (stat, chart, list, progress) in `passive_paths`; an ended session's page visit is redirected to the login page (`302`, `303` after a write; the login page must be an Inertia route) and its plain-JSON call answers `401 {message}`. The runner keeps a session cookie that a line clears in an `idleSession` case, so only the server can end the session. Adapters that never expire cursors, never end idle sessions or let widget loads extend them fail the cases (tests). Compensating package tests for rows the case DSL cannot express yet (§9 table): a remembered device skips the challenge only for its own actor and `TwoFactor::revoke_devices` ends it on a password change or reset, "log out other sessions" and an administrator's reset (`examples/demo/src/tests_two_factor.rs`: the demo wires the password change and resets to it; "log out other sessions" and the administrator's reset are proven through the helper itself, as the demo has no such screens); `ScopedUnique` counts a `unique` rule only over rows in the actor's scope, minus the edited record, and answers a value taken outside it like a free one (`crates/xitekit-laravel-rust/tests/unique.rs`).

Conformance (D162–D167, the frozen 1.0 set): sign-out answers `303` with `Clear-Site-Data: "cache"` (`signed_out`) and ends the session's channels and signed media URLs; `DocumentHead` puts `X-Robots-Tag: noindex, nofollow` on every redirect and error that is not a page, and `SecurityHeaders` the rest of the §6 headers on every answer; the runner fails a CSP nonce that two answers share; `MediaRedirect` answers `HEAD` as `GET`; a signed URL needs the field's `see` and `media.see` (the demo leaves the field out otherwise); detail blocks and media cells carry only visible, unmasked values; `resolve_parent_call` checks the handle on every child call and a sibling form refuses it; refreshing figures are exactly `no-store` and a widget over a hidden or masked column is absent. Controls in the demo fail the cases for figures cached privately, widgets that ignore their columns, unfiltered blocks and media cells, a signed URL on the field's `see` alone, one handle for both refs and a sibling that takes the handle.

Conformance (D160, D180, D195, D197, D200, SEC-4): `access/created-secret` runs through `run_resource_case`. The demo's API key form (`api-keys.create`, a `secret` form over `api_keys` behind `keys.create`) checks, after the `X-Xitekit` check (`400`), the client class of every `POST {endpoint}` with `secret_save_refusal`: any client that is not plain JSON (an Inertia submit with or without `X-Xitekit: 1`, a document request carrying an `X-Inertia` header) gets a bare `400` before the ability check and before any key is made (D197); then the save ability on the load and on every save before reading the body (a `bare_refusal(403)`, never a form or a secret), then the required name (`422`), then stores only a SHA-256 hash of a fresh random key (40 characters from the OS source, about 238 bits; a shorter or person-chosen secret needs a password hash or a keyed HMAC) and answers it once through `save_answer` (`SaveResponse` `created` with `CreatedSecret`, exactly `no-store`). The runner makes every value captured from `/secret/value` a leak value of the actor's later answers, headers included, whatever its length; fails a secret that is not a string, shorter than `MIN_CREATED_SECRET` (16), in a header of its own answer or without `/model/key`; and fails one that equals an earlier one or holds one another with it, or holds a submitted value (also with its whitespace removed) or the created key, ignoring ASCII case. Containment is looked for only with values of four or more characters, the D126 leak-value floor, so a key such as `3` inside a random secret passes (a divergence: D160 states no floor). Adapters that let the answer be stored, send the latest key back on a load or in a `422`, create for readonly, hand out the same key twice, build it from the name or derive it from the body fail the case (tests). Since D180 the case also replays the first create's body (a new row and a new key) and loads the form in a new login session (`restart`) after the last create, its answers scanned for every earlier key. Since D195 every actor also loads the `api-keys` table over the created rows as plain JSON and as a full Inertia visit after the creates; an adapter that lists each stored secret fails the case. Since D200 every actor visits the detail page of the writer's latest created row and of the peer's row after the creates (readonly gets a `404` for the former: it created nothing); the demo builds the page from stored columns only, and an adapter that titles it with the stored key fails the case at both steps. Review items stay: a keyed load, the stored hash and logs and the renderer's one-time dialog.

Conformance (D158, SEC-5): `access/sign-up-link` runs through `run_auth_case` with the demo's mail recorded (`CaseBackend::sent_mail`). A new email's sign-up mails one link to the reset page (`mail_link`: built from `APP_URL`, never the request's host); only the latest link of a pending email works, once, for that email only and for `linkMinutes`; a refused reset answers alike for an account, a pending sign-up and an unknown email (D187); its submit sets the password entered there and the latest sign-up's name and ends signed out at the login page; the sign-up password never works; a reset request for a pending email mails nothing; a reset link is single-use. The link page is exactly `no-store` with `Referrer-Policy: no-referrer` (`link_page_answer`). The runner compares each step's mails, requires every link on the application's origin (also under a forged `X-Forwarded-Host`) and fails any answer that echoes a mailed link or a link page's token. The demo trusts no proxy, so a forged `X-Forwarded-Host` never reaches it; `crates/xitekit-laravel-rust/tests/mail_link.rs` proves `mail_link` ignores it with every proxy trusted, and an application runs the case with its production proxy trust. Review items stay as D158 lists them: the notice to a taken email's owner, mail text, a per-email sign-up throttle and the timing of the sign-up answer.

Conformance (D111, SEC-1): `access/phone-enumeration` runs through `run_auth_case` with phone accounts only. Password login, sign-in by code, reset-code request and phone sign-up answer the actor's number and a number without an account alike (`auth.failed` under `phone`; `auth.otp.sent` to the code or reset page), and a wrong code on the code and reset pages is `auth.otp.invalid` under `code` for both. `effects.sms` checks that sign-in and reset codes go only to the actor's number, sign-up codes only to new numbers, at most one per number per interval and the daily cap per number over the last 24 hours. The code and reset pages never show the number. The adapter lifts per-session and per-client caps and keeps the per-number limits. Still review-only: timing, the per-prefix and global budgets, number changes, the SMS text and the session binding of a pending request.

#### MCP OAuth back channel (D243, XIT-522)

| Entry point | Client input | Data returned | Scope owner | Guard |
| --- | --- | --- | --- | --- |
| `McpServer::oauth_token` (`POST /oauth/token`) | form: `grant_type`, `code`, `redirect_uri`, `code_verifier`, `refresh_token`, `scope`, `resource`, client credentials | an access and a refresh token, `scope` | adapter: the grant (actor, client, resource, level) | outside `web` (no session, no CSRF); form-urlencoded only, 8 KB, every parameter once; one `invalid_client` for unknown, disabled or wrongly authenticated clients; the code or refresh row locked and claimed in one transaction; code: same client (another client's attempt does not spend it), unused (a replay ends the grant), 60 s, same `redirect_uri` byte for byte, PKCE `S256`, grant pending, resource ours; refresh: same client (else the grant ends), grant live, unspent (after the 30 s leeway, or when the next pair was used, reuse ends the grant), scope narrows only; the cap re-checked every time (`none` ends every grant); refused requests count per address (30 a minute, then `429`); `no-store` |
| `McpServer::oauth_revoke` (`POST /oauth/revoke`) | form: `token`, client credentials | nothing | adapter | as the token endpoint; a token of the calling client ends its grant, any other token answers `200` and changes nothing; personal tokens `unsupported_token_type` |
| `authorization_server_metadata`, `protected_resource_metadata` | none | discovery documents | adapter | URLs from `McpApp::mcp_url` and `issuer`, canonicalised at boot, never from `Host`; CORS `*`, cached an hour |
| `McpServer::authorize` (`GET /oauth/authorize`) | query: `client_id`, `redirect_uri`, `response_type`, `code_challenge`, `state`, `resource`, `scope` | `303` to the consent page | adapter: the signed-in actor (sign-in and two-factor middleware of the application) | web group; `403` impersonated or for an actor whose cap is `none` (before any fetch); 20 a minute per actor (`429`); `409` + `X-Inertia-Location` (path and query only) for Inertia visits; query 8 KB, every parameter once; unknown, disabled or `cimd`-kind-mismatched client, a redirect URI not registered byte-exact (loopback port aside), a metadata document that fails (resolver gives a non-public address, not `200`, a redirect, over 16 KB or 3 s for the whole fetch, `client_id` not the URL, `grant_types` without `authorization_code` or `response_types` without `code`; other types beside them are ignored and never served) are a `400` page, never a redirect; later errors redirect with `error`, `state`, `iss`; the document fetched only here, after sign-in, connection pinned to the vetted address, no proxy, cached 5 min to 24 h; the request stored server-side 10 min under a 256-bit id (hash only), bound to actor and a random per-session value, 5 pending per session |
| `McpServer::consent_page` | session | `auth.consent` state | adapter | only the request this session stored last, unspent, unexpired, this actor's; levels capped by `max_level` and, without password or two-factor, `read` unless signed in within 5 min; `verified` only for a `cimd` client whose document host and `https` redirect host are both on `McpApp::trusted_client_hosts`; a state the page cannot show is a `400` page; `no-store`, `no-referrer`, `X-Frame-Options: DENY` (the application keeps `frame-ancestors 'none'` in its CSP) |
| `McpServer::consent_decision` (`POST /_xk/auth/consent`) | JSON: `request`, `decision`, `level`, re-authentication field | `{redirect}` | adapter | `X-Xitekit: 1` and CSRF; `409` for a request missing, spent, expired, another actor's or session's, or of a disabled client; `422` (request unspent) for a level above the cap or a failed re-authentication of `write`/`full` (D76 throttle for codes, the password throttle); the redirect URI re-checked against the client's current list, then the request spent by compare-and-set before the grant is created; redirect computed from the stored request only; `no-store`, `no-referrer` |
| `McpServer::profile_action` `connections/{id}/level`, `connections/{id}/revoke` (D242) | JSON: `level`, re-authentication field | `{connection}`, `{status}` | adapter: the actor's live grants | `X-Xitekit: 1` and CSRF; `403` impersonated or for an action the state does not offer (only `revoke` at cap `none`, no level above the cap); another actor's or an unknown id is the bare `404`; a raise re-authenticates, clamps the grant to the level's ceiling from consent (never extends) and notifies; the level changes on the grant and its tokens under compare-and-set (`409` when it moved); revoke ends every token of the grant; the listed client shows no token, code or redirect URI, `verified` recomputed per load; `no-store` |
| `/mcp` with an OAuth access token | bearer | tools | `McpApp` hooks | token by hash, unexpired, unrevoked, resource ours, grant live, client enabled; level = lower of the token's and the grant's, then the actor's cap |
| `mcp:client:create`, `mcp:client:disable`, `mcp:prune` (console) | arguments | the client id; a confidential client's secret once on the terminal | operator | registered by `mcp::console::register`; redirect URIs under the same rules as client documents; a disabled client's tokens stop at once; `mcp:prune` hourly deletes expired tokens, codes, requests, ended grants and unused `cimd` clients |
| OAuth audit (`McpApp::oauth_audit`) | none | `mcp.oauth.authorized`, `.denied`, `.connected`, `.connection_ended` (`code_replay`, `refresh_reuse`, …), `.connection_level`, `.connection_revoked` | application | actor, client id, grant id, level, reason only: never a token, code, `state` or redirect URI; written after the change commits (a level event only when the level changed); a failing hook is logged and the change stands; `connection_ended` reasons `code_replay`, `refresh_reuse`, `refresh_foreign_client` (logged against the grant's own client), `client_revoked`; grants ended by `tokens::revoke_all` or a cap of `none` are not audited here (the application audits their cause) |
| Redirect-host restriction (`McpApp::redirect_hosts`) | none | none | application | when the application lists hosts, an `https` redirect elsewhere is the `400` page at authorization and at the consent page, and the decision (approve or deny) answers `409` without a redirect; loopback redirects stay allowed; entries are lowercase ASCII hosts without port; grants issued before a narrowing keep working until they end or are revoked |

#### Development MCP server (D248, XIT-565)

| Entry point | Client input | Data returned | Scope owner | Guard |
| --- | --- | --- | --- | --- |
| `xitekit:mcp` (console, stdio) | MCP tool calls: `route`, `as`, `query`, `path` | page names, element lists, the redacted page payload, docs text, doctor findings | the application's `DevMcpApp` (`pages`, `act_as`) | off unless built with the `dev-mcp` feature, `XITEKIT_DEV_MCP=true` and `APP_ENV` exactly `local` or `testing` (else the fixed closed text, exit 1; checked again on every call); stdio only, no route; unknown arguments refused, text lengths capped, answers capped at 1 MiB; `route` a `localHref` without dot segments, under `/_xk/` or a listed page; `describe-page`, `page-schema` and doctor runs only while every configured connection is read-only (checked before each call, gap 24; a split writer/reader connection is refused; MySQL and MariaDB only when every pooled session starts read-only; the database account that may only `SELECT` is the firm boundary, since application code could change session settings), cache and session in memory or cookie, mail, queue, notifications, broadcasts, processes and the HTTP client faked; the handler runs as the `as` actor through the application's own middleware, so access checks are the real ones; `page-schema` keeps only the `keys.json` allowlist (D248 `devSchema`), so no record value, label text or href query reaches the agent; doctor names settings, never their values |

#### Change log (D249, XIT-573)

| Entry point | Client input | Data returned | Scope owner | Guard |
| --- | --- | --- | --- | --- |
| `ChangeLog::index` (`GET /change-log`) | table query: `filter[type]`, `filter[event]`, `filter[log]`, `filter[origin]`, `filter[subject]`, sort, page | entries: time, event, origin, subject label, causer name, the labels of changed fields the actor may see | application: each subject's ability and `Reach`, each field's `see` and `sensitive` | the log's own ability first (bare `403`); visibility is one SQL condition before paging: registered subject type the actor may read, inside its reach or (deleted) matching the stored scope snapshot, an update, or an own event that stores changes, only with a field the actor may see; the declared logs and the entry reach (`ChangeLog::log`, `::reach`) narrow all of it; unregistered types and deleted records without a snapshot only with the separate unregistered ability; an invalid `filter[subject]` matches nothing; filter errors `422` with `no-store` |
| `ChangeLog::show` (`GET /change-log/{id}`) | path id | entry fields and the `changes` block | same | the same condition as the list for that one id; hidden, unknown and malformed ids are one bare `404` with `no-store`; secret values never stored (writer), sensitive values masked without the unmask ability, always-masked fields masked for everyone, values cut at 1000 characters |
| `ChangeLog::history` (record history) | record key, cursor | the record's entries | same | `None` without the log's ability; otherwise the same visibility condition as the list, so a record outside the actor's reach yields an empty history; keyset on the entry id |
| Writer (`ChangeLogged`, `record`) | none | none | application: `SECRET`, `JSON`, `change_log_scope` | runs inside the write transaction (a rollback leaves no entry); secret names from the spec list plus `SECRET` are removed before storage, only their names in `properties.xitekit.secretChanged`; `origin` set by the server (middleware, MCP, console, queue), never read from the client |

#### Other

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

### What a downstream app still does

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

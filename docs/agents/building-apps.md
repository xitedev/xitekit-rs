# Building an application on xitekit-rs

For coding agents that build an admin or cabinet application on laravel-rust 0.7 with these
crates. It is the short path through the API: the order of things, what is yours, and the traps.
Every option of every builder is in the human guides (`docs/README.md`, `docs/guide/`), and
`examples/demo/src` is a complete, tested application to copy from. All names below are
synthetic.

## 1. The split

xitekit gives the wire contract, the page builders, the Inertia glue and the security
primitives. The application gives its domain, data, actions, scopes, policies, routes and
copy. Anything the builders do not cover goes into the application's own custom pages, never
into a fork of these crates.

## 2. Set up

```sh
cargo add xitekit --features laravel-rust                 # xitekit::X = xitekit_core::X
cargo add --dev xitekit-laravel-rust --features testing   # same version as the facade
```

Adapter features (`testing`, `model-options`, `mcp`, the spatie bridges) are enabled on
`xitekit-laravel-rust` itself. Git pins, the renderer, icons and laravel-rust from git
(`[patch.crates-io]` before adding these crates): `docs/guide/installation.md` and
`docs/consumer-setup.md`. An MCP server for AI agents (feature `mcp`): `docs/guide/mcp.md`.

Middleware, in this order (copy `app_with` in `examples/demo/src/main.rs`):

1. Global, first: `SecurityHeaders::new().strengthen()` (CSP with nonce, `Cache-Control:
   no-store, private`, framing, HSTS, `nosniff`; `.strengthen()` replaces a weaker header a
   handler set instead of keeping it). It must
   come before `RequireXitekitHeader` and outside any compression layer, so the `400` and every
   error answer carry the headers (D133). The root view passes the nonce to `vite(..)` and
   carries `<meta property="csp-nonce" nonce="{{ csp_nonce() }}">`, or Vite's later chunks are
   blocked (`docs/security.md`, "Secure defaults" and "Security headers and CORS";
   `docs/guide/first-app.md`, "Root view").
2. Global: `middleware.replace(xitekit_laravel_rust::trim_strings())` so posted passwords are
   not trimmed (`trim_strings_for(&[&form])` when a password input has another name).
3. Global, with realtime only: `ChannelAuthNoStore::at("/broadcasting/auth")`, so a channel
   grant is exactly `no-store` (D132), and the run channel in `routing.channels` with
   `authorize_run_channel` (`run_channel` in `examples/demo/src/protocol.rs`).
4. Global: `DocumentHead::under("/_xk")`, then `RequireXitekitHeader::under("/_xk")` (plain
   JSON calls under `/_xk/` need `X-Xitekit: 1`, checked before routing). Without
   `SecurityHeaders`, prepend `ChildCallNoStore` before `RequireXitekitHeader` when the
   application has child forms (D131).
5. `web` group: `DropHeadProp::default()`, `CheckPageUrl`, `IgnoreErrorBag`, then
   `inertia::middleware(HandleInertiaRequests)` (and the two-factor guard after it).
6. Per route group: `FormValues`, then `PageForm::new("/page")`, then laravel-rust's
   `Authenticate` (or `RedirectIfAuthenticated` for guest forms) on form save endpoints, in
   that order, so `PageForm` also shapes the answers of the auth middleware
   (`examples/demo/src/main.rs`, `fn web`). `Authenticate` alone on everything else that needs
   a user. Two-factor and phone routes sit inside `phone::NoStore`, outermost (D76 item 8).

Error mappers in `with_errors`: `page_form_errors`, `table_query_errors`, `json_call_errors`,
`csrf_errors` (a stale CSRF token is `419`, not laravel-rust 0.7's `403`), then `ErrorPages::new().register(errors)` last (D127: every HTTP error of a page `GET` becomes
the `XitekitError` page with a generic message, never the error's text). End the web routes
with `route.fallback(async || Err::<(), _>(xitekit_laravel_rust::not_found()))`, so an
unknown URL gets that page too; a `405` and an error raised before the Inertia middleware keep
the framework's page.

Never put pages, `/_xk/` or media routes under the framework's `cors.paths` (D133).

First in `middleware.web`: `SessionBeforeCsrf::under("/_xk/").install(web)` (D169). It takes
the place of `PreventRequestForgery`, so a plain-JSON call that needs a signed-in user and has
none answers `401` before CSRF; guest endpoints under `/_xk/auth/` keep CSRF (`419`). Declare
every other guest endpoint under `/_xk/` (a public form) with `.guest(prefix)`, and pass a
customised `PreventRequestForgery` through `.forgery(..)`: `install` removes the group's own. Share
`props.xk.notifications` with `notification_channel(settings, key)`, the key the channel
authorization compares (D170).

`HandleInertiaRequests::share` returns `xitekit_laravel_rust::share(&shared)` with
`SharedProps::app(locale, user.shared(), menu.authorize(&user))` (or `SharedProps::guest`)
plus `.layout(Layout::app().brand(..))` and an app-wide `.head(Head::new().app_name(..))`.
`configure` returns `xitekit_laravel_rust::local_page_urls(config)`.

## 3. A page handler

Every handler has the same shape: check the policy, build, `authorize` the builder for the
actor, read the client's input against what the actor sees, load data in the actor's scope,
render.

```rust
pub async fn invoices(
    Authenticated(user): Authenticated<User>,
    request: Request,
) -> laravel::Result<inertia::Page> {
    user.authorize(InvoicePolicy::view_any, ()).await?;
    let table = invoices_table().authorize(&user);          // gated parts drop out
    let query = xitekit_laravel_rust::table_query(&request, &table)?; // typed, allowlisted
    let data = load_invoices(&table, &query, &user).await?; // the app binds typed values
    Ok(render(Page::table(table, data).query_errors(&query)))
}
```

- Load relations for the whole page, never per row: `table.relations()` names what the
  relation columns read; one query per relation keyed by the page's foreign keys (D120). An
  optional `Table::include` offers relations to API clients (`docs/guide/tables.md`,
  "Relation loading").
- Build each page in one function shared by the page and its protocol endpoints (buttons,
  options, lazy widgets), so both see the same commands and fields.
- `authorize(&actor)` resolves every `.can("perm")` and `.visible_if(..)`; the actor
  implements `xitekit_core::Permissions`. An unresolved gate fails serialization.
- Page kinds: `Page::form`, `Page::table`, `Page::dashboard`, `Page::detail`. Auth pages use
  the presets in `xitekit_core::auth` (`login`, `register`, `forgot`, `reset`, `profile_edit`,
  two-factor and phone presets).
- Widgets: stats, charts, tables, and since D119 `Widget::list` (more than 50 rows left after
  the gates fails the render, so query at most 50; gate rows with `.can(..)`) and `Widget::progress` (`value <= max`, exact decimals); lazy ones
  answer through `stat_answer`, `chart_answer`, `list_answer`, `progress_answer` after the
  same policy and scope checks as the page. Lists and progress bars go in a detail page's
  `widgets`, never its `blocks`.
- Older activity entries (D99, D157): one `GET {page}/{block}` route for every block calls
  `activity_page_request` (400), then the page ability (bare `403` before the record), the
  record through the scope (bare `404`) and the block's `see` (passed to `ActivityPaging::answer`,
  which answers a hidden block like an unknown one); refusals are `Ok(bare_refusal(status))`.
- Nested forms (D121–D123): `Field::group`, `Field::repeater` (replaced whole on save) and
  `Form::step` (2 to 10 wizard steps; the server still validates the whole form). On save run
  `field.nested_errors(&value)` before anything reads the value, build the values the rules
  run on with `values_for_rules` (stored values for children the actor cannot see or change), and filter a live-validation answer through
  `ValidateResponse::for_target`. A row key inside a repeater is an ordinary client key: reach
  it through the scope.
- `render` fails closed: a page that breaks the contract (a secret-looking unmasked value, a
  bad link, a broken gate) answers 500 instead of sending a half-checked payload. Read the
  error, fix the builder call; never post-process the JSON.

## 4. Scopes: every key from the client

A key the client sends (route parameter, row key, selection, reveal, modal load, option
value) reaches a record only through the resource's `xitekit_core::Scope`:

```rust
struct TeamInvoices { team_id: i64 }

impl Scope for TeamInvoices {
    type Record = Invoice;
    type Error = laravel::Error;
    async fn reach(&self, key: &Key) -> laravel::Result<Option<Invoice>> {
        let Key::Int(id) = key else { return Ok(None) };
        Invoice::find_for_team(id.get(), self.team_id).await // the scope is in the query
    }
}
```

| Endpoint | Helper (adapter) |
|---|---|
| Route key (`/invoices/{id}`, detail, lazy stat of a record) | `reach_param(&request, "id", &scope)` |
| Row and global buttons | `button_request(&mut req, &table, &key, page, &scope)`; on a detail page reach the record with `reach_param` first, then `detail_button_request(&mut req, &detail, &key, page)` |
| Modal or page form load | `form_load(&request, &scope)` (`NoRecords` for create-only forms) |
| Live validation, resolve, field options, generators | `validate_request`, `resolve_request`, `field_options_request`, `generate_request`; `validate_create_request` / `resolve_create_request` on create-only forms |
| Selection, bulk runs, reveal, reorder | `selection_request`, `run_request` / `run_id`, `reach_selected`, `reveal_request`, `reorder_request`; override `Scope::reach_many` with one query for these |
| Option lists and selected labels | an `OptionsScope` with `options_answer`, or `ModelOptions` over a table |
| Uploads (D69, D128) | `Uploads::new(actor).receive(&request, &form, name, may_save)`; on save `sent` then `consume` the token bound to actor, session, form and field |
| Child forms (D73, D131) | `issue_parent_handles` on the parent form; `resolve_parent(&request, actor, child_form, has_key, reach)` on every child call, after the child form's own ability check (`403`) |
| Media files (D130, D134) | your own `GET` route outside `/_xk/`: scope and `see` ability on every request, then `media_answer`; `SignedMedia::verify` first for signed URLs |
| Run polls and channels (D132) | `run_is_bound` before looking the run up; `bind_run` where it starts, `authorize_run_channel` for its channel (`examples/demo/src/protocol.rs`) |

A key outside the scope answers exactly like a key that does not exist (404); selections drop
it silently and runs leave it out. Keep one scope per resource and put the restriction in the
query. Never read a record key with the framework's `Params` extractor; build breadcrumbs from
the reached record. `docs/security.md` lists every entry point
and what is still the application's.

## 5. Security defaults you get, and what stays yours

You get, without setup: `Secret<T>` never serializes; secret-looking names (`api_key`,
`token`, `password`...) fail the render unless masked (`.not_secret()` is only for a
flag-style name that is not a secret, such as `has_password`, per entry);
form `values` and table cells are allowlists of what is sent; `encryptHistory` on every page;
created secrets only through `SaveResponse::secret(CreatedSecret::new(..))`, each generated
afresh whatever the body and never answered again (D160, D180), after `secret_save_refusal`
(a bare `400` to any client but plain JSON, before the ability check, D197); masks through
`Mask` (never hand-written mask strings); the security headers of `SecurityHeaders`; generic
error pages (`ErrorPages`). `signed_in` / `signed_out` clear history and per-login state:
`signed_in` renews the per-login secret, which ends the previous session's locked-state
tokens, upload tokens, child-form handles, bound runs and signed media URLs.

Answers that carry a grant are exactly `Cache-Control: no-store` (SEC-2): two-factor and
phone flows (`phone::NoStore`), the upload `201` (`Uploads::receive`), child calls
(`SecurityHeaders` or `ChildCallNoStore`), channel grants (`ChannelAuthNoStore`), answers
carrying signed media URLs (`SignedMedia::answer`), generators (`generate_answer`), media
(`media_answer`, `media_not_found`). Run polls are yours to answer `no-store`. A refusal
carries the same headers as the answer to an unknown key.

Yours: a policy check on every endpoint (page, JSON call, lazy widget, options, upload,
media, download), scope queries, figures (stats, charts, `meta.total`, menu badges) computed
in the actor's scope, uniqueness checks scoped to the tenant, notification content and custom
page props in scope, realtime channels authorized (`authorize_run_channel`,
`authorize_notifications_channel`), dependency values treated as untrusted and re-checked on
save, a call to `signed_in` (or `revoke_locked_states`) on every sign-in and actor change, a
server-side session driver, `SESSION_ENCRYPT`, cookie flags, masks for every value an actor
may not read raw, constant-time secret comparison, no secrets in URLs, filters or props, the
`X-Xitekit-Parent` header and media query strings kept out of every log, and no inline
scripts or third-party origins. `docs/security.md`, "What a downstream app still does", is the
full list. Walk `docs/agents/security-checklist.md` (part B) for every new screen.

## 6. Files and media

The full rules and examples are in `docs/guide/files-and-media.md`; an application must not miss
these:

- Uploads (D69, D128): build `Uploads::new(actor)` (`.disk(..)`, `.allow_guests()` for guest
  forms); the upload endpoint answers `receive(&request, &form, name, may_save)`: `404` for
  an unknown or hidden field before `403` for no save ability or a readonly field, then the
  type detected from the content, `201` with `no-store`. The save reads the tokens with
  `sent` and takes the files with `consume`; every unusable token is the same `422` under the
  field (`UPLOAD_REFUSED_MESSAGE`). Schedule `prune_uploads` for files never saved. Moving the file into storage is yours, or `spatie-media`'s
  `spatie::media::MediaField` (`docs/spatie-packages.md`).
- `Form::field` gives `file` and `media_gallery` fields no initial value (D69 item 7); set
  `.value(..)` only to list the media to keep.
- Serving media (D130): one `GET`/`HEAD` route outside `/_xk/` that checks session, record
  scope and `see` ability on every request, then answers `media_answer(bytes, &stored_mime,
  &stored_name)` (stored type, `nosniff`, `no-store`, sandbox CSP, `attachment` for anything
  but a raster image). `media_answer` checks nothing. Every refusal and failure after the
  decision, storage included, is `Ok(media_not_found())`, never an `Err`. `media_answer`
  itself answers `500` for a stored mime that is not a lowercase `type/subtype`: validate it
  when storing. Keep the route out
  of CORS, `SecurityHeaders::static_paths` and ETag layers.
- Signed media URLs (D134), the one grant allowed in a URL: `SignedMedia::minutes(n)` (at most
  15) issues `signer.url(&request, actor_key, path)` only in answers to actors who may see the
  media, sent through `SignedMedia::answer(..)`. The media route calls
  `signer.verify(&request, actor_key)` first, then the scope and ability checks, and answers
  `signed_media_answer(..)` or `Ok(media_not_found())`. Issue and serve on the same host. The
  demo's item manuals (`show_item` and `item_manual` in `examples/demo/src/pages.rs`) show the
  whole path.
  Object-store presigned URLs bind no session and do not meet D134. Keep media queries out of
  every log: access logs, reverse proxies, traces and error reports.
- Media library redirect (D143): a `GET` may answer `MediaRedirect::seconds(60).answer(..)`
  (after `verified` and the scope and ability checks) with a `302` to the storage's
  presigned URL of that file, which signs `TemporaryOverrides`; never put that URL in a
  payload, never log the `Location`, keep the storage on another site with private objects,
  and refuse with `media_not_found()`, never a redirect.

## 7. Auth flows

- Email sign-in, reset and profile: the presets plus your handlers; `examples/demo/src/pages.rs`
  shows answers that do not reveal whether an account exists (D106, D107). Sign-up and reset
  mails carry one link built with `mail_link` (from `APP_URL`, never the request's host) to
  the reset page, answered with `link_page_answer`; a sign-up finishes only there, with the
  latest link of that email, once and before it expires (D158). A refused reset token answers
  alike for an account, a pending sign-up and an unknown email (D187).
- Two-factor: `xitekit_laravel_rust::two_factor::TwoFactor` and a guard in the `web` group
  (`examples/demo/src/two_factor.rs`).
- Phone accounts: `xitekit_laravel_rust::phone::PhoneAuth` with your `PhoneAccounts` and
  `OtpSender` (`examples/demo/src/phone.rs`); wrap the routes in `phone::NoStore`.
- A new browser (D256, optional): `TwoFactor::new_browser(NewBrowser::new(..))`; then every path
  a password or a provider opens goes through `TwoFactor::sign_in`, a phone code through
  `sign_in_after_code`, and a completed reset calls `NewBrowser::reset_completed`.
- Every sign-in path (password, second factor, phone code, invitation, impersonation) ends
  in `signed_in(&request, target)`, which renews the per-login secret (section 5).
- Idle sign-out: `IdleTimeout` after the Inertia middleware; list polled URLs in
  `passive_paths` (the notifications poll and `GET /_xk/session` are passive already). Warn
  before the end (D244): `SharedProps::session(idle.session_settings())` on `app` pages and the
  routes `session_status` / `session_keep_alive` on `/_xk/session`.
- Cursor lifetime (D161): `ActivityPaging::cursor_lifetime` and `palette_request_within` with
  one `CursorLifetime` (at most 24 hours).
- Sign-out (D162): `auth.logout()` then `signed_out("/login")`, a `303` with
  `Clear-Site-Data: "cache"`; the sign-in page is an Inertia route.
- Refreshing figures answer `no-store` (D167); a widget whose figures read a column the
  actor may not see unmasked is absent and its URL a bare `403`.
- Child forms (D166, D179): resolve the handle on every child call with `resolve_parent_call`
  (options, resolve, validate, generate, upload), with the same parent re-check in the `reach`
  closure as the load (the parent form's abilities and the parent record's scope); count every
  refused handle toward the throttle before `refuse_parent_load()` (D73 item 5); an edit key of
  no child row is the bare `404`; a sibling child form refuses any handle.
- Media (D164): route `HEAD` through the checked `GET` handler, answer a cookieless media
  request with the bare `404`, and issue a signed URL only with the field's `see` and
  `media.see`. Detail blocks and media cells carry only visible, unmasked values (D165).
- Revoke remembered devices with `TwoFactor::revoke_devices` on a password change or reset,
  "log out other sessions" and an administrator's reset; check `unique` rules with
  `ScopedUnique` over the actor's scope.

## 8. Tests

Write feature tests with laravel-rust's test client and the `testing` feature
(`use xitekit_laravel_rust::testing::{AssertXitekit, inertia_visit};`):

- `inertia_visit(app.get("/invoices"), "").await.assert_xitekit().kind("table")` checks the
  page component, kind, preset and id.
- Two actors per resource: `assert_same_answer(&denied, &unknown)` (out of scope equals
  unknown, byte for byte) and `assert_no_leak(&response, &markers)`.
- Denial tests for every endpoint: no permission (403), out of scope (404), a hidden command,
  option source or generator (404), live validation or resolve of a hidden field (the empty
  answer, as for any guess), missing `X-Xitekit` (400).
- `testing::TestDatabase` (feature `model-options`) gives each test its own SQLite,
  PostgreSQL or MySQL database (`XK_TEST_DATABASE_URL`).
- The spec's access cases (`vendor/xitekit-spec/fixtures/access/`): `testing::cases::run_auth_case`
  and `run_resource_case` with a backend for your application
  (`examples/demo/src/tests_cases.rs`, `examples/demo/src/tests_access.rs` and its
  `tests_access/` files). Replay every case your screens touch, at least `scoping`,
  `security-headers`, and `upload-token`, `child-handle`, `media-access`, `signed-media` when
  you have uploads, child forms or media. The case DSL (D126) adds placeholders, `capture`,
  `multipart`, `OPTIONS` and `restart` steps; the runner checks headers (`headersLike`) and
  the strict CSP rule (`testing::cases::csp_strict_problems`).
- Error pages: a test that a failing page `GET` answers `XitekitError` with the generic
  message and no error text (`crates/xitekit-laravel-rust/tests/error_page.rs`).

## 9. Traps

- A page cannot unset a shared head field: share only app-wide `Head` fields.
- `Table::sortable_rows_by("position")` needs `.sort("position", ..)` as the only default
  sort; otherwise reorder answers 404 for everyone.
- Every reorderable, refreshed or polled URL must be listed in `IdleTimeout::passive_paths`.
- Live validation answers with `validate_answer`, not a framework `invalid()` (it adds a
  `message` the contract does not allow).
- Stored phone numbers must pass `phone.schema.json`; migrate lax data before upgrading.
- The renderer pins the same spec version as these crates: repin both together. Send list
  and progress widgets (D119) and groups, repeaters and steps (D121–D123) only to a renderer
  that knows them (D115 item 4).
- `SecurityHeaders::cache_control(..)` without `no-store` panics at start-up; `.csp(..)`,
  `.allow("script-src", ..)` and `.without_csp()` can break the strict CSP rule.
- A child call checks the child form's ability (`403`) before `resolve_parent`, passes
  `LoadRequest::sent_key(query)` as `has_key`, and refuses with `refuse_parent_load()` (404) or
  `refuse_parent_save(key)` (422, never 409).
- A run poll checks `run_is_bound` first; an unbound and an unknown run get the same bare
  `404`. Queued runs keep progress in the database, never the session.
- `ErrorPages` takes `reference` only from an id the server or a trusted proxy sets.
- An engine search (D124) is a candidate list, not an answer: filter the engine query by the
  actor's scope and pass every candidate through `search::rank`'s SQL re-check (scope,
  filters, related rows in reach, no held rows); hold a row when a searched value is hidden,
  since laravel-rust's index sync is not synchronous; never show engine snippets.

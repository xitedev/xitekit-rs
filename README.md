# xitekit-rs

Rust backend for xitekit: table and form builder for Laravel for Rust and Inertia.

Status: 1.5.0, conforming to xitekit-spec 1.4, on laravel-rust 0.3. The crates go to
crates.io ([`docs/release.md`](docs/release.md)): `xitekit-core` and `xitekit-laravel-rust`
from 1.0.0 (on laravel-rust 0.2), the facade `xitekit` from 1.1.0; git dependencies pinned to
a tag or commit still work. Security reports: [`SECURITY.md`](SECURITY.md);
contributing: [`CONTRIBUTING.md`](CONTRIBUTING.md). Coding agents: [`AGENTS.md`](AGENTS.md) and
[`docs/agents/building-apps.md`](docs/agents/building-apps.md).

- Spec: [xitekit-spec](https://github.com/xitedev/xitekit-spec) `1.4.0`, pinned in
  [`spec.lock`](spec.lock) to commit `7dfabfd` on the spec's `main` (decisions D35–D240).
  Refresh with `scripts/sync-spec.sh` and check with `scripts/check-spec.sh`.
- MSRV: Rust **1.99** (edition 2024), the same as laravel-rust 0.3.

## Conformance

xitekit-rs **runs the cases** of the spec it pins (D139): the case runner in
`xitekit_laravel_rust::testing::cases` follows the spec's runner profile
(`docs/case-dsl.md`), and the demo's tests run every case under `fixtures/access` through it
with every actor the case lists; the adapter crate's own tests (feature `testing`) run the
`cspStrict`, `cookieStrict`, `cookieRememberDevice` and `cookieTwinNames` vectors. Before running, the runner validates each case file against
its schema (an unknown key fails the case) and aligns the expected steps with the requests by
`id`; a case or actor it cannot run fails, it is never skipped. A failed check or replay
names the case, the spec minor that requires it (`since`), the spec version the runner runs,
then each actor and step that differs. A pass is the passing test of that case: one test per
case.

| xitekit-rs | Spec | Conforms to |
|------------|------|-------------|
| `1.0.0` | `1.0.0` | spec 1.0 (every required case, all `since: "1.0.0"`) |
| `1.1.0` | `1.0.0` | spec 1.0 (every required case, all `since: "1.0.0"`) |
| `1.2.0` | `1.1.0` | spec 1.1 (every required case of the 1.1 fixtures, D168–D171) |
| `1.3.0` | `1.2.0` | spec 1.2 (every required case of the 1.2 fixtures, D172) |
| `1.4.0` | `1.3.0` | spec 1.3 (every required case of the 1.3 fixtures, D173–D184, and the optional `access/login-throttle`) |
| `1.5.0` | `1.4.0` | spec 1.4 (every required case of the 1.4 fixtures, D185–D240, and the optional `access/login-throttle`) |

This table lists each xitekit-rs version against the spec 1.x minor it conforms to: a version
conforms to 1.N when the demo passes every required case of the 1.N fixtures with `since` at
most 1.N (D116; the spec's `docs/versioning.md`: a minor may grow a required case).

## Crates

| Crate | What |
|-------|------|
| [`xitekit`](crates/xitekit) | Facade: re-exports `xitekit-core` (`xitekit::X` = `xitekit_core::X`) and, with the `laravel-rust` feature, the adapter as `xitekit::laravel_rust`. No code of its own; from 1.1.0. |
| [`xitekit-core`](crates/xitekit-core) | Wire types and builders for the spec: forms, auth presets, tables and table data, the table query and reorder requests, dashboards, detail pages, menu, layout, shared props, errors, money. serde only, no web framework. |
| [`xitekit-laravel-rust`](crates/xitekit-laravel-rust) | Glue for [laravel-rust](https://github.com/laravel/rust-framework) 0.3: render through its Inertia middleware (`auth` layout kind for auth pages), the `xk` shared prop, 403/404/422 mapping, the `FormValues` middleware for the `{values}` save body, `PageForm` for the page-form answers (D20, D22, D23), `RequireXitekitHeader` for `X-Xitekit` under `/_xk/` (D24), `local_page_urls` and `CheckPageUrl` for a `localHref` page `url`, a password-safe `TrimStrings`, throttled submits (303 or 429, D26) and plain-JSON calls (`json_call_errors`, D50), `errors` on every Inertia answer (D33), `reorder_request` (D34, D52), `table_query` per client class (D48), `button_request` for row and global actions (D39, D40), `IgnoreErrorBag` (D51), `Uploads` for `file` and `media_gallery` uploads with single-use tokens (D69), `WithoutRememberTokens` for users without remember tokens, and test helpers (feature `testing`). |
| [`examples/demo`](examples/demo) | Demo app: login, logout, forgot/reset, profile, a protected dashboard (stat cards, table widgets), a table page and an item's detail page. |

## Scope and non-goals

xitekit is a toolkit for building admin and cabinet interfaces; products are built on it. The
line between the two is strict:

- **xitekit provides** the wire contract (the spec), the builders for pages, tables, forms,
  dashboards, detail pages and menus, the renderer support (the Inertia glue in
  `xitekit-laravel-rust`, the Vue renderer in xitekit-vue), security primitives (scopes,
  sealed handles, upload tokens, secure response headers, denial-test helpers), generic option
  sources over a table (`ModelOptions`), bridges to generic packages (spatie), and generic auth
  flows (sign-in, sign-out, password reset, and later a second-factor step).
- **xitekit never contains** product domain logic or business rules, storage of product data
  (its own tables are limited to generic toolkit state), delivery channels (Telegram, SMTP,
  SMS, push), integrations with outside services, or a product's pages and copy.
- **A product provides** its domain, data and actions, its channels and integrations, its
  scopes per resource, and its pages, built with the xitekit builders; anything the builders
  do not cover goes into the product's own custom pages.

When a feature could live on either side: if a second, unrelated product would use it as is,
it belongs in xitekit; if it names a product's data, rules or channels, it stays in the product.

## Usage

From crates.io, through the facade (1.1.0 and later):

```sh
cargo add xitekit --features laravel-rust   # xitekit::X = xitekit_core::X, xitekit::laravel_rust
cargo add --dev xitekit-laravel-rust --features testing   # test helpers, same version
```

Or the crates on their own (1.0.0 and later), as the example below does:

```sh
cargo add xitekit-core xitekit-laravel-rust
cargo add --dev xitekit-laravel-rust --features testing
```

Or from git, pinned to a tag or commit:

```toml
[dependencies]
xitekit-core = { git = "https://github.com/xitedev/xitekit-rs", rev = "<commit>" }
xitekit-laravel-rust = { git = "https://github.com/xitedev/xitekit-rs", rev = "<commit>" }

[dev-dependencies]
xitekit-laravel-rust = { git = "https://github.com/xitedev/xitekit-rs", rev = "<commit>", features = ["testing"] }
```

Setting up an application ([`docs/consumer-setup.md`](docs/consumer-setup.md) has the
details):

- cargo cannot fetch the git dependencies (proxy, SSH-only setup, `insteadOf` rules): set
  `CARGO_NET_GIT_FETCH_WITH_CLI=true` (or `[net] git-fetch-with-cli = true`).
- The renderer: `npm install @xitedev/xitekit` (1.0.1 and later on npm) with its peers, as the
  renderer's README, section "Install", describes.
- `i-heroicons-*` icons sent by the server: `npm install -D @iconify-json/heroicons` and list
  them in `ui({ icon: { clientBundle: { icons: [...] } } })`; otherwise the browser fetches
  them from the Iconify API.
- laravel-rust from git (such as its `0.x` branch): add the same git source under
  `[patch.crates-io]` **before** `cargo add`-ing these crates, or the build has two `laravel`
  crates and fails with `E0308`, or (with an older `Cargo.lock`) stops at "failed to select a
  version for `inertia-laravel-rust`".

```rust
use laravel::inertia::{self, Props};
use laravel::prelude::*;
use xitekit_core::{Column, Dashboard, Layout, Page, SharedProps, Table, TableData, Widget, auth};
use xitekit_laravel_rust::render;

// The login page, a spec `auth.login` form posting to /_xk/auth/login, with a
// "forgot password" link (`register` is the other one).
#[laravel::auth::page(login)]
pub async fn show_login() -> inertia::Page {
    render(Page::form(auth::login().links(auth::AuthLinks::new().forgot("/forgot-password"))))
}

// A dashboard. `.can("perm")` entries are resolved for the user, server-side.
pub async fn home(Authenticated(user): Authenticated<User>) -> inertia::Page {
    let table = Table::new("dashboard.recent")
        .column(Column::text("name").title("Name"))
        .authorize(&user);
    let data: TableData = load_rows(&table);
    let dashboard = Dashboard::new("dashboard")
        .widget(Widget::stat("orders", "Orders today", 128).span(4))
        .widget(Widget::stat("revenue", "Revenue", revenue).can("admin.finance.view"))
        .widget(Widget::table("recent", table, data).title("Recent"))
        .authorize(&user);
    render(Page::dashboard(dashboard))
}

// `HandleInertiaRequests::share`: the `xk` shared prop.
async fn share(&self, request: &Request) -> laravel::Result<Props> {
    let shared = SharedProps::app("en", user.shared(), menu.authorize(&user))
        .layout(Layout::app().brand("Admin", "/dashboard"));
    Ok(xitekit_laravel_rust::share(&shared))
}
```

Register `inertia::middleware(HandleInertiaRequests)` in the `web` group as usual (behind
`DropHeadProp`, see below), wrap the
xitekit form endpoints (`/_xk/auth/*`, `/_xk/profile*`, any form's save endpoint) in
`xitekit_laravel_rust::FormValues`, and replace the global `TrimStrings`. Row commands
(`/_xk/table/*/buttons/*`) post `{rowKey}`, not a save body, so they need no `FormValues`:

```rust
Application::configure().with_middleware(|middleware, _| {
    // Passwords are posted as `{values: {password}}`; the default `TrimStrings` would trim
    // them before `FormValues` moves them to the top level.
    middleware.replace(xitekit_laravel_rust::trim_strings());
});
```

`trim_strings()` leaves `values.password`, `values.password_confirmation`,
`values.current_password` (and the `currentPassword` spellings) untouched, **and nothing
else**: a password input with another name (`Field::password("pin")`, `new_password`) is
still trimmed. If the app has one, use `trim_strings_for(&[&form, ..])` with every form that has
a password input; it spares their password inputs whatever their names
(`Form::password_inputs`). `trim_strings_except([..])` takes input paths by hand. See
[`examples/demo/src`](examples/demo/src) for the whole setup.

### Preset fields

The `auth.*` and `profile.*` builders match the spec fixtures, and their fields are the
application's (§8.6, `presetRules`): `auth::profile_edit_with([(field, value), ..], email)` and
`auth::register_with([(field, value), ..])` put the application's fields (`first_name`,
`last_name`, ...) in place of `name` and keep the preset's email and password inputs, endpoint,
page mode, `POST` and dictionary texts; label such fields, since the dictionaries only know the
spec's names. `auth::login().without_remember()` leaves the remember-me checkbox out (log in
with `remember(false)` then, whatever is posted), and `Form::field` / `Form::without_field` add
or remove fields on any preset. Field names must be unique, every email or password input of a
preset form (the application's too, such as `Field::email("backup_email")`) declares
`autocomplete` (`presetRules`), and a password input never carries a value (D20): a form that
breaks one of these fails to serialize and to read.

Since spec 0.3.0-alpha.1 two more rules are checked the same way (the spec's `check:schema`
checks them too since D68):

- **Unique input names (D28).** The input names of a form are every field's `name` plus
  `<name>_confirmation` for a `text` field with `confirmation: true`, and none repeats. So an
  application field `password_confirmation` next to the register preset's `password`, or a
  second `email` on `profile.edit`, fails.
- **Labels of application fields (D29).** On a preset form, every rendered field the
  dictionaries do not label carries a non-empty `label`. The dictionaries label a field named
  `code`, `email`, `name`, `password` or `remember` (`auth.field.<name>`,
  `auth::DICTIONARY_FIELD_NAMES`), a password input with `autocomplete: "new-password"`
  (`ui.password.new`), and the password input named `current_password` (`ui.password.current`;
  since D51 the single canonical name: `currentPassword` needs a `label`); a blank `label`
  counts as none; `auth::dictionary_labels` tells. A `current_password` password input sends
  `autocomplete: "current-password"` or none (D51); another token fails to serialize. A hidden input, a field with `visible: false` and a field that is not sent need no
  label. **Breaking:** an unlabelled application field such as `Field::text("first_name")` on
  `profile.edit`, which serialized before, now fails.

### Users without remember tokens

laravel-rust's `Auth::logout` always stores a new remember token, so a user provider that has
no `remember_token` column fails on logout. Register the guard with
`auth.session::<xitekit_laravel_rust::WithoutRememberTokens<Users>>()`: it skips that call for
users without a token (and only for them), so logout works; remember-me cannot, so use
`auth::login().without_remember()` ([`docs/laravel-rust-gaps.md`](docs/laravel-rust-gaps.md),
gap 14).

### Submits of page forms (D20, D22, D23)

Auth and profile presets, and every `mode: page` form, are page forms. Wrap each submit
endpoint in `PageForm` with the page that shows the form, and register `page_form_errors`:

```rust
Application::configure()
    .with_errors(|errors, _| {
        xitekit_laravel_rust::page_form_errors(errors);
        xitekit_laravel_rust::json_call_errors(errors);
        // laravel-rust 0.3 answers a stale CSRF token with 403; the contract says 419.
        xitekit_laravel_rust::csrf_errors(errors);
    })
    .with_routing(|routing, _| {
        routing.web(|route| {
            route.middleware(FormValues).middleware(PageForm::new("/login")).group(|route| {
                route.post(xitekit_core::auth::LOGIN, login);
            });
        });
    });
```

A failed submit (any `InvalidInput`, including `invalid(..)` and `Auth::attempt`) by an Inertia
visit then answers `303 See Other` to that page, never to the endpoint or the `Referer`; the
next visit carries the errors in `props.errors`, once, with one message string per key (D23:
several messages of a key are joined with a space, `ValidationError::page_errors`). Only the
errors are flashed, never the input, so no password comes back. A JSON client (which sends
`X-Xitekit: 1`) gets `422` with the validation-error body, whose values stay lists. Leave
Inertia's `all_errors` off.

**`PageForm` must be the outermost middleware of the route that can redirect.** It only
rewrites the redirects that pass through it, so a guard in front of it answers on its own: with
`RedirectIfAuthenticated` outside, a signed-in user who submits a stale login form gets the
framework's `302` with an absolute `Location`, to Inertia and JSON clients alike. Put
`FormValues` and `PageForm` first and the guards after them:

```rust
route
    .middleware(FormValues)
    .middleware(PageForm::new("/login"))
    .middleware(RedirectIfAuthenticated)
    .group(|route| {
        route.post(xitekit_core::auth::LOGIN, login);
    });
```

Then the guard's redirect is answered like the handler's (`303 /dashboard`, or
`{"redirect": "/dashboard"}`), and `Authenticate`'s redirect of a guest whose session ended is
`303 /login` (a JSON client gets its `401`). Keep the `GET` routes of the pages in a separate
group. Logout (`/_xk/auth/logout`) is no form, but it is under `/_xk/auth/`, where a JSON client
never gets a redirect: wrap it in `PageForm::new("/login")` too.

A successful submit is the handler's redirect. `PageForm` sends it to an Inertia visit as
`303` (never `302`), and to a JSON client as `200` with `{"redirect": "/dashboard"}`
(`auth#/$defs/response`, D22), keeping the session cookies. A target that is not same-origin,
or the endpoint itself, becomes a `500` instead. A page form without a preset answers a JSON
client with `form.schema.json#/$defs/saveResponse`, not `{redirect}`: name its status with
`PageForm::new(page).saves(SaveStatus::Created)` (a redirect from the handler is then
`{"status": "created", "redirect": target}`), or return `save_answer(&request,
SaveResponse::new(..).message(..).model(..).redirect(..))` for the whole answer (see "Saves and
commands" below).
`PageForm::resolve(fallback, |request| ..)` builds the page from the input (such as
`/reset-password/{token}` with `xitekit_core::path_segment`), and falls back when the result is
not same-origin. A `Form` with a value for a password input fails to serialize, and its `Debug`
output redacts such values.

A submit over a rate limit answers per client, as a failed submit does (D26). With
`rate_limit::check(&key, limit).await??` in the handler (or a `Throttle` middleware inside
`PageForm`):

- an Inertia visit gets `303 See Other` back to the form's page, without `Retry-After`, and the
  next visit carries the message in `props.errors`, one string under one key (D27): `email`,
  the login field of the `auth.*` presets, unless `PageForm::on_throttle(field, message)` names
  another field path (a dotted path of names; anything else panics when the route is built);
- any other client gets `429 Too Many Requests` with `Retry-After` in whole seconds (rounded
  up, at least 1) and exactly `{"message": "Too Many Attempts."}`
  (`common.schema.json#/$defs/errorBody`); the framework's `X-RateLimit-*` headers stay.

Which key to give `on_throttle` (D27): keep the default `email` on `auth.*` presets. On
`profile.*` presets and other forms the server chooses a field path, and the default is only
right when the form shows an `email` field: `profile.password` has none, so name one it shows
(such as `current_password`). A key no rendered field shows is not lost, the renderer lists it in
the form's error alert (there is no reserved form-level key). The message closure only gets the
seconds to wait; never build it from the submitted input. The key does not change the answers
above (D26).

Every other plain-JSON call (`X-Xitekit: 1`: lazy widgets, options, reorder, selection,
reveal, form loads) over a rate limit answers the same `429`, whatever its `Accept` (D50), once
`json_call_errors` is registered next to `page_form_errors`; without it laravel-rust answers
such a call with its HTML error page unless the request asks for JSON. Under the prefix
`RequireXitekitHeader` guards, such a call is already read as asking for JSON (its `Accept`
becomes `application/json`), so every refusal there is `{message}`. Inertia visits and
document requests keep the framework's answer.

laravel-rust 0.3 answers a missing or stale CSRF token with `403` and `X-CSRF-Error:
token-mismatch`; the contract says `419`, which the renderer hands to session expiry. Register
`csrf_errors` in `with_errors` (other `403`s stay) so every client gets `419` with the
framework's `message` and header; a request with any `X-Inertia` header gets `{message}` too
rather than the framework's HTML error page (D230). It registers a renderer for that, so an
application's own `errors.render::<TokenMismatch>` goes after `csrf_errors` to replace it.

The session comes before CSRF on plain-JSON calls that need a signed-in user (D169): install
`SessionBeforeCsrf` first in the `web` group. It takes the place of `PreventRequestForgery`
(pass a customised one through `.forgery(..)`), so such a call without a session answers `401`
before CSRF, while guest endpoints under `/_xk/auth/` (and every `.guest(prefix)`), Inertia
visits, form posts and `/broadcasting/auth` keep CSRF first (`419`). A call that passes the
session check still needs its token. Declare every guest endpoint under `/_xk/` outside
`/_xk/auth/` (a public form) with `.guest(..)`, or a guest's call to it answers `401`.

```rust
middleware.web(|web| {
    xitekit_laravel_rust::SessionBeforeCsrf::under("/_xk/").install(web);
    // ... the rest of the `web` group
});
```

No password is echoed in either answer, and no input is flashed, so the next visit shows the
form without the submitted email (the spec's `page/valid/auth-login-throttled.json` keeps it; the
builders reproduce that page when the application sets the value). See
[`docs/laravel-rust-gaps.md`](docs/laravel-rust-gaps.md), gap 5.

After a successful login, redirect to `xitekit_laravel_rust::intended_page(request,
"/dashboard")` rather than `Redirect::intended`: the framework remembers the guest's page as an
absolute URL built from the request's `Host`, while redirects after an auth step are
same-origin `localHref`s. `intended_page` keeps the remembered page only when it is on this
origin and a `localHref`, and otherwise returns the fallback.

Every plain-JSON call under `/_xk/` needs `X-Xitekit: 1` (D24: table data, actions, form
calls, JSON saves, lazy widgets, ...). Install `RequireXitekitHeader::under("/_xk/")` as global
middleware (`middleware.append(..)`): it runs before routing, so every URL under the prefix,
including one that does not exist, answers 400 `{"message": "Bad Request"}` for everyone
without the header. Inertia visits (`X-Inertia`), such as the submits of preset forms, pass.
As route middleware it would only see URLs that exist, and an unknown one would answer 404.

Every page is the `Xitekit` component (spec D16, `page.schema.json`) with the props `schema`
(the form, table or dashboard), `xk` (shared) and `errors`. A table page also sends its rows in
the prop `data`; dashboard table widgets carry theirs inside `schema`. A partial reload
(`only: ["data"]`) carries `data` and `errors` only: Inertia filters the props `render` gave
it, so the rows are the same checked rows as on a full visit (`Page::partial` and
`PartialProps` build and read them without Inertia).

laravel-rust adds its own `head` prop (the `<title>` tags) to full visits and cannot switch it
off, while `page.schema.json` keeps `props` closed. Install `DropHeadProp` in front of the
Inertia middleware, and xitekit pages go out without it, as Inertia JSON and as the page data of
the first visit's HTML document when that is rendered on the client:

```rust
middleware.web(|web| {
    web.append(xitekit_laravel_rust::DropHeadProp::default());
    web.append(inertia::middleware(HandleInertiaRequests));
});
```

The page `url` must be a same-origin `localHref`, but Inertia copies the request's path and
query as sent (a browser sends a backslash in a query raw). Install the `page_url` resolver from
`HandleInertiaRequests::configure`, and `CheckPageUrl` next to `DropHeadProp`: the resolver
percent-encodes what can be encoded, and `CheckPageUrl` answers 404 instead of a xitekit page
whose `url` still is not a `localHref` (`/reset-password/..`, `%2f` or a backslash in the path;
[`docs/laravel-rust-gaps.md`](docs/laravel-rust-gaps.md), gap 12):

```rust
impl inertia::Middleware for HandleInertiaRequests {
    fn configure(&self, config: inertia::Config) -> inertia::Config {
        xitekit_laravel_rust::local_page_urls(config)
    }
}

middleware.web(|web| {
    web.append(xitekit_laravel_rust::CheckPageUrl);
    web.append(xitekit_laravel_rust::DropHeadProp::default());
    web.append(inertia::middleware(HandleInertiaRequests));
});
```

Pages of other components keep `head`, and the document's `<head>` keeps its title; updating the
title on client-side visits is the renderer's job. Use `DropHeadProp::named(..)` if the prop was
renamed with `HeadConfig::inertia_prop`, and keep response compression outside it
([`docs/laravel-rust-gaps.md`](docs/laravel-rust-gaps.md), gap 8). With an SSR gateway,
laravel-rust passes the page (`head` included) to the gateway before the middleware runs, and
the server-rendered document is not rewritten, so a server-rendered first visit can still carry
`head`; Inertia JSON is covered either way.

`auth.*` preset forms use the `auth` layout and `profile.*` presets the `app` layout (D18).
`render` sets the page prop `xk.layout.kind`, which Inertia merges into the shared `xk`: brand,
`showLocaleSwitcher`, `showThemeToggle` and the rest of `xk` stay as shared. For that, share
`xk` as a plain prop (`xitekit_laravel_rust::share`, not lazy, deferred, merge or once). The
merge cannot remove keys, and the `auth` layout forbids `topbar`, `showNotifications` and
`collapsibleSidebar`: don't share them on auth pages, or give the page its whole `xk` with
`Page::shared(shared)`, which applies `SharedProps::for_page` (same merge, minus the forbidden
keys). An `auth.*` page that carries `xk` without a layout fails to serialize and to read
(D18). See [`docs/laravel-rust-gaps.md`](docs/laravel-rust-gaps.md), gap 10.

### Root view

The first visit's HTML document is laravel-rust's root view, by default the template
`resources/views/app.html` (feature `minijinja`). Load the app entry only:

```html
<!DOCTYPE html>
<html lang="{{ page.props.xk.locale if page.props.xk else 'en' }}">
<head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    {{ vite("resources/js/app.ts") }}
    {{ inertia_head }}
</head>
<body>
    {{ inertia }}
</body>
</html>
```

Every xitekit page is the component `Xitekit`, which `app.ts` takes from `@xitedev/xitekit`
(`resolve: (name) => xitekit.resolve(name) ?? ..`), so there is no
`resources/js/pages/Xitekit.vue`. laravel-rust's documented template preloads one page per
component, `vite("resources/js/app.ts", "resources/js/pages/" ~ page.component ~ ".vue")`
(`laravel-rust-http-0.2.0/src/inertia/mod.rs:926-934` at the time of writing): with a build the missing entry is
skipped with a warning in the log, and with the Vite dev server it becomes a
`<script type="module" src=".../resources/js/pages/Xitekit.vue">` that fails to load
(`laravel-vite-rust-0.1.1/src/lib.rs:201-218` and `:234-239`). The demo uses this template
([`examples/demo/resources/views/app.html`](examples/demo/resources/views/app.html)); a
`root_view` written in Rust uses `laravel::view::vite(["resources/js/app.ts"])` the same way.
Pages of the application's own components can still come from `resources/js/pages`, loaded by
`app.ts` (lazily, so they are chunks of the entry).

### Asset version (D30)

Keep `inertia::Middleware::version` at its default, the hash of Vite's build manifest (`""`
without a build). Every Inertia `GET`, partial reloads included, sends `X-Inertia-Version`
with the `version` of the last page it received (D30); one whose version differs from the
server's (or leaves it out, once `public/build` exists; without a build the version is `""`
and a visit without the header is a match, D53) gets `409` with `X-Inertia-Location`,
and Inertia's client does a full page load: that is how stale clients pick up a deploy. This
409 is not the save conflict of a form. Hand-made Inertia requests, tests included, must send
the backend's current version ([`docs/laravel-rust-gaps.md`](docs/laravel-rust-gaps.md),
gap 15).

### Errors on partial reloads (D33)

`errors` is in every Inertia answer of a xitekit page, `{}` without errors, partial reloads
with `only: ["data"]` included (`page/valid/partial-data-with-errors.json`; required on a
partial reload since D68, so `PartialProps::errors` is no longer optional): the Inertia
middleware shares the session's error bag as an always-prop, and `render` sends a bag set with
`Page::errors` as an always-prop too (a plain page prop would be left out of the reload). Do
not share a prop named `errors` yourself. `Page::partial`, for adapters that build the partial
answer themselves, does the same ([`docs/laravel-rust-gaps.md`](docs/laravel-rust-gaps.md),
gap 18). A xitekit page never uses a named error bag (D51): append `IgnoreErrorBag` in front of
the Inertia middleware, so a client's `X-Inertia-Error-Bag` never nests `errors` under its name.

### Testing

With the feature `testing`, `xitekit_laravel_rust::testing` checks xitekit pages on
laravel-rust's test responses. laravel-rust's `assert_inertia().component("Xitekit")` wants a
`resources/js/pages/Xitekit.vue` once that directory exists; `assert_xitekit()` checks the
component without it, and the schema's `kind`, `preset` and `id`:

```rust
use xitekit_laravel_rust::testing::{AssertXitekit, inertia_visit};

inertia_visit(app.get("/login"), "")   // the asset version: "" without a build
    .await
    .assert_xitekit()
    .kind("form")
    .preset("auth.login")
    .id("auth.login");
```

Failures name what differs and show the props; a `409` is reported as an asset-version
conflict. `.inertia()` gives laravel-rust's `AssertablePage` for the other prop assertions.

`assert_same_answer(&denied, &unknown)` and `assert_no_leak(&response, &markers)` check data
scoping (XIT-158): a key outside the actor's scope answers exactly as a key that does not
exist, and none of another actor's markers appear in the body or headers.

Tests that act as Inertia clients send `X-Inertia-Version` with the backend's current version
on every Inertia `GET` (D30): `inertia_visit(request, version)` does, and so do the demo's and
this repository's tests (the version is `""` there, as no build exists). Use the `version` of a
first visit's page (`assert_xitekit().page().version`) when the application has a build.

### Table filters and the table query

A table declares its filters (`filter.schema.json`) with `Table::filter`, and a column that a
filter applies to says so with `.filterable()` (the filter has the column's name) or
`.filterable_by("name")`:

```rust
let table = Table::new("items")
    .endpoint("/_xk/table/items")
    .column(Column::badge("status").title("Status").filterable())
    .column(Column::text("price").title("Price").filterable())
    .filter(Filter::select("status").option("active", "Active").option("draft", "Draft").multiple())
    .filter(Filter::number_range("price"))
    .filter(Filter::date_range("updatedAt"))
    .filter(Filter::boolean("archived"))
    .filter(Filter::async_select("owner", "owners").searchable())
    .per_page_options([10, 25, 50]);
```

Every filter type of the spec has a constructor (`text`, `number`, `boolean`, `select`,
`async_select`, `date`, `date_range`, `number_range`), with `title`, `placeholder`, `options` /
`option`, `multiple` (state `list`, strategy `in`), `state`, `strategy`, `size`, `searchable`,
`nullable`, `fill_on_create`, `source`, `reset_on_change` and `default_value`. Filters are
checked both ways like columns: a range type is state `range` and never `multiple`, an
`async_select` names its options source, option values are strings, safe integers or booleans,
names are unique, and a masked column cannot carry a filter. A filter gated off with
`.can(..)` / `.visible_if(..)`, or named after a hidden column, is absent from the schema, from
`meta.filters`, from every column's `filterable` and from the other filters' `resetOnChange`.
An `async_select` filter adds its options target (`{endpoint}/options/{name}`) to the D25 checks.
`per_page_options` (or `Table::pagination(Pagination::new(25).options([..]))`) sets
`perPageOptions`.

`TableQuery::parse(&table, raw_query)` reads the renderer's query string (Spatie style) against
the table **as the actor sees it** (call it after `authorize`), with `table_query(&request,
&table)?` as the laravel-rust helper:

- `page` (1 or more), `perPage` (a size the table offers; another one falls back to the
  table's size and is reported as `not_allowed` with its value, and on a table without
  `perPageOptions` every `perPage` is `disabled`, D42), `sort=-a,b` (sortable
  visible columns only, else the table's default sort), `search=`, `search[field]=` (the
  table's search allowlist), `strict=1` (when the table offers the toggle; strict searches
  root fields only, so a relation key such as `search[brand.name]` is then dropped as
  `disabled`, spec S5);
- `filter[x]=v`, `filter[x][]=a&filter[x][]=b` (a `multiple` filter), `filter[x][from]=` /
  `filter[x][to]=` (ranges), a boolean filter's value (D32: without `options` exactly `1` or
  `0`, any other value such as `true`, `yes`, `2`, a list or a range a `422` on `filter.x`; with
  `options`, one of their values, anything else the same `422`; always one value, as the
  renderer sends it; the applied state in `meta.filters` is `true` / `false`, D38; `0` matches
  false only, never NULL, also on a `nullable` filter, D35), typed per filter
  (`FilterInput`: text, a decimal number (an integral one must be a safe integer, |n| <=
  2^53 − 1, D19), a `Date`, the matching option value, lists, ranges). No wire value stands for NULL on
  any filter type (D61): `nullable` adds no value, so the `exact`, `prefix`, `in` and `range`
  strategies never match NULL; a "not set" choice is a declared option (`none`) with
  `strategy: "custom"`, which the application's scope turns into `IS NULL`;
- everything it does not apply goes to `ignored` (`meta.ignored`) with the spec's reason
  (Q13): `unknown` (no such column or filter, a hidden one, the legacy `filter=a:1;b:2`; a
  hidden filter named by a key of a visible column, its name or its `filterable_by` key, gets
  that key's `not_allowed`, as without the filter),
  `masked`, `not_allowed` (a visible column that is not sortable / searchable / filterable),
  `disabled` (a control the table does not offer; it does not depend on the key, so a hidden
  key keeps it too);
- a filter's **`default`** (`Filter::default_value`) is applied when the query has no
  `filter[x]` parameter of any shape, and reported in `meta.filters`; a blank `filter[x]=` (or
  `filter[x][]=`, `filter[x][from]=&filter[x][to]=`) clears it (D36). A widget applies it only
  with `features.filters` on; a gated filter has none. The default must be a valid value of
  its filter, exactly as typed (`3`, not `"3"`, for an integer option): a table with an
  invalid one fails to serialize, so it is never sent;
- an **invalid filter value** (`InvalidFilters`, spec S9) has the Q7 keys `filter.x`,
  `filter.x.from`, `filter.x.to` (and `filter.x` for an inverted range), never a silent drop.
  The answer follows the client (D48): `table_query(&request, &table)?` answers a plain-JSON
  client (`X-Xitekit: 1`) with `422` (register `table_query_errors(errors)` for the
  validation-error body), and gives an Inertia visit (full or partial) or a document request
  the query with the invalid filter dropped (`InvalidFilters::query`, `TableQuery::invalid`):
  render the page as usual and add `Page::query_errors(&query)`, so the messages go to
  `props.errors` of that response only (`TableQuery::page_errors`). `Client::of(&request)`
  tells the three classes apart.

Values are never interpolated into SQL by the library: the application gets typed values
(`query.filter("status")`, `query.sort`, `query.search`, `query.offset()`, `query.per_page`)
and builds its query with bindings. `query.meta(total)` fills `TableMeta` (pagination, sort,
search, applied filters, ignored). Limits, so no request can blow up memory or a query: at most
`MAX_QUERY_PAIRS` (1000) parameters are read; search terms are cut at `MAX_VALUE_CHARS` (255
characters), while a longer text or async-select filter value is a `422` (`filter.x`; `filter.x.from` /
`filter.x.to` for a bound of a text range); a list filter takes at most `MAX_LIST_ITEMS` (100) values (more is a `422`);
`ignored` keeps at most `MAX_IGNORED` (50) entries, each echoed value cut at 255 characters;
numbers have at most 40 characters; no input panics. No value handed to the application holds a
control character (U+0000 to U+001F, U+007F to U+009F; PostgreSQL rejects U+0000 in a bound
text parameter): one in a text, async-select or text-range filter value is a `422`, and in a
`search` / `search[key]` term (and the options request's `search` and `values[name]`) it becomes
a space before the term is trimmed and cut; an options `cursor` with one is dropped. An empty
value or one of only whitespace (Unicode White_Space: `filter[x]=`, `filter[x][from]=%20`,
`filter[x][]=`, `filter[x]=%C2%A0`) is no value in any shape, also one the filter does not
take (`filter[flag][]=` on a boolean): nothing is applied or reported (D37). The blank test runs
on the value as sent, then text values (and text range bounds) are trimmed of Unicode
White_Space, then the control-character test runs: `filter[name]=%09` is blank,
`filter[name]=%09Alpha%0A` is `Alpha`, `filter[name]=Al%09pha` is a `422`. Other values are
read as sent (`filter[qty]=%205` is a `422`). Blank list items are dropped; a range with one
blank bound is half-open. The spec's `access/table-query-rules` case is replayed in
`crates/xitekit-core/tests/query_rules.rs`.

**Select options from an enum.** Implement `FilterEnum` for a fieldless enum (`VARIANTS`,
`value` as a `Scalar`, `label`; override `option` for a description, icon or color) and build
the filter with `Filter::select_enum::<Status>("status")`: the options are the variants, in
order, exactly as `Filter::select(..).option(..)` would write them. Read the applied value back
with `query.choice::<Status>("status")` (`Ok(None)` without a value) or, for a `multiple`
filter, `query.choices::<Status>("status")`. A value that is not a variant is a `422` like any
select value; an applied value that does not map back (the filter was built from another enum)
is an `UnknownChoice` error, never "no filter". An enum without variants, or with two variants
that share a URL value (`"1"`, `1` and `true` are all `filter[x]=1`), panics when the filter is
declared.

```rust
#[derive(Clone, Copy, PartialEq)]
enum Status { Active, Draft }

impl FilterEnum for Status {
    const VARIANTS: &'static [Self] = &[Self::Active, Self::Draft];
    fn value(&self) -> Scalar {
        match self { Self::Active => "active", Self::Draft => "draft" }.into()
    }
    fn label(&self) -> String {
        match self { Self::Active => "Active", Self::Draft => "Draft" }.to_owned()
    }
}

let table = Table::new("items").filter(Filter::select_enum::<Status>("status").multiple());
let query = TableQuery::parse(&table, "filter[status][]=draft")?;
assert_eq!(query.choices::<Status>("status")?, [Status::Draft]);
```

**Lazy widgets with a fixed sort.** A lazy table widget reads its query with
`table_widget_query(&request, &table, features)` (`TableQuery::parse_widget`): controls its
`features` do not switch on are ignored as `disabled`, and the sort is the table's default.
When the widget needs another order than the table page (the list by `-updatedAt`, a "top
items" widget by `-qty`), use `table_widget_query_sorted(&request, &table, features, "-qty")`
(`TableQuery::parse_widget_sorted`) instead of assigning `query.sort` after the parse: the
applied sort and `meta.sort` are the pinned expression, and a client `sort` is ignored as
`disabled` even when `features.sort` is on. The pinned keys follow the rule of a table's default
sort: in `sort.allowed`, or a key the application sorts by that is not a hidden or masked
column's key. Any other pin (a masked column, a column the actor cannot see, not a sort
expression) is an `InvalidSort`, a `500` from the adapter, so nothing is sorted by it.

### Async filter options

`GET {endpoint}/options/{name}?search=&limit=&cursor=` (`options.schema.json`, Q6) answers the
options of an `async_select` filter, through an `OptionsScope` (XIT-158).
`filter_options(&request, &table, &name)?` checks
`X-Xitekit: 1` (400, D24) and that `name` is the options of a filter the actor is sent (404 for
an unknown or hidden one), and returns the filter with the bounded `OptionsRequest` (`search`
up to 255 characters; `limit` 1 to 100, default 20, leniently (D42: not an integer or below 1
is 20, above 100 is 100, never a 422); `cursor` up to 512, else the first page; `values[name]`;
no control characters, see above). Check
the ability next (403), then answer `options_answer(&scope, &query).await` with the option
source's `OptionsScope`: its `options` gives the page (`OptionsResponse::page(items,
next_cursor)` or `OptionsResponse::last(items)`) within the actor's scope, cut to `limit`, empty
for invalid dependency values. The same scope's `labels` gives the labels of a stored value:
`Field::async_select(..).selected(selected(&scope, &value).await?)`, so a value outside the
scope shows no label.

The `async_select` fields of a form (`Field::async_select(name, options)`) load the same way
from the form's endpoint: `field_options(&request, &form, &name)?` answers 400 without the
header and 404 for a name that is not the options of a field the actor is sent, and returns
the field and the `OptionsRequest`. A dependent field's renderer sends the values of its
`dependsOn` fields with the encoding of D58: `values[name]=..` for one value,
`values[name][]=..` per item of a list, booleans as `1` / `0`, and `null`, an absent value and
an empty list sent empty. Read them with `query.value(name)`, `query.list(name)` and
`query.flag(name)`; scope the options by them, answer empty items (never a 422) when
`query.has_invalid_values()` or a value is invalid for its field, and check them again on
save.

On an edit form the renderer adds the record (D94): `key=` after `search`, `limit` and `cursor`.
Read such a request with `field_options_request(&request, &scope).await?`: `400` without the
header, then the record through the actor's scope (`404` outside it, unknown, or a `key` that
is no key: empty, `.`, `..`, too long, with `/` or `\`, repeated or bracketed; never the first
page or an empty list), then check the form's ability (`403`), then `options.field(&form,
&name)?` (`404` for a field the actor is not sent, after the ability). The record may narrow the
options (leave out itself and its descendants, or use stored values the actor sees unmasked),
never widen them, and never depend on a stored value the actor cannot see:
`query.for_field(&form, field, record)` (D150) keeps only the field's `dependsOn` values, drops
a value its `select` does not offer, reads a seen `readonly` dependency from the record when a
key reached one, and never uses one the actor cannot see; each refused value gives empty items
(never `422`). `query.values_for_options(&form, field, &stored)` gives the same values as a map. Narrowing by
the record is the handler's. `field_options` (create-only forms; an edit form that still uses
it answers as without `key`, D94 item 5) and `filter_options` ignore `key`. In a child form
(D73) check the child ability and resolve the parent first.

### Model options (XIT-162)

`options::ModelOptions` (feature `model-options`, with a laravel-rust database driver) is an
`OptionsScope` over one table: it writes the options page, the search, the paging and the
labels once, so a source cannot forget the tenant filter, escape a `LIKE` wrongly or label a
foreign key. It plugs into `options_answer` and `selected` unchanged.

```rust
use laravel::db::{self, col};
use xitekit_laravel_rust::options::{ModelOptions, ValueType};

/// The customers of the actor's tenant (options and labels share this scope).
fn customers(tenant: i64) -> ModelOptions {
    ModelOptions::scoped(move || {
        db::table("customers").filter(col("tenant_id").eq(tenant) & col("deleted_at").is_null())
    })
    .label("name")                        // NULL or empty: the value as text; cut at 255
    .description("city")
    .search_spec(&search)                 // the field's own SearchSpec (`hybrid` subset)
    .min_search(2)                        // a shorter term answers empty items
}

/// Global reference data: every actor sees every row.
let countries = ModelOptions::unscoped("countries").value("code", ValueType::Str).label("name");

/// A key dependency: the parent key goes through the parent's scope.
let contacts = ModelOptions::scoped(move || db::table("contacts").filter(col("tenant_id").eq(tenant)))
    .label("name")
    .depends_on_scoped("customer_id", "customer_id", &customers(tenant));
```

- **Constructors:** only `scoped(|| query)` (built from the actor alone, it never sees the
  request; select from the table itself and leave `select` and `order_by` to the source) and
  `unscoped(table)`, the greppable opt-out for global data.
- **Values:** `value(column, ValueType::Int | Str)`, default `id` as `Int`. The column must be
  unique within the scope: a page or a label lookup that finds a value twice is a server error
  (a join that repeats rows). Values of the other JSON type never reach a query (`10` is not
  `"10"`), and an integer outside the safe range skips its row.
- **Display:** `label` / `label_with`, `description` / `description_with`, `icon_with`,
  `color_with` (tokens that are not icon or color tokens are dropped), `disabled_when`. The
  closures read only the value, label and description columns and the `columns([..])` they
  declare (label and description columns are text; a value column is an integer or text) (`row.get::<T>(column)`, `row.text(column)`); nothing else is selected or sent.
- **Search:** `search_spec(&field.search)` follows the field's SearchSpec in `hybrid` mode
  (tokens on Unicode White_Space, AND between tokens, OR between columns; `like` and `prefix`
  per column with `%`, `_` and `\` literal; `exact` columns with `=`, integer ones listed in
  `integers([..])`; `minLength` adds no constraint below it; `enabled: false` ignores the
  term). A filter has no SearchSpec: use `search([columns])`. `search_with(|query, term| ..)`
  replaces the column match with bound conditions of your own. `engine_hits(keys)` (D152)
  backs a non-empty term with a search engine: pass every candidate the engine returns for
  the label column inside the actor's scope attributes; only those whose current row is in the
  source's scope are offered, labelled from the row (stale, deleted and out-of-scope hits
  drop out), in the source's order (set `.order(key)` for key order), while no or a blank term
  stays the SQL list and a `key` is reached through the scope first. Build the source per
  request; at most `MAX_ENGINE_HITS` keys of the value type. Any other SearchSpec feature
  (`strict`, `exact` mode, `relations`, `splitByComma`, `keyExact`, `normalize`, `allowlist`)
  fails the source closed. Case folding is the driver's case-insensitive `LIKE`: `ILIKE` on
  PostgreSQL (non-ASCII letters fold only under a non-`C` ctype or an ICU collation, spec Q9;
  a `pg_trgm` GIN index serves `%token%`), the column collation on MySQL (avoid `_bin` and
  `_ai`; under `NO_BACKSLASH_ESCAPES` a `%` or `_` in a term is a wildcard again, within the
  scope), ASCII only on SQLite. A term is at most 255 characters, so at most about 128 tokens.
- **Order and paging:** `order(column, Direction)`, default the label, always ending with the
  value. The cursor is a decimal offset (`0` to `MAX_OPTIONS_OFFSET` = 5000) inside the scoped
  query: malformed, huge or replayed cursors are the first page or a position in the actor's
  own rows, and no cursor past the cap is issued (`hasMore: false`); rows further down are
  reached by searching. `NULL` labels sort first on SQLite and MySQL and last on PostgreSQL. The
  scope's own `order_by` is dropped; it must set no `limit` or `offset`.
- **Dependencies:** `depends_on(name, |query, dependency| Option<query>)` for values that are
  not keys (a flag, an enum; `None` answers empty items), `depends_on_scoped(name, column,
  &parent)` for keys: `column IN (parent scope WHERE parent value = ?)`, typed as the parent's
  value. A missing or empty value answers empty items unless followed by `.optional()`.
- **`exclude(values)`:** values never offered (the edited record itself); take them from a
  reached record, typed as the value column (a value of the other type fails the source
  closed). Labels still name them.
- **Labels** use the scope only: no search, dependency or exclusion, so a stored value keeps
  its label whatever the other fields hold now.
- **Fail closed:** a column that is not a plain identifier (`column` or `table.column`,
  lowercase) or a secret-looking value, label, description, search, order or closure column without
  `.not_secret(column)` fails every query; `problem()` names it.
- **Tests:** `testing::assert_field_source(&field, &source)` checks that the source is well
  formed, follows the field's `search` and reads exactly its `dependsOn` names;
  `assert_filter_source` for a filter. A misconfigured source only fails at request time, so
  call one of them in a test for every source.

Still the handler's job: `field_options` / `filter_options` first (`404` for a name the actor
is not sent), then the ability check (`403`), then `options_answer`. A search column the actor
may not see (an email, a note) is a value oracle: do not search it for such actors. The save
reaches the chosen value through the same scope (`reach`, `reach_all`) and re-checks
exclusions. Put the options routes behind the application's throttle (D50). Index the scope
columns plus the label (order) column.

#### Trees (nested set)

```rust
use xitekit_laravel_rust::options::{Context, ModelOptions, NestedSet};

let parents = ModelOptions::scoped(move || db::table("categories").filter(col("tenant_id").eq(tenant)))
    .label("name")
    .search_spec(&search)
    .tree(NestedSet::new("categories", "lft", "rgt").scope(["menu_id"]))
    .label_path(" / ")                 // "Vehicles / Cars" as the description (no description column)
    .exclude_subtree([category.id]);   // the node's own edit form: not itself, not a descendant
```

The field is built with `tree: true` (`assert_field_source` checks it; a tree on a filter is
refused). Options come in pre-order (tree scope columns, `lft`, value) with `depth` = the number
of **in-scope** ancestors, clamped at `MAX_TREE_DEPTH` (32): the actor's visible roots are `0`
even when the scope starts inside a bigger tree (`depth_column(col)` reads a stored depth
instead, only for scopes that see whole trees). A search answers the rows that match or have a
matching in-scope descendant, each once, ancestors before descendants, paged as one sequence
(`limit` counts ancestors). Ancestors shown only for context are selectable by default,
`ancestors(Context::Disabled)` disables them, and one that fails a dependency or an exclusion
is always disabled. An out-of-scope row is never sent, not even as an ancestor or in a path.
Every subquery limits its aliased copy of the table to the scope's rows by the tree's row key
(`NestedSet::key`, default `id`, unique in the **whole** table: the option value may be a code
unique per tenant), never re-using the closure on an alias. So the scoped base selects from the
tree table itself: no alias, and a join only with qualified columns.
`testing::assert_tree_source(&source).await` checks this on seeded data (a first page runs,
no `NULL` tree scope column, a unique key). A tree page runs four to five queries. `order` is not allowed with a tree. Index (tree scope
columns, `lft`) and (tree scope columns, `rgt`); the tree scope columns must be non-null. The
save checks the chosen parent again (reach it, and refuse a descendant). Adjacency lists
(`parent_id`) are a follow-up.

When a source needs more than this (a union of two tables, a label from another table), pass
closures, or implement `OptionsScope` by hand as above.

### Modal forms (D59)

A `modal` command names its form with a `FormRef`; give it the form's `endpoint`
(`FormRef::new("admin.item").endpoint("/_xk/form/admin.item")`), or the client loads
`FormRef::load_endpoint()`, `/_xk/form/{form}`. Serve the load `GET {endpoint}?key=&fill[name]=`
with `form_load(&request, &scope).await?` (400 without `X-Xitekit: 1`, 404 for a broken key
or a record outside the actor's scope, the same answer; pass `NoRecords` for a form that only
creates), check the form's ability (403), fill `values` from `load.record()`, put
`load.fill_for(&form)` into `values`, and answer `form_answer(&form)`: a bare form, never an
Inertia page. A `phone` fill arrives as its number string: parse it into a phone value or
drop it. The modal save is the JSON form protocol, so `save_answer` answers `200` with
the `saveResponse` (never a `303`). Write only `save.values_to_write(&form, &stored)` (the
`SaveRequest` from `save_lock`, the form built and authorized for the actor, with
`visible: false` on fields its display rules hide for the values as saved): unknown, hidden,
readonly, masked and unsent fields are left out, so they keep their stored value. Run the
rules of every field with `is_written()` over `save.values_for_rules(&form, &stored)`, sent
or not, compare the lock with `save.conflicts(..)` on every update, and write in one
statement that re-checks the scope and the lock. The demo's
`tests_access/form.rs` passes `access/form-readonly`, `access/fill-ignores-masked`,
`access/hidden-not-saved` and `access/page-form-errors`.

A create form under an owner, opened from the owner's detail page (D95): name the owner in the
ref's endpoint and mark it keyless, `Command::global_modal("invite", "Invite member",
FormRef::new("invitations").endpoint(format!("/_xk/form/invitations/{org}")).keyless())`, so the
client loads it without the page's key. `keyless` is refused on row and bulk commands, columns
and the `create` / `edit` refs of a field. Serve the
endpoint create-only: on every call of the form (load, options, resolve, validate, generate,
upload, save) reach the owner with `reach_param(&request, "org", &scope)` (`404`), check the
create ability (`403`), and load with `form_load(&request, &NoRecords)`, so a stray `key` is
`404` and never opens a record. Every call runs that same owner check before its body is read
(D147): `400` without `X-Xitekit`, then a bare `404` for an owner out of scope, unknown or not
in canonical form (`010`, `1e1`), then a bare `403`, and only then validation; the save stores
the owner from the path, never one sent in its values or query. `reach_param` hands `010` to the
scope as `Key::Str`: an integer-keyed owner's scope refuses every `Key::Str`, or a database
that coerces `'010'` to 10 reaches team 10. The demo's `tests_access/dashboard.rs` passes
`access/owner-form-calls` on options, resolve, validate, generate, upload and the save. Sending `keyless` only to renderers on 0.6.0-alpha.17 or later is
the application's job (nothing checks the renderer's pin); an older renderer sends the page's
key, which the create-only endpoint answers `404`.

A dashboard takes page commands too (D100): `Dashboard::button(Command::link("report", "Report",
"/reports/daily"))` or `Command::global_modal(..)` (with a `keyless` ref when it creates), gated
with `.can(..)` and resolved by `Dashboard::authorize`. Only global `link` and `modal` commands
are allowed: a dashboard has no endpoint, so an `action` (or a row or bulk command) fails the
render for every actor, hidden or not; sent keys are unique, at most 50, and the list is left out
when none is sent. The list carries no grant: serve the modal's form endpoint as above (load
without `key`, every call authorized), and let the link target authorize itself. Send `buttons`
only to renderers on 0.6.0-alpha.21 or later.

### Field types

Besides `text`, `textarea`, `boolean`, `select`, `checkbox` and `radio`: `Field::async_select`
(with `selected`, `search`, `create`, `edit`, `limit` 1–100), `Field::date` (`with_time` for
instants, `range`, `format`, `min` / `max` as `Date`), `Field::time`, `Field::money(name,
currency)` (`currencies`, `precision` 0–8, `min` / `max` / `step` as `Money`, sent as amount
strings) and `Field::phone` (`country`, `countries` as region codes). A bound in the wrong
encoding for its field type (a number on a money field, a non-date on a datetime field) fails
to serialize and to read.

Editors, uploads and components: `Field::rich_text`, `Field::markdown`, `Field::key_value`,
`Field::file(name, accept)` (`existing` media, `maxSize`), `Field::media_gallery(name,
collection)` and `Field::component(name, "ColorPicker")` with JSON `props`.

With the `spatie-tags` feature, `TagsField::suggestions(TagScope::.., limit)` lists existing
tags only within a `TagScope`: `None` (the default, nothing), `Namespace` (a namespace the
actor may read whole, such as one per tenant) or `AttachedTo(&reached_records)`. With
`spatie-media`, `MediaField::new(library, owner.as_ref(), collection)` takes the owner as a
`Reached` record.

Lists of texts (D60): `Field::tags(name)` (`suggestions`, `only_suggestions()` for
`allowCreate: false`, `max_items`) and `Field::text_list(name)`. Their value is an array of
strings: clean a submitted one with `field.string_list(values.get(name))?`, which trims each
item, drops empty ones and `tags` duplicates, reads `null` as `[]`, and gives the 422 errors
under `<name>` (not a list, more than 1000 items, more than `maxItems`) and `<name>.<index>`
(not a string, a control character, more than 255 characters, not a suggestion).

### Column types

Besides `text`, `badge`, `link`, `actions`, `checkbox` and `drag_handle`: `Column::relation`
(`cell.v` + `cell.href`), `Column::relation_many(name, limit)` (`cell.items`, `count` as a
flag), `Column::media(name, MediaDisplay)` (`count` as a number of items, `thumbnail`,
`collection`), `Column::component(name, "ColorSwatch")` with `props`, and
`Column::stack(name, children)`. A stack's child cells are keyed by child name in the row;
each child has its own gate, a hidden child's cell is dropped, and a stack the actor sees no
child of is hidden whole (`columns` has `minItems: 1`).

### Reorder (D34, D52)

A table with `Table::sortable_rows_by("position")` lets the client post `table.schema.json#/$defs/reorderRequest`
to `{endpoint}/reorder`: `{op: "up" | "down", key}` (moveUp, moveDown) or `{op: "order", keys}`
(drag and drop). `xitekit_core::ReorderRequest` reads and writes it, checked both ways: each key
a `common.schema.json#/$defs/key` (a safe integer, or a string of 1 to 191 characters that is
not `.` or `..` and has no `/` or `\`), an `order` with 2 to `MAX_REORDER_KEYS` (500) keys,
none twice (`1` and `"1"` count as one row). In a handler,
`reorder_request(&mut request, &table, &scope).await?` checks in the order of D52: `400` without
`X-Xitekit: 1` (D24), `400` `{message}` for a body that is not a reorder request (not JSON, an
unknown `op`, `[1, "1"]`, more than 500 keys), then `404` for a table without an order column (D93),
then every key through the actor's scope (any key outside it: `404` for the whole call), and
returns a `Reorder` with the reached `rows()`. The body is read from the bytes as sent, so input
transforms such as `TrimStrings` never change a string key. Nothing is moved: the handler then
follows S9: the reorder ability (`403`), the move (`up` / `down` swap with the neighbour
among the rows the actor can see; `order` reassigns the order values the rows already hold,
ascending, in the given order), and `204` without a body. The `table` passed to `reorder_request`
carries `sortableRows` as declared for the resource, never derived from the actor's reorder
ability (even when the page shows drag handles only to actors who may reorder): an actor without
the ability must reach the handler's `403`, as the spec's `access/reorder-policy` expects for its
`readonly` actor, not the helper's `404`. The tests replay `access/reorder-policy` and
`access/reorder-invalid`.

A lazy table widget with `TableFeatures::reorder_for` posts to `{widget.endpoint}/reorder`
(D92, D136): route it through the same `reorder_request` with the widget's table, then answer
`403` without the widget's `see` or the reorder ability, and move inside the widget rows'
scope (the demo's `tests_access/dashboard.rs`, `access/widget-reorder`).

Default order only (D93): a table reorders only in its default order, so
`sortable_rows_by("position")` names the order column and the table declares it as its default
sort, one plain key, ascending (`.sort("position", [..])`; the key tiebreak belongs in the query,
which is stricter than the spec). Otherwise `Table::order_column` is `None`: `sortableRows` is
not sent, and `reorder_request` answers `404` to every actor, including those who used to get
`403`. A default hidden from the actor also keeps `sortableRows` out of that actor's page (the
endpoint still reads the table as declared, so the handler's `403` stays); a masked default fails
to serialize. `sortable_rows()` is deprecated: it names no order column and takes the default
sort at its word.
The application lists the rows without a `sort` parameter by the order column, then key, with
distinct order values among the actor's rows. Renderers now send only `{op: "order", keys}` for
the rows on screen; `up` and `down` are still accepted.

Lazy table widgets (D92): `TableFeatures::new().reorder_for(&table, "position")` sends
`features.reorder` only when the widget's table can be reordered by that order column: the table
has `sortableRows` and a visible `Column::drag_handle` column, its declared default sort is
exactly the order column (ascending, usable for this actor: allowed, not hidden or masked), and no
filter has a `default` (a filtered or reversed list would renumber the hidden rows). The key
tiebreak belongs in the query, not in `sort.default`. A widget answered with a pinned sort
(`table_widget_query_sorted`) cannot reorder, and setting `features.reorder` by hand skips
these checks. `Table::reorder_problem` names what is missing. An embedded `Widget::table`
with `reorder` fails to serialize (D92: lazy widgets only). Still the application's duty, since
the core cannot see the data: the widget's rows come back ordered by the order column, then key;
the order values are distinct within the rows the widget shows; and the widget table's reorder
endpoint reaches rows through the same scope as the widget rows (on a detail page, the record's
scope, never the whole table), so `reorder_request(&mut request, &table, &scope)` gets that
scope; and `reorder` goes only to renderers on spec 0.6.0-alpha.14 or later (`tableFeatures`
is closed, an older renderer refuses the page).

### Selection, bulk actions and reveal

The table declares the targets (`Table::selectable()`, a `CommandScope::Bulk` action, a masked
column with `.revealable()`); the library reads the requests and checks what it can, in the
spec's order, reaches the rows through the actor's scope (XIT-158), and leaves ability and the
work to the handler. Pass each helper the table
**as declared for the resource** (the action and `revealable` whatever the actor may do), so an
actor without the ability reaches the handler's `403`, as the spec's `access/locked-selection`
and `access/reveal-audit` expect for their `readonly` actor, not the helper's `404`.

- **Selection** (`POST {endpoint}/selection`). `selection_request(&mut request, &table, &scope).await?`
  answers `400` without `X-Xitekit: 1`, `404` for a table without a selection target
  (`Table::has_selection`: `selectable` or a bulk action), `400` `{message}` for a body that is
  not a `SelectionRequest` (`add` / `remove` with 1 to 1000 keys, `all`, `clear`,
  `toggleShowSelected`), and keeps only the keys the scope reaches (the others are dropped, not
  an error). The handler applies the request to the
  `SelectedRows` it stores per table id and actor (session, cache; never by `Referer`) and
  answers `rows.selection(total)` (`{count, showSelected}`; after `all`, `total` minus the rows
  taken out). Keys compare as the client writes them in a URL, so `1` and `"1"` are one row.
- **Bulk runs** (`POST {endpoint}/actions/{key}`, `GET {endpoint}/actions/runs/{runId}`).
  `run_request(&mut request, &table, &key).await?` answers `400` without the header, `404` for a
  key that is not a bulk action the actor is sent (`Table::bulk_action`), `400` for a body that
  is not a `RunRequest`, and returns the action and the request. Other keys of the body (a forged
  `keys` list, a `filter`) are dropped (`RunRequest::from_body`), so the run can only take the
  stored selection. The handler checks the ability (`403`), validates `fields` (`422`), reaches
  the stored selection again with `reach_selected(&scope, &rows, &candidates).await?` (after
  "select all", `candidates` are the keys under the current filters from your query, minus the
  rows taken out; a row no longer in scope is left out, never `failed`), runs row by row through the policy (`failed` counts refusals) and answers `RunStarted`
  (`runId`, and `progress` for a foreground run). `run_id(&request, &table, &id)?` reads the
  progress URL (`400`, `404` for a table without bulk actions or an id outside
  `^[A-Za-z0-9_-]{1,64}$`); the handler answers `RunProgress` for this actor's run, `404` for
  anyone else's.
- **Reveal** (`POST {endpoint}/reveal`). `reveal_request(&mut request, &table, &scope).await?` answers
  `400` without the header or for a body that is not `{key, column}`, `404` for a column that is
  not a revealable masked column the actor is sent (`Table::revealable_column`) or a row outside
  the actor's scope, and returns a `Reveal` with the reached `row()`. The handler checks the
  reveal right
  (`403`), and answers with `reveal.answer(actor, resource, at, value, audit).await`: the value
  (`RevealValue`: null, boolean, safe integer, text, `Money`, `Phone`) is checked, the
  `AuditEntry` (`{action: "reveal", actor, resource, key, column, at}`) is handed to the
  application's async `audit` hook, and only when the hook succeeds does `{value}` go out. A hook
  error or an entry that breaks the schema is a `500` without the value. There is no other way to
  build the answer from a `Reveal`, so a reveal handler cannot forget the audit.

The demo serves all three on its items table (a fictional supplier phone is the revealable
column), and the adapter tests replay both spec cases for their three actors.

**Locked state tokens (D66).** A table's `state` (selection and run) and a form's `locked` are
handles issued by the backend that owns the table or form. `issue_locked_state(&request,
&LockScope::table(actor, table_id))?` (or `LockScope::form(actor, form_id, Some(&key))`, `None`
for a create) returns a `LockedState` with 40 random letters and digits and an `expiresAt` 12
hours out. Tokens live in the session, under the actor: a request from another actor (sign-in,
sign-out, impersonation) replaces them all, a session-id regeneration keeps them, and
`revoke_locked_states(&request)?` ends them: call it right after every sign-in (the session data
survives `auth.login`) and impersonation change, and after a password change. Use a
server-side session driver (`database`, `redis`): with the `cookie` driver an older cookie
brings revoked tokens back.
Issuing again for the same scope keeps the older tokens for five minutes at most (and four per
scope). After session, ability and scope, and before validating `fields` or `values`,
`check_locked_state(&request, &scope, sent)?` says `Absent` (use the stored state), `Resolved`
or `Refused`; answer a refusal with `refuse_locked_state(key)`, `422` under the command key of a
run or a key of your choice on a form (the `303` of D20 behind `PageForm`), never a `409`.
`LockedState`'s `Debug` leaves the token out; never log it or put it in a URL.

### Back links and breadcrumbs

`Back::new(href)` (checked when serialized) or `Back::parse(href)` (checked now) builds the back
link of §8.5; its `href`, like a breadcrumb's, is a same-origin `LocalHref` (D68): no external
URL, `mailto:`, query- or fragment-only link or `#` placeholder. A form page sets it with
`Form::back(..)` / `Form::no_back()` (an explicit `null`) or
`FormPage::new().breadcrumbs([..]).back(..)`. Any page, a table or dashboard included, sets
breadcrumbs and back link with `Page::chrome(PageChrome::new().breadcrumbs([..]).back(..))`:
`render` sends it as the page prop `xk.page`, which Inertia merges into the shared `xk`
(replacing a shared `xk.page`), and a page with its own `xk` (`Page::shared`) carries it there.

#### Breadcrumbs registry (XIT-155)

`xitekit_core::Breadcrumbs` mirrors PHP's `tabuna/breadcrumbs`: define named trails once
(keep the registry in the container), each pushing its crumbs after its parent's, then build a
page's trail in the handler.

| `tabuna/breadcrumbs` | xitekit-rs |
| --- | --- |
| `Breadcrumbs::for('post', fn (Trail $trail, Post $post) => ...)` | `breadcrumbs.define("post", \|trail, post: &Post\| { ...; })` |
| `fn (Trail $trail, $user, $post)` | `\|trail, (user, post): &(User, Post)\| { .. }` (owned, `'static`) |
| `$trail->parent('blog')->push('Post', route(..))` | `trail.parent("blog", &()).push("Post", href)` |
| `$trail->push('Edit')` | `trail.push_title("Edit")` |
| `Breadcrumbs::has('post')` / `generate('post', $post)` | `has("post")` / `generate("post", &post)` |
| `Breadcrumbs::current()` | `xitekit_laravel_rust::current_breadcrumbs(&breadcrumbs, &request)`: the definition named after the route's URI pattern (`"/tags/{tag}"`, group prefix included) |
| route parameters by name | `\|trail, params: &RouteParams\|`: `get(name)` for titles, `segment(name)` for links |

`trail(name, &params)` (and `chrome(..)`, a `PageChrome`) unlinks the last crumb, the current
page. Parameters are typed and must match exactly (`&5_i64`, not `&5`); a call with another
type, an undefined name, a chain deeper than `MAX_BREADCRUMB_DEPTH` (32 definitions; loops
stop there, and a definition may be its own parent for nested categories), more than
`MAX_BREADCRUMBS` (64) crumbs or `MAX_BREADCRUMB_CALLS` (256) calls, a blank title, one with a
control character or over 4000 characters, or an `href` that is not a same-origin `localHref`
is a `BreadcrumbError` (`?` turns it into a server error). Route parameter values are
untrusted: `RouteParams::segment` percent-encodes one, and refuses a `/`, `\` or dot segment,
which no `localHref` carries; push the crumb without a link then. Defining a name twice panics.

### Saves and commands

`save_answer(&request, SaveResponse)` answers a successful save of a page form without a
preset: `200` with the whole `saveResponse` (`status`, `message`, `model` with `updatedAt`,
`redirect`) for a JSON client, `303` to `redirect` (or the form's page, from `PageForm`) for an
Inertia visit.

**Optimistic lock (Q22, D67).** `FormModel::new(key).updated_at(..).version(..)` sends the lock
with the form; `version` (1 to 128 characters of `[A-Za-z0-9._~-]`, a per-write counter or a
random value, a keyed MAC if derived from content with hidden or masked inputs) is the lock
when present. Read the lock with `save_lock(&mut request).await?` (a `SaveRequest`; behind
`FormValues` too) and refuse with `save.conflicts(&stored)`, where `stored` is the record's current `FormModel`: a different or
missing `version` conflicts when the record has one, else a different or missing `updatedAt`.
`save_conflict(&request, ConflictResponse::new().message(..).version(..), key)` answers `409`
with the current lock (never the values) to a JSON client and the `303` of D20 with the message
under `key` to an Inertia visit. Return the new lock in `SavedModel::version`. The objects are
closed: send `version` only to clients on spec 0.5.0-alpha.10 or later. `FormValues` keeps
the lock aside (`_xk_lock`) before it moves the values up, so a field named `version` cannot
replace it.

**Row and global actions (D39, D40).** One route serves every `action` command of a table,
`POST {endpoint}/buttons/{key}`. `button_request(&mut request, &table, &key, page, &scope).await?`
reads the body (`rowKey`, `return`; other keys ignored) and resolves the command with
`Table::button_call`: with a `rowKey`, the row action of the key, else the global one; without
one, the global action, else `422` under `rowKey` when only a row action has the key; `404` for
a key without an action (bulk keys included). Command keys are unique within each of
`buttons.global`, `buttons.row` and `actions` (checked when the table is serialized); the same
key may live in two of them. A row action's row is reached through the actor's scope:
`button.row()` is the reached record, and a row outside the scope is the same `404` as a key
that names no row. The `Button` it returns answers per client:

| | plain JSON (`X-Xitekit: 1`) | Inertia visit |
| --- | --- | --- |
| `button.answer(CommandResponse)` | `200` `buttonResponse` | `303` to `redirect`, else to `return` when it is a `localHref` of the table page, else the bare page path (never the `Referer`; `landing`) |
| `button.refuse(message)` | `422` under the command key | `303` back, the message in the next visit's `props.errors` under the command key |
| `button.conflict(message)` | `409` `{message}` | as `refuse` |
| `button.throttled(&error, message)` | `429` with `Retry-After` and `{message}` | as `refuse`, without `Retry-After` |
| `button.forbidden()`, `button.not_found()` | `403` / `404` `{message}` | the same, never an error page or a redirect |

A handler returns `Result<Answer, Answer>`: a framework error raised with `?` (a failed
`authorize`) becomes an `Answer` too, `403` and `404` as plain `{message}` for every client.
A document request (no `X-Inertia`, no `X-Xitekit`) is `400`. Widget tables call their actions
as plain JSON, so they never get a `303`. `command_answer(&request, CommandResponse, back)`
stays for a route that does not use `button_request`: it answers success like
`button.answer`, with `back` (the table's page) when the answer has no `redirect`. Both return an `Answer`; `.flash(key, value)` flashes a toast for the
next page of an Inertia visit. A target that is not a same-origin `localHref` is a `500` for both
clients. `SaveResponse` is checked both ways (plain text up to 4000 characters, `updatedAt` a
UTC instant).

A command route whose handler only redirects (`Redirect::to(..)`) can sit behind
`PageForm::command(back)` instead: a JSON client gets `buttonResponse` `{"redirect": target}`,
an Inertia visit gets the `303`, and an off-site target is a `500` for both. Use `command_answer`
in the handler when the answer carries `notify` (toasts), or when the handler builds the answer
anyway; use `PageForm::command` when it only redirects. Data flashed on a redirect behind
`PageForm` stays in the session for a JSON client, so toasts belong in `command_answer`.

Row-specific confirmation text (D96): `table.row_confirm(row, "cancel", |row| Some(format!("Cancel
order {}?", row.text("number")?).into()))?` adds `rows[].confirms.cancel`. The closure sees only
the row's key and the display text of cells in columns sent to the actor that are not masked
(`RowNames`); what it read is recorded, and when the row is sent an entry whose key or cells
changed, were masked or are no longer sent is dropped. Only `row_confirm` and reading JSON write
`confirms`. The library guarantees only what `RowNames` hands out: anything the closure
captures from elsewhere (the record, a revealed value) is the application's to keep out. The
text is plain, with no placeholders. An entry only rewords a confirmation the command shows
anyway (its `confirm` or D87's default; the closure is not even called otherwise) and never
weakens `danger`; blank (ECMAScript `\s` only) or too long text fails, and entries for commands
the table does not send to the actor, or that the row does not show, are dropped before the data
goes out. Sending `confirms` only to renderers on 0.6.0-alpha.18 or later is the application's
job: rows are closed objects, so an older renderer refuses the whole answer.

### Detail pages, blocks and stats (D54–D56, D77)

`Detail::new(id, title, endpoint, key)` builds a `kind: "detail"` page for one record:
`DetailSection`s of `DetailItem`s whose values are table `Cell`s (masked cells included,
revealed through `{endpoint}/reveal` with `{key, column: item name}`), the record's commands
(`global` links, modals and actions), and dashboard widgets. Gate items, commands and widgets
with `.can(..)` and resolve them with `Detail::authorize`; a section left without a visible item
is left out. Serializing (and reading) checks what the schema cannot: section ids and item names
unique, an item `span` within its section's `columns`, every command `global` with a unique
key, and the dashboard widget rules. Render it with `Page::detail(..)`; it has no `data`.

An action posts `{}` or `{return}` to `{endpoint}/buttons/{key}`:
`detail_button_request(&mut request, &detail, &key, page).await?` returns the same `Button` as
a table action (D40 answers per client, with the detail page in place of the table page; a
`return` is kept only when its path is `page`), and `404` for a key that names no visible
action. Reach the record with `reach_param(&request, "id", &scope).await?` before building the
page: outside the scope, `404`.

Since D77 a record page can be built from typed blocks instead of sections plus widgets
(never both): `Detail::block(..)` takes a `FieldsBlock` (a section as a block, with a `span`),
any dashboard `Widget` (stat, table with its own filters, chart), a `MediaBlock` (files and
images; serve their URLs through a session- and scope-checked endpoint or sign them), an
`ActivityBlock` of `ActivityEntry`s (newest first, at most 100 visible go out, `href` to the
full history), a `ComponentBlock` (a renderer `registerBlock` component with JSON props) or,
since D228, a `FlowBlock` (a graph of steps: `FlowLane`s, `FlowNode`s with values, badges, a
diff `FlowState` and a link or a drawer, and `FlowEdge`s; a node gates with `.can(..)` and
takes its edges along). A `waterfall` chart (`Widget::waterfall` over
`ChartData::waterfall` of `WaterfallStep`s) computes its running totals exactly.
`Detail::status(Badge)` and `Detail::meta(DetailItem)` (up to six key facts) show under the
title in both layouts. Every block and every activity entry gates with `.can(..)`; a block the
actor may not see is absent, and one with nothing visible left (no item, no file, no entry, an
embedded chart without data) is left out. Activity `text` and `actor` must not carry a value
hidden from or masked for the actor (name the field only); component prop keys that look like
secrets, handles, cookies or signatures fail the render unless their path is cleared with
`.not_secret("usage.token_count")`. Gate the status with `status_can(..)`; a badge has no masked form, so over a sensitive column also require the column's unmask ability, or set no status when the column has none (D185). `Detail::revealable_item(name)`
finds the masked item a reveal request may target (meta, sections, visible fields blocks).
Send blocks, `status` and `meta` only to renderers on spec 0.6.0-alpha.8 or later.

Older activity entries load in place (D99, "load more"). Build the block and its endpoint with
the same `activity_paging(&request, actor, record, block, url)`: on the page,
`paging.block(ActivityBlock::new("history"), |after, limit| async move { .. }).await?` fills the
newest entries and, when older ones exist, sets `url` and a cursor; in `GET {url}?cursor=` call
`activity_page_request(&request)?` first (`400` without `X-Xitekit`), then check the page
ability (`403`, before the record is read, also for a record outside the scope), reach the record
through the scope (`404`) and the block the actor may see now (`404`, byte-identical to an unknown
block id: pass that as `block_visible` and `answer` refuses it itself), and answer with
`paging.answer(&cursor, block_visible, load).await`. Serve every block from one
`GET {page}/{block}` route and answer each refusal with `Ok(bare_refusal(status))`: no body and
no header but `Cache-Control: no-store` (D157); the cursor opens only for the block that issued it,
and only within its lifetime (D161: `.cursor_lifetime(CursorLifetime::minutes(30))` on the page
and in the endpoint, default 60 minutes, at most a day; an expired cursor ends the list). The loader returns up to
`limit` entries of the record older than the keyset value `after` (time and id, newest first),
each with its keyset value, and an empty list at the end; filter in the query. The cursor is that value sealed with AES-256-GCM under a key bound to
the actor and the login session, with record, block and URL as associated data, so it opens only
there and never shows the keyset. Entries still hidden after loading are skipped and loading goes
on, so a page is cut only after filtering; after `MAX_ACTIVITY_LOADS` loads the page goes out
short or empty with a cursor after the last entry scanned, and the list goes on in the next call
(an embedded block left with no visible entry in that window is still left out). A missing, malformed, too long, expired or foreign cursor answers `{items: [], cursor:
null}` with `200`; every answer is `no-store`. Paging needs the per-login secret of `signed_in`;
without it the block carries its first page only. Send `url` and `cursor` only to renderers on
0.6.0-alpha.20 or later.

Stats take a `valueType` (D55): `Widget::stat_content(id, label, StatContent::..)` with
`text` (1–120 characters), `date` (`Date`), `datetime` (a UTC instant), `badge` (a color token,
never a raw CSS color) or `link` (`StatLink`, a `localHref`; no card `href` then), or
`StatContent::none(value_type)` for "no value yet". Only a number has a `delta`; its
`StatDelta::label("vs last month")` names the comparison period (D64: one line, 1 to 60
characters, no figures). The delta object is closed, so send a label only to renderers on spec
0.5.0-alpha.7 or later.
`Widget::lazy_stat(id, label, url)` (with `.value_type(..)`) sends `url` instead of the value
(D56); its endpoint answers `Json(StatWidgetResponse)`, which is a `StatContent`.

### Charts (D78)

Ten chart kinds as dashboard widgets (and detail page widgets), data only: labels, series and
figures, no formatting code, markup or CSS. `Widget::line`, `area`, `bar`, `bar_horizontal`,
`radar`, `pie`, `donut`, `funnel`, `scatter` and `gauge` take a title (the accessible name) and
a `ChartData`; `Widget::lazy_chart(id, title, kind, url)` loads it from `/_xk/` and
`.refresh_every(Duration::from_secs(60))` keeps it live.

A refreshed chart or lazy stat must not keep an unattended session alive (D78 item 7, D110),
and laravel-rust
writes the session back on every request (gap 19). Add `IdleTimeout` to the `web` group, after
Inertia's middleware: it keeps its own last-activity mark and signs the session out once it is
older than the window. List every refreshed widget URL and the notifications poll (D75) in
`passive_paths`: requests there never move the mark, whatever they answer (a failing refresh
is retried by the renderer, and a `403`, `429` or `500` must not count as activity either).
`chart_answer`, `stat_answer`, `list_answer` and `progress_answer` answers and routes behind the `Passive` route middleware are
passive too, as a
backstop for successful answers:

```rust,ignore
use std::time::Duration;
use xitekit_laravel_rust::{IdleTimeout, Passive};

middleware.web(|web| {
    web.append(inertia::middleware(HandleInertiaRequests));
    web.append(
        IdleTimeout::new(Duration::from_secs(30 * 60))
            .login_page("/login")
            .passive_paths(["/_xk/charts/", "/_xk/notifications"]),
    );
});
route.get("/_xk/notifications", notifications).middleware(Passive);
```

Past the window, a plain-JSON call gets `401` (the renderer drops the chart's data and hands
over to session expiry), and a page visit, Inertia or not, a redirect to the login page (D161:
`302`, `303` after a write; an Inertia visit also clears the history on the next page, so the
login page must be an Inertia route), with
`Clear-Site-Data: "cache"`; remember-me cookies go too unless `.keep_remember_me()`. Two limits: Inertia
polling, prefetch and timer-driven partial reloads are activity unless their path is passive;
and a remember-me cookie outlives a session that expires on its own (no request between the
end of the window and `SESSION_LIFETIME`), so the next active request signs the user in again.
An application that needs a hard idle limit does not offer remember-me. Without `IdleTimeout`
nothing changes: the protection is opt-in.

`ChartData` lays out aggregates the application has already scoped and authorized; it never
queries anything:

```rust
use xitekit_core::{ChartData, Date, TimeAxis, ValueFormat, Widget, Currency};

let month = TimeAxis::days(Date::new(2026, 12, 1).unwrap(), Date::new(2026, 12, 31).unwrap());
let revenue = ChartData::over(month).series_at("revenue", "Revenue", daily_totals); // (Date, Decimal)
let widget = Widget::line("revenue", "Revenue", revenue)
    .value_format(ValueFormat::money(Currency::UAH))
    .can("reports.revenue");
```

`series_at` puts each figure into its bucket (days, ISO weeks, months, quarters, years or UTC
hours) and sends `null` for empty buckets; a figure outside the axis or two in one bucket is an
error. `ChartData::categories(labels).series_by_label(..)` does the same for category labels,
`ChartData::parts` builds pie, donut and funnel data, `ChartData::scatter().points(..)` and
`ChartData::gauge(value, min, max)` the rest. A broken chart fails to serialize.

An unstacked `line` or a `scatter` chart may pin its value axis (D108): `.y_scale(YScale::Zero)`
makes it include zero, `.y_min(..)` and `.y_max(..)` set its ends while the data lies within
them (a bound never clips: data beyond it still extends the axis). A percent line is `.y_scale(YScale::Zero).y_max(100)`; a
live rate chart that should not jump on refresh sends both bounds. Bounds on any other kind or
a stacked line, `y_min` not below `y_max`, or `Zero` with a `y_min` or a `y_max` at or below
zero fail to serialize. The bounds live on the widget, never in a lazy answer.

A lazy chart's endpoint authorizes and scopes on every request, refreshes included, and answers
`xitekit_laravel_rust::chart_answer(&ChartWidgetResponse::for_widget(&widget, data), refresh)`,
with `widget` built by the same function as on the page: the answer is checked against the
widget's kind and `xType` and cached privately per actor for one second less than the refresh
interval (D110: `max-age` below `refreshMs`, so every refresh is re-authorized). A lazy stat
refreshes the same way (`Widget::lazy_stat(..).refresh_every(..)`, D110) and answers with
`xitekit_laravel_rust::stat_answer(&answer, refresh)`. Send `refreshMs` on a stat only to
renderers on spec 0.6.0-alpha.31 or later: the stat object is closed, so an older renderer
rejects the page. laravel-rust still writes the
session back on each refresh (gap 19); with `IdleTimeout` installed and the chart URL passive,
that no longer extends the idle window.

### List and progress widgets (D119)

`Widget::list(id, title, [ListItem..])` is a short, flat list of rows: at most 50 rows sent,
each with a label, an optional `description`, `value` (a `StatContent` without a change, under
the stat value rules), `icon` and `href` (not with a `link` value). `Widget::progress(id, label,
value, max)` is one bar from 0: both non-negative, `max > 0`, `value <= max` compared exactly,
sent as safe integers or canonical decimal strings; `.value_text("3 of 5 steps")`, `.tone(..)`,
`.href(..)`. Gate rows with `.can(..)` / `.visible_if(..)` and the widgets as any other; the page's
`authorize` resolves them, and an unresolved gate fails the render. The 50-row cap counts the
rows the actor is sent, so query at most 50 and test with the widest actor. Decimals have at
most 28 significant digits (a longer one is refused when read). Values are never masked:
leave out a row whose value the actor would only see masked.

`Widget::lazy_list(id, title, url)` and `Widget::lazy_progress(id, label, url)` load after the
page renders; answer with `list_answer(&ListWidgetResponse::new(rows).authorize(&actor),
refresh)` or `progress_answer(&ProgressReading::new(value, max), refresh)` after re-checking the
ability and scope, and live with `.refresh_every(..)` as lazy stats (D110; list the URL in
`IdleTimeout::passive_paths`). Detail pages take both in `widgets`, not in `blocks` (refused).

Send them only to a renderer that knows D119 (spec D115 item 4): an older renderer shows a
placeholder in their place.

### Relation loading and `include=` (D120)

Load every relation the declared columns read for the whole page, never per row: one query per
relation, keyed by the page's foreign keys, so a page of 1 row and a page of `perPage` rows run
the same number of queries. `Table::relations()` names the relation columns (stack children
included); add the relations row links and confirms read yourself. The demo's
`/_xk/table/admin.models` shows it, and its test counts queries with `laravel::db::listen`.

A table may also offer up to 10 relations to API clients: `.include("brand")` or
`.include(TableInclude::new("sellers").can("sellers.view"))`, gated per actor like columns
(offer only relations the actor may see). `TableQuery::parse_json` (and `table_query` for a
plain-JSON client, and the lazy widget readers) reads `include=a,b`; an Inertia visit never
does. Answer the applied `query.includes` with `TableData::include(name, [(row key,
Included::one(record) | Included::many(records))])`: an entry for every row, `None` for a
to-one record that is missing or outside the actor's scope, and for to-many only records in
scope (`Included::many` orders them by key and keeps the first 100). Build each record with
`RelatedRow::for_table(&related_table.authorize(&actor), key, cells)`, so the related table's
hidden columns are dropped and a masked cell must be masked. Build the data's meta with
`query.meta(total)`: `Table::visible_data` (and so every answer) fails when `included` lacks
a name the query applied or holds one it did not (an Inertia visit applies none), and drops
names the actor is not offered. A database collation may order string keys differently from
the contract's UTF-16 order, so cut a to-many list after `Included::many` sorted it. The 100 count only records in scope and per parent row (D186): apply the relation's scope in the query first, and in a batched query cut per parent (`ROW_NUMBER() OVER (PARTITION BY fk ORDER BY key) <= 100`), never with one `LIMIT` for the whole query.

### Groups, repeaters and wizards (D121–D123)

`Field::group("address", [Field::text("street").required(), Field::text("city")])` sends a
group whose value is an object keyed by the child names; `Field::repeater("lines", [..])
.min_rows(1).max_rows(20).sortable_rows().add_row_label("Add line")` a list of row objects
(`max` 100 when absent) that a save replaces whole. Children are fields of the D121 allowlist
(no upload, `async_select`, component, password, hidden, confirmation or one-time-code input,
no `masked`, `sensitive`, `dependsOn` or `generator`, no secret-looking name), unique per level,
at most 50 per container and 3 levels deep; no repeater inside a repeater and none in bulk
command fields. Anything else fails the render and the read.

Gate children with `.can(..)` like any field: a child the actor may not see is left out with
its value, a group left without children is not sent, and a repeater with a child the actor
may not see or edit goes out `readonly`, so a save cannot drop rows' hidden values. Form values
must fit the template (an object, a list of at most `max` row objects, template keys only).
On save and in live validation (`validate` names the top-level field), `values_for_rules`
merges a group per child (readonly or hidden children keep their stored values) and takes a
writable repeater's list whole; `field.nested_errors(&value)` gives the structural errors
under dotted keys (`lines`, `lines.0`, `lines.0.sku`, `address.city`) before the
application's own rules run under the same keys; run it before anything reads the
value, since `values_for_rules` takes a repeater's list as sent. A group sent as anything but an
object changes no child. Filter a live-validation answer for a group or repeater through
`ValidateResponse::for_target(&field, &errors)` before `validate_answer`, so no key below a
child the actor cannot see or change goes out. A row that maps to a record carries its key
in an ordinary child: resolve it through the actor's scope.

`Form::step(FormStep::new("who", "Who", ["name", "email"]).description(..))` makes a wizard:
2 to 10 steps naming every top-level field once, not on `auth.*` or `profile.*` presets. The
renderer keeps the values and submits once; the server validates the whole form as always.
Steps lose fields the actor is not sent, empty steps go, and fewer than two left send a plain
form. Send these only to a renderer that knows D121–D123 (D115 item 4).

### External search engines (D124)

`SearchSpec::fields(["name", "sku"]).relation(..).engine()` declares an engine search: hybrid
over `fields` and `relations` only (any other control fails the render and the read), and each
searched field and relation names a declared column that is not gated, masked, revealable or
derived from sensitive columns for anyone, because one index serves every actor of the table
(a relation path is a column name, so a dotted path is refused). The wire does not change and
the rank is never sent. `rank_models` also refuses a model whose `#[search]` text is not a
declared `fields` name (or `<path>_<field>` for a related value copied onto the model) and a
model with embeddings; the related fields themselves must be searchable by every actor of the
related resource.

The engine only proposes keys. `search::rank(cap, engine, recheck)` runs the two-phase query:
`engine(limit)` returns the best candidate keys **already filtered by the actor's scope** (a
per-tenant index or a filterable tenant attribute), `recheck(keys)` reads them back through SQL
with the full scope and the applied filters (`WHERE key IN (…) AND scope AND filters`), and the
engine is paged until `cap` (at most 1000) rows passed. With laravel-rust's model search
(feature `search-engine`, `SEARCH_ENGINE=meilisearch` and the like):

```rust,ignore
// `in_reach(team, &query)`: the rows the actor may see in this answer (see below).
let ranked = search::rank_models(&table, &query, 1000,
    |term| Part::search(term),
    EngineScope::filter(move |search| search.filter(Part::team_id.eq(team))),
    |keys| in_reach(team, &query).filter(col("parts.id").is_in(keys)).pluck("parts.id"),
).await?;
let Some(ranked) = ranked else { /* no term: the rows as without search */ };
let total = ranked.total(); // meta.total, at most the cap
let page = if query.rank_order(&table) {
    let keys = ranked.page(query.page, query.per_page).to_vec();
    ranked.in_rank_order(in_reach(team, &query).filter(col("parts.id").is_in(keys)).get().await?, |row| row.0)
} else {
    // `sort=` wins: the same keys, read in that order through the same reach.
    in_reach(team, &query).filter(col("parts.id").is_in(ranked.keys().to_vec()))
        .order_by(..).for_page(query.page, query.per_page).get().await?
};
```

The re-check (`in_reach`) has three duties. It applies the scope and the applied filters. For
each searched relation it requires the related row in the actor's reach (`fk IS NULL OR EXISTS
(related row AND related scope)`, D90), since the engine does not say which field matched. And
it excludes held rows: when a searched value becomes masked, hidden or redacted, set a hold
(`search_hold`) in the same transaction and filter it out in the re-check and in
`Searchable::indexed`, so the row leaves every answer at commit while the engine applies its
delete later (D124 item 3; laravel-rust does not wait, gap 20). Lift the hold once the engine no
longer returns the key for the old value. A redacted related value (a supplier's name) holds
every row indexed with it. A column that becomes gated or masked by a deploy cannot be held per
row: drop it from the index and reimport before the deploy (the table refuses it anyway). While ranked, `meta.sort` is `""`; the rank and engine
snippets are never sent, and highlights come from the cells the actor gets. Engines that cap
their own hits (Meilisearch `maxTotalHits`, 1000 by default) must allow the largest window
(`search::MAX_ENGINE_WINDOW`) or fewer rows than the cap may be answered. `search::sql_condition(&spec, term,
is_integer)` (feature `model-options`) is the `sql` driver's condition over root columns (no
relations, allowlist or normalizers yet), the one `ModelOptions` uses; model options refuse an
`engine` spec.

### Compatibility of later minors (D115)

Renderers ignore object keys they do not know (outside commands), but this crate stays a strict
producer and reader: every wire type refuses unknown keys, and a server sends a new key, widget
type or command option only once every renderer it serves is pinned on a spec version that
knows it. `crates/xitekit-core/tests/consumer_d115.rs` checks the spec's consumer fixtures: the
types refuse each payload as it is and read it with the added keys removed. Case runners expose
`since` (D116) through `AuthCase::since` / `ResourceCase::since`.

### Menu activation

`Menu::activate(path)` marks the item whose `href` is exactly `path`. `Menu::activate_prefix(path)`
marks the item of the section: an item matches when its path is a prefix of `path` on a segment
boundary (`/admins` matches `/admins/12/edit`, not `/adminsx`), the longest match wins, query and
fragment are ignored, a root `/` item only matches `/`, and hidden items and off-site hrefs never
match. The groups and parents of the active item are active too. With both methods, a hidden
item or group is never active and its children are not looked at, so an entry the actor cannot
see never makes a visible group active.

### Permissions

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
`User::can` per code (so list only the codes the page gates on). See [`docs/spatie-packages.md`](docs/spatie-packages.md).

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

### Masked values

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

### Secure defaults (XIT-154)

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

### Security headers and CORS (D133)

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

### Session cookies and sign-in (D135)

The auth cases check every sign-in answer's cookies, the session id change and the history
clearing (`access/two-factor-*`, `access/account-enumeration`, `access/phone-enumeration`).

- Serve the application over HTTPS with `APP_URL=https://...` (or `SESSION_SECURE_COOKIE=true`),
  so every cookie is `Secure`; never set `SESSION_SECURE_COOKIE=false`, which overrides an
  HTTPS `APP_URL`. Leave `SESSION_DOMAIN` unset (host-only), `SESSION_PATH` at `/`,
  `SESSION_HTTP_ONLY` on and `SESSION_SAME_SITE` at `lax` or `strict`. These settings apply to
  every cookie without its own attributes (the remember-me cookies included); the rule is
  `testing::cases::set_cookies_strict_problems`. Only `XSRF-TOKEN` may be readable by scripts.
- Sign in through `TwoFactor::sign_in` (or `auth.login(..)` then `signed_in`): the session id
  changes, so the cookies from before the sign-in are signed out, and the first page clears the
  history.
- A remember-me sign-in (the browser restarted) is cleared by `TwoFactor::guard`: mount it on
  every signed-in web route, after Inertia's middleware. The first request of a session that
  `sign_in` never bound marks the next page to clear the history and ends that session's
  locked-state tokens. Without the guard, clear the history yourself
  (`laravel::inertia::clear_history()`) on the first request of a session that the remember-me
  cookie signed in.
- A save answer that carries a created secret goes out exactly `no-store` through
  `save_answer`; never send a `SaveResponse` with a secret as a bare `Json`. After the
  `X-Xitekit` check (`400`), check the save ability before reading the body (a bare `403`, D160);
  refuse a client that is not JSON before the key is made (`save_answer` fails an Inertia
  visit, which would leave a key nobody saw); store only a hash; never send the secret again,
  on a load, a `422`, a later page or in a header. A plain SHA-256 is enough only for a key of
  128 or more random bits from the OS source (`laravel::str::random(40)` gives about 238);
  anything shorter or chosen by a person needs a password hash or a keyed HMAC, and lookups
  compare hashes in constant time.

### Data scoping (XIT-158)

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

### Child forms (D73)

An `async_select` field's `create` / `edit` refs open a child form stacked over the form, and
the saved record comes back into the field. `FormRef::fill_from(child, source)` prefills the
child from the parent's current values; a source must be a key-like field of the same form
(`select`, `async_select`, `radio`, `checkbox`, `boolean`, `datetime`, `time` or a number
`text`), never masked, `sensitive`, invisible or secret-looking: the fill travels in the load
query. A gated source is dropped from `fillFrom`. `fillFrom` and `parent` on any other ref
(commands, columns, a table's create / edit form) fail serialization.
`FormPage::confirm_dirty_leave(false)` switches off the unsaved-changes guard of a page form
(on by default in the renderer).

The adapter binds each child to its parent with a sealed handle:

- `issue_parent_handles(&request, actor, &mut form, opened_by)` gives every `create` / `edit`
  ref of the form a `parent` handle. The handle is AES-256-GCM over the binding (parent form,
  field, ref, child form, parent record or this one load of a create form, depth) under a key
  derived from `APP_KEY`, the actor and a per-login secret in the session; it holds no
  identifier in clear and stores nothing per handle. A form at `MAX_CHILD_DEPTH` (3) loses its
  refs instead.
- `resolve_parent(&request, actor, child_form, has_key, reach)` reads `X-Xitekit-Parent` on
  every call of the child form (load, options, resolve, validate, upload, save), after the
  child form's own ability check: `Absent` (standalone), `Resolved(ParentContext)` or
  `Refused`. It refuses a repeated header, another actor or login session, another child form,
  a `create` handle on a call with `key` and an `edit` handle on one without, a depth over the
  limit, and a parent `reach` says the actor can no longer see. Every refusal gets one answer:
  `refuse_parent_load()` (404) for the load, options, resolve, validate and upload calls,
  `refuse_parent_save(key)` (422, never 409) for the save.
- A child save answers `saveResponse.model` with `key` and `label` (`child_saved(save)` checks
  it). Handles end with the login session: `signed_in` and `revoke_locked_states` drop the
  per-login secret. Never log the header.
- D131: offer a `create` ref only to an actor who may write the field and holds the child
  form's ability; on a child call check that ability (`403`) before `resolve_parent`, and
  pass `LoadRequest::sent_key(query)` as `has_key` (never a substring test); a form that is
  nobody's child answers any handle sent to its loads with `refuse_parent_load()` and to its
  save with `refuse_parent_save(form_id)`; a parent save validates a child field's value
  against its options like any other. Every answer to a call carrying the header is exactly
  `no-store`: `prepend` `ChildCallNoStore` (before `RequireXitekitHeader`) or install
  `SecurityHeaders`. The demo's `tests_access/form.rs`
  (`child_check`, `child_load`, `child_save`) passes `access/child-handle`.

### Widgets in the page URL (D72)

`TableFeatures::history()` keeps a lazy table widget's state in the page URL under `{id}[`
(`orders[filter][status]=paid`), so a reload or a shared link restores it. Only lazy widgets
take it, and the widget id may not be `filter`, `search`, `sort`, `page` or `strict`. Page
handlers ignore the namespaced parameters; `page_url` and `landing` keep the page query as sent
(a bracket may come back percent-encoded, which decodes to the same pair). It puts filter
values and search terms in the address bar, history and access logs, so use it only where the
page needs it. `xitekit_core::widget_query::{read, write, serialize}` implement the mapping
(the spec's vectors, including `&`, `=`, `#`, `%` and `+` inside names and values) for links
built on the server.

### Menu badges (D75)

`NotificationsPage` is the answer of `GET /_xk/notifications`. `menu_badge(id, Some(badge))`
sets a live badge and `menu_badge(id, None)` removes one; `for_menu(&menu)` keeps only the ids
of entries the actor's menu shows as sent (gates applied, empty groups absent, nested items
included), so an answer never names an entry the actor may not see. Badges that did not pass
`for_menu` fail to serialize. At most 200 badges.

### Document head (D125)

`SharedProps::head(Head::new().app_name("Acme").theme_colors("#ffffff", "#0b0b10"))` sets the
app-wide head once; `Page::head(Head::new().title("Price requests").description(..))` adds a
page's fields, which replace the shared ones field by field (`render` sends them as `xk.head.*`
page props). Texts are plain, server-localized text: 1 to 200 characters for the title, 100 for
the application name, 300 for the description, no control, line-separator or bidi characters;
`title_template` holds `{title}` once and `{app}` at most once (default `{title} · {app}`).
`robots(Robots::Index)` is for public `guest` pages whose URL carries no token only: with
another layout, or on an `auth.*` or `profile.*` page, the page fails to serialize. Never put a
masked, sensitive or reveal-only value, a token or the account's name in a title or description;
a resource with sensitive record labels sends a generic title on its detail and edit pages.

`document_title(&TitleSources)` is the title chain (`head.title`, last breadcrumb, payload title,
dictionary title; `head.appName`, brand title), run against the spec's vectors.
`xitekit_laravel_rust::DocumentHead` (`::under(prefix)` with the prefix of
`RequireXitekitHeader`), installed globally in front of it and inside any compression layer,
writes the document title into the first visit's `<title data-xk-default="…">` (dropping a
`data-inertia` attribute there, since Inertia's head manager removes the tags it owns once the
client renders and the first visit would end with no title), adds the
head's tags marked `data-xk-head` (description, theme colour, robots, Open Graph on indexed
guest pages), and sends `X-Robots-Tag: noindex, nofollow` on `app` and `auth` pages, `guest`
pages with `robots: noindex` and every `/_xk/` answer. A page whose head breaks a rule answers
`500`; an Inertia answer it cannot read (compressed, SSR) gets the header and no tags. With a
head, the app emits no description, robots, theme-color or `og:*` tag of its own. The
dictionary title is the page's `xk.i18n` row, else the `en` / `uk` text of the shared
dictionaries (`dictionary_title`); for other locales send `head.title` on preset pages. Share
only the app-wide fields: a page cannot unset a shared description or robots.

### Error pages (D127)

`ErrorPages::new().reference(|request| ..).register(errors)`, last in `with_errors`, turns every
HTTP error (400 to 599) answered to a page `GET` (an Inertia visit or a full page load) into
the Inertia page `XitekitError` with `ErrorProps`: `status`, a plain-text `message`,
`retryAfter` on `429` and `503` whenever the answer carries `Retry-After` (seconds or an
HTTP-date, at most a day), and `reference` when the closure gives an opaque support id (such as
the request id; anything else is left out). The message is `generic_error_message(status)` or
what `ErrorPages::message` returns, never the error's own text, so no exception, SQL or trace
text reaches the page, debug builds included (an empty or over-long app text falls back to the
generic one). Plain-JSON calls, requests that expect JSON, other methods, redirects and the
D30 version answer keep their answers; an error raised before the Inertia middleware, a `405`
and an unknown URL keep the framework's page, unless the web routes end with
`route.fallback(async || Err::<(), _>(xitekit_laravel_rust::not_found()))` (laravel-rust's own
fallback runs outside the route middleware). Take `reference` from an id the server or a
trusted proxy sets. `DropHeadProp` and `CheckPageUrl` treat the error page
like a `Xitekit` page. The `ErrorProps` type checks every rule on serialize and read.

### Non-geographic numbers (D114)

A phone value is `Phone { number, country }` with `country: Option<String>`: `Phone::new(number,
"UA")` for a number with a region, `Phone::non_geographic(number)` (`country: null`) for +800,
+808, +870, +878, +881, +882, +883, +888 and +979. Only a field with
`Field::phone(..).non_geographic()` takes them, and never one on an `auth.*` or `profile.*`
form. A form value or a resolve patch with a regionless number (or a region pasted onto a
non-geographic code) for a field without the option fails to serialize and to read;
`ResolveResponse::for_form` sends such a patch as `null`. A save handler refuses a submitted one
with `field.phone_value_problem(&value)` (`non_geographic`, a `422` under the field), and a
stored one is sent through `field.sendable_phone_value(value)` (`null`) after the option is
dropped. A value pairs its country with its calling code
when written, and has the `phone.schema.json` shape when read; there is no libphonenumber, so
the spec's parse vectors run in the renderer, not here. `PhoneNumber::parse` (phone accounts)
refuses non-geographic numbers like any malformed one, and the code sender never sends to them.
Such a number is no SMS or call destination unless the application has its own sender policy
(+979 is premium-rate). Set the option, or send such a value, only once every renderer you
serve is on spec 0.7.0-alpha.2 or later.

### Phone accounts (D109)

An application may name accounts by phone. The forms come from `xitekit_core::auth`:
`login_phone(phone)` (number and password), `login_code(phone)` (sign-in by code, posting to
its own `LOGIN_CODE` endpoint), `register_phone_with(fields, phone)` (no password),
`forgot_phone(phone)`, the code pages `otp()` and `otp_sign_up()` (code plus the new password)
and `reset_code()` (code plus the new password), with `phone = auth::phone_input(["UA"])`.
The spec asks the application to put messages under `phone` on a number form and under `code`
on a code page, and to answer every code request with `auth.otp.sent` and every bad code with
`auth.otp.invalid`, for every number. A form that
mixes `email` and `phone`, asks a phone sign-up for a password, puts a `one-time-code` input on
a number form, or echoes a code fails to serialize.

The flows are `xitekit_laravel_rust::phone::PhoneAuth`: the application implements
`PhoneAccounts` (find by E.164, create in one step that fails on a taken number, reset the
password and revoke sessions and tokens, change the number) and an `OtpSender` (its SMS or
messenger provider; tests use `testing::FakeOtpSender`). The handlers call `request_code`,
`code_page`, `verify` (then `TwoFactor::sign_in`, so an enrolled actor still gets the D76
challenge), `reset_page`, `reset`, and for a number change, after checking `current_password`,
`request_change` and `confirm_change`. Codes, pending requests and counters live in the cache
(use `database` or `redis` in production); the session holds only ids. Never log the request
bodies of these endpoints. See `examples/demo/src/phone.rs`.

The per-number daily cap counts the codes of the last 24 hours (a rolling window, D111), and
codes are never all zeros. Conformance (D111): `run_auth_case` replays the spec's
`access/phone-enumeration` against a backend configured with `AuthFlow::otp_limits()` (the
case's per-number limits, per-session and per-client caps lifted), the sender fake as its
`OtpSender`, and `CaseBackend::sent_codes` returning `FakeOtpSender::codes()` (number and
purpose of each code, no notices) for `effects.sms`. The demo runs it with phone accounts in
place of the email forms (`DemoOptions::phone_only`).

### Two-factor authentication (D76)

The library holds the flows; the application keeps the data and the policy. It implements
`two_factor::TwoFactorStore<User>` (secret encrypted at rest, recovery codes and device tokens
stored only as hashes, one conditional update for the accepted TOTP step and one conditional
delete per recovery code, whether an actor must use two-factor, how long a device is
remembered) and registers one `TwoFactor` in the container:

```rust
use xitekit_laravel_rust::two_factor::TwoFactor;

let flows = TwoFactor::new(MyTwoFactorStore::new(), "/login", "/two-factor-challenge", "/profile/two-factor")
    .allow(["/logout", xitekit_core::auth::LOGOUT]);
```

`TwoFactor::limits(TwoFactorLimits { .. })` tightens the challenge lifetime (default 15
minutes), the tries per challenge (5) and the per-actor throttle (10 per 15 minutes); a limit
looser than D76 allows panics. `NewEnrollment::existing(&user, secret, &codes, last_step)`
stores an enrollment that exists elsewhere (another system's accounts, the spec's case actors)
through `TwoFactorStore::enable`.

- Login: after `Auth::validate`, call `flows.sign_in(request, &auth, &user, remember, "/dashboard")`
  instead of `signed_in`. Without two-factor it signs in; with it, it keeps a challenge in the
  cache (opaque id in the session, 15 minutes, 5 tries) and redirects to the challenge page.
  `remember` is applied only after the second step.
- Challenge: `GET /two-factor-challenge` renders `flows.challenge_page(&request)` (`auth::two_factor()`,
  never the account's email); `POST auth::TWO_FACTOR` calls `flows.challenge(&mut request, &auth)`
  behind `PageForm`. One message (`CODE_INVALID`) for every wrong code; both or neither field
  is `422` under `code`; 10 failures per actor per 15 minutes (challenge, confirm and code
  re-authentication together) lock the actor (`429`); the login step answers the same while
  locked. TOTP is SHA-1, 6 digits, 30 s, window ±1, and a step is never accepted twice.
- Settings: `GET /profile/two-factor` renders `flows.settings_form(&user)`; `POST
  /_xk/profile/two-factor/{action}` calls `flows.action(&mut request, &auth, action)` for
  `enable`, `confirm`, `recovery-codes` and `disable`. Plain JSON only (`400` for Inertia or
  without `X-Xitekit`), `403` for an action the state does not offer, `409` for an expired or
  foreign setup, `422` for a wrong password or code, and `Cache-Control: no-store` on every
  answer. The secret, the `otpauth://` URI and the recovery codes are sent once, in these
  answers only, never in a page.
- Caching (D76 item 8): put `NoStore` outermost on the challenge page, the challenge endpoint,
  the settings page and the settings actions (outside `Authenticate` and
  `RedirectIfAuthenticated`), so their answers (pages, redirects, refusals, throttled answers)
  carry exactly `Cache-Control: no-store`; the guard marks its own sign-out and confinement
  answers. The `access/two-factor-*` cases pin it. Answers of other `web`-group or global
  middleware (an asset-version `409`) are not covered.
- Guard: append `flows.guard(&auth, request, next)` as a web middleware. It binds each
  session to the actor's two-factor credentials: a session that signed in without the second
  step (a forgotten login path, a password reset, an invitation, `acting_as`), or that dates
  from before the current enrollment (another session confirmed or reset it), is signed out;
  only that session ends, the actor's other devices and remember-me stay. A remember-me
  sign-in passes with its companion cookie, bound to the enrollment and the remember token
  (a logout, which rotates the token, kills it). Rotating `APP_KEY` signs enrolled actors out
  of their sessions once (fail closed). An actor the store
  `required` confines is limited to the settings page, its endpoint and the `allow` list
  until enrolled, and cannot disable.
- Remember device: only when the store returns `remember_device_for`, only after a TOTP code
  (never a recovery code), a 256-bit token stored as a SHA-256 hash; regenerating codes,
  enabling or disabling forget the devices. It skips the challenge, never the password. The
  application must also call `TwoFactor::revoke_devices` when the password changes or is
  reset, on "log out other sessions" and on an administrator's reset (D76 item 5, D138):
  `PasswordChanged` (lifts the lockout) only for a change that asked for the current password
  in a session that passed the second factor, `PasswordReplaced` for any other new password. The cookie is `__Host-xk_2fa_device`
  (`TwoFactor::device_cookie` names another; keep the `__Host-` prefix): persistent for the
  store's lifetime, `Secure`, `HttpOnly`, `SameSite=Lax`, `Path=/`. Leave `SESSION_DOMAIN`
  unset (D135): the framework would add it as `Domain`, and browsers drop a `__Host-` cookie
  that carries one. Revocation and expiry are
  checked on the server: a copy of the cookie kept past either never skips the challenge
  (D138, `access/two-factor-remember-device`).
- Throttle: 5 wrong codes discard a challenge or a setup; 10 per actor per 15 minutes lock
  every second-factor check of the actor (challenge, `confirm`, `code` re-authentication)
  until the window passes. On top of that every 10th failed code of the actor locks the
  checks, for 15 minutes the first time, then 30 minutes, 1, 2 and at most 4 hours, from the
  failure that caused it. Failures count toward that until 24 hours pass without one, so
  spreading guesses over windows does not dodge it. An accepted code (a sign-in, a confirm, a
  `code` re-authentication) clears the failures since the last one (D191), but not a lock in
  force or the lockouts already served, so the next lockout still lengthens; a guesser who
  knows the password gets at most 9 silent guesses between the holder's sign-ins, so tell
  the holder about failed codes since their last sign-in. While locked, checks answer `429` with
  `Retry-After` (the message under `email` on an Inertia visit) and are not evaluated or
  counted (a refused challenge submit still uses one of the challenge's 5 tries); the login
  step answers the same either way. Call `flows.reset_lockout(&user)` after a password change
  that asked for the current password in a session that passed the second factor, after a
  reset through the actor's mailbox, and on an administrator's reset of the actor's
  two-factor. `TwoFactorEvent::LockedOut` fires once per lockout.
- `TwoFactorStore::on_event` runs after the state changed; a failing hook is logged and never
  fails the flow.
- Primitives for an application that needs them: `TotpSecret`, `Totp` (RFC 6238, also
  SHA-256/512 and 8 digits), `RecoveryCodes::generate` / `candidates` (HMAC under the
  application key, bound to the actor, every key of `APP_PREVIOUS_KEYS` tried).
- Conformance (D91, D106, D107): `testing::cases::run_auth_case(&backend, dir)` replays the
  spec's `access/two-factor-*` cases and `access/account-enumeration` (login, reset-link,
  reset and sign-up answer a known and an unknown email alike, and a sign-up never signs in:
  each `sameAs` twin is compared with its known twin, the unknown email replaced by the known
  one, the head of pair visits and the `Set-Cookie` names, set or cleared, included (D174); the actor's row in `effects.db` is read through `CaseBackend::table_rows`, which such a
  backend implements). The application implements `testing::cases::CaseBackend`: an
  application on the case's `input.json` `auth` (pages, endpoints, `AuthFlow::limits()`,
  `SESSION_EXPIRE_ON_CLOSE=true`), `provision` (password hash, reset token,
  `NewEnrollment::existing`, the policy flag) and `sign_in` for cases that start signed in.
  The runner moves the application clock to each step's `at`, drops session cookies on
  `restart`, sends the D24/D48 headers, and checks status, `Location`, headers, bodies after
  `ignore`, `has` and the leak values (every credential, secret, recovery code and submitted
  code), and the empty-or-`{message}` rule of steps without a body; `validate` (the spec's
  schemas) is required. Two leniencies, both laravel-rust's answers: with
  `CaseBackend::origin`, a same-origin absolute `Location` (`http://localhost/login`) counts as
  its path, and a `validation-error` body's top-level `message` is not compared when the case
  has none. The demo passes all seven (`examples/demo/src/tests_cases.rs`).
- SEC-1 resource cases (D101 and later): `testing::cases::run_resource_case(&backend, dir)`
  replays a case that is not about sign-in (`access/options-scope` first) once per actor in a
  fresh application, with the same checks and leak values (the case's `leaks` per actor;
  the `ignored` list of any `meta` is not scanned, it echoes the client's input; a value of 7
  or more digits also leaks through any 7 consecutive of its digits in one JSON string). In a
  table case a `GET` of `table.url` without headers is the plain-JSON data call, and when the
  case has `expected.<actor>.schema.json`, each actor's Inertia visit of that page (before the
  steps, leak-scanned) must carry it as `props.schema` (table defaults written out); an
  Inertia page body is compared without Inertia's own page-object keys the case leaves out
  (`encryptHistory`, `sharedProps`, ...). The demo's `tests_access/table.rs` passes
  `access/scoping`, `access/masked-sort-blocked`, `access/relation-counts`,
  `access/column-hidden`, `access/table-query-rules`, `access/filter-invalid-422` and
  `access/action-per-row-policy`. The page step of a dashboard or
  detail case is compared on `props.schema`; `tests_access/dashboard.rs` passes
  `access/dashboard-widgets` and `tests_access/detail.rs` `access/detail-activity`. The
  application implements `testing::cases::ResourceCaseBackend`: `application` (a fresh
  database holding `seed.sql`, the case's form, table or page built on its own xitekit
  builders and served inside `input.json` `scope`), `sign_in` (a session that answers as the
  actor, with its `abilities` and `attributes`) and `validate`. `ResourceCase` gives the
  typed `form` (`CaseForm`, `CaseField` with D101's `source`), `resource` and `scope`. An
  options body's `cursor: null` counts as absent. The demo's adapter
  (`examples/demo/src/tests_access.rs`) builds the `async_select` fields as `ModelOptions` over
  the case resource and answers through `field_options` / `options_answer`, and serves live
  validation (`access/validate-scope`, D102) through `validate_request` with a `Scope` over the
  same rows, and resolve (`access/resolve-scope`, D103) through `resolve_request`; deliberately
  broken adapters (no scope, no `see` gate, no mask, the ability before the scope, resolving an
  unwritable change, no visibility) must fail the cases. The inbox case
  (`access/notifications-scope`, D104) also checks `effects.db` through
  `ResourceCaseBackend::table_rows`; the adapter answers with `notifications_answer` (`no-store`).
  The palette case (`access/palette-scope`, D105) searches through `palette_request` and
  answers with `PaletteSearch::answer` (`no-store`): per module the `see` gate, the scope and
  only columns the actor sees unmasked, matched with `col(..).contains` (never a raw `LIKE`).
- Case DSL steps (D126), both runners: `vars` and `{{name}}` placeholders in the URL, header
  values, body strings and multipart fields, filled in one pass per actor with the value the
  actor captured earlier (`capture` on an expected step: a body pointer to a string or safe
  integer, or exactly one `header:<Name>`; a missing value fails the step), else the fallback.
  In a URL the value is percent-encoded (`encodeURIComponent`); a URL that is one placeholder is
  inserted raw and must be a page link outside `/_xk/`; a body string that is one placeholder
  keeps the captured JSON type. Captured values of 4 or more characters are leak values of the
  actor's later answers (shorter ones, such as a small key, would match any answer).
  `multipart` sends text fields and the synthetic files of `docs/fixtures.md` (`text`, `png`,
  `svg-script`, `html`, padded or cut to `size`) with their declared name and type; an
  `OPTIONS` step sends exactly its headers, no body and no cookie. In a resource case
  `restart` drops every cookie and, unless the case is a guest one, calls
  `ResourceCaseBackend::sign_in` again (a new login session; the old one stays alive); in an
  `auth` case it keeps the persistent cookies (D76). `401`, `405`, `413` and `415` are
  expected statuses like any other; their answers carry an empty body or exactly `{message}`,
  as `400`, `403` and `404` do. A literal `{{` that is not a well-formed placeholder of a
  declared var breaks the case.

### App chrome, palette search and generators (D79–D90)

Since spec 0.6.0-alpha.10 to 0.6.0-alpha.12 (XIT-186):

- **Column variants (D90).** `Column::badge(..).variant(BadgeVariant::Dot)`,
  `Column::relation_many(..).relation_display(MediaDisplay::Text).variant(..)`,
  `Column::relation_count(name)`, `Column::stack(..).as_row()`. Cells: `Cell::relation(label,
  page)` for a related record inside the actor's scope (set `cell.id`; send no cell at all
  for one outside it or none, D145; `relation_outside_scope(label)` is kept but tells hidden
  from missing), `Cell::count(n, related)`, `Cell::items(items, more, related)` with
  `CellItem`, and `Cell::quick_filter(name, value)`. `Table::related_href(&page, filter, key)`
  builds the counter / "+N" link on the related page's table as authorized for the actor:
  `None` unless that table sends the filter and the key is a valid value of it; blank
  `filter[x]=` for its other defaulted filters. Count and list related records inside the
  actor's scope. When table data is sent, a `cell.filter` stays only for a visible, unmasked
  column with a `quick_filter` decoration naming a filter the table sends that is not a range
  or `boolean` filter.

- **Page tabs (D85).** `PageChrome::new().tabs([PageTab::new(id, title, href).icon(..)
  .badge(..).active(true).can("perm")]).authorize(&perms)`: 2 to 12 same-origin tabs, unique
  ids, at most one active. A tab the actor may not open is absent; with fewer than two visible
  tabs no bar is sent. Each tab's page re-authorizes on visit.
- **Signed-in only.** `user_menu`, `palette` and `brand.version` are left out of `xk` unless
  `user` is signed in and the layout kind is `app`.
- **User menu (D86).** `SharedProps::user_menu(UserMenu::new().item(UserMenuItem::new(id,
  title, href).can(..)).divider(MenuDivider::new(id)).authorize(&perms))`: at most 20
  entries, `localHref` links only, gated entries absent.
- **`confirm: false` (D87).** `Command::no_confirm()` opts a harmless action out of the
  default confirmation; `confirm: true` is refused when read.
- **Time zone (D88).** `SharedProps::datetime(DatetimeSettings::new().time_zone("Europe/Kyiv")
  .hour_cycle(HourCycle::H23).date_style(DateStyle::Medium))`; zone names are checked by shape.
- **Brand version (D89).** `Layout::app().brand(..).brand_version("0.2.0+81a1f5a")`, sent on
  `app` layouts only (`for_auth` and `with_kind` drop it). Leave it out where the build should
  not be public.
- **Palette search (D79).** Opt in with `SharedProps::palette(PaletteSettings::search())` and
  answer `GET /_xk/palette` with `palette_request(&request, actor, &settings)` (or
  `palette_request_within(.., CursorLifetime::minutes(n))`, D161: a cursor opens for that long
  after its issue, default 60 minutes) and
  `PaletteSearch::answer` (`palette_answer` for the no-search case). A request outside the contract, or a cursor that does not open, is
  `Ok(None)`: answer `PaletteResponse::empty()`, never a 4xx. Search only modules the actor
  may open (`search.wants("orders")`), inside the actor's scope, matching only values the
  actor sees unmasked; `search.next_page(module, offset)` seals the handler's cursor with
  AES-256-GCM, bound to the actor, the login session, the module and the term; `answer`
  refuses any other cursor and keeps only the asked module on a next-page call. The palette
  never mints the per-login secret (`signed_in` does): without it there is no paging. Throttle per
  actor and keep `q` out of logs.
- **Generators (D81).** `Field::text("slug").generator("slug")`; answer
  `POST {endpoint}/generate/{name}` with `generate_request(&mut request, &scope)` (`404`
  outside the scope), `request().target(&form, name)` (`404` for a field the save would not
  write, and on `auth.*` presets), the allowlisted generator over
  `request().values_for_generator(&form, &stored)` (only values the actor sees in clear), and
  `generate_answer(field, value)` (exactly `no-store`). Read the input with
  `request().input(&form, &values, from)` (only a field the actor sees in clear): a missing
  or blank one answers
  `generate_invalid(from, &errors)`, `422` under the input (D146). A unique generator suffixes
  with `unique_value(base, taken)`, `taken` being the column's values on rows inside the
  actor's scope other than the record, never all rows (D146). Secrets come from a CSPRNG. The
  demo's case adapter passes `access/generate-scope`: the record through the scope (`404`)
  before the save ability (`403`), then the field rule (`404`), the `422` and the scoped
  suffix.
- **Realtime names (D82).** `RunId::channel()` (`private-xk.run.{id}`), `RUN_PROGRESS_EVENT`,
  `NOTIFICATIONS_CHANGED_EVENT` with the empty `NotificationsChanged` payload;
  `NotificationSettings.channel` is checked (`private-[a-z0-9_.-]+`, never `private-xk.run.…`
  or `private-encrypted-…`, D137 amended).
- **Realtime helpers (D82).** `broadcast_run_progress(&run, &progress)` sends counts only on
  `private-xk.run.{id}`; `broadcast_notifications_changed(actor)` sends `{}` on
  `private-xk.notifications.{actor}`, and `notification_channel(settings, actor)` puts that
  channel in the shared props (`actor` is one `[a-z0-9_-]{1,64}` segment). Call
  `bind_run(&request, &run)` where the run starts; register both channels with
  `routing.channels`: `authorize_run_channel(&request, signed_in, &run, recheck)` allows only a
  run the same actor bound in this login session and that `recheck` (the run's owner is that
  actor, it is not expired, its table is still allowed) confirms;
  `authorize_notifications_channel(&channel_actor, signed_in)` allows only the signed-in actor's
  own key. `bind_run(&request, actor, &run)` needs an id of at least 22 characters (128 bits),
  keeps the latest `MAX_BOUND_RUNS` (32) for one actor, and forgets them when another actor binds
  or on a new sign-in (`signed_in` / `revoke_locked_states`); `unbind_run` drops a finished
  run. Sign-out does not close a socket that already subscribed (no framework hook); payloads
  carry nothing, so it learns only that something changed. D132: install
  `ChannelAuthNoStore::at("/broadcasting/auth")` as global middleware, so a channel grant is
  `Cache-Control: no-store` exactly; it also turns the framework's `400` for a name it cannot
  read into the same bare `403` as a refused name. D137: name the notifications channel
  `private-xk.notifications.{key}` with the actor's key exactly as a string, compare it
  exactly (never trimmed, never as a number), and replace the global `TrimStrings` with
  `trim_strings()`, which leaves `channel_name` and `socket_id` as sent (`CHANNEL_AUTH_FIELDS`),
  so `...1 ` is refused as the case expects, not trimmed into the actor's own channel (a
  conformance matter: the trimmed grant is still only the actor's own). Gate the run poll `GET {endpoint}/actions/runs/{runId}`
  (`run_id`) on `run_is_bound(&request, actor, &run)` first, then look the run up by table,
  actor and run id wherever the application keeps its progress (a queued run writes it to the
  database, never to the session); answer it `no-store`, and both misses with the same bare
  `404`. A run evicted past `MAX_BOUND_RUNS` or dropped with `unbind_run` then answers as an
  unknown one (the demo's `tests_access/table.rs`).
- **`rulesClient` (D84).** Only the vocabulary (`required`, `min`, `max`, `between`, `email`,
  `url`, `integer`, `numeric`) is sent; other rules are left out (`is_client_rule`). `in`,
  `not_in`, `regex`, `not_regex`, `unique` and `exists` (any case) fail the form, and so do
  vocabulary rules with malformed parameters.
- **D80, D112.** `Table::create_form` / `edit_form` are removed (0.7.0-alpha.0); send a
  `global` / `row` modal command. `Filter::fill_on_create` is not deprecated: it now
  fills the table's `global` modal commands (`fill[name]`); a filter of a masked column or with
  a secret-looking name already fails the table.
- D83 (chart table dictionary keys) is renderer-only.

### Links

Two rules, both checked when serialized and deserialized:

- **Action targets** are same-origin `xitekit_core::LocalHref`s
  (`common.schema.json#/$defs/localHref`): `AuthResponse.redirect`, `SaveResponse.redirect`,
  `CommandResponse.redirect`, `FormPage.redirect_after_save`, command `href`,
  `ClientAction::Url`, row links (`Row::link`) and the `url` of a Xitekit page (`Envelope`).
  One leading `/`, no scheme, no `//host`, `/\host` or `\\host`, no backslash, whitespace or
  control character anywhere, no empty, `.` or `..` segment, no `%2e` / `%2f` / `%5c` in the
  path (`check_local_href`).
- **Auth links** (`AuthLinks`, `forgot` and `register`) are `xitekit_core::NavHref`
  (`common.schema.json#/$defs/navHref`, D21): a `LocalHref`, or `https://host[:port]` plus
  path, query and fragment, so sign-up can live at an external identity provider. No
  `http:`, other scheme, `//host`, userinfo (`https://app.example@evil.example`), backslash,
  whitespace or control character (`check_nav_href`). They are links only, never submit or
  redirect targets.
- **In-app links** (D68): breadcrumbs, back links, the layout brand `href` and the stat card
  `href` are `LocalHref`. A menu item's `href` is a `LocalHref` unless the item is
  `MenuItem::external()`, and an external item is followed with `get` (checked when
  serialized and read).
- **Display links** that may leave the app (external menu items, cells, avatar, media) are
  `xitekit_core::Href` (`common.schema.json#/$defs/href`): a path (`/x`, not `//x` or `/\x`),
  `?query`, `#fragment`, `http(s)://`, `mailto:` or `tel:`, with no whitespace or control
  characters (`check_href`). (Notification `url`s are `localHref` since D21; this crate has no
  notification type yet.)

Form and table endpoints and lazy widget URLs follow `common.schema.json#/$defs/endpoint`
(`is_endpoint`; never `/` and never ending in `/`). Every URL the client computes from an
endpoint is `endpoint + "/" + suffix` and must be a `localHref`, length included (D25): a form
checks its update target `endpoint/encodeURIComponent(key)` (`encode_uri_component`),
`validate` and, with dependent fields, `resolve`; a table checks the targets of what it sends
(`buttons/{key}`, `actions/{key}`, `selection`, `reorder`, `reveal`). `target_problem` tells
why a target fails. Command keys, field names and string row keys, which the client appends to
endpoints, are checked too (`is_command_key`, `is_name`; a `Key` is never `.` or `..` and never
contains `/` or `\`), as are
the names the client puts in queries or reads cells by: column, filter and quick-filter names,
cell keys and row buttons (`is_name`, `is_command_key`), sort and search keys (`is_path`), and
sort expressions (`is_sort_expression`). Form, table, dashboard, widget and menu ids, and the
form a `FormRef` opens (the client loads a form by its id), are identifiers (`is_identifier`):
never a path or a dot segment.

Strings that land in HTML attributes are checked as well: every `class` (fields, columns,
commands, cells, rows) is a `cssClass` without `<>"'` or a backtick (`is_css_class`), and field
`attrs` take no event handler (`on*`) or `style` key (`is_attr_name`), only scalar values, and
no `value` on a password input.

### Numbers and money

JSON numbers are safe integers only (|n| ≤ 2^53 − 1), and every figure has one encoding
(spec D19): an integer is a JSON number, a fraction a canonical decimal string (`"3.75"`, never
`"3.750"`, and never `"128"` or `"128.0"` for an integer). `xitekit_core::number::figure` turns a
`rust_decimal::Decimal` into that form; cell values, stat values and deltas use it. There are no
conversions from `f64`. Free-form JSON (form `values`, `attrs`, `fill`, ...) and counters are
checked when serialized: a fraction or unsafe integer fails serialization instead of reaching
the client. Since D68 every number the schemas type follows this rule: text field `min`, `max`
and `step` take a safe integer or a decimal string (`Field::number("price").step(Decimal::new(1,
2))` sends `"0.01"`); a step is positive.

`Money` serializes as `{"amount": "<decimal string>", "currency": "UAH"}` with the amount at the
currency's ISO 4217 minor unit (`"12.50"` UAH, `"1250"` JPY, `"1.250"` IQD; spec S4). The
minor-unit table is embedded (`ISO_4217_EDITION`, same data as the spec's vectors);
`Currency::new` rejects unknown codes and codes without a minor unit (`XXX`, `XAU`, `XDR`, ...).
`Money::new` fails when the amount needs rounding, `Money::round` rounds half to even (and
fails when the result cannot be written at the currency scale), and `Money::with_precision` sets
the scale a column or field declares with `precision`, from the minor unit up to 8.

Decimals are `rust_decimal::Decimal`, re-exported as `xitekit_core::Decimal` (and the crate as
`xitekit_core::rust_decimal`), so an application names the same type the contract types use
without its own `rust_decimal` dependency: `use xitekit_core::Decimal;` in a number filter, a
stat value or a money amount. An application that already depends on `rust_decimal` directly
keeps working as long as it resolves to the same `1.x` release. A `Decimal` holds 28 significant digits. `common#/$defs/decimal`
and money amounts allow longer strings (up to 40 characters), so a longer one, such as
`"11111111111111111111111111111111111.5"`, fails to read instead of being rounded.

### Not covered yet

- Reorder, selection, bulk runs and reveal have request types, parsers and scoped request
  helpers ([D34](#reorder-d34), [above](#selection-bulk-actions-and-reveal)), not routes or
  storage: moving rows, storing the selection, running the action and persisting the audit
  entry stay the application's. A selection does not remember the filters `all` ran under.
- Media (D130): serve stored files from one endpoint outside `/_xk/` (`GET` and `HEAD`) that
  checks the session, the record's scope and the ability on every request and answers
  `media_answer(bytes, &stored_mime, &stored_name)`: `Content-Type` as detected at upload,
  `nosniff`, `no-store`, `CSP: sandbox; default-src 'none'`, `CORP: same-origin`, and
  `Content-Disposition: attachment` (`content_disposition`) for anything but a raster image.
  `media_answer` checks nothing itself. An unknown id, a record outside the scope, a missing
  ability, and every failure after that decision (a non-canonical id, a file missing on the
  disk, a storage error) all answer `Ok(media_not_found())`, a bare `404` (an `Err` or `?`
  would become the HTML error page or a `500`). Keep the route out of every CORS layer (the
  framework's covers `api/*` by default), out of `SecurityHeaders::static_paths` and away
  from ETag layers. The URLs of `spatie::media::MediaField::existing` come from the disk, not
  this endpoint: object-store presigned URLs bind no login session and do not meet D134.
- Signed media URLs (D134), the one grant allowed in a URL: `SignedMedia::minutes(n)` (clamped
  to 1 to 15) issues `signer.url(&request, actor_key, "/media/1")` (`?expires=…&signature=…`,
  HMAC-SHA-256 over the host with its port, the raw path and `expires` under a key derived
  from `APP_KEY`, the actor key and the login session's secret). The secret is renewed by
  `signed_in` and `revoke_locked_states`: call one on every sign-in and actor change, or old
  URLs keep verifying in that session (and a session without a secret mints one lazily, last
  write wins). Give the path exactly as the browser sends it, and serve issue and media
  requests on the same host and port. Issue URLs only in answers to actors who may see the
  media and send those answers through `SignedMedia::answer(..)` (exactly `no-store`). The
  media route calls `signer.verify(&request, actor_key)` first (exactly `expires` then
  `signature`, live, same actor and session, constant-time compare), then re-checks scope and
  ability as for D130, and
  answers `signed_media_answer(..)` (the D130 headers plus `Referrer-Policy: no-referrer`) or
  `Ok(media_not_found())` for every refusal. Never log the query of a media request (access
  logs, traces, error reports). An edge host (CDN) that cannot read the session is the
  application's to make conform (D134 item 5).
- Media library redirect (D143): payloads always carry the D134 URL. After `verified`
  (the signed URL checked) and the scope and ability re-check, the route streams the file
  through the media library (the default) or, for `GET`, answers
  `MediaRedirect::seconds(60).answer(&request, &verified, mime, name, issue)`: a `302` with no
  body, `no-store` and `no-referrer` to the temporary URL `issue` gets from the storage's
  presigned `GET` of that file, signing the `TemporaryOverrides` (type, `no-store`, and
  `attachment` for everything but raster images). The lifetime is the shorter of 60 seconds
  and what the signed URL has left (a second less); the URL must be `https`, on another host,
  without the grant. Keep the storage on another registrable domain with private objects, no
  app cookies, no CORS reads and no cache unless keyed on the full URL after verifying the signature;
  list it in the CSP's `img-src` and `media-src` only; never log the `Location`. Refusals,
  and every failure of `answer`, stay `media_not_found()`. `HEAD` and the signed URL's last
  second still stream, so keep the stream path working.
- A `file` or `media_gallery` field gets no initial value from `Form::field` (D69 item 7): the
  client then keeps its `existing` media. Set `.value(..)` only to list the media to keep.
- Uploads (D69, D128): `Uploads` receives, resolves and consumes them. `receive(&request,
  &form, name, may_save)` answers `404` for an unknown or hidden field before the `403` for
  no save ability or a readonly field, then checks the type detected from the content, and
  answers `201` with `no-store`; every unusable token on a save is the same `422` under the
  field (`UPLOAD_REFUSED_MESSAGE`, the `en` text of `form.validation.upload_invalid`); moving a consumed file into
  the application's media storage and detaching the media a save leaves out stay the
  application's, unless it uses spatie-laravel-medialibrary with the `spatie-media` feature
  (`spatie::media::MediaField`, see [`docs/spatie-packages.md`](docs/spatie-packages.md)).
- String patterns and lengths the types leave to the schema: color and icon tokens, field
  `rules` items, `autocomplete`, `lockedState.token`, `media.mime`, `clientAction.event`,
  `locale`, the form and table `i18n` namespace token, `can` keys, the notification `channel`,
  and the 4000-character limit of plain text (titles, labels, messages; a `SaveResponse`
  checks its own). The golden tests
  validate builder output against them. Checked both ways: URL, markup and identifier
  carriers, `xk.i18n`, sizes, `pollMs`, `perPage` and `perPageOptions` (1 to 500 rows), toast
  ids, badge texts, and the lists the types model with `uniqueItems` or `minItems` (sort and
  search keys, `dependsOn`, `dependsOnSensitive`, `translatable`, `perPageOptions`, row
  `buttons`, `FormRef.fill` keys), plus unique input names in a form (D28) and labels of
  application fields on preset forms (D29).
- Keeping the submitted (non-password) input for the visit after a failed or throttled submit:
  no input is flashed (gap 5); D50 makes the kept email a SHOULD.
- Cross-key rules that the flat `Field`, `Column` and `Command` types leave to the schema (keys
  per type, command scope and kind, phone numbers): the list is pinned in
  `crates/xitekit-core/tests/fixtures.rs` (`SCHEMA_ONLY`), and the golden tests validate builder
  output against the schemas.

## Demo

```sh
cd examples/demo                 # the base path: resources/views/app.html
cp .env.example .env
cargo run -- key:generate
cargo run -- migrate             # the SQLite catalog tables of the ModelOptions pages
cargo run                        # http://127.0.0.1:8000/login
```

Demo users (synthetic): `admin@example.test` and `viewer@example.test`, password `password`.
The demo keeps sessions and "remember me" tokens in memory (`SESSION_DRIVER=memory`), so a
restart logs everyone out; `DEMO_REMEMBER_ME=false` takes remember-me off the login page and
the login. Five failed logins a minute (per email and IP) throttle the next one: `303` back with
the message for the page, `429` for a JSON client. `APP_DEBUG=true` in `.env.example` is for
local use only.
`/dashboard` shows stat cards, an embedded table widget and, for the admin, a revenue stat and a
lazy table widget (`/_xk/dashboard/dashboard/widgets/top-items`). The viewer lacks
`admin.items.manage`: those widgets and the admin menu are absent, and `/admin/items`, the lazy
widget URL, the row action and the new-item form (`/admin/items/new`) answer 403. The items
table has filters (status, a price range, an async item filter at
`/_xk/table/admin.items/options/items`) and page sizes; an invalid filter value answers 422. The demo has no frontend build: its root view
(`resources/views/app.html`) asks Vite for `resources/js/app.ts` and gets nothing, so a first
visit is the HTML document with the page object and no script.
An item's detail page (`/admin/items/1`) links the item's manual through a signed URL (D134):
the page answer is exactly `no-store`, and `/media/item-manuals/{id}` checks the signature, the
policy and the scope on every request, answering every refusal it makes with the same bare
`404` (the two-factor guard answers a confined session first). A
bulk run's id is random, bound to the actor and login session (`bind_run`), and its poll and
run channel (`private-xk.run.{id}`, at `/broadcasting/auth` with `BROADCAST_CONNECTION=reverb`)
refuse any other session (D132).
`/admin/catalog` and `/admin/categories/{id}/edit` (admin only) serve `ModelOptions` sources
from the SQLite catalog (`examples/demo/src/catalog.rs`): brands, models (`multiple`, search
over name and code, depending on the brand) and a category tree whose parent picker leaves out
the category's own subtree.

## Development

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace            # also --all-features
bash scripts/check-spec.sh        # spec.lock and vendor/ match the spec commit
bash scripts/check-scrub.sh
cargo deny check licenses
bash scripts/canary.sh            # the same against laravel-rust's 0.x branch (network)
```

The `canary (laravel-rust 0.x)` CI job runs `scripts/canary.sh` when a maintainer starts it
(`workflow_dispatch`, [`docs/ci.md`](docs/ci.md)). It is informational (`continue-on-error`): it patches crates.io's
laravel-rust with the git branch in a scratch copy, then checks and tests the workspace, so a
red canary means the next 0.3.x release would break these crates, not that the change
did. It never changes `Cargo.lock`. An application on laravel-rust from git needs the same
patch, or its build fails with `E0308` (gap 16, [`docs/consumer-setup.md`](docs/consumer-setup.md)).

`scripts/sync-spec.sh` re-vendors `schema/`, `fixtures/` and `SPEC_VERSION` into
`vendor/xitekit-spec/` for the commit in `spec.lock`. Vendored files are used by tests only.

Notes:

- [`docs/laravel-rust-gaps.md`](docs/laravel-rust-gaps.md): where laravel-rust 0.3 and the contract differ.
- [`docs/backlog.md`](docs/backlog.md): planned work, as self-sufficient briefs for the next tasks.

Related repositories:

- https://github.com/xitedev/xitekit-spec
- https://github.com/xitedev/xitekit-php
- https://github.com/xitedev/xitekit-vue

License: MIT.

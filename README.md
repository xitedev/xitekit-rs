# xitekit-rs

Rust backend for xitekit: table and form builder for Laravel for Rust and Inertia.

Status: pre-alpha. The crates are not stable and are not published (`publish = false`); use them
as git dependencies pinned to a commit.

- Spec: [xitekit-spec](https://github.com/xitedev/xitekit-spec) `0.3.0-alpha.0`, pinned in
  [`spec.lock`](spec.lock) to commit `0ed35ec` on the spec's `main` (squash-merge of PR #3).
  Refresh with `scripts/sync-spec.sh` and check with `scripts/check-spec.sh`.
- MSRV: Rust **1.99** (edition 2024), the same as laravel-rust 0.2.

## Crates

| Crate | What |
|-------|------|
| [`xitekit-core`](crates/xitekit-core) | Wire types and builders for the spec: forms, auth presets, tables and table data, dashboards, menu, layout, shared props, errors, money. serde only, no web framework. |
| [`xitekit-laravel-rust`](crates/xitekit-laravel-rust) | Glue for [laravel-rust](https://github.com/laravel/rust-framework) 0.2: render through its Inertia middleware (`auth` layout kind for auth pages), the `xk` shared prop, 403/404/422 mapping, the `FormValues` middleware for the `{values}` save body, `PageForm` for the page-form answers (D20, D22, D23), `RequireXitekitHeader` for `X-Xitekit` under `/_xk/` (D24), `local_page_urls` and `CheckPageUrl` for a `localHref` page `url`, a password-safe `TrimStrings`, throttled submits (303 or 429), `WithoutRememberTokens` for users without remember tokens, and test helpers (feature `testing`). |
| [`examples/demo`](examples/demo) | Demo app: login, logout, forgot/reset, profile, a protected dashboard (stat cards, table widgets) and a table page. |

## Usage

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
- The renderer from npm: `"@xitedev/xitekit": "git+https://github.com/xitedev/xitekit-vue.git#<commit-sha>"`,
  over `https`, not SSH.
- `i-heroicons-*` icons sent by the server: `npm install -D @iconify-json/heroicons` and list
  them in `ui({ icon: { clientBundle: { icons: [...] } } })`; otherwise the browser fetches
  them from the Iconify API.
- laravel-rust from git (such as its `0.x` branch): add the same git source under
  `[patch.crates-io]`, or the build has two `laravel` crates and fails with `E0308`.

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
or the endpoint itself, becomes a `500` instead. For a page form without a preset, answer JSON
clients yourself with a `SaveResponse`.
`PageForm::resolve(fallback, |request| ..)` builds the page from the input (such as
`/reset-password/{token}` with `xitekit_core::path_segment`), and falls back when the result is
not same-origin. A `Form` with a value for a password input fails to serialize, and its `Debug`
output redacts such values.

A submit over a rate limit is a failed submit too. With `rate_limit::check(&key,
limit).await??` in the handler (or a `Throttle` middleware inside `PageForm`), an Inertia visit
gets `303` back to the page with the message in `props.errors` (under `email` unless
`PageForm::on_throttle(field, message)` says otherwise), and a JSON client gets `429` with
`Retry-After` and `{"message": "Too Many Attempts."}` (`errorBody`; the spec has no 429 body of
its own, see [`docs/laravel-rust-gaps.md`](docs/laravel-rust-gaps.md), gap 5).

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
(`laravel-rust-http-0.2.0/src/inertia/mod.rs:926-934`): with a build the missing entry is
skipped with a warning in the log, and with the Vite dev server it becomes a
`<script type="module" src=".../resources/js/pages/Xitekit.vue">` that fails to load
(`laravel-vite-rust-0.1.1/src/lib.rs:201-218` and `:234-239`). The demo uses this template
([`examples/demo/resources/views/app.html`](examples/demo/resources/views/app.html)); a
`root_view` written in Rust uses `laravel::view::vite(["resources/js/app.ts"])` the same way.
Pages of the application's own components can still come from `resources/js/pages`, loaded by
`app.ts` (lazily, so they are chunks of the entry).

### Asset version

Keep `inertia::Middleware::version` at its default, the hash of Vite's build manifest. An
Inertia `GET` whose `X-Inertia-Version` differs from it (or leaves it out, once
`public/build` exists) gets `409` with `X-Inertia-Location`, and Inertia's client reloads the
page: that is how stale clients pick up a deploy. Hand-made Inertia requests, tests included,
must send the page's `version` ([`docs/laravel-rust-gaps.md`](docs/laravel-rust-gaps.md),
gap 15).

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

### Masked values

A masked column (`Column::masked(Mask::phone(4))`) is never sortable, filterable or
searchable, takes no `copy`, `link` or `quick_filter` decoration, and stays out of the table's
`sort` and `search`. Each of its cells must be a `Cell::masked(mask)`: `{v: mask}` plus at most
`class`, `color` and `icon`, because any other key could carry or rebuild the raw value.
`Page::table`, table widgets and lazy widget responses fail instead of sending a raw cell for a
masked column, or a `meta` that sorts, filters or searches by it. A masked field
(`Field::masked`) is read-only and its form value is the mask string. These rules are checked
when serialized and when read.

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
- **Display links** that may leave the app (menu, breadcrumbs, back, cells, stats, brand,
  avatar, media) are `xitekit_core::Href` (`common.schema.json#/$defs/href`): a path (`/x`,
  not `//x` or `/\x`), `?query`, `#fragment`, `http(s)://`, `mailto:` or `tel:`, with no
  whitespace or control characters (`check_href`). (Notification `url`s are `localHref` since
  D21; this crate has no notification type yet.)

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
the client. Text field `min`, `max` and `step` are integers for now: the pinned
`field.schema.json` types them `number` while D19 sends fractions as decimal strings, so a
fractional bound has no encoding that is valid on both sides yet (spec open question 10). It
fails to serialize and to read instead of sending a page a validating renderer rejects; a
money input with `step 0.01` has to wait for the spec, or leave `step` out.

`Money` serializes as `{"amount": "<decimal string>", "currency": "UAH"}` with the amount at the
currency's ISO 4217 minor unit (`"12.50"` UAH, `"1250"` JPY, `"1.250"` IQD; spec S4). The
minor-unit table is embedded (`ISO_4217_EDITION`, same data as the spec's vectors);
`Currency::new` rejects unknown codes and codes without a minor unit (`XXX`, `XAU`, `XDR`, ...).
`Money::new` fails when the amount needs rounding, `Money::round` rounds half to even (and
fails when the result cannot be written at the currency scale), and `Money::with_precision` sets
the scale a column or field declares with `precision`, from the minor unit up to 8.

Decimals are `rust_decimal::Decimal`, which holds 28 significant digits. `common#/$defs/decimal`
and money amounts allow longer strings (up to 40 characters), so a longer one, such as
`"11111111111111111111111111111111111.5"`, fails to read instead of being rounded.

### Not covered yet

- **Table filters.** `Table` has no `filters`, so the spec's `page/valid/table.json` (a table page
  with filters, one of its required fixtures) can be neither read nor emitted. A table that
  needs filters has to wait for them.
- Column types `relation`, `media`, `stack`, `component`; field types `async_select`,
  `datetime`, `time`, `money`, `phone`, `rich_text`, `markdown`, `key_value`, `file`,
  `media_gallery`, `tags`, `text_list`, `component`. Reading them fails instead of dropping keys.
- Fractional field bounds (see above).
- String patterns and lengths the types leave to the schema: color and icon tokens, field
  `rules` items, `autocomplete`, `lockedState.token`, `media.mime`, `clientAction.event`,
  `locale`, the form and table `i18n` namespace token, `can` keys, the notification `channel`,
  and the 4000-character limit of plain text (titles, labels, messages). The golden tests
  validate builder output against them. Checked both ways: URL, markup and identifier
  carriers, `xk.i18n`, sizes, `pollMs`, `perPage` and `perPageOptions` (1 to 500 rows), toast
  ids, badge texts, and the lists the types model with `uniqueItems` or `minItems` (sort and
  search keys, `dependsOn`, `dependsOnSensitive`, `translatable`, `perPageOptions`, row
  `buttons`, `FormRef.fill` keys), plus unique field names in a form.
- Cross-key rules that the flat `Field`, `Column` and `Command` types leave to the schema (keys
  per type, command scope and kind, phone numbers): the list is pinned in
  `crates/xitekit-core/tests/fixtures.rs` (`SCHEMA_ONLY`), and the golden tests validate builder
  output against the schemas.

## Demo

```sh
cd examples/demo                 # the base path: resources/views/app.html
cp .env.example .env
cargo run -- key:generate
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
widget URL and the row action answer 403. The demo has no frontend build: its root view
(`resources/views/app.html`) asks Vite for `resources/js/app.ts` and gets nothing, so a first
visit is the HTML document with the page object and no script.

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

The `canary (laravel-rust 0.x)` CI job runs `scripts/canary.sh` on pull requests and on a
weekday schedule. It is informational (`continue-on-error`): it patches crates.io's
laravel-rust with the git branch in a scratch copy, then checks and tests the workspace, so a
red canary means the next 0.2.x release would break these crates, not that the pull request
did. It never changes `Cargo.lock`. An application on laravel-rust from git needs the same
patch, or its build fails with `E0308` (gap 16, [`docs/consumer-setup.md`](docs/consumer-setup.md)).

`scripts/sync-spec.sh` re-vendors `schema/`, `fixtures/` and `SPEC_VERSION` into
`vendor/xitekit-spec/` for the commit in `spec.lock`. Vendored files are used by tests only.

Notes:

- [`docs/laravel-rust-gaps.md`](docs/laravel-rust-gaps.md): where laravel-rust 0.2 and the contract differ.

Related repositories:

- https://github.com/xitedev/xitekit-spec
- https://github.com/xitedev/xitekit-php
- https://github.com/xitedev/xitekit-vue

License: MIT.

# A first application

A login page, a dashboard, the shared props and the middleware, then the root view, the asset version and errors on partial reloads. The demo has the whole setup: [`../../examples/demo/src`](../../examples/demo/src).

## A first page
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
`DropHeadProp`, see [Submits of page forms](forms.md#submits-of-page-forms-d20-d22-d23)), wrap the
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
[`examples/demo/src`](../../examples/demo/src) for the whole setup.

## Root view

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
([`examples/demo/resources/views/app.html`](../../examples/demo/resources/views/app.html)); a
`root_view` written in Rust uses `laravel::view::vite(["resources/js/app.ts"])` the same way.
Pages of the application's own components can still come from `resources/js/pages`, loaded by
`app.ts` (lazily, so they are chunks of the entry).

## Asset version (D30)

Keep `inertia::Middleware::version` at its default, the hash of Vite's build manifest (`""`
without a build). Every Inertia `GET`, partial reloads included, sends `X-Inertia-Version`
with the `version` of the last page it received (D30); one whose version differs from the
server's (or leaves it out, once `public/build` exists; without a build the version is `""`
and a visit without the header is a match, D53) gets `409` with `X-Inertia-Location`,
and Inertia's client does a full page load: that is how stale clients pick up a deploy. This
409 is not the save conflict of a form. Hand-made Inertia requests, tests included, must send
the backend's current version ([`docs/laravel-rust-gaps.md`](../laravel-rust-gaps.md),
gap 15).

## Errors on partial reloads (D33)

`errors` is in every Inertia answer of a xitekit page, `{}` without errors, partial reloads
with `only: ["data"]` included (`page/valid/partial-data-with-errors.json`; required on a
partial reload since D68, so `PartialProps::errors` is no longer optional): the Inertia
middleware shares the session's error bag as an always-prop, and `render` sends a bag set with
`Page::errors` as an always-prop too (a plain page prop would be left out of the reload). Do
not share a prop named `errors` yourself. `Page::partial`, for adapters that build the partial
answer themselves, does the same ([`docs/laravel-rust-gaps.md`](../laravel-rust-gaps.md),
gap 18). A xitekit page never uses a named error bag (D51): append `IgnoreErrorBag` in front of
the Inertia middleware, so a client's `X-Inertia-Error-Bag` never nests `errors` under its name.

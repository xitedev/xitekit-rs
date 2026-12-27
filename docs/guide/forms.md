# Forms

Page form submits, field types, modal forms, groups, repeaters and wizards, child forms, numbers and money.

## Submits of page forms (D20, D22, D23)

Auth and profile presets, and every `mode: page` form, are page forms. Wrap each submit
endpoint in `PageForm` with the page that shows the form, and register `page_form_errors`:

```rust
Application::configure()
    .with_errors(|errors, _| {
        xitekit_laravel_rust::page_form_errors(errors);
        xitekit_laravel_rust::json_call_errors(errors);
        // laravel-rust 0.7 answers a stale CSRF token with 403; the contract says 419.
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
SaveResponse::new(..).message(..).model(..).redirect(..))` for the whole answer (see [Saves and
commands](commands.md#saves-and-commands)).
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

laravel-rust 0.7 answers a missing or stale CSRF token with `403` and `X-CSRF-Error:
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
[`docs/laravel-rust-gaps.md`](../laravel-rust-gaps.md), gap 5. The login throttle built into
laravel-rust's `Auth::validate` (0.6 and later) is a validation error, not `TooManyAttempts`:
Inertia visits get the same 303, JSON clients a 429 without `Retry-After` (gap 25).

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
[`docs/laravel-rust-gaps.md`](../laravel-rust-gaps.md), gap 12):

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
([`docs/laravel-rust-gaps.md`](../laravel-rust-gaps.md), gap 8). With an SSR gateway,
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
(D18). See [`docs/laravel-rust-gaps.md`](../laravel-rust-gaps.md), gap 10.

## Typed column references (XIT-570)

Field names take a model column as well as a string (`Field::text(Product::name)`, feature
`typed`), and `xitekit_laravel_rust::typed::Field` checks the field's type
(`typed::Field::money(Product::price, Currency::USD)`). See
[tables.md, "Typed column references"](tables.md#typed-column-references-xit-570).

## Field types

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

## Modal forms (D59)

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

## Groups, repeaters and wizards (D121–D123)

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

## Child forms (D73)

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

## Non-geographic numbers (D114)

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

## Numbers and money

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

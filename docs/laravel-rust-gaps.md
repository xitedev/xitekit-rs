# laravel-rust gaps

Where laravel-rust and the xitekit contract (renderer `xitekit-vue`) don't line up, and what
this repository does about each.

The gaps were found against laravel-rust 0.2.0 and spec 0.6.0-alpha.7 (`fcccae4`). Since 1.1.0
the crates built on laravel-rust 0.3; since XIT-553 (1.7.0) on 0.4, since XIT-579 (1.8.0) on 0.5, and since XIT-595 (1.9.0) they build on 0.7 (0.6 was skipped), and the adapter
tests that pin each workaround pass there.
Evidence lines were taken on 0.2.0, inside the published crates
(`~/.cargo/registry/src/index.crates.io-*/<crate>-0.2.0/src/...`), as `file:line`. New on 0.3: a
missing or stale CSRF token is `403` with `X-CSRF-Error: token-mismatch`, while the contract
says `419`; the workaround is `csrf_errors` (gap 22).

| # | Gap | Workaround here |
|---|-----|-----------------|
| 1 | Inertia error page props: `error: {status, message}` vs `status`, `message` | `ErrorPages` (D127): an error responder renders `XitekitError` itself; `error_page` stays off |
| 2 | Without an Inertia error page, 403/404 on Inertia visits are HTML | `ErrorPages` (D127); spec JSON for JSON requests |
| 3 | 422 `message` can't be chosen | `ValidationError::message` is not sent |
| 4 | Validation reads top-level input; xitekit posts `{values: {..}}` | `FormValues` middleware |
| 5 | Rate limiter's error is a 429 with no form error, also for an Inertia visit | `page_form_errors`: 303 back with the message, or 429 + `Retry-After` (D26, D27) |
| 6 | No user provider without a database | Demo implements `UserProvider` in memory |
| 7 | `#[auth::page]` only discovered in a crate named `app` | `auth.discover(env!("CARGO_CRATE_NAME"))` |
| 8 | Extra `head` prop on every full visit; `page.schema.json` keeps props closed | `DropHeadProp` middleware |
| 9 | Global `TrimStrings` trims `values.password` before `FormValues` runs | `trim_strings()` replaces it |
| 10 | A dotted page prop cannot remove shared keys | `render` sets only `xk.layout.kind`; see 10 |
| 11 | Failed submits redirect back with 302 to the `Referer`, with old input; successful ones are 302 for JSON clients too; several messages per key reach `props.errors` as the first only | `PageForm` + `page_form_errors` (D20, D22, D23) |
| 12 | The Inertia page `url` is the request's path and query as sent, not a `localHref` | `local_page_urls` + `CheckPageUrl` |
| 13 | `Redirect::intended` sends an absolute, unchecked URL | `intended_page` |
| 14 | `Auth::logout` always stores a new remember token, so a provider without one fails | `WithoutRememberTokens` |
| 15 | An Inertia `GET` without `X-Inertia-Version` answers 409 once `public/build` exists | None needed: protocol behaviour (D30); documented, `testing::inertia_visit` |
| 16 | An application on laravel-rust from git builds two `laravel` crates: `E0308` | Documented: `[patch.crates-io]` in the application; `canary (laravel-rust 0.x)` CI job |
| 17 | A 422 of an Inertia `GET` is an HTML page or a redirect back, not JSON | D48: the page with `props.errors` (`table_query`, `Page::query_errors`); `table_query_errors` for plain JSON |
| 18 | A page prop `errors` replaces the always-prop, so a partial reload leaves it out | `render` sends a page's bag as an always-prop (D33) |
| 22 | laravel-rust 0.3 to 0.7 answer a CSRF token mismatch with `403` (`X-CSRF-Error: token-mismatch`); the contract says `419` | `csrf_errors`: `419`, the framework's body and header kept (`{message}` for an `X-Inertia` request, D230) |
| 23 | On MySQL, laravel-rust 0.3 to 0.7 `update` returns changed rows, not matched rows | A lock-checked save treats 0 as a conflict only when the row is no longer at the lock (demo) |
| 24 | laravel-rust 0.4 to 0.7 start every request in a new context, outside the caller's transaction | The dev MCP page tools run only on read-only connections, checked on every call (D248) |
| 25 | Since laravel-rust 0.6, `Auth::validate` and `attempt` throttle logins themselves (5 a minute per login and client network; `validate`'s limit is fixed) and answer a validation error with status 429, not `TooManyAttempts`: a JSON client gets no `Retry-After` and a body with `errors` | Inertia visits behind `PageForm` already get D26's 303 with the message under the login field; a JSON login is not D26. Documented; the demo checks the password itself so its declared limit is the only one |

## 1. Inertia error page props don't match `XitekitError`

- **What.** `inertia::Middleware::error_page()` renders the named component with a single prop,
  `error: {status, message}`, plus the shared props. The renderer's `XitekitError` component takes
  `status`, optional `message` and `xk` as top-level props (xitekit-vue `docs/guide/rendering.md`, "What the server sends").
- **Why it matters.** With `error_page() -> Some("XitekitError")` the page gets no `status` and
  shows nothing useful. A custom component name can't change the prop shape.
- **Evidence.**
  - `laravel-rust-http-0.2.0/src/inertia/mod.rs:124-135`: trait docs ("The page receives an `error`
    prop that holds the error's `status` and `message`").
  - `laravel-rust-http-0.2.0/src/inertia/mod.rs:958-965`: `props! { error => json!({"status", "message"}) }`.
- **Here.** `xitekit-laravel-rust` doesn't set `error_page`. Since D127 (XIT-269),
  `ErrorPages` registers an error responder (`Errors::respond`) that renders the
  `XitekitError` page with `ErrorProps` through the request's Inertia instance, for page
  `GET`s that reach the Inertia middleware. Upstream, one of these would still be simpler: laravel-rust lets the middleware build the error props (a hook
  `fn error_props(status, message) -> Props`), or the renderer also reads `error.status` and
  `error.message`.

## 2. Without an error page, Inertia visits get HTML for 403/404

- **What.** For a request that doesn't expect JSON, the error handler renders the application's
  error view or the built-in HTML page. An Inertia visit sends `X-Inertia` but not
  `Accept: application/json`, so a 403 or 404 comes back as an HTML document. The Inertia client
  shows that in its modal, not as a `XitekitError` page.
- **Evidence.**
  - `laravel-rust-http-0.2.0/src/errors/mod.rs:459-475`: a 403 keeps its message; then
    `ErrorPages` if the Inertia middleware set one, else `error_view` / `page::simple`.
  - JSON requests do get the spec body `{"message": ".."}`; see the 403/404 render above that, at
    `errors/mod.rs:436-452`.
- **Here.** `forbidden()` / `not_found()` (and the framework's own `authorize` denial) produce the
  spec body for JSON requests: `{"message": "This action is unauthorized."}` and
  `{"message": "Not Found"}`. Page `GET`s get the `XitekitError` page through `ErrorPages`
  (gap 1).

## 3. The 422 `message` can't be chosen

- **What.** `InvalidInput` renders JSON as
  `{"message": <first error> (and N more errors), "errors": {..}}`. The message is the error's
  `Display`, so there's no way to send a form-level message such as "Please fix the highlighted
  fields."
- **Evidence.**
  - `laravel-rust-http-0.2.0/src/validation/invalid_input.rs:169-187`: `Display` writes the first
    message and a count.
  - `laravel-rust-http-0.2.0/src/validation/invalid_input.rs:192-210`: `render` uses
    `error.to_string()` as `message` for JSON. Other requests are redirected back with the
    `errors` bag and old input.
- **Here.** `xitekit_laravel_rust::invalid(&ValidationError)` copies every key and message into
  an `InvalidInput`; `ValidationError::message` is dropped. The spec's `message` is optional, so
  responses still validate.

## 4. Validation reads top-level input; xitekit posts `{values: {..}}`

- **What.** The renderer saves with `form.schema.json#/$defs/saveRequest`:
  `{values: {email, password}, updatedAt?, locked?}`. laravel-rust's `Valid<T>` and
  `ValidRequest<T>` read top-level fields, so their errors would be keyed `values.email`, not
  `email` as the form declares. (`Auth::attempt(login, &password)` takes the values from the
  handler and doesn't read input; a failed attempt is a 422 on `Authenticatable::LOGIN_FIELD`,
  `email` by default, `laravel-rust-http-0.2.0/src/auth/guard.rs:640`.)
- **Evidence.** `laravel-rust-http-0.2.0/src/http/request.rs:429`: `Request::transform_input` is
  the hook that makes this fixable without touching handlers.
- **Here.** `xitekit_laravel_rust::FormValues` route middleware moves `values.*` to the top level
  before extractors run. The demo applies it to every xitekit form endpoint.

## 5. The rate limiter's error isn't a form error

- **What.** `rate_limit::check` and `attempt` return `TooManyAttempts`, which the error handler
  renders as a `429` with `Retry-After`, `X-RateLimit-Limit`, `X-RateLimit-Remaining` and
  `X-RateLimit-Reset`, and `{"message": "Too Many Attempts."}` for JSON. An Inertia visit (a
  page-form submit) gets the 429 as an HTML error page in Inertia's modal instead of a message
  on the form. There's no login-throttle helper like Laravel's `ThrottlesLogins` / Fortify's
  `EnsureLoginIsNotThrottled`.
- **Evidence.** `laravel-rust-cache-0.2.0/src/rate_limit.rs:128-171` (`TooManyAttempts`, status
  429, `retry_after`, `headers`: whole seconds rounded up, at least 1), `:194-212` (`attempt`,
  `check`); `laravel-rust-http-0.2.0/src/errors/mod.rs:131-135` (the responder that adds those
  headers to every answer to a `TooManyAttempts`), `:352-383` (responders run on the rendered
  response, renderers first), `:436-451` (the JSON body).
- **The spec.** Since 0.3.0-alpha.1, D26 and D27 (`docs/decisions.md`; `docs/dashboard.md`,
  "Failed submits") fix the answer, which is what this adapter did since R2b (R2b questions 1
  and 2): an Inertia visit gets `303 See Other` to the form page without `Retry-After`, and the
  message arrives in `props.errors` of the next visit, one string under one key (`email` on
  `auth.*` presets, a field path the server chooses on other forms, no form-level key); any
  other client gets `429` with `Retry-After` in whole seconds (rounded up, at least 1) and the
  body exactly `common.schema.json#/$defs/errorBody`. No password is echoed in either answer.
  Fixtures: `page/valid/auth-login-throttled.json`, `common/defs/errorBody/valid/too-many-attempts.json`.
- **Here.** `page_form_errors` also renders `TooManyAttempts` on routes behind `PageForm`
  (from the handler's `rate_limit::..??`, or a `Throttle` middleware inside `PageForm`):
  - an Inertia visit gets `303` to the form page, and the next visit's `props.errors` carries
    the message under `email` (`PageForm::on_throttle(field, message)` picks the key and the
    text). The 303 goes without `Retry-After`, which on a redirect asks the client to wait
    before following it; the `X-RateLimit-*` headers stay. No input is flashed.
  - any other request gets `429` with `Retry-After` (and the framework's `X-RateLimit-*`) and
    `{"message": "Too Many Attempts."}`, which is `common.schema.json#/$defs/errorBody`.
  - Routes without `PageForm` keep the framework's answer (a 429 for an Inertia visit too).
  The key given to `on_throttle` must be a dotted path of names (`xitekit_core::is_path`), a
  subset of the error-key pattern of `validation-error.schema.json` (D27); anything else panics
  when the route is built. Keep `email` on `auth.*` presets; on `profile.*` and other forms name
  a field the form shows (`profile.password` has no `email`), since a key no field shows lands
  in the form-level alert. The demo's login uses it (5 failed attempts a minute per email and
  IP; the message is "Too many login attempts. Please try again in N seconds."). Tests:
  `throttled_page_form_submits_answer_per_client`, `throttled_retry_after_rounds_up`
  (`tests/adapter.rs`), `throttled_login_answers_follow_d26` (`tests/decisions.rs`: the next
  visit has the shape of the spec fixture) and `throttled_logins_answer_303_or_429` (demo).
- **Left open.** No input is flashed, so the visit after the 303 shows an empty email, where
  the spec's fixture keeps it. D26 does not require it; an application that wants it sets the
  value on the form it renders.

## 6. No user provider without a database

- **What.** The session guard needs a `UserProvider`. The built-in one reads a database model;
  nothing in-memory exists for demos and tests.
- **Evidence.** `laravel-rust-http-0.2.0/src/auth/mod.rs:336`: `pub trait UserProvider`;
  `laravel-rust-0.2.0/src/model/users.rs:86`: the only implementation, `Users<M>` over a model.
- **Here.** `examples/demo/src/users.rs` implements `UserProvider` over two synthetic users, with
  password changes and remember tokens kept in memory. A real app uses its Postgres model
  provider. The demo also uses the `memory` session driver: with the `cookie` driver, a copied
  pre-logout cookie stays logged in until it expires and `destroy_other_sessions` does nothing
  (`laravel-rust-http-0.2.0/src/session/mod.rs:286-288`, `laravel-rust-http-0.2.0/src/auth/guard.rs:570-573`).

## 7. Auth pages are only discovered in a crate named `app`

- **What.** `#[laravel::auth::page(login)]` registers through `inventory`; the framework only
  scans the crate named `app`. Any other binary or library crate (the demo, xitekit's own crates)
  must call `discover`.
- **Evidence.** `laravel-rust-http-0.2.0/src/auth/mod.rs:542-551` ("Laravel adds the application's
  `app` crate itself").
- **Here.** The demo calls `auth.discover(env!("CARGO_CRATE_NAME"))`. `xitekit-laravel-rust`
  defines no auth pages itself, so applications keep the `#[auth::page]` handlers in their own
  crate.

## 8. Extra `head` prop

- **What.** laravel-rust adds a shared `head` prop (the `<title>` tags) to every full Inertia
  visit; partial reloads leave it out. It's not part of the xitekit page props, and since
  `0.3.0-alpha.0` `page.schema.json` keeps `props` closed (`additionalProperties: false`), so a
  full visit from laravel-rust fails the page schema on this one key. The prop can be renamed
  (`HeadConfig::inertia_prop`) but not switched off, and a page prop of that name fails the
  render.
- **Evidence.** `laravel-rust-http-0.2.0/src/head/config.rs:28` (`inertia_prop: "head"`),
  `src/inertia/mod.rs:774-814` (`share_head`, `guard_head_prop`).
- **Here.** `DropHeadProp`, a middleware in front of the Inertia middleware in the `web`
  group, removes the prop from every page whose component is `Xitekit`: from the JSON of an
  Inertia visit, and from the page data `<script data-page>` of a first visit's HTML document
  (re-escaped as Inertia escapes it). It also leaves `sharedProps`. Other components keep
  `head`, and the document's `<head>` keeps the title, which laravel-rust renders from the head
  itself. The client-side title update the prop drove is the renderer's job. A renamed prop
  needs `DropHeadProp::named`; a compressed body is left alone, so compression goes outside it.
  The first-visit rewrite covers client-side rendering only: with an SSR gateway configured,
  `document()` sends the page, `head` included, to the gateway before the middleware runs
  (`inertia-laravel-rust-0.1.1/src/response.rs:290-307`), and the gateway's body is not the
  `<script data-page=.. type="application/json">` form the middleware rewrites, so a
  server-rendered first visit can still carry `head`. Inertia JSON is covered either way.
  The demo installs it, and the adapter and demo tests validate the page objects as sent, with
  nothing removed (`xitekit_pages_leave_out_the_framework_head`,
  `every_page_follows_the_page_schema_as_sent`); without it the page schema fails
  (`without_drop_head_prop_the_framework_head_breaks_the_page_schema`). Whether the spec should
  allow framework props anyway is still asked (question W).

## 9. The global `TrimStrings` trims passwords inside `values`

- **What.** The default global `TrimStrings` spares only the top-level `password`,
  `password_confirmation` and `current_password`. xitekit posts `{values: {password}}`; input
  transforms apply in the order their middleware ran, and the global middleware runs before the
  route middleware `FormValues`, so `values.password` is trimmed before it is moved to the top
  level. A password with leading or trailing spaces silently changes.
- **Evidence.** `TrimStrings::except` takes dot-notation paths
  (`laravel-rust-http-0.2.0/src/http/middleware/input.rs:44-60`); `Request::transform_input`
  queues transforms in middleware order (`laravel-rust-http-0.2.0/src/http/request.rs:429`).
- **Here.** `xitekit_laravel_rust::trim_strings()` is `TrimStrings::except` with
  `PASSWORD_VALUES` (`values.password`, `values.password_confirmation`,
  `values.current_password` and the `currentPassword` spellings); applications install it with
  `middleware.replace(..)`, as the demo does. `trim_strings_except` adds other names.
  `tests/adapter.rs` checks both the fix and the default behaviour.

## 10. A dotted page prop cannot remove shared keys

- **What.** A page prop `xk.layout.kind` merges into a plain shared `xk` and keeps the siblings,
  but there is no way to drop one. The `auth` layout (D18) forbids `topbar`,
  `showNotifications` and `collapsibleSidebar`; if the shared layout has any of them, an `auth.*`
  page that only changes the kind is invalid. The merge also needs `xk` to be a plain prop: a
  lazy, deferred, `merge`, `once` or `always` prop is replaced, not merged
  (`inertia-laravel-rust-0.1.1/src/props/resolver.rs:440-468`, `is_plain`).
- **Here.** `render` sets only `xk.layout.kind` (S4), so brand, `showLocaleSwitcher` and
  `showThemeToggle` stay. Share `xk` with `xitekit_laravel_rust::share` (a plain prop), and don't
  share the forbidden keys on auth pages. Where that isn't possible, build the whole `xk` for the
  page with `Page::shared(..)`: `SharedProps::for_page` drops the forbidden keys, and a page
  that has `xk` sends it as a page prop that replaces the shared one.

## 11. Failed submits go back with 302 to the `Referer`, with old input

- **What.** For a request that doesn't expect JSON, laravel-rust renders `InvalidInput` as
  `Redirect::back().with_errors(..).with_input_map(..)`: a 302 to the `Referer` (or the last
  page of the session), with the input flashed as `_old_input` minus the top-level
  `password`, `password_confirmation` and `current_password`. inertia-laravel-rust upgrades a
  302 to 303 only after `PUT`, `PATCH`, `DELETE` and `QUERY`. D20 wants 303 for every method,
  to the page that showed the form (never an unchecked `Referer`), and no password anywhere.
- **Evidence.** `laravel-rust-http-0.2.0/src/validation/invalid_input.rs:192-210` (`render`),
  `src/session/redirect.rs:14-24` (`Redirect::back` reads the `Referer`),
  `src/errors/input.rs:82-93` (`scrub_input`), `inertia-laravel-rust-0.1.1/src/protocol.rs:40-106`.
- **Also.** A successful submit is the handler's `Redirect` (302 by default), whoever asked;
  D22 wants 303 for Inertia visits and the JSON body `auth#/$defs/response` for JSON clients.
  The flashed errors keep every message, and inertia-laravel-rust sends the first per key
  (all of them as a list with `all_errors`); D23 wants one string per key, several joined with
  a space. A form named with `for_form`, `_form` or `#[validate(form = ..)]` lands in its own
  bag, so `props.errors` would be `{form: {..}}`.
- **Evidence (also).** `inertia-laravel-rust-0.1.1/src/errors.rs:76-90` (`to_value`, first
  message), `:122-139` (`to_prop`, bags), `laravel-rust-http-0.2.0/src/validation/responses.rs:20-31`
  (`Redirect::with_errors` flashes under the form's name).
- **Here.** `PageForm` (route middleware) records the form's page, and `page_form_errors`
  registers an `InvalidInput` renderer: for an Inertia visit, 303 to that page with only the
  errors flashed, one joined message per key, always in the default bag; for any other
  request, 422 JSON with the lists. On the way out `PageForm` turns a redirect into a 303 for
  Inertia visits and into `{"redirect": target}` for other clients (keeping the cookies), and
  answers 500 for a target that is not same-origin or is the endpoint (unless it is the form's
  page). Routes without `PageForm` keep the framework's rendering. `tests/adapter.rs` and the
  demo tests check it.

## 12. The Inertia page `url` is the request's path and query as sent

- **What.** `page.schema.json` makes the page `url` a same-origin `localHref`. inertia-laravel-rust
  copies it from the request's raw path and query, and laravel-rust's router matches the raw
  path. A request whose path or query holds a character `localHref` refuses gets a page that
  breaks the schema, as Inertia JSON and in the first visit's `<script data-page>`. This is not
  only a crafted client: browsers send a backslash in a query raw (the WHATWG query
  percent-encode set leaves it), so a link or a typed `/admin/items?search=C:\x` is enough.
  A client can also send `[ ] " { } | ^` and non-ASCII bytes raw in the path, and the router
  routes `/reset-password/..`, `/reset-password/%2e%2e` or `/reset-password/a%2Fb` to
  `/reset-password/{token}`.
- **Evidence.** `inertia-laravel-rust-0.1.1/src/request.rs:26-29` (the `url` is
  `path_and_query`), `src/response.rs:257-260` (the `url` resolver, if any, decides it),
  `src/config.rs:111-115` (`Config::resolve_url_using`, public), and
  `laravel-rust-http-0.2.0/src/inertia/mod.rs:121` (`inertia::Middleware::configure`, which
  returns the changed `Config`). `http-1.6.0/src/uri/path.rs:418-458` lists what a request
  target may hold raw.
- **Here.** Two parts, both in the demo:
  - `xitekit_laravel_rust::local_page_urls(config)`, from `HandleInertiaRequests::configure`,
    installs `page_url` as the resolver: it percent-encodes what `localHref` refuses but encoding
    can fix (`xitekit_core::encode_local_href`): a backslash, whitespace, control characters
    and U+FEFF in the query; every byte of the path that is not a `pchar`, `/` or a `%XX`
    escape. A valid `localHref` stays as it is.
  - `CheckPageUrl`, in front of the Inertia middleware, answers 404 instead of a `Xitekit` page
    whose final `url` still fails `check_local_href`: a `.`, `..` or empty segment, `%2e`,
    `%2f` or `%5c`, a backslash in the path (a browser reads it as `/`, so encoding it would
    change the page), or more than 2048 characters. It reads the page as `DropHeadProp` does,
    so it shares its limit: with an SSR gateway, the first visit is not checked (Inertia JSON
    is).
  - `xitekit_core::Envelope` also fails to serialize a Xitekit page with a non-local `url`.
  - Tests: `page_urls_are_local_hrefs_or_the_page_is_refused` (demo; the round-5 probes),
    `page_urls_are_encoded_into_local_hrefs_where_they_can_be` (core, against the schema) and
    `xitekit_pages_with_a_non_local_url_are_refused` (adapter).

## 13. `Redirect::intended` sends an absolute, unchecked URL

- **What.** `Authenticate` remembers a guest's `GET` as `Request::full_url()`, the origin from
  the `Host` (or trusted forwarded) headers plus the path and query, and `Redirect::intended`
  sends that string back as it is. Redirects after an auth step are same-origin `localHref`s,
  so an absolute URL, a forged `Host`, or a path the `localHref` rule refuses (`%2e%2e`) must
  not come back.
- **Evidence.** `laravel-rust-http-0.2.0/src/auth/middleware.rs:89-95` (`remember_intended`),
  `src/auth/redirect.rs:29-40` (`Redirect::intended`), `src/http/request.rs:473-477`
  (`full_url`).
- **Here.** `xitekit_laravel_rust::intended_page(request, fallback)` pulls the remembered URL,
  keeps it only when its origin is the current request's and the rest is a `localHref`, and
  otherwise returns `fallback`; the demo's login uses it with `Redirect::to`.
  `login_returns_to_the_intended_page_on_this_origin_only` (demo) sends a guest `GET` with a
  forged `Host` and checks the login goes to `/dashboard`, not to the forged origin.
  laravel-rust's own guest redirect to the login page is built from the same headers.
  `TrustHosts` is already default global middleware (`laravel-rust-http-0.2.0/src/defaults.rs:18`),
  but it trusts the host in `APP_URL` and checks nothing when `APP_ENV` is `local` or `testing`
  (`src/http/middleware/hosts.rs:14-16`). So set `APP_URL` (or `trust_hosts(..)`) to the real
  host and never deploy with `APP_ENV=local`; the demo's `.env.example` uses `local` for local
  runs only.

## 14. `Auth::logout` always stores a new remember token

- **What.** `Auth::logout` gives the logged-in user a new remember token through
  `UserProvider::update_remember_token`, whether or not the user has one, so that remember
  cookies on other devices stop working. A user table without a `remember_token` column (or a
  provider that cannot store the token) makes that call fail, and logging out answers `500`.
  `update_remember_token` is a required trait method, so such a provider cannot leave it out.
- **Evidence.**
  - `laravel-rust-http-0.2.0/src/auth/guard.rs:530-538`: `logout` calls
    `update_remember_token(&user, &try_random(TOKEN_LENGTH)?)` for any logged-in user, and `?`
    returns its error.
  - `guard.rs:620-630`: a login with `remember(true)` also stores a new token when the user has
    none; `guard.rs:667-674`: a remember cookie only logs in a user whose stored
    `remember_token()` matches it.
  - `src/auth/mod.rs:372-377`: `update_remember_token` has no default.
  - `laravel-rust-http-macros-0.2.0/src/authenticatable.rs:145`: `#[derive(Authenticatable)]`
    requires a remember token field, so only hand-written providers can lack one.
- **Here.** `xitekit_laravel_rust::WithoutRememberTokens<P>` wraps the provider:
  `auth.session::<WithoutRememberTokens<Users>>()`. It forwards every call to `P`, except
  `update_remember_token` for a user whose `remember_token()` is `None` or empty, which it
  skips: such a user has no remember cookie that could still work. For a user who has a token,
  the call still goes to `P` (and a failure still fails the logout), so wrapping a provider by
  mistake never leaves an old token valid. Remember-me cannot work through it (the token of a
  remember cookie is stored nowhere, so the cookie logs nobody in), so leave the checkbox out
  (`auth::login().without_remember()`) and log in with `remember(false)`. The adaptor also
  forwards laravel-rust's hidden provider hooks `__id_column` and `__resolve`
  (`src/auth/mod.rs:428-441`), so `P` is resolved as before; a change there shows up in the
  canary job. Tests: `crates/xitekit-laravel-rust/tests/remember.rs` (logout fails without the
  adaptor, works with it, the remember cookie logs nobody in, a control provider that stores
  tokens, and a user with a token is not skipped).
- **Upstream.** Skip the rotation in `logout` when `user.remember_token()` is `None` (there is
  no cookie to invalidate), or give `update_remember_token` a default and a way for the
  provider to say it does not support remember-me.

## 15. An Inertia `GET` without `X-Inertia-Version` answers 409 once there is a build

- **What.** A `GET` with `X-Inertia: true` whose `X-Inertia-Version` differs from the current
  asset version gets `409 Conflict` with `X-Inertia-Location` (the request's absolute URL) and
  `X-Inertia-Version` (the current version), and the handler does not run. A missing header
  counts as `""`. Unless `inertia::Middleware::version` is overridden, the current version is a
  hash of Vite's build manifest, and `""` when there is none. So without `public/build` a
  visit that leaves the header out matches, and once `npm run build` has written the manifest
  the same visit gets 409.
- **Evidence.**
  - `inertia-laravel-rust-0.1.1/src/protocol.rs:16-33` (`before`: only Inertia `GET`s are
    checked; `request.version().unwrap_or_default() == version` passes, anything else gets
    `location(request, request.full_url())` plus the version header), `:85-95` (`location`:
    `409` with `X-Inertia-Location` for an Inertia visit).
  - `laravel-rust-http-0.2.0/src/inertia/mod.rs:68-72` (`version()` defaults to `None`),
    `:975-979` (`None` uses `vite.manifest_hash().unwrap_or_default()`), and
    `src/view/mod.rs:661-663` (the manifest under `public/`, re-read on change when
    `APP_DEBUG` is on).
  - `laravel-vite-rust-0.1.1/src/lib.rs:142-157` (`public/build/.vite/manifest.json`, or
    `public/build/manifest.json`), `:282-329` (the hash is FNV-1a of the manifest's bytes, 16
    hex digits; no manifest gives `None`).
- **Why.** This is Inertia's asset versioning, not a bug: a client whose page came from other
  assets must reload the whole document, and `409` + `X-Inertia-Location` is how the server says
  so. Inertia's client always sends the `version` of the page it holds, so a browser only sees
  it after a deploy (or a rebuild while `APP_DEBUG` is on), and then reloads once. Requests
  without `X-Inertia` (first visits, the JSON calls under `/_xk/`) are never checked, and nor
  are submits (`POST` and the rest), so D20/D22 answers are unaffected.
- **The spec.** D30 (0.3.0-alpha.1, `docs/decisions.md`; `docs/dashboard.md`, "Asset
  version") states this protocol rule for xitekit pages: every Inertia `GET`, full visits and
  partial reloads alike, sends `X-Inertia-Version` with the `version` of the last page; on a
  mismatch the server answers `409` with `X-Inertia-Location` and the client does a full page
  load; backends document how they compute the version (this section and "Recommended
  configuration" below); tests that act as Inertia clients send it. This 409 is not the save
  conflict of a form (Q22).
- **What clients must do.** Send the page's `version` as `X-Inertia-Version` on every Inertia
  visit, and answer a `409` with `X-Inertia-Location` by loading that URL in full. A hand-made
  client (a test, `curl`, a `fetch` with `X-Inertia: true`) that leaves the header out gets the
  409 as soon as the app has a build.
- **Recommended configuration.** Keep the default (the manifest hash): it changes exactly when
  the assets change. If the version must come from elsewhere, return a build identifier that
  changes with every asset build (such as the commit the assets were built from), never a
  constant that outlives a deploy (stale clients would never reload) and never a value that
  changes per process or request (every visit would get 409). The demo keeps the default.
- **Here.** Nothing to fix in the adapter. Tests send the version:
  `xitekit_laravel_rust::testing::inertia_visit(request, version)` (feature `testing`), with
  `""` without a build or the `version` of a first visit's page; `assert_xitekit()` names a 409
  instead of failing on its body. Reproduced in `tests/testing.rs`
  (`inertia_visits_without_the_asset_version_conflict_once_built`) and in the demo
  (`inertia_visits_need_the_asset_version_once_built`). Every Inertia `GET` of the demo's tests
  and of `tests/adapter.rs` and `tests/decisions.rs` sends the version (`""`: no build), as D30
  asks.

## 16. laravel-rust from git: two `laravel` crates, `E0308`

- **What.** An application that depends on laravel-rust from its git repository (for example
  `laravel-rust = { git = "https://github.com/laravel/rust-framework", branch = "0.x" }`) and
  on these crates fails to build:

  ```text
  error[E0308]: mismatched types
    |     xitekit_laravel_rust::render(Page::form(auth::login()))
    |     ^^^^ expected `laravel::inertia::Page`, found a different `laravel::inertia::Page`
  note: there are multiple different versions of crate `laravel` in the dependency graph
  ```

- **Why.** The crates depend on `laravel-rust = "0.2"` from crates.io (`Cargo.toml`,
  `[workspace.dependencies]`). A git source is a different package to cargo even at the same
  version, so the build holds both `laravel-rust 0.2.0` (crates.io) and `laravel-rust 0.2.0`
  (git): `cargo tree -i laravel-rust` reports the spec as ambiguous between
  `registry+https://github.com/rust-lang/crates.io-index#laravel-rust@0.2.0` and
  `git+https://github.com/laravel/rust-framework?branch=0.x#laravel-rust@0.2.0`. Every type
  that crosses from these crates to the application (`inertia::Page`, middleware, `Error`)
  is then a different type. The crates themselves build and pass their tests against the
  `0.x` branch (573bfd8 on 2026-12-04, `scripts/canary.sh`), so it is no API break.
- **Why not fixed here.** Cargo applies `[patch]` only from the root manifest of the build
  (the application's), not from a dependency's, and these crates cannot depend on the git
  source without forcing it on every application on the crates.io release.
- **What applications do.** Replace crates.io's laravel-rust with the git source for the
  whole build:

  ```toml
  [patch.crates-io]
  laravel-rust = { git = "https://github.com/laravel/rust-framework", branch = "0.x" }
  ```

  It applies while the branch's version still matches `0.2` (cargo warns that the patch "was
  not used in the crate graph" otherwise; the `1.x` branch is `0.1.3` today, so it cannot be
  used this way). Add the patch before adding these crates: with a `Cargo.lock` that already
  locks `inertia-laravel-rust` 0.1.1, the unpatched build stops earlier, at "failed to select a
  version for `inertia-laravel-rust`" (crates.io laravel-rust 0.2.0 asks for `^0.1.1`, the
  `0.x` branch since `e46420b` for `^0.1.2`; reproduced on 2026-12-05 in a scratch consumer,
  and the patch resolves it to one 0.1.2). These crates pin neither (`laravel-rust = "0.2"`, no
  direct `inertia-laravel-rust` dependency). `docs/consumer-setup.md` has the setup and the
  order of steps.
- **Here.** The `canary (laravel-rust 0.x)` job (`.github/workflows/canary.yml`, started by
  hand only; `continue-on-error`) runs `scripts/canary.sh`:
  a scratch copy of the tree, the same patch through `cargo --config`, then
  `cargo check --workspace --all-targets --all-features` and `cargo test --workspace
  --all-features`. It fails when the patch is unused or
  two laravel-rust packages remain, and never changes this repository's `Cargo.lock`.

## 17. A 422 of an Inertia `GET` is an HTML page or a redirect back, not JSON

- **What.** An invalid filter value in a table query is a `422` with the validation-error body
  (spec S9, Q7), and the renderer shows that body above the rows when it comes back from the
  table's Inertia visit or partial reload. laravel-rust renders an error of an Inertia request as
  for a browser: `Request::expects_json` is false for an Inertia visit (`X-Inertia` set, an
  `Accept` that does not prefer JSON, a route outside the `api` group;
  `laravel-rust-http-0.2.0/src/routing/request.rs:15-29`), so an `Error::new(422, ..)` becomes
  the HTML error page "Unprocessable Content" (`src/errors/mod.rs:436-472`), and an
  `InvalidInput` (what `invalid(..)` raises) a redirect back with the errors flashed
  (`src/validation/invalid_input.rs:198-210`). Neither reaches the renderer as a 422 body.
- **Why not fixed here.** The rendering is the framework's error handler; an application decides
  per error type with `Errors::render` (`src/errors/mod.rs:215`).
- **What applications do.** Since spec 0.3.0-alpha.2 (D48) an Inertia visit and a document
  request never get the 422: `table_query` returns the query with the invalid filter dropped,
  and the handler adds `Page::query_errors(&query)`, so the page (200) carries the messages in
  `props.errors`. Only a plain-JSON client (`X-Xitekit: 1`) gets `InvalidTableQuery`, and
  `xitekit_laravel_rust::table_query_errors(errors)` renders it as `422` with the
  validation-error body. The demo registers it, and
  `the_items_table_filters_and_answers_invalid_values` checks the page of a full and a partial
  Inertia visit and the 422 body of a plain-JSON call.

## 18. A page prop `errors` replaces the always-prop, so a partial reload leaves it out

- **What.** D33 (spec 0.3.0-alpha.1) says a server SHOULD send `errors` (`{}` when empty) in
  every Inertia answer of a xitekit page, partial reloads included, whatever `only` asks for
  (`page/valid/partial-data-with-errors.json`). inertia-laravel-rust does this for the session's
  error bag: it shares `errors` as an always-prop before the application's shared props, `{}`
  when no bag was flashed. But the page props replace shared props of the same name, so a page
  that sends its own `errors` (as `render(page.errors(bag))` did) turned it into a plain prop,
  and a partial reload with `only: ["data"]` left it out: the client kept the old bag.
- **Evidence.** `inertia-laravel-rust-0.1.1/src/response.rs:213-219` (`errors` is
  `props::always(..)`, then the application's `share` results extend the shared props, so a
  shared `errors` replaces it too), `src/errors.rs:122-140` (`to_prop`: the default bag, `{}`
  without one; scoped under the client's `X-Inertia-Error-Bag` when it names one),
  `src/props/resolver.rs:72-73` (page props extend the shared props, replacing equal keys),
  `:104,225-227` (a partial reload keeps an always-prop and drops other props it did not ask
  for).
- **Here.** `render` sends a bag set with `Page::errors` as an always-prop
  (`xitekit_laravel_rust::ERRORS_PROP`, `inertia::always`), and only that bag; a page without
  one keeps the middleware's always-prop (the flashed bag, or `{}`), so a real bag is never
  overridden. `share` never adds `errors`; an application must not share one either.
  `xitekit_core::Page::partial`, for adapters that build the partial answer themselves, also
  always includes `errors`. A client that sends `X-Inertia-Error-Bag` gets the bag nested under
  that name, which `page.schema.json` does not describe; the Vue renderer does not send it.
  Tests: `every_inertia_answer_carries_errors_d33` (`tests/decisions.rs`: `{}`, the page's bag
  and a flashed bag on `only: ["data"]`, each validated against
  `page.schema.json#/$defs/partialProps`; with the fix removed the page's bag is missing),
  `partial_reloads_carry_only_data_and_errors` (`tests/adapter.rs`) and the demo's
  `the_items_table_applies_its_query_and_reports_the_rest`.

## 19. Every request extends the session, a chart refresh included

- **What.** D78 item 7: the server MUST NOT extend an idle-session window on a `GET` to the
  `url` of a chart declared with `refreshMs`, so an unattended tab does not keep a session
  alive. laravel-rust 0.2 writes the session back after every request through `StartSession`:
  a store driver rewrites the payload with the full `lifetime`, the cookie driver stamps a new
  `expires`. A handler cannot opt one route out.
- **Evidence.** `laravel-rust-http-0.2.0/src/session/middleware.rs:160-215` (`save`: `store.write(..,
  lifetime, ..)` or `expires: now() + lifetime` on every response).
- **Here.** Worked around (XIT-184, RS-23). The window is no longer laravel-rust's session
  lifetime but a last-activity mark of our own: `IdleTimeout` (`web` group, after Inertia's
  middleware) stamps `_xk_idle` in the session after every active request of a signed-in
  session and signs the session out once the mark is older than the configured window (`401`
  `errorBody` for plain-JSON calls, a redirect to the login page for Inertia visits and
  documents, D161; remember-me cookies removed unless `keep_remember_me`). Requests to
  `passive_paths` (decided before the route runs, so failed refreshes count too) and answers of
  `chart_answer`, `stat_answer` (live lazy stats, D110) or the `Passive` route middleware never
  move the mark, and a passive request
  may not start one (a remember-me sign-in on a chart refresh gets `401`). The framework still
  writes the session back on a passive request, so the store's own expiry keeps moving; that
  no longer matters, because the mark decides. Limit: a remember-me cookie outlives a session
  that the store expires before any request sees the stale mark. Tests: `tests/idle.rs`.
- **Upstream request** (for laravel-rust, not filed). Let a route skip the session write-back:
  - API sketch: `request.session()?.skip_write()` (or a route attribute
    `route.get(..).without_session_touch()`), honoured by `StartSession::save` when the
    session data is unchanged.
  - Store drivers: no `store.write`, so neither the payload's expiry nor the `database`
    store's `last_activity` moves.
  - Cookie driver: no `Set-Cookie` at all (a new `expires` inside the encrypted payload is the
    extension), not merely an unchanged value.
  - A changed session (flash, regenerate, invalidate) is still written: skipping is only for
    reads.
  - Make the session guard's `USER_ID_KEY` public (see below).
  With both, `IdleTimeout` could use the framework's lifetime as the idle window, a passive
  request would cost no session write, and the remember-me limit above would shrink to the
  remember cookie itself.

## 20. Search syncs never wait for the engine, so a de-index is not synchronous

- **What.** D124 item 3: a value that becomes masked, hidden, `sensitive` or redacted is removed
  from the engine index before the change is reported done. laravel-rust 0.2 syncs a searchable
  model after the write's commit, through a queued job when `SEARCH_QUEUE=true`, only reports a
  failed sync, and its Meilisearch engine posts the delete without waiting for the task. The
  engine itself is not reachable from an application (`engine::current` is crate-private).
- **Evidence.** `laravel-rust-search-0.2.0/src/search/sync.rs` (`sync`: `dispatch_chunk` when
  queued), `src/search/engines/meilisearch.rs:69-77` (`delete` returns after the request, no
  `finished` wait), `src/search/engine.rs:200-207` (`current` is `pub(crate)`).
- **Here.** Worked around (XIT-262, RS-51): the row is held (`search_hold`, set in the same
  transaction) and excluded by `Searchable::indexed` and the SQL re-check of `search::rank`, so
  it leaves every answer at commit whatever the index still holds; the hold is lifted only once
  the engine no longer returns the key for the old value. Tests: `tests/search_engine.rs`.
- **Upstream request** (for laravel-rust, not filed). `search::sync_now(rows)` that writes inline
  (never queued), waits for the engine to apply it (Meilisearch task `succeeded`) and returns
  the error.

## 21. The channel authorization endpoint answers `400` for a malformed channel name

- **What.** D132: every refused run channel subscription is a bare `403`. laravel-rust 0.2
  answers `400` ("Invalid broadcast channel name.") for a name that is not a valid channel name
  (for example `private-xk.run.a/b`) before any authorizer runs.
- **Evidence.** `laravel-rust-http-0.2.0/src/broadcast/channels.rs` (name validation before the match).
- **Here.** Accepted: the `400` depends only on the name, never on whether a run exists, so it
  tells nothing; the spec cases send only valid names. The answer is still `no-store`
  (`ChannelAuthNoStore`).
- **Upstream request** (not filed). Answer a malformed private or presence name with the same
  `403` as a refused one.

## 22. A CSRF token mismatch answers `403` (laravel-rust 0.3 to 0.7)

- **What.** The spec's security model answers a missing or stale CSRF token with `419`, which
  a renderer hands to session expiry. laravel-rust 0.3 answers its `TokenMismatch` with `403`
  and `X-CSRF-Error: token-mismatch`; a `403` reads as a refused ability.
- **Evidence.** `laravel-rust-http-0.3.0/src/session/forgery.rs:16-26` (`TokenMismatch`,
  `#[status(403)]`) and `:165`; `laravel-rust-http-0.3.0/src/errors/mod.rs:137` (the header,
  added by error type).
- **Here.** `csrf_errors` registers status `419` for `TokenMismatch`: the JSON `message`
  ("CSRF token mismatch.") and the header stay; other `403`s are untouched. 0.3 dropped the
  `Page Expired` reason, so an HTML answer reads "419 Error". `PreventRequestForgery::origin_only`
  still answers a plain `403` ("Origin mismatch."), as on 0.2.
  An Inertia request (any `X-Inertia` header) gets `{message}` from `csrf_errors`' renderer
  instead of the HTML page, which the cases refuse for a refused CSRF step (D230).

## 23. On MySQL an update that changes nothing counts 0 rows (laravel-rust 0.3 to 0.7)

- **What.** laravel-rust 0.3 talks to MySQL through `mysql_async` without `CLIENT_FOUND_ROWS`,
  so `update` returns the rows it changed, as PHP's PDO does; 0.2 (sqlx) returned the rows it
  matched. A D67 save filtered by its lock that writes the values the row already holds (the
  same `updated_at` within one second, or nothing changed) returns 0.
- **Evidence.** `laravel-rust-database-0.3.0/src/db/driver/mysql.rs:351-367` (`build_opts`, no
  `client_found_rows`) and `:101`, `:182`, `:237` (`affected_rows`).
- **Here.** The demo's form save (`examples/demo/src/tests_access/form.rs`) calls a 0 a conflict
  only when the row is no longer at the lock, inside the same transaction. Applications with a
  lock-checked write on MySQL need the same check. The adapter itself uses no update counts.

## 24. A request does not join the caller's transaction (laravel-rust 0.4 to 0.7)

- **What.** D248 item 4 runs a page's GET handler for `describe-page` and `page-schema` so that
  it writes nothing. The natural way is an in-process request inside a transaction that is
  rolled back. laravel-rust 0.7 builds a new `Context` for every request, with no transaction,
  so the handler's queries take another pool connection: on SQLite they wait on the caller's
  write lock ("database is locked"), and on Postgres or MySQL they would commit.
- **Evidence.** `laravel-rust-core-0.7.0/src/context/mod.rs:488-505` (`Context::from_parts`, a new `Context` per request, `transaction: None`; on 0.5 `context/mod.rs:760,778`, on 0.4 the same in its `kernel.rs`).
- **Here.** Worked around (XIT-565, RS-157): the page tools run only while every connection the
  application names is read-only for the process (Postgres `transaction_read_only`, MySQL
  `@@session.transaction_read_only`, MariaDB `@@session.tx_read_only`, both only when every
  pooled session starts read-only, SQLite `?mode=ro`), checked before every call, and no
  connection has a separate writer; the cache and session stores must be in memory or cookie, and
  mail, queue, notifications, broadcasts, processes and the HTTP client are faked. The spec
  allows this form (D248 item 4). Tests: `examples/demo/src/tests_dev_mcp.rs`.
- **Upstream request** (for laravel-rust, not filed). A testing request that runs in the
  caller's context and transaction.

## 25. `Auth::validate` throttles logins itself (laravel-rust 0.6 and later)

- **What.** Since laravel-rust 0.6, `Auth::validate` and `Auth::attempt` count every login
  attempt before checking the password: five a minute per login (case, accents and surrounding
  whitespace ignored) and client network (an IPv4 address or an IPv6 `/64`), cleared when the
  password matches. `attempt(..).throttle(limit)` changes the limit; `validate` has no such
  option. Over the limit both fail with `Error::new(429, InvalidInput)`: the message ("Too many
  login attempts. Please try again in N seconds.") under the user type's `LOGIN_FIELD`. That
  is a form error, not `TooManyAttempts`, so the answer carries no `Retry-After`.
- **Evidence.** `laravel-rust-http-0.7.0/src/auth/guard.rs:42` (`LOGIN_LIMIT`, five a minute),
  `:694-705` (`validate` counts with that limit), `:970-997` (`limit_login`: the key, the
  `LoginThrottled` event, the 429 `InvalidInput`), `:1370-1373` (`PendingAttempt::throttle`).
  `docs/upgrade.md` of the crate, v0.6.0, "Login throttling".
- **The spec.** D26: an Inertia submit over a limit gets `303` back with the message under one
  key (`email` on `auth.*` presets); any other client gets `429` with `Retry-After` and exactly
  `{message}`. D178: a backend applies the login limit it declares (`auth.loginThrottle`).
- **Here.** On a route behind `PageForm`, `page_form_errors` renders the framework's error like
  any other failed submit: an Inertia visit gets the `303` with the message under the login
  field, as D26 asks. A JSON client gets `429` with `{message, errors}` and no `Retry-After`,
  which is not D26. The adapter does not rewrite it: the remaining wait is only in the
  translated message. Applications choose one of:
  - rely on the framework's limit (the usual case: the xitekit login form is an Inertia form)
    and remove their own counter for the same key, so attempts are not counted twice;
  - keep their own `rate_limit::attempt(..)??` before `validate`, no looser than five a minute
    per login and `ip_network`, when JSON clients must get D26's answer: theirs answers first,
    and the framework's limit stays a backstop;
  - check the password without `validate` when the declared limit is looser than five a
    minute or must be lifted, since `validate`'s own limit cannot be raised. The check must
    keep what `validate` does: the demo's `credentials` (`examples/demo/src/pages.rs`) spends
    one hash at the configured rounds for a missing account or a hash that is not bcrypt,
    checks a hash at other rounds while making one and stores the new hash once the password
    matches. It emits no `CredentialsValidated` event, which `validate` does. Prefer `validate`
    whenever its limit fits.
  The framework's refusal ignores `PageForm::on_throttle`: the key is the user type's
  `LOGIN_FIELD` and the text is laravel-rust's.
  Tests: `tests/login_throttle.rs` (the framework's answers through `page_form_errors`), the
  demo's `login_throttle_d178`, `the_declared_login_limit_is_the_one_applied_d178`,
  `a_lock_that_lets_the_correct_password_through_fails_d178` and `sign_up_link_d158` (a case
  that lifts the limits).
- **Upstream request** (for laravel-rust, not filed). A throttle option on `validate`, and the
  throttled login answered as `TooManyAttempts` with `Retry-After` for JSON clients.

## 26. The Redis session driver keeps no list of a user's sessions (laravel-rust 0.7)

- **What.** D254 lists an actor's sign-ins and ends one. The Redis driver gets the user, address
  and user agent at each write and drops them, and its `destroy_others` does nothing, so a list
  or the end of one session is not possible through it.
- **Evidence.** `laravel-rust-http-0.7.0/src/session/` (the Redis store's `write` and
  `destroy_others`; only the database store uses them).
- **Here.** Worked around (XIT-600, RS-166): `sign_ins::SignIns` keeps its own entries beside the
  sessions, keyed by a random handle inside the session, and refuses a session without one.
- **Upstream request** (for laravel-rust, not filed). A per-user index in the Redis driver,
  `destroy_others` over it, and the end of one session by an opaque name.

## Behaviour this repository relies on

Not gaps, but framework behaviour that `xitekit-laravel-rust` depends on; a change here would
break it.

- **Dotted page props merge into shared props.** For `auth.*` and `profile.*` preset forms,
  `render` adds the page prop `xk.layout.kind`. inertia-laravel-rust combines the shared props
  with the page's own (`inertia-laravel-rust-0.1.1/src/props/resolver.rs:72-75`), then unpacks
  dotted keys into nested props, keeping the siblings of a plain shared object
  (`resolver.rs:413-455`, "existing siblings survive"). So only `kind` changes; the rest of
  `xk.layout` and of `xk` stays. `tests/adapter.rs` checks this.
- **The signed-in user is the session key `_auth.web.id`.** `IdleTimeout` and `SignIns` read it to tell a
  signed-in session from a guest's (`laravel-rust-http-0.7.0/src/session/mod.rs:520`). If the key changes, no session counts
  as signed in, nothing is signed out, and `tests/idle.rs` fails.
- **The intended page is the session key `url.intended`.** `intended_page` reads it under
  that name, which laravel-rust keeps crate-private (`laravel-rust-http-0.7.0/src/auth/mod.rs:205`).
  If the key changes, `intended_page` returns its fallback, and the demo test fails.
- **`share` runs before the handler.** `HandleInertiaRequests::share` is awaited before the
  route runs (`laravel-rust-http-0.2.0/src/inertia/mod.rs:698`), so a handler cannot change the
  shared props it produced; the page prop above is the way to override them per page.
- **Global middleware runs before routing, and the router matches the raw path.**
  `RequireXitekitHeader::under(prefix)` relies on both: global middleware runs on every request
  before the router (`laravel-rust-http-0.2.0/src/http/middleware/pipeline.rs:982-983`), and the
  router matches `request.uri().path()` as sent (`src/routing/dispatch.rs:47`) against route
  text percent-encoded as browsers do (`src/routing/pattern.rs:208-210`). So a path routed
  under `/_xk/` starts with that prefix byte for byte, and the 400 for a missing `X-Xitekit`
  comes before routing, for known and unknown URLs alike (D24).
  `the_widget_header_is_checked_before_routing` (`tests/adapter.rs`) and the demo's
  `plain_calls_under_xk_need_the_xitekit_header` check it.
- **Partial reloads filter the props `render` gave.** inertia-laravel-rust answers
  `X-Inertia-Partial-Data` with the requested props plus the always-props (`errors`, gap 18),
  and leaves
  out the rest, including `head` (which `DropHeadProp` removes when it is asked for)
  (`inertia-laravel-rust-0.1.1/src/props/resolver.rs:104,225-239`). Since
  `render` serializes the whole checked `Page`, the `data` of a partial reload is the same
  checked rows. `partial_reloads_carry_only_data_and_errors` (`tests/adapter.rs`) checks it.

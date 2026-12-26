# App chrome

Back links and breadcrumbs, menu activation and badges, the document head, error pages, the palette search and generators.

## Back links and breadcrumbs

`Back::new(href)` (checked when serialized) or `Back::parse(href)` (checked now) builds the back
link of §8.5; its `href`, like a breadcrumb's, is a same-origin `LocalHref` (D68): no external
URL, `mailto:`, query- or fragment-only link or `#` placeholder. A form page sets it with
`Form::back(..)` / `Form::no_back()` (an explicit `null`) or
`FormPage::new().breadcrumbs([..]).back(..)`. Any page, a table or dashboard included, sets
breadcrumbs and back link with `Page::chrome(PageChrome::new().breadcrumbs([..]).back(..))`:
`render` sends it as the page prop `xk.page`, which Inertia merges into the shared `xk`
(replacing a shared `xk.page`), and a page with its own `xk` (`Page::shared`) carries it there.

### Breadcrumbs registry (XIT-155)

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

## Menu activation

`Menu::activate(path)` marks the item whose `href` is exactly `path`. `Menu::activate_prefix(path)`
marks the item of the section: an item matches when its path is a prefix of `path` on a segment
boundary (`/admins` matches `/admins/12/edit`, not `/adminsx`), the longest match wins, query and
fragment are ignored, a root `/` item only matches `/`, and hidden items and off-site hrefs never
match. The groups and parents of the active item are active too. With both methods, a hidden
item or group is never active and its children are not looked at, so an entry the actor cannot
see never makes a visible group active.

## Menu badges (D75)

`NotificationsPage` is the answer of `GET /_xk/notifications`. `menu_badge(id, Some(badge))`
sets a live badge and `menu_badge(id, None)` removes one; `for_menu(&menu)` keeps only the ids
of entries the actor's menu shows as sent (gates applied, empty groups absent, nested items
included), so an answer never names an entry the actor may not see. Badges that did not pass
`for_menu` fail to serialize. At most 200 badges.

## Document head (D125)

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

## Languages (XIT-580)

The texts xitekit itself writes on the server (field and nested-form validation messages,
upload, 2FA, phone and social sign-in messages, stale-form refusals, the throttle message, the
error page's generic message, 403/404 bodies, the MCP connection pages of the profile) are
English keys of laravel-rust's translations. Register the provider and they follow the
request's language (`lang::set_locale`):

```rust
Application::configure()
    .with_providers(|providers| {
        providers.add(xitekit_laravel_rust::XitekitServiceProvider);
    })
```

The crate ships `lang/uk.json`; English is the key itself. A line in the application's own
`lang/<locale>.json` wins over the crate's, so an application changes any wording, or adds a
language, by writing the English text as the key. Without the provider, and outside the
application (a plain `#[test]`, `tokio::spawn`), every text stays English.
`xitekit_core::lang::{text, choice}` fill `:name` placeholders as laravel-rust does; the core
stays framework-free and only calls the translator the provider installs
(`xitekit_core::lang::set_translator`, once per process). Answers that only a broken or forged
client receives ("The run request is invalid.", "Bad Request" bodies of the protocol), the MCP
JSON-RPC server, the development MCP server, console commands and logs stay English. Pass
`lang::locale()` to `SharedProps::app` so the renderer's own texts match.

Translated refusals keep one wording per status: xitekit's `forbidden()` and `not_found()`
read the same for every cause. laravel-rust's own 404 and 403 texts (`find_or_fail`, a bare
`abort(404)`) are not translated by this provider, so an endpoint that answers some misses
through laravel-rust and others through xitekit would tell them apart in another language;
answer every miss of one endpoint the same way (or translate the framework's texts too).

## Error pages (D127)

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

## App chrome, palette search and generators (D79–D90)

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
  D252: `.locale("uk")` formats dates and times in another locale than the interface language
  and `DateStyle::Numeric` shows `26.12.2026, 15:04`; locale tags are checked by shape
  (`is_locale_tag`). Take both from the actor's stored setting or the app default.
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

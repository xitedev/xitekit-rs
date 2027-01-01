# Dashboard pages, the Xitekit page and the auth layout

Contract for `kind: "dashboard"` (`schema/dashboard.schema.json`), for the Inertia page that carries every xitekit page kind (`schema/page.schema.json`), and for the `auth` layout, added in `0.3.0-alpha.0`. The decisions behind them are D14–D33 in `docs/decisions.md`, with D36 (filter defaults on widget tables), D40 (widget actions are JSON calls) and D47 (rate-limit cases) of 0.3.0-alpha.2, and D55 (stat value types) and D56 (lazy stats) of 0.4.0-alpha.0. The detail page (`kind: "detail"`, D54) has its own document, `docs/detail.md`. Fixtures: `fixtures/dashboard/`, `fixtures/page/`, `fixtures/auth/valid/`, `fixtures/layout/valid/auth.json`, and the access case `fixtures/access/dashboard-widgets/`.

## The Xitekit page (D16)

Every xitekit page is one Inertia component, `Xitekit`, whatever its kind (HTTP error pages excepted: component `XitekitError`, D127): form, table, dashboard, detail (D54), and the auth and profile pages (forms with a `preset`). The props are fixed (`page.schema.json`):

| Prop | Required | Content |
| --- | --- | --- |
| `schema` | yes | the page payload: `form.schema.json`, `table.schema.json`, `dashboard.schema.json` or `detail.schema.json`, told apart by `kind`. An unknown kind is invalid; a renderer shows an invalid-payload error page for it (D115). |
| `xk` | yes | shared props (`shared-props.schema.json`): locale, dictionaries, layout, menu, user, toasts |
| `data` | table pages only | the first page of rows (`table-data.schema.json`); present exactly when `schema.kind` is `table`. A partial reload asks for `only: ["data"]`. |
| `errors` | no | the Inertia error bag, `{}` when there are none; keys are the dotted paths of `validation-error.schema.json`, each with ONE message string (D23; several messages are joined server-side with a single space). The 422 body keeps a list per key. A server SHOULD send it in every response, partial reloads included (D33). |

No other prop belongs to a xitekit page; a payload under any other name (`page`, `dashboard`, `table`) is invalid.

**Partial reloads.** A partial reload (Inertia `only: ["data"]`, or a visit that only refreshes errors) answers the same envelope with `props` reduced to `errors` (required since D68) and, when asked for, `data`, nothing else (`page.schema.json#/$defs/partialProps`; `page/valid/partial-{data-with-errors,errors}.json`, `page/invalid/partial-*.json`). A full visit always carries `schema` and `xk`; `page.schema.json` tells the two apart by their props. The generic `envelope.schema.json` and its fixtures stay as they are; `page.schema.json` is the stricter contract for xitekit pages.

**`errors` on partial reloads (D33).** Inertia merges the props of a partial reload into the current page, so a prop the answer leaves out keeps its old value. A server MUST send `errors` (`{}` when there are none) in every partial reload, whatever `only` asks for (`page/valid/partial-data-with-errors.json`; required since D68, `page/invalid/partial-data-without-errors.json`), and SHOULD send it on full visits too. A renderer that still receives an older answer without `errors` on a partial reload treats it as `{}` for the table's own error area, not as "no change": so messages of an earlier answer are cleared when new `data` arrives. After Inertia's merge an absent `errors` and an unchanged one can look the same, so the renderer MUST decide on the raw answer, before the merge (a visit response interceptor or an equivalent): an absent `errors` is `{}`, and a bag sent again, even unchanged, is shown as new (D53). `errors` is always flat: a xitekit page never uses a named Inertia error bag, renderers do not send `X-Inertia-Error-Bag`, and a server ignores it (D51).

**Asset version (D30).** Every Inertia `GET` visit, partial reloads included, sends `X-Inertia-Version` with the `version` of the last page object the client received. When it differs from the server's current asset version, the server answers `409 Conflict` with `X-Inertia-Location` (the requested URL) and no page, and the client does a full page load of that URL. Backends document how they compute the version (for example a hash of the build manifest); `""` means no versioned build. Inertia clients send the header only when the version is truthy, so a backend without a versioned build MUST treat an absent header as a match, while a versioned backend answers 409 to an absent or different one (D53). Tests that act as Inertia clients MUST send the header with the backend's current version; the access cases pin `version: ""`. This 409 is not the form save conflict (Q22).

```json
{
  "component": "Xitekit",
  "props": {
    "errors": {},
    "schema": { "$v": 1, "kind": "dashboard", "id": "admin.dashboard", "widgets": [] },
    "xk": { "i18n": {}, "layout": { "kind": "app" }, "locale": "en", "user": { "id": 1, "name": "Admin User" } }
  },
  "url": "/admin",
  "version": "c32b8e4965f418ad16eaebba1d4e960f"
}
```

`docs/02-schema-contract.md` §3 sketches table partial reloads as `only: ['table.rows', 'table.meta']`; with D16 the rows and meta are the single prop `data`. Modal form loads (§5) and lazy widget loads (below) are plain JSON requests, never this envelope.

Fixtures: `page/valid/{form,table,dashboard,auth-login,auth-login-errors,auth-login-throttled,partial-data-with-errors,partial-errors}.json`; `page/invalid/` covers a wrong component, the payload under another prop, an unknown kind, a table page without `data`, `data` on a dashboard, a missing `xk`, bracketed error keys, a list or empty error message, partial props that are empty or carry other props, an `auth.*` page in the `app` or `guest` layout or without a layout, and payloads that break a rule JSON Schema cannot express (`dashboard-span-exceeds-cols.json`, `table-search-allowlist-undeclared.json`: `check:schema` applies the dashboard, SearchSpec and password rules to `props.schema`).

## Dashboard page

A dashboard is a page payload like a table or a form: the same `$v`, a `kind`, a stable `id`.

```json
{
  "$v": 1,
  "kind": "dashboard",
  "id": "admin.dashboard",
  "title": "Dashboard",
  "description": "Key figures for the last 30 days.",
  "grid": { "cols": 12 },
  "widgets": [
    { "type": "stat", "id": "orders-today", "label": "Orders today", "value": 128, "span": 3 },
    { "type": "stat", "id": "revenue", "label": "Revenue",
      "value": { "amount": "10250.00", "currency": "USD" },
      "delta": { "value": "430.00", "direction": "down", "tone": "danger", "label": "vs last month" }, "span": 3 },
    { "type": "table", "id": "top-products", "title": "Top products", "span": 6,
      "url": "/_xk/dashboard/admin.dashboard/widgets/top-products" }
  ]
}
```

| Key | Required | Meaning |
| --- | --- | --- |
| `$v` | yes | `1` |
| `kind` | yes | `"dashboard"` |
| `id` | yes | identifier of the page |
| `title` | no | server-localized plain text, not empty; without it the client shows `ui.dashboard.title` |
| `description` | no | plain text |
| `grid` | no | `{cols}`, 1–12: the number of columns every `span` is measured in. Without `grid`, `cols` is 12. |
| `buttons` | no | page commands, global `link` or `modal` only, unique keys, at most 50 (D100, below) |
| `widgets` | yes | widgets in display order. May be empty: an actor who may see no widget gets an empty dashboard, not an error. |

Every object is closed (`additionalProperties: false`), keys are camelCase, and a widget with an unknown `type` makes the page invalid for producers; a renderer shows it as an "unsupported" placeholder and ignores unknown keys outside commands (D115). Texts (`title`, `label`) are plain text the server has already localized, as everywhere else in the contract (table and column titles, menu titles); they are rendered escaped. Labels and titles are never empty strings.

Widget `id`s are unique within the page. JSON Schema cannot say that, so `check:schema` checks it (`scripts/lib.mjs`, `dashboardProblems`); backends must guarantee it.

**Grid and span.** `span` (on every widget type) is the number of grid columns the widget covers, counted in `grid.cols` columns (12 when `grid` is absent): `1 <= span <= cols`. A span wider than `cols` is invalid; `check:schema` rejects it (`dashboard/invalid/span-exceeds-cols.json`), because JSON Schema cannot compare two values at different levels. With `grid: {cols: 2}`, `span: 1` is half the row and `span: 2` the full row. Without `span` the width is fixed by D62: a `stat`, `list` or `progress` covers `ceil(cols / 4)` columns (3 of 12, 2 of 6 or 8, 1 of 1 to 4) and a `table` widget the full row (`cols`). The same default holds for the widgets of a detail page. Widgets flow left to right in array order and wrap when the next one does not fit in the row; leftover columns at the end of a row stay empty. The default is computed from the declared `cols`, before any reflow to fewer columns on narrow screens. On narrow screens the client may reflow to fewer columns, keeping the proportions.

### Page commands (D100)

`buttons` holds the dashboard's page commands in display order, already filtered for the actor, shown in the page header. Each is a `command.schema.json` command with `scope: "global"` and `kind` `link` or `modal`; `action` is invalid (a dashboard has no endpoint to post to; an action belongs to a table or detail page). A renderer drops any command in dashboard `buttons` that is not a global `link` or `modal` and never posts one (D43's fail-closed rule). A `modal` loads its form as D59 says, without `key` (D95 `keyless` is allowed and changes nothing here), and after a save the renderer follows the answer's `redirect` when there is one, otherwise reloads the dashboard (D59 item 6). A confirmed `link` follows D43. Keys are unique in the list (`check:schema`, `dashboard/invalid/buttons-duplicate-key.json`). The server authorizes the form on every call, never because the command was shown.

## Widgets

### `stat`

| Key | Required | Meaning |
| --- | --- | --- |
| `type` | yes | `"stat"` |
| `id` | yes | identifier, unique within the page |
| `label` | yes | plain text, not empty |
| `value` | one of | embedded: an integer (JSON number), a decimal string, or money `{amount, currency}`; with `valueType`, the encoding of that type (D55); see below |
| `url` | one of | lazy: a `GET` path under `/_xk/` that answers the value (D56), see "Lazy stats" |
| `refreshMs` | no | only with `url`: live refresh every 15000 to 3600000 ms (D110), see "Live refresh" |
| `valueType` | no | `text`, `date`, `datetime`, `badge` or `link` (D55); absent for a number or money |
| `delta` | no | change against a comparison period, see below; only without `valueType` (on an embedded stat or in a lazy stat answer) |
| `icon` | no | icon token (`common.schema.json#/$defs/icon`) |
| `href` | no | link of the card, a same-origin `localHref` (D68); not with `valueType: "link"` |
| `span` | no | grid columns, `1 <= span <= grid.cols`; default `ceil(cols / 4)` for a stat, `cols` for a table (D62) |

**Value: one encoding per figure (D19).** The wire carries the value, never display text; there is no `formatted` key. Each figure has exactly one valid encoding, so two backends produce the same bytes:

- **Integer** → a JSON number within the safe range, |n| <= 2^53−1 = 9007199254740991 (`common.schema.json#/$defs/safeInteger`). `128`, `-12`. Never `"128"`, never `128.0`.
- **Non-integral figure** → a canonical decimal string (`common.schema.json#/$defs/decimal`): `.` separator, at least one fractional digit, the last one non-zero, no exponent, no grouping, no leading `+` or zeros. `"3.75"`, `"-0.5"`. Invalid: `"128"` and `"128.0"` (integers are numbers), `"3.750"` (trailing zero), `"1.5e3"`, `3.75` as a JSON number.
- **Money** → `{amount, currency}` (`money.schema.json`) with the amount at exactly the canonical currency scale, the ISO 4217 minor unit (decision S4): `"10250.00"` USD, `"1200"` JPY. `"10250.5"`, `"10250.000"` USD and `"1200.00"` JPY are invalid; `check:schema` checks the scale with the oracle's ISO 4217 table (`dashboard/invalid/stat-money-scale-*.json`, `delta-money-scale.json`).

A fractional JSON number, an integer outside the safe range and exponent forms (`1e21`) are invalid (`dashboard/invalid/stat-value-*.json`). The client formats with the display locale (`shared.xk.locale`) through `Intl.NumberFormat`, a decimal string without converting it through a float (string input), money as currency with the CLDR display scale and HALF_UP rounding, as for money cells. Because formatting happens on the client, two clients with different CLDR versions may show different text for the same stat. Fixtures therefore pin the value, never the display string.

**Delta.** `{value, direction, tone?, unit?, label?}`:

- `value` is the magnitude of the change, never negative; the sign lives in `direction`, so there is one way to write each change. It follows the value rule: a non-negative safe integer (`2`, `0`) or a positive canonical decimal string (`"12.5"`). For a money stat without `unit`, the delta is an amount in the stat's currency and is written like a money amount: a non-negative string at the canonical currency scale (`"430.00"` USD, `"300"` JPY), never a JSON number.
- `direction` is `up`, `down` or `flat`. The client shows it as an arrow (or none for `flat`) with the accessible label `ui.dashboard.delta_up`, `ui.dashboard.delta_down` or `ui.dashboard.delta_flat`. `up` and `down` need a non-zero magnitude: `up` with `0` (or `"0.00"`) is invalid. `flat` is the server's call: it may send `flat` for a change it considers negligible, with that change as `value`.
- `tone` is `success`, `danger`, `warning`, `neutral` or `info`, default `neutral`. It says whether the change is good or bad, independently of the direction: more revenue is `up` + `success`, more open tickets is `up` + `warning`. The renderer maps tones to its palette; there are no raw colors. `danger` is the tone of notification `type: "error"`.
- `unit: "percent"` means `value` is a percentage (`"12.5"` is 12.5 %), under the number rule also on a money stat. Without `unit`, `value` is in the unit of the stat value.
- `label` (D64): a server MAY name the comparison period here, in server-localized plain text on one line, 1 to 60 code points, not blank and without control characters: `"vs last month"`, `"vs same day last week"`. It names the period only and SHOULD NOT carry figures such as the previous value (the client formats figures, D19). A renderer MUST show it escaped as visible text in the delta, after the change, exposed to assistive technology once, in the order direction label, change, `label`; never only in a tooltip or `title`, and wrapped rather than cut. When the period is not obvious a server SHOULD name it here or in the stat `label`. The same holds for the `delta` of a lazy stat answer. Fixtures: `dashboard/defs/stat/valid/{delta-label,delta-label-max}.json`, `dashboard/defs/stat/invalid/delta-label-{empty,blank,too-long,newline}.json`, `dashboard/defs/statWidgetResponse/{valid,invalid}/delta-label*.json`.

**Masking.** Stats are hidden, never masked, in this version. A stat whose figure the actor may not see, or would only see masked (for example a sum over a masked column), is absent from `widgets`. There is no masked form of a stat: a `masked` key and mask strings are each invalid on their own (`dashboard/invalid/masked-flag-stat.json`, `mask-string-stat.json`), so a stat cannot leak the formatted form of a value the masked-cell rules (B1, Q3) would withhold.

**Links.** The card `href` is a same-origin `localHref` since D68 (`dashboard/defs/stat/invalid/href-external.json`), as are breadcrumbs, back links, the brand href and menu items without `external: true`; row links, commands and notifications were already `localHref`, auth links `navHref`. Stat `link` values were already `localHref` (D55). Display links that show data (cells, media, the brand logo, menu items with `external: true`) use `common.schema.json#/$defs/href`: app-relative paths, `?query`, `#fragment`, `http(s)://`, `mailto:`, `tel:`. `javascript:`, `data:`, other schemes and protocol-relative `//host` (or `/\host`) are rejected. So is any control character (C0, DEL, C1) or whitespace anywhere in the string, including tab, CR, LF, NBSP, U+2028 and U+FEFF: URL parsers strip tab and newline, so `/\t/evil.example` would otherwise become `//evil.example`. Spaces in a URL are sent as `%20`. A typical `href` points at the table behind the figure, e.g. `/admin/tickets?filter[status]=open`; the target page applies its own access rules.

**Value types (D55).** A stat with `valueType` shows a value that is not a figure. Without `valueType` everything above applies unchanged, so every stat of 0.3.0 keeps its meaning.

| `valueType` | `value` | Shown as |
| --- | --- | --- |
| absent | safe integer, canonical decimal string, or money (D19) | a number or an amount; the only kind with a `delta` |
| `text` | plain text, 1–120 characters | escaped text, never HTML |
| `date` | `YYYY-MM-DD` (`common.schema.json#/$defs/date`) | a date in the display locale (`Intl.DateTimeFormat`, `dateStyle: "medium"`, or `xk.datetime.dateStyle` when sent, D88; in `xk.datetime.locale` when sent, D252) |
| `datetime` | a UTC instant `YYYY-MM-DDTHH:MM:SSZ` (`common.schema.json#/$defs/instant`, Q5) | date and time in the display locale and the browser's time zone, or `xk.datetime.timeZone` and `hourCycle` when sent (D88) (`dateStyle: "medium"`, or `xk.datetime.dateStyle` when sent, D88, `timeStyle: "short"`; in `xk.datetime.locale` when sent, D252) |
| `badge` | `{text, color?}` (`common.schema.json#/$defs/badge`; `color` is a token, never a raw CSS color) | a badge, as a badge cell |
| `link` | `{label, href}` with `href` a same-origin `localHref` (as notification links, D21) | a link into the app |

- **No display text from the server** for dates and instants: the client formats them, like the date cells of a table. The exact output may differ between browsers; fixtures pin values only. A renderer MAY offer a relative form ("3 hours ago") as a tooltip, never instead of the value.
- **No value yet.** With `valueType`, `value` may be `null` (`dashboard/defs/stat/valid/date-null.json`): the card is shown with the dictionary text `ui.dashboard.no_value` ("No value yet"), for example a "Last refund" card before the first refund. Without `valueType`, `null` stays invalid: a count or a sum always has a value (`0`).
- **No `delta`** with `valueType` (`dashboard/defs/stat/invalid/text-with-delta.json`): a comparison period is defined only for numbers.
- **One link per card.** A `link` stat carries no card `href` (`dashboard/defs/stat/invalid/link-with-card-href.json`), because a link inside a link is invalid HTML and two targets are ambiguous. Other stats keep `href`.
- **Masking** is unchanged: a stat whose value the actor would see only masked is absent, whatever its type.
- An unknown `valueType` is invalid (`dashboard/defs/stat/invalid/unknown-value-type.json`); a renderer that meets one from a newer spec shows the stat as an "unsupported" placeholder (`ui.state.unsupported`, D115).

Fixtures: `dashboard/valid/stat-values.json`, `dashboard/defs/stat/valid/{text,date,datetime,date-null,badge,link}.json`, `dashboard/defs/stat/invalid/{text-*,date-*,datetime-*,badge-*,link-*,number-null,number-text,unknown-value-type}.json`.

### Lazy stats (D56)

A stat may carry `url` instead of `value`: a heavy aggregate (a sum over a large table, a figure from another service) is then computed after the page is sent. `label`, `icon`, `href`, `span` and `valueType` stay in the page payload; only the value is lazy. A stat has exactly one of `value` and `url` (`dashboard/defs/stat/invalid/{value-and-url,no-value-no-url}.json`), and a lazy stat carries no `delta` on the page (it comes in the answer; `lazy-with-delta.json`).

```json
{ "type": "stat", "id": "revenue-year", "label": "Revenue this year", "span": 4,
  "url": "/_xk/dashboard/admin.dashboard/widgets/revenue-year" }
```

**Transport.** Exactly the lazy widget transport below: `GET {url}` (no query parameters), same-origin, with credentials, `Accept: application/json` and `X-Xitekit: 1` (D24), no `X-Inertia`. `url` is a `widgetUrl`, checked segment by segment like a lazy table URL.

- **200**: the body is `dashboard.schema.json#/$defs/statWidgetResponse`, exactly the value part of the stat: `{valueType?, value, delta?}`, under the rules of an embedded stat (D19 for numbers and money, D55 for the other types, `delta` only without `valueType`). `valueType` is present exactly when the widget has one and equals it; a client that receives another one shows the widget's error state. Nothing else: no `label`, no Inertia envelope (`dashboard/defs/statWidgetResponse/invalid/{with-label,page-envelope}.json`).
- **400** without `X-Xitekit: 1`, before routing and before any access check.
- **403 / 404** with an empty body or `{message}` (S3): the actor may not see the stat (403), or the stat is unknown or outside the actor's scope (404). The card shows `ui.state.forbidden` or `ui.state.not_found` in place of the value. As for every widget, a stat the actor may not see should simply be absent from the page; the 403 covers a URL called directly.
- **429** with `Retry-After` and `{message}` (D50): the card shows its error state with the message.
- **401 / 419**: the app's session-expiry handling.
- **5xx, a network error, or a body that does not validate** (with unknown keys ignored, D115): the card shows `ui.state.error` with a retry control. The rest of the page stays usable.

**Loading.** While the answer is pending the card shows its label and a skeleton in place of the value (`ui.state.loading` as the accessible label). There is no `value` key while loading: the page payload has none.

**No hammering.** Without `refreshMs`, a client loads each lazy stat once per page visit (a full load, or an Inertia visit that renders the page again), and again only when the user asks for it with the retry control after a failure, never before a `Retry-After` has passed. It never reloads such a stat on a timer, on focus or on visibility change. A client MAY cap the number of lazy widget requests in flight and queue the rest; a renderer that refreshes any widget MUST cap them at most 4, refreshes queued behind first loads. Each lazy stat is its own request; batching several stats into one call is not defined. Table widgets have no timer.

**Live refresh (D110).** A lazy stat with `refreshMs` (15000 to 3600000) refreshes like a live chart:

- the timer starts after the first successful answer; if the first load fails, the error state and retry control show and no timer starts;
- the shown value stays until the answer arrives, and at most one request per stat is in flight;
- polling pauses while the document is hidden and resumes with one request when it is shown again; timers stop on unmount, Inertia navigation, sign-out and any change of `xk.user`, and never run in `guest` or `auth` layouts;
- on `403` or `404` the value is discarded and replaced by `ui.state.forbidden` or `ui.state.not_found`, and polling stops; on `401` or `419` the value is discarded, polling stops and session expiry runs;
- on `429`, `5xx`, any other `4xx`, a network error or an answer that does not fit (including another `valueType`), the value stays, marked stale with `ui.dashboard.stale` (not by color alone; no retry control, and a `429` `{message}` is not shown), and the next request backs off (doubling, capped at `min(10 × refreshMs, 1 hour)`), never before `Retry-After`;
- a refresh is not announced to assistive technology.

**Caching.** A server MAY answer with `Cache-Control: private, max-age=N` when a figure may be a little stale, together with `Vary: Cookie` or an actor-specific URL (D74), and SHOULD send `Cache-Control: no-store` otherwise. For a stat, chart, list or progress with `refreshMs`, `N` MUST be below `refreshMs`, so every refresh reaches the server and is re-authorized (D110). A client relies on the browser's HTTP cache only and keeps no cache of its own across page visits. `ETag` and conditional requests are allowed but not required.

Fixtures: `dashboard/valid/lazy-stat.json`, `dashboard/defs/stat/valid/{lazy,lazy-datetime,lazy-live,lazy-live-bounds,lazy-live-max}.json`, `dashboard/defs/stat/invalid/refresh-*.json`, `dashboard/defs/statWidgetResponse/valid/{money,integer,datetime,date-null,badge,delta-label}.json`, `dashboard/defs/statWidgetResponse/invalid/*.json` (including the money scale of the value and of a money delta, which `check:schema` checks).

### `table`

| Key | Required | Meaning |
| --- | --- | --- |
| `type` | yes | `"table"` |
| `id` | yes | identifier of the widget, unique within the page |
| `title` | no | plain text, not empty |
| `span` | no | grid columns, `1 <= span <= grid.cols`; default `ceil(cols / 4)` for a stat, `cols` for a table (D62) |
| `features` | no | opt-in controls, see below |
| `table` + `data` | one of | embedded: the table schema (`table.schema.json`) and its first page (`table-data.schema.json`) |
| `url` | one of | lazy: a `GET` path under `/_xk/` |

Exactly one source: `table` with `data`, or `url`. Both, neither, or `table` without `data` are invalid (`dashboard/invalid/table-and-url.json`, `table-without-source.json`, `table-without-data.json`).

**Lazy URL.** `url` is a same-origin absolute path under `/_xk/` (`dashboard.schema.json#/$defs/widgetUrl`), checked segment by segment so no URL parser can resolve it elsewhere: every segment is one or more of `A-Z a-z 0-9 . _ ~ -`; no segment is `.` or `..`; no empty segment (`//`); no `%` at all, so no `%2e`, `%2f` or `%5c`; no `\`; no whitespace or control characters; no query or fragment. `/_xk/a/../../logout`, `/_xk/a\..\..\logout` and `/_xk/a/%2e%2e/logout` are all invalid (`dashboard/invalid/url-*.json`). `common.schema.json#/$defs/endpoint`, used by every protocol endpoint, follows the same segment rule.

The path shape below `/_xk/` is the backend's choice; the fixtures use `/_xk/dashboard/{dashboard id}/widgets/{widget id}`. The server re-checks access on that call: a URL on the wire is not a grant.

**Lazy widget transport.** The client loads a lazy widget after the page renders, with a plain JSON request, not an Inertia visit:

- `GET {url}` (plus query parameters only for enabled `features`, below), same-origin, with credentials (the session cookie), and the headers `Accept: application/json` and `X-Xitekit: 1`. No `X-Inertia` header.
- **400**: the server rejects a request without `X-Xitekit: 1` with 400 (empty body or `{message}`), before routing to the widget and before any access check. Since D24 this holds for every plain-JSON call under `/_xk/` (table data, options, selection, actions, reorder, reveal, form load, resolve, validate and JSON save, palette, notifications poll, uploads), not only for widgets: one middleware on the `/_xk/` prefix checks it. Inertia visits (`X-Inertia: true`) and page URLs are not affected. A plain navigation or a cross-site `<img>`/link therefore never reaches the widget handler, and the answer is the same for every actor and every URL, so it reveals nothing. (404 would also hide the endpoint, but would make a missing header indistinguishable from an unknown widget in conformance runs; 400 is the safer and clearer choice here.)
- **200**: the body is the bare `dashboard.schema.json#/$defs/tableWidgetResponse`, `{table, data}`, the same pair an embedded widget carries. It is not wrapped in an Inertia page object.
- **403 / 404**: empty body or exactly `{message}` (`common.schema.json#/$defs/errorBody`), like every other protocol call (S3). 403: the actor may not see the widget. 404: unknown widget, or a widget outside the actor's scope. The client shows the widget's state (`ui.state.forbidden`, `ui.state.not_found`) in place of the widget.
- **429**: the server rate-limits the call: `Retry-After` in whole seconds and exactly `{message}` (D50). The widget shows its error state with the message as escaped text and its retry, and does not retry by itself before `Retry-After` has passed. The same holds for every plain-JSON call under `/_xk/` (options, actions, reorder, the locale switch and the rest).
- **401 / 419**: the session expired or the CSRF token is stale. The client hands over to the app's session-expiry handling, the same as for any other xitekit request: it redirects to the login page.
- **5xx or a network error**: the widget shows `ui.state.error` with a retry action. The rest of the dashboard stays usable; one failing widget never blanks the page.

`check:cases` runs these answers in `access/dashboard-widgets` (below).

**Table rules apply unchanged.** An embedded or lazily loaded table is an ordinary table: row scoping, hidden columns (absent), masked columns and masked cells (B1, Q3), `meta.ignored`, reveal, commands with per-row checks, 403/404 bodies, and selection scoped by `table.id` plus actor (Q17). Row links and commands use the table's own `endpoint`. Actions of a widget table are plain JSON calls, never Inertia visits (D40).

**Table ids (D17).** A widget table has a `table.id` of its own, distinct from the id of every full-page table and unique within the dashboard. Selection state is keyed by table id and actor (Q17), so a widget that reused the id of the full `orders` table would share its selection. The fixtures use `admin.dashboard.recent-orders`. `check:schema` checks uniqueness among embedded tables; the access case checks that the lazy widget's `tableId` differs from the page table it serves; across pages and for lazy widgets the rule is a backend requirement.

**Features (interaction in a widget).** `features` is an object of booleans, `{pagination, sort, filters, search, selection, history, reorder}`. Every flag defaults to `false`; without `features` the widget is a read-only first page. Unknown flags and non-boolean values are invalid (`dashboard/invalid/features-*.json`).

- With a flag **off**, the client MUST NOT render that control, and the server MUST NOT require it: it serves the first page with the table's default sort, no filters and no search. If the matching query parameters reach the lazy URL anyway, the server ignores them and lists each in `meta.ignored` with reason `disabled` (the existing reason for a feature that is switched off; `value` is echoed for the unbracketed `page`, `perPage`, `sort`, `search` and `strict`): `pagination` covers `page` and `perPage`, `sort` covers `sort`, `filters` covers `filter[...]`, `search` covers `search`, `search[...]` and `strict`.
- With a flag **on**, the client sends that state as query parameters on the lazy `url`, under the table URL contract (§8.1), and replaces the widget's page with the answer. Without `history` the page's own query string is never touched; with it the state is also kept there (below, D72). With `filters` on, a filter `default` applies to the lazy URL like on a page table: when the request has no parameter for the filter, and a blank parameter clears it, which the client keeps sending on the widget's later requests while the filter is absent from `meta.filters` (D36, D37); with `filters` off no filter applies, defaults included.
- Row links, row commands and reveal work whatever the flags say. Row and global `action` commands of a widget table are always plain JSON calls (`POST {endpoint}/buttons/{key}` with `X-Xitekit: 1`), answered with `buttonResponse` or the JSON errors, never with a 303: an action never leaves the dashboard. After the answer the renderer applies `notify`, follows `redirect` if present, and otherwise refreshes the widget: a lazy widget re-requests its `url` with its current query, an embedded widget (no URL of its own) by a full Inertia visit of the dashboard page; actions of different widgets may run at the same time (D40).
- Bulk commands, the row checkboxes and `meta.selection` are used only with `selection: true`.
- Row reordering (the `drag_handle` column, move up and move down) is used only with `reorder: true` on a lazy widget whose table has `sortableRows` (D92); the server sends the flag only when the default order is the order column. It is active only in the default order (`meta.sort` equals `sort.default`, `meta.filters` and `meta.search.fields` are `{}`, `meta.search.term` is empty, `sort.default` not descending; otherwise disabled with `ui.table.reorder_default_order`). Every move posts `POST {table.endpoint}/reorder` as plain JSON with `{op: "order", keys}` naming only rows on screen (move up and down: the two adjacent rows, disabled at the first and last row on screen). A failed move is rolled back; the widget then re-requests its `url` with its current query (not before `Retry-After`; on 401/419 the session-expiry rule instead).
- A control is shown only when the widget flag is on **and** the table offers the feature: selection needs `selectable` or bulk `actions`, sort a non-empty `sort.allowed`, filters a non-empty `filters`, search an enabled `search`, pagination the table's `pagination`. A flag cannot add a capability the table lacks, and a capability the table has stays hidden while its flag is off.
- An **embedded** widget has no URL to re-query, so it may switch on only `selection`; `pagination`, `sort`, `filters`, `search`, `history` or `reorder` set to `true` on an embedded widget is invalid (`dashboard/invalid/embedded-table-pagination.json`, `embedded-table-history.json`, `embedded-table-reorder.json`). Use a lazy widget for those.

**Several tables and the page URL (D72).** A dashboard or detail page holds as many interactive lazy table widgets as it needs. With `history: true` a widget keeps its state in the page URL, so a reload, back/forward or a shared link restores it:

```
/customers/12?orders[filter][status]=paid&orders[sort]=-createdAt&orders[page]=2&refunds[search]=alpha
```

- The namespace is the widget `id`. A namespaced key is the flat string `{id}[` + the bare key's first name + `]` + the rest (`filter[x]` → `{id}[filter][x]`, `search[sku]` → `{id}[search][sku]`, `page` → `{id}[page]`). Keys are matched and rewritten as strings on the decoded query, never decoded into nested objects.
- Only keys of enabled features travel (`pagination`: `page`, `perPage`; `sort`; `filters`: `filter[...]`; `search`: `search`, `search[...]`, `strict`). Selection, tokens and locked values never do. Malformed keys, keys of a disabled feature and keys of a widget that is not on the page are never sent anywhere.
- On every render the renderer sends a widget's namespaced keys (from the Inertia page `url`) as bare parameters on its first `GET {url}`; a blank value (a cleared filter default) is kept. A refused or failed call leaves the URL untouched. When an answer arrives (never a stale one, never after the page was left) the renderer rewrites that widget's keys from `meta` plus its kept blanks, leaving out every value that is the table's default and every `meta.ignored` parameter, keeps every other key in order, and replaces the history entry and the Inertia page `url` without a request. A full visit of the current page URL (after an action or a modal save) therefore keeps the state. When the page URL would exceed the 2048 characters of a `localHref`, the renderer keeps that widget's state in memory instead.
- The page handler ignores namespaced parameters and echoes the query unchanged in the page `url` and in any `Location` built from `return`. History widget ids are never `filter`, `search`, `sort`, `page` or `strict`. The widget endpoint checks the bare parameters as always: a bad value is a `422`, which the widget shows in its filter area; it drops the named filter (sending its blank form when it has a `default`) and requests once more, and shows its error state if that fails too.
- `fixtures/widget-query/namespace/case.json` pins the mapping (`check:vectors`).

A "view all" link, if wanted, belongs in the table's own global buttons.

### `list` and `progress` (D119)

A `list` widget shows up to 50 flat rows (`title`, `items[]` of `{label, description?, value?, valueType?, icon?, href?}`); item values follow the stat rules (D19, D55), `[]` shows `ui.dashboard.list_empty`. A `progress` widget shows one bar (`label`, `value`, `max`, `valueText?`, `tone?`, `href?`) with `role="progressbar"` and `aria-valuemin`/`aria-valuemax`/`aria-valuenow`/`aria-valuetext`; without `valueText` the reading is `floor(100 × value / max)` percent. Both are embedded or lazy (`url`, answers `listWidgetResponse` / `progressWidgetResponse`) and refresh with `refreshMs` exactly like lazy stats (D56, D110): `403`/`404` discard the data, `401`/`419` discard the data, stop refreshing and hand over to session expiry, HTTP `max-age` below `refreshMs`. Without `span` they cover `ceil(cols / 4)` columns. Items and bars the actor may not see are absent; a value the actor would only see masked is never sent.

### `chart` (D78)

A chart widget: `{type: "chart", id, title, description?, span?, chart, stacked?, xType?, xUnit?, xLabel?, yLabel?, yScale?, yMin?, yMax?, height?, legend?, valueFormat?, data | url, refreshMs?}`. `title` is required: it is the chart's accessible name. Without `span` it covers the full row (D62, like a table).

| `chart` | Data | Notes |
| --- | --- | --- |
| `line`, `area`, `bar`, `bar_horizontal`, `radar` | `labels` + `series[].values` (one per label, `null` for a gap) | `stacked` on line, area and both bars; `xType` `category` (default), `date` or `datetime`; radar needs at least 3 labels |
| `pie`, `donut`, `funnel` | `labels` (at most 50) + one series, values not negative | funnel stages in the order sent |
| `scatter` | `series[].points` `{x, y}` | no `labels`; `valueFormat` applies to `y` |
| `gauge` | `value`, `min`, `max` (`min` <= `value` <= `max`, `min` < `max`) | no `labels`, no `series`, no legend |
| `waterfall` (D228) | `labels` (at most 100) and one series of changes, no `null`; optional `totals` | the first change starts at zero, each next where the previous ended; a label at a `totals` index is a bar from zero to the running sum (below zero when negative), which its value equals exactly (`chartProblems`); increases, decreases and totals differ by more than color; optional connectors; no legend by default; the tooltip shows the change and the running sum; `xLabel`/`yLabel` allowed, no `stacked`, `xType` or y bounds |

**Data.** Every figure is a safe integer or a canonical decimal string (D68), compared exactly; at most 1000 labels, 20 series and 1000 points per series; series keys and category labels unique (two series may share a label); series labels at most 200 characters. `valueFormat` `{style?, currency?, decimals?}` formats axes, tooltips and the table view with the locale's `Intl.NumberFormat`: `number` (default), `percent` (values already in percent) or `money` with an ISO 4217 `currency` (values in currency units as chart figures, `"1250.5"`, not money amounts at the currency scale; the currency's own fraction digits apply and `decimals` is ignored). Axis tick labels never repeat (D108): with `decimals` (the currency's digits for `money`) the tick step is a multiple of that precision, otherwise ticks show the fewest fraction digits (at most 6) that keep adjacent labels distinct, and the renderer draws fewer ticks when that is not enough, keeping at least two distinct labels (adding fraction digits on the axis only when `decimals` cannot give two); axes MAY use compact notation while every formatted tick stays distinct; tooltips and the table never do. Labels, series labels and axis titles (`xLabel`, `yLabel`, on line, area, bars and scatter) are plain text; colors are tokens; the renderer picks its own palette for series without `color`. `check:schema` checks the per-kind rules (`chartProblems`) and that `yMin` is below `yMax` and a `yMax` with `yScale: "zero"` is above zero (`chartAxisProblems`, D108).

**Time axes.** With `xType: "date"` labels are `YYYY-MM-DD`, strictly ascending, bucketed by the server in the application's or actor's zone and shown without conversion; with `datetime` they are UTC instants, strictly ascending, shown in the browser's time zone (or `xk.datetime.timeZone` when sent, D88) (as D55 `datetime`). `xUnit` (`hour`, `day`, `week`, `month`, `quarter`, `year`; default `day` for dates, `hour` for instants) only picks the label format ("Jul 2026" for `month`, in `xk.datetime.locale` when sent, D252). A time axis is spaced evenly, one step per label: missing buckets are sent as labels with `null`.

**Rendering rules.** Bars, areas and stacked lines start at zero. The value axis of an unstacked line or a scatter is fitted by default (D108, `yScale: "auto"`): it covers the data and any sent bound, never extends to zero for its own sake (all-positive data keeps a minimum at or above zero; zero is included when the data or a bound crosses it), keeps the line off the edge with a margin of up to 10 % of the span, then rounded outward to a tick step, and ends exactly at a sent `yMin`/`yMax` when the data lies within it; bounds never clip data. `yScale: "zero"` includes zero and covers every value, the far side fitted the same way or ending at an optional positive `yMax`. A scatter's `x` axis is fitted the same way, without bounds. A lazy or refreshed chart recomputes its axis from each answer; `yMin` and `yMax` hold it steady. In a stacked chart `null` counts as 0, positive values stack up and negative values stack down from zero; `stacked` on `line` stacks the lines like areas without fill. An unstacked line or area breaks at `null`. Pie and donut tooltips show the value and its share of the total. No data (`series: []`, every value `null`, no points, or a part-of-whole total of 0) shows `ui.chart.empty`; an embedded chart block with no data is left out of a detail page (D77), a lazy one shows `ui.chart.empty`. The renderer draws the chart itself (no third-party origin, no remote fonts or scripts; D74 CSP unchanged), sizes it by `height` (`sm`, `md`, `lg`), shows a legend by `legend` (default: two or more series in the received data, or a part-of-whole chart; never on a gauge), and tooltips as escaped text.

**Accessibility.** The accessible name is `title`; series stay distinguishable without color (markers, dash patterns or direct labels); the same data is offered as a table (`ui.chart.show_table` / `ui.chart.show_chart`), formatted with `valueFormat`, `null` shown as the empty-cell placeholder, scrolling when large; a waterfall's table lists each label with its value, totals marked `ui.chart.total`; a gauge's rows are labelled `ui.chart.value`, `ui.chart.min` and `ui.chart.max`, and a scatter table's columns are headed by `xLabel`/`yLabel` or `ui.chart.x`/`ui.chart.y` (D83). A live refresh is not announced.

**Lazy and live.** With `url` instead of `data` the chart loads like a lazy stat (D56: transport, states, `Cache-Control: private, max-age` with `Vary: Cookie` or `no-store`), and `GET {url}` answers exactly the data (`chartWidgetResponse`); an answer that does not fit the widget's `chart` or `xType` shows the error state (for a `waterfall`: a second series, a gap, over 100 labels; `totals` on any other kind, D228). With `refreshMs` (15000 to 3600000, only with `url`) the renderer re-requests while the page is visible:

- the shown data stays until the answer arrives; a renderer that refreshes MUST cap the widget requests in flight across the page (at most 4), refreshes queued behind first loads, and at most one request per chart is in flight;
- polling pauses while the document is hidden and resumes with one request when it is shown again; timers stop on unmount, Inertia navigation, sign-out and any change of `xk.user`;
- on `403` or `404` the shown data is discarded and replaced by `ui.state.forbidden` or `ui.state.not_found`, and polling stops; on `401` or `419` the data is discarded, polling stops and the app's session-expiry handling runs;
- on `429`, `5xx`, any other `4xx`, a network error or an answer that does not validate (with unknown keys ignored, D115), the shown data stays, marked stale with the text `ui.chart.stale` (not by color alone; a `429` `{message}` is not shown during a refresh), and the next request backs off (doubling, capped at `min(10 × refreshMs, 1 hour)`), never before `Retry-After`;
- a refresh never starts in `guest` or `auth` layouts;
- the timer starts after the first successful answer (a failed first load shows the error state and starts no timer), and an HTTP `max-age` on the answer MUST be below `refreshMs` (D110).

The server MUST NOT extend an idle-session window on a `GET` to the `url` of a chart, lazy stat, list or progress declared with `refreshMs` (D78, D110; it knows the URL), so an unattended tab does not keep a session alive.

A server SHOULD keep a server-side cache (not HTTP `max-age`) of a refreshed chart, stat, list or progress figure for at least `refreshMs`, computed after the ability and scope check and keyed by actor and scope (or dropped when the actor's abilities or scope change), so several tabs do not multiply the cost.

**Access.** Figures are computed in the actor's scope, like `meta.total`; a chart whose figures derive from values the actor would only see masked, or not at all, is absent. A lazy chart's endpoint re-checks the widget's ability and scope on every request, refreshes included. A backend data builder takes already scoped and authorized aggregates and never queries data itself.

## Access and visibility

There is no access key on a widget. The contract keeps one access vocabulary, the one used for columns, fields, commands and menu entries: the server evaluates its policies (the `see` ability of the case DSL, `canSee` of §6, policies of §6a), and **a widget the actor may not see is absent from `widgets`**. It is never sent with a `hidden` or `visible: false` flag, never as an empty shell or placeholder. The same holds for the data behind a widget: a stat derived from rows outside the actor's scope counts only the rows inside it, exactly like `meta.total`.

Nothing on the client decides visibility. A widget that is on the wire is one the server decided to show.

**Conformance case `access/dashboard-widgets`.** The case DSL (`input.json`) declares a `dashboard` with a `count` stat, a revenue `sum` stat that needs `dashboard.revenue.view`, and a lazy table widget that needs `items.update`:

| Step | admin | manager | readonly |
| --- | --- | --- | --- |
| `GET /dashboard` (the page payload) | items 6, revenue 117.74 USD, table widget | items 3 (own team), table widget; **no revenue key** | items 3; no revenue, no table widget |
| `GET {url}` with `X-Xitekit: 1` | 200 `tableWidgetResponse`, 6 rows in scope | 200, 3 rows of the own team | 403 |
| `GET {url}?page=2&sort=name` | 200, both parameters in `meta.ignored` as `disabled` | same | 403 |
| `GET` an unknown widget | 404 | 404 | 404 |
| `GET {url}` without `X-Xitekit` | 400 | 400 | 400 |
| page `buttons` (D100) | invite modal, report link | report link | report link |
| `GET /_xk/form/admin.invitations.form` (the invite form load) | 200, exactly the declared form | 403 | 403 |
| the same without `X-Xitekit` | 400 | 400 | 400 |
| `GET /_xk/form/admin.unknown.form` | 404 | 404 | 404 |

`check:cases` checks that each actor's widgets are exactly those whose `see` ability the actor holds, recomputes the stats from `seed.sql` inside the actor scope, checks the lazy widget statuses (400/403/200) and lints the widget tables, and scans every body for the revenue figure and other teams' rows (`leaks`).

## Auth layout

`shared.xk.layout.kind` is `app`, `guest` or `auth` (`layout.schema.json`):

| Kind | For |
| --- | --- |
| `app` | signed-in pages: sidebar, topbar, menu. Dashboards, tables, forms, and `profile.*` preset forms. |
| `auth` | `auth.*` preset forms: sign in, register, forgot and reset password, email verification, two-factor. A centered card without app navigation. |
| `guest` | public pages that are not auth pages; also the default when no layout arrives (D65). |

**Chrome of the auth layout.** `kind: "auth"` allows `brand`, `showLocaleSwitcher` and `showThemeToggle`. `topbar`, `showNotifications` and `collapsibleSidebar` are invalid with it, even as `false` or `[]` (`layout/invalid/auth-with-*.json`): an auth page has no app navigation to configure.

**Which layout an `auth.*` page uses (D18).** `auth.*` presets are always rendered in the `auth` layout:

1. The server MUST send `shared.xk.layout.kind: "auth"` for a page whose form has an `auth.*` preset, overriding any layout its global middleware shares for other pages.
2. The client renders in the layout it is told. An `auth.*` page that arrives with another `layout.kind` is a server contract violation; `page.schema.json` rejects it (`page/invalid/auth-login-app-layout.json`, `auth-login-guest-layout.json`).
3. `xk.layout` is required on an `auth.*` page; a page without it is invalid (`page/invalid/auth-login-without-layout.json`). As renderer robustness only, a client that receives one anyway renders it in `auth`.
4. Every other page without a layout, a `profile.*` preset included, renders in `guest` (D65); a renderer MUST NOT infer `app` from `user`, `menu` or the page kind. The layout is decided on the `xk` of the last full visit; a partial reload carries no `xk` and does not change it. A server MUST send `kind: "app"` where the app shell is needed (servers send it for `profile.*` presets) and SHOULD send `layout` on every other page.

### Auth links

A form with an `auth.*` preset may carry `links`, `{forgot?, register?}`, each a `common.schema.json#/$defs/navHref` (D21): a same-origin `localHref` or an absolute `https://` URL of an external identity provider, without userinfo; never `http:`, `javascript:` or `//host`. They are navigation only; redirects after an auth step are same-origin `localHref`s:

```json
"links": { "forgot": "/forgot-password", "register": "/register" }
```

- `forgot` is rendered with the label `auth.login.forgot_link`, `register` with `auth.login.register_link`.
- **A link that is absent MUST NOT be rendered.** That is how a backend switches off registration or password reset: `auth/valid/login-registration-disabled.json` has only `forgot`, `auth/valid/login-without-links.json` has neither. The client never builds these URLs itself.
- Unknown keys, an empty `links` object, unsafe hrefs, and `links` on a form without an `auth.*` preset (including `profile.*`) are invalid (`auth/invalid/links-*.json`, `form/invalid/links-without-preset.json`).

### Failed submits (D20)

Auth and profile preset forms are page forms, so a failed submit follows D20 (`docs/decisions.md`):

1. The Inertia visit `POST /_xk/auth/login` (or any other preset endpoint) that fails validation answers `303 See Other` with `Location: /login`, the page that showed the form, not the endpoint.
2. The browser's `GET /login` is a normal Xitekit page whose `props.errors` carries the dotted keys with one message string each (D23; `page/valid/auth-login-errors.json`).
3. No password value comes back: `password`, `password_confirmation` and `current_password` are `""` (or absent) in the form's `values`, no message quotes them, and there is no `old` prop. Non-password input such as `email` may come back in `values`.

Inertia visits are the primary protocol of preset endpoints (D22). A JSON client posting to the same endpoint without `X-Inertia` sends `X-Xitekit: 1` (D24) and gets 422 with `validation-error.schema.json`, whose values are lists, never a redirect. The case `access/page-form-errors` pins both paths for `profile.password`: two Inertia submits answered 303 with the errors in the next visit, and one JSON-client submit answered 422.

**Rate-limited submits (D26, D27).** A submit refused because the client is over a rate limit answers per client, like a failed submit:

| Submitted by | Answer | The message |
| --- | --- | --- |
| an Inertia visit | `303 See Other` to the form page, no `Retry-After` on the redirect | in `props.errors` of the next visit, one string under one key: `email` on `auth.*` presets (`phone` on a phone form and `code` on a code page, D109, and on `auth.browser`, D256; `password` on `auth.confirm`, D253), a field path the server chooses on other forms (on `profile.*` it SHOULD be the field being submitted, `current_password` for `profile.password`, D50) |
| a JSON client (`X-Xitekit: 1`) | `429 Too Many Requests`, `Retry-After` in whole seconds (rounded up, at least 1) | the body `{message}` (`common.schema.json#/$defs/errorBody`) |

No password comes back in either answer (D20). `page/valid/auth-login-throttled.json` is the visit after the 303 (it keeps the email in `values`, which is a SHOULD, D50); `common/defs/errorBody/valid/too-many-attempts.json` a 429 body. The access case `access/rate-limited-submit` runs both answers, `Retry-After` included (D47).

**Errors without a field (D27).** A renderer MUST show every error whose key matches no rendered field (the field's `name`, the `<name>_confirmation` input of a field with `confirmation: true`, or a path below the name such as `name.uk`) in the form-level error alert, as escaped plain text; hidden inputs and `visible: false` fields count as not rendered. A key below the name of a built-in field (`username.0`) may be shown next to the field or in the alert, but is never dropped (D51). There is no reserved form-level key. So the throttle message under `email` is visible on an `auth.twofactor` form, which has no `email` field.

**Unique input names (D28).** Input names MUST be unique within a form: no two fields share a `name`, and a field with `confirmation: true` owns `<name>_confirmation`, which no other field may use. This matters when a server adds fields to a preset (§8.6): an application field `email` on a `profile.edit` that has one, or a `password_confirmation` field next to `password` with `confirmation: true` on `auth.register`, makes values and errors ambiguous. `check:schema` rejects a form whose input names repeat (D68), and a renderer that receives one anyway fails closed (D51).

### Preset titles, submit labels and field labels

Auth and profile pages are `kind: "form"` with a `preset` (Q1). When such a form has no `title` or no `submit.label`, the client takes them from the shared dictionaries:

| Preset | Title key | Submit key | Submit method |
| --- | --- | --- | --- |
| `auth.login` | `auth.login.title` | `auth.login.submit` | `post` |
| `auth.register` | `auth.register.title` | `auth.register.submit` | `post` |
| `auth.forgot` | `auth.forgot.title` | `auth.forgot.submit` | `post` |
| `auth.reset` | `auth.reset.title` | `auth.reset.submit` | `post` |
| `auth.verify` | `auth.verify.title` | `auth.verify.submit` | `post` |
| `auth.otp` | `auth.otp.title` | `auth.otp.submit` | `post` |
| `auth.twofactor` | `auth.twofactor.title` | `auth.twofactor.submit` | `post` |
| `auth.browser` | `auth.browser.title` (and `auth.browser.body` under it) | `auth.browser.submit`, and `auth.browser.resend`, a plain-JSON call (D256) | `post` |
| `auth.confirm` | `auth.confirm.title` (and `auth.confirm.body` under it) | `auth.confirm.submit` | `post` |
| `profile.edit` | `auth.profile.title` | `auth.profile.save` | `post` |
| `profile.password` | `auth.profile.password` | `auth.profile.update_password` | `post` |
| `profile.twofactor` | `auth.profile.twofactor` | none: one button per `twoFactor.actions` entry (`auth.profile.twofactor.enable`, `.disable`, `.regenerate`), plain-JSON calls (D76) | `post` |
| `profile.social` | `auth.profile.social` | none: one button per provider action (`auth.profile.social.link`, `.unlink`), plain-JSON calls (D215) | `post` |
| `auth.consent` | `auth.consent.title` (with `{client}`) | none: `auth.consent.approve` and `auth.consent.deny`, one plain-JSON call each (D241) | `post` |
| `profile.mcp` | `auth.profile.mcp` | none: `auth.profile.mcp.create` and one button per token or connection action (`.change_level`, `.revoke`), plain-JSON calls (D242) | `post` |
| `profile.sessions` | `auth.profile.sessions` (and `auth.profile.sessions.body` under it) | none: `auth.profile.sessions.end` per sign-in and `auth.profile.sessions.end_others`, plain-JSON calls (D254) | `post` |

**Answers that name no account (D106).** `auth.login`, `auth.forgot` and `auth.reset` answer a known and an unknown email alike, with catalog messages: a failed login is `auth.failed` under `email`; every reset-link request is a success with `auth.forgot.sent` (the `message` of the JSON answer, a `success` toast in `xk.notify` after the Inertia redirect), whether or not the link was sent; a reset with a wrong token is `auth.reset.invalid` under `email`. A sign-up never signs in (D107): every accepted sign-up answers with `auth.register.sent` (JSON `message`, or a `success` toast after the redirect to the done page, the login page by default), whether the email was new or not, and the account is finished through the emailed link (phone forms answer as D109 instead). `access/account-enumeration` pins them.

**Phone accounts (D109).** An application may name accounts by phone: the `auth.login`, `auth.register` and `auth.forgot` forms then carry a `phone` field (`type: "phone"`, `autocomplete: "tel"`) in place of `email`, never both, and every message that D26, D27, D76, D106 and D107 put under `email` goes under `phone`. Sign-in by code (an `auth.login` without a password, on its own endpoint), a phone sign-up and a phone reset request all answer like a code request: `auth.otp.sent`, redirecting to the code page (`auth.otp`, or `auth.reset` with `code` and a new password for a reset). A code page has a `code` input with `autocomplete: "one-time-code"`, never echoed, and no `phone` or `email` field; a phone sign-up asks for no password, its code page does. An email sign-up may still carry a contact `phone`. A bad code is `auth.otp.invalid` under `code`, the same for every number; messages on a code page go under `code`. The code rules, the sending limits, number changes and the transport are in D109.

**Submit method.** Preset forms have no `model`, so there is no `PUT {endpoint}/{key}` (for a form with a model that target is exactly `endpoint + "/" + encodeURIComponent(String(model.key))` and must be a `localHref`, D25): every preset posts `{values}` to its endpoint with `POST`. That includes `profile.edit`, which updates the signed-in actor's own profile at `POST /_xk/profile`; the backend implements `POST` there (`auth/valid/profile-edit.json`). `submit.method: "put"` still validates for compatibility, but backends need not accept it on preset endpoints.

**Field labels.** A field without `label` (or with a blank one, D51) on a preset form is labelled from the dictionaries, first match wins. This table is the complete list of dictionary rows that label a field (D29, D51); implementations copy it from here:

| Field | Key |
| --- | --- |
| a password input (`type: "text"`, `inputType: "password"`) with `autocomplete: "new-password"` (`auth.register`, `auth.reset`, `profile.password`) | `ui.password.new` |
| the password input named `current_password` (the single canonical name; an input named `currentPassword` is not a match). The field MUST send `autocomplete: "current-password"` (D51; `check:schema` since D112) | `ui.password.current` |
| the confirmation input of a field with `confirmation: true` | `ui.password.confirm` |
| any other field, when the key exists: in the shared dictionaries `code`, `email`, `name`, `password`, `phone`, `recovery_code`, `remember`, `remember_device`; or a row the server sends in `xk.i18n` for that page | `auth.field.<name>` |

A `title` or `label` on the wire is server-localized text and always wins.

**Two-factor (D76).** On `auth.twofactor`, when the form has both `code` and `recovery_code`, the renderer shows one at a time, starting with `code`, with a toggle link (`auth.twofactor.use_recovery` / `auth.twofactor.use_code`), and sends the hidden one as `""`. On `profile.twofactor` the renderer shows the status from `twoFactor`, the form's re-authentication fields and one button per listed action; the setup step (QR code drawn locally from `otpauthUri`, the setup key, a `code` input) and the one-time recovery-codes dialog follow D76 item 3, and the page reloads after the dialog closes or after `disable`.

**External providers (D215).** On `auth.login`, `providers` are buttons below the form after a divider (`auth.login.or`), in order, each a plain link with a full document load and `rel="nofollow"` (never an Inertia visit), with the built-in brand mark for `google` and `telegram` and otherwise `icon` or a generic sign-in mark; the accessible name is `label`. On `profile.social` the renderer lists `social.providers` with their status (`account` and `auth.profile.social.linked_at`, or `auth.profile.social.not_linked`), the form's re-authentication fields and one button per listed action; `link` answers `{redirect}`, which the renderer opens with a full document load, and `unlink` (after `auth.profile.social.unlink_confirm`) answers `{status: "unlinked"}`, after which it reloads the page with a full Inertia visit.

**MCP consent and access (D241, D242).** On `auth.consent` the renderer shows the client name with the verified or unverified mark (`auth.consent.verified`, `.unverified`), `clientHost`, the account (`auth.consent.as`), the redirect host in large type (`auth.consent.redirect`), `auth.consent.started` always and `auth.consent.loopback` when `loopbackOnly`, the levels as a radio under `auth.consent.level` with their descriptions (`auth.consent.level.*`; a level with `allowed: false` disabled with `auth.consent.level_unavailable`), `auth.consent.lifetime` for the chosen level from `grantDays`, and the re-authentication field only while the chosen level is in `reauth` (`auth.consent.reauth`). Approve and deny post the decision; the answer's `redirect` is opened with `window.location.assign`, and a `409` reloads the page. On `profile.mcp` the renderer shows the "How to connect" block (`auth.profile.mcp.how_to_connect`, `.url`) with `mcpUrl` and a copy button, the tokens table (`.name`, `.level` with `.level.read|write|full` badges, `.prefix`, `.created`, `.last_used` or `.never_used`, `.expires`) and the connections list (`auth.consent.client_host`, `.verified` or `.unverified`), with `.empty_tokens` and `.empty_connections` and one button per listed action (`.change_level`, `.revoke`), `.limit` when the token limit is reached, and the create dialog (name, level up to `maxLevel`, days up to `limits.maxDays`); the re-authentication field is asked for create and for a raise. A `secret` in an answer is shown in a dialog that stays until closed, with a copy button and `auth.profile.mcp.secret_once` (`.secret_rotated` after a raise), never in a toast, history state or URL; the page reloads after it closes, and after a lower level or `revoke` (asked first with `auth.profile.mcp.revoke_confirm`, then a `success` toast `.revoked`). Before navigating to a consent `redirect` the renderer checks its scheme (`https:`, or `http:` on a loopback host) and uses `window.location.replace`; on a `409` it shows `auth.consent.expired` and reloads.

**Application fields (D29).** A field the server adds to a preset form (§8.6), such as `first_name` on `profile.edit`, that none of the rows above labels (not one of the `ui.password.*` inputs, and no `auth.field.<name>` key) MUST carry `label` (`auth/valid/profile-edit-application-field.json`). A whitespace-only `label` counts as none; a server may also label it with its own `auth.field.<name>` row in `xk.i18n` (`label` is RECOMMENDED). Hidden inputs, `visible: false` fields and fields not sent to the actor need no label. A renderer that receives one without a label falls back to the field name (it may humanize it, not locale-aware: `_`, `.` and `-` become spaces and the first letter is upper-cased, so `first_name` → "First name") and MAY warn in development for any form with a `preset` (D51).

**Remember-me (D31).** `remember` is optional in `auth.login`: a login form without the field and without its value conforms (`auth/valid/login-without-remember.json`). When present it is a `type: "boolean"` field with a boolean value.

**Autocomplete.** The sign-up email is the account name, so `auth/valid/register.json` uses `autocomplete: "username"` on it, as login and reset do; password managers pair `username` with `new-password`. Servers send `autocomplete: "current-password"` on the password input named `current_password` (D51, checked since D112); a renderer MAY still set it for payloads from older servers. Label rows match the value on the wire.

The fixtures `auth/valid/{register,forgot,reset,verify,profile-edit}.json` carry no `title` and no `submit.label`, so they exercise the dictionary path; `auth/valid/login.json` carries both, plus both `links`.

# Dashboards and detail pages

Detail pages, blocks and stats, charts, list and progress widgets, widgets in the page URL.

## Detail pages, blocks and stats (D54–D56, D77)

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

## Charts (D78)

Ten chart kinds as dashboard widgets (and detail page widgets), data only: labels, series and
figures, no formatting code, markup or CSS. `Widget::line`, `area`, `bar`, `bar_horizontal`,
`radar`, `pie`, `donut`, `funnel`, `scatter` and `gauge` take a title (the accessible name) and
a `ChartData`; `Widget::lazy_chart(id, title, kind, url)` loads it from `/_xk/` and
`.refresh_every(Duration::from_secs(60))` keeps it live.

A refreshed chart or lazy stat must not keep an unattended session alive (D78 item 7, D110),
and laravel-rust
writes the session back on every request (gap 19). Add `IdleTimeout` to the `web` group, after
Inertia's middleware: it keeps its own last-activity mark and signs the session out once it is
older than the window. List every refreshed widget URL in
`passive_paths` (`GET /_xk/notifications` and `GET /_xk/session` are passive already, D244;
another protocol prefix is set with `.protocol_prefix(..)`): requests there never move the mark, whatever they answer (a failing refresh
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

**Warning before the end (D244).** Send `xk.session` on signed-in `app` pages with
`SharedProps::session(idle.session_settings()?)` (the same `IdleTimeout`, so the renderer and the
server agree on the window; 15 minutes to 24 hours, `.warn_before(..)` 30 to 600 seconds, the
renderer's default 120) and route the session endpoint behind `IdleTimeout`:

```rust,ignore
route.get("/_xk/session", xitekit_laravel_rust::session_status);
route.post("/_xk/session", xitekit_laravel_rust::session_keep_alive);
```

`GET` answers `{remaining}` without moving the window; `POST` (CSRF, only on the user's "stay
signed in") moves it. Both answer `401` once the session ended, and `404` without `IdleTimeout`
in front. A last-activity mark up to `clock_tolerance` (default one minute) in the future counts
as now (XIT-551), so another replica's clock a little ahead does not sign anyone out; further
ahead still ends the session.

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

## List and progress widgets (D119)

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

## Widgets in the page URL (D72)

`TableFeatures::history()` keeps a lazy table widget's state in the page URL under `{id}[`
(`orders[filter][status]=paid`), so a reload or a shared link restores it. Only lazy widgets
take it, and the widget id may not be `filter`, `search`, `sort`, `page` or `strict`. Page
handlers ignore the namespaced parameters; `page_url` and `landing` keep the page query as sent
(a bracket may come back percent-encoded, which decodes to the same pair). It puts filter
values and search terms in the address bar, history and access logs, so use it only where the
page needs it. `xitekit_core::widget_query::{read, write, serialize}` implement the mapping
(the spec's vectors, including `&`, `=`, `#`, `%` and `+` inside names and values) for links
built on the server.

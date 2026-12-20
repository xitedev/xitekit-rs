# Detail pages

Contract for `kind: "detail"` (`schema/detail.schema.json`), added in `0.4.0-alpha.0` by D54 (`docs/decisions.md`). A detail page shows one record, read-only: labelled values in sections, the record's commands, and related lists and figures as dashboard widgets; or, since D77, the same built from typed blocks (fields, stats, tables, media, activity, application components) with a header status and key facts. Fixtures: `fixtures/detail/`, `fixtures/page/valid/detail.json`, `fixtures/page/valid/detail-command-error.json`.

It replaces two workarounds: a dashboard that embeds a one-row table, and a form whose fields are all `readonly`. Neither is the canonical shape of a record page.

## The page

A detail page is a page payload like `form`, `table` and `dashboard`, carried by the `Xitekit` Inertia component (D16): props `schema` (this payload), `xk`, `errors`, and no `data` (`data` exists only on table pages; `page/invalid/detail-with-data.json`).

```json
{
  "$v": 1,
  "kind": "detail",
  "id": "admin.items.show",
  "title": "Alpha Widget",
  "endpoint": "/_xk/items/12",
  "model": { "key": 12, "updatedAt": "2026-12-01T09:00:00Z" },
  "back": { "href": "/items" },
  "sections": [
    { "id": "main", "title": "Item", "columns": 2, "items": [
      { "name": "status", "label": "Status", "value": { "v": "draft", "text": "Draft", "color": "gray" } },
      { "name": "phone", "label": "Phone", "value": { "v": "•••• •• 4567", "masked": true } }
    ] }
  ],
  "buttons": [
    { "key": "edit", "scope": "global", "kind": "link", "title": "Edit", "href": "/items/12/edit" },
    { "key": "archive", "scope": "global", "kind": "action", "title": "Archive", "confirm": { "message": "Archive this item?", "danger": true } }
  ],
  "widgets": [
    { "type": "table", "id": "orders", "title": "Orders", "url": "/_xk/items/12/widgets/orders" }
  ]
}
```

| Key | Required | Meaning |
| --- | --- | --- |
| `$v` | yes | `1` |
| `kind` | yes | `"detail"` |
| `id` | yes | identifier of the page (not of the record), e.g. `admin.items.show` |
| `title` | yes | server-localized plain text, not empty; usually the record's label |
| `description` | no | plain text |
| `endpoint` | yes | the record's protocol endpoint (`common.schema.json#/$defs/endpoint`), e.g. `/_xk/items/12` |
| `model` | yes | `{key, updatedAt?}`: the record key and its version when the page was built |
| `back` | no | `{href}`, a same-origin `localHref` (D68), as on a form page |
| `breadcrumbs` | no | as on a form page |
| `status` | no | D77: the record's status as a badge `{text, color?}` under the title |
| `meta` | no | D77: 1 to 6 key facts under the title, as items `{name, label, value}` (no `span`); left out when the actor may see none |
| `sections` | one of `sections` / `blocks` | sections in display order, already filtered for the actor; may be empty |
| `blocks` | one of `sections` / `blocks` | D77: typed blocks in display order (see "Blocks"); never together with `sections` or `widgets` |
| `buttons` | no | the record's commands, see below |
| `grid` | no | `{cols}` for `widgets` or `blocks`, as on a dashboard |
| `widgets` | no | dashboard widgets (stats and tables) below the sections |

Every object is closed for producers; a renderer ignores unknown keys outside commands and shows an unknown block type as unsupported (D115). Texts are server-localized plain text, rendered escaped.

## Sections and values

A section is `{id, title?, description?, columns?, items}`. Sections do not nest. `columns` (1–4) is the number of label/value columns on wide screens; the renderer picks without it and may use one column on narrow screens. An item is `{name, label, value, span?}`; `span` (at most `columns`) lets a long value cover several columns.

**Values are cells.** `value` is `table-data.schema.json#/$defs/cell`, the shape of a table cell: `v`, `text`, `format`, `formatted`, `href`, `color`, `icon`, `items`, `media`, … The renderer formats it with the component it uses for table cells, so a value looks the same on the list and on the record. An empty value is `{v: null}`; the renderer shows its empty-cell placeholder.

**Hidden and masked values.** A value the actor may not see is absent: the item is left out, and a section left with no item is left out (§6a.2; `items` has at least one entry). A masked value is a masked cell: `{v: mask, masked: true}` plus at most `class`, `color` and `icon`, with every key that could carry the raw value rejected (B1, Q3; `detail/invalid/item-masked-with-{text,href}.json`). The actor reveals it with `POST {endpoint}/reveal` and the body `{key: model.key, column: item name}` (`reveal.schema.json`, D25), answered and audited exactly as a table reveal: out of scope is 404, without the reveal right 403.

**Names.** Section `id`s are unique on the page, and item `name`s are unique across all sections, `fields` blocks and `meta`, because the name is the reveal `column`. `check:schema` checks both, and that an item `span` does not exceed its section's `columns` (`scripts/lib.mjs`, `detailProblems`).

## Commands

`buttons` holds `command.schema.json` commands with `scope: "global"` and `kind` `link`, `modal` or `action`; `row` and `bulk` are invalid on a detail page (`detail/invalid/button-{row,bulk}-scope.json`). The page's `endpoint` names the record, so a command needs no row key:

- **`action`**: `POST endpoint + "/buttons/" + encodeURIComponent(key)` (D25) with `command.schema.json#/$defs/globalButtonRequest`, `{}` or `{return}` (D39). The server resolves the record from the endpoint, loads it through the actor's scope (404 outside it) and re-checks the command's ability. The answers are D40's with "the table page" read as "the detail page": an Inertia visit gets `303` to the detail page (or to the handler's `redirect`, for example the list after a delete), a refusal the user must read comes back in `props.errors` under the command `key` (`page/valid/detail-command-error.json`), and a plain-JSON client gets `buttonResponse`, 422, 409 or 429. A renderer sends the detail page's `url` as `return`; the server accepts it only when its path is the detail page's path.
- **`link`**: navigates to its `href` (`localHref`). Editing is a link to the form page, or a `modal` command.
- **`modal`**: opens the form in `modal` (`formRef`), loaded with `key` = `model.key` (none when the ref has `keyless: true`: an owner-scoped create form, no `model`, whose `endpoint` names this record, D95) and refreshed with a full reload of the page after a save (D59). An edit form has its own `model` with `updatedAt` (or `version`, D67), which is the lock token of the save (Q22); the detail `model` gets no `version`; `model.updatedAt` of the detail page is informational.

Command `key`s are unique in `buttons` (D39; `check:schema` checks it, D68). `can` is not used on a detail page: a command the actor may not run is absent.

## Widgets

`widgets` holds dashboard widgets (`dashboard.schema.json#/$defs/widget`) with every dashboard rule: stats (including the value types of D55 and lazy stats of D56, live with `refreshMs` by D110), embedded and lazy table widgets for relations (each with a table id of its own, D17), `span` within `grid.cols` (12 without `grid`; without `span` the default of D62), ids unique, a widget the actor may not see absent. Actions of a widget table are plain JSON calls (D40). Lazy URLs are under `/_xk/`; the fixtures put them below the record's endpoint (`/_xk/items/12/widgets/orders`), and the server re-checks access on each call. Several interactive related tables go here as lazy widgets; with `features.history` each keeps its filters, search, sort and page in the page URL under its widget id (D72, `docs/dashboard.md`).

## Blocks (D77)

A record page assembled from standard reusable blocks instead of sections plus widgets. A page carries either `sections` (with optional `widgets`) or `blocks`, never both (`detail/invalid/blocks-with-{sections,widgets}.json`). Blocks flow in order on the grid (`grid.cols`, 12 without it) by `span`, several per row on wide screens and one per row on phones. Without `span` a `stat` block covers `ceil(cols / 4)` columns (D62) and every other block the full row.

| `type` | Shape | Notes |
| --- | --- | --- |
| `fields` | `{id, title?, description?, span?, columns?, items}` | a section as a block; same items, reveal and name rules |
| `stat` | a dashboard stat widget | D55 value types, D56 lazy stats, D110 live refresh |
| `table` | a dashboard table widget | embedded or lazy, `features`, D72 `history`, D92 `reorder` |
| `chart` | a dashboard chart widget (D78) | eleven chart kinds (`waterfall`, D228), embedded or lazy, optional live refresh; an embedded chart with no data is left out (a lazy one shows `ui.chart.empty`) |
| `media` | `{id, title?, description?, span?, items}` | 1 to 100 `common.schema.json#/$defs/media`; raster images inline, other files as download links |
| `activity` | `{id, title?, description?, span?, items, href?, url?, cursor?}` | 1 to 100 entries `{at, text, actor?, icon?, color?}`, plain text; `href` (a `localHref`) is the "show all" link, `ui.detail.activity_all`; `url` with `cursor` loads older entries (`activityPage`, "load more" `ui.detail.activity_more`, D99) |
| `component` | `{id, title?, description?, span?, component, props?}` | an application block registered in the renderer (`registerBlock`), JSON props filtered for the actor (nothing masked or hidden, no secret, handle or token); a renderer without the component leaves the whole block out |
| `flow` (D228) | `{id, title, description?, span?, direction?, height?, lanes?, nodes, edges?}` | a graph of steps laid out by the renderer: 1 to 200 nodes `{id, lane?, title, icon?, badges?, values?, state?, href? \| drawer?}`, up to 20 lanes `{id, title}`, up to 400 directed edges `{from, to, label?, state?}`; text only; `state` `normal`, `changed`, `added`, `removed` for a diff view; `href` a same-origin page, `drawer` `{title?, rows}` opens a side panel |

**Older activity entries (D99).** With `url` and `cursor` the renderer shows "load more" (`ui.detail.activity_more`) and sends `GET {url}?cursor=…` as plain JSON (`X-Xitekit: 1`), one request at a time; the answer `activityPage` `{items, cursor}` is appended and its `cursor` replaces the old one (`null` removes the button). The server re-authorizes the record and the block on every call, filters entries as embedded ones before cutting the page and answers a missing or bad cursor with an empty last page; the renderer drops answers that started before a page visit or a user change; on `403`/`404` the renderer discards the block's entries and shows the forbidden or not-found state, on `401`/`419` it discards them and hands over to session expiry; at most 1000 entries per block.

Block ids are unique across all blocks, stat, table and chart blocks included; table ids are unique; item names are unique across `meta` and every `fields` block; every `span` is at most `grid.cols`; an item `span` is at most its block's `columns`; media ids are unique within a media block; in a `flow` block node and lane ids are unique, every node names a sent lane (all or none have one), and edges join two different nodes, at most once per direction (`check:schema`, `detailProblems`).

**Flow blocks (D228).** The renderer lays the graph out itself (`direction` `right`, the default, or `down`; lanes as bands in the order sent), draws it without a third-party origin, inline script, worker or `eval`, and never renders server text as markup; `title` is its accessible name. Every node is focusable by keyboard; a node with `href` is a link (an Inertia visit), one with `drawer` opens a side panel of its rows, one at a time (a dialog: focus moves in, Escape or `ui.flow.close` closes it and returns focus). Pan and zoom, if offered, also work by buttons and keys and never take over page scrolling; on narrow screens the graph scrolls in its box; motion respects reduced motion. `state` is shown by more than color (`ui.flow.state.changed`, `ui.flow.state.added`, `ui.flow.state.removed`), and a `removed` node or edge stays visible, struck through. The same content is offered as a list (`ui.flow.show_list` / `ui.flow.show_graph`): nodes in the order sent, grouped by lane in the order of `lanes`, each with its values, badges, state and outgoing edges. Values are server-formatted text; the block carries nothing the actor may not see, and a hidden node is absent with its edges, its neighbours not joined in its place. At most 1000 drawer rows per block.

**Header.** `status` (a badge) and `meta` (up to 6 items) show under the title in both layouts. A masked `meta` value is revealed like any item.

**Access.** A block the actor may not see is absent (no placeholder, no access key), and a block with nothing to show is left out (`items` has at least one entry). Activity entries are filtered like values: an entry about something outside the actor's scope is absent, an entry's `text` and `actor` never contain a value hidden from or masked for the actor (such an entry is absent or names the field only), and `actor` is display text only. D62 defaults and D72 id rules (reserved ids, the `history` namespace) apply to `stat` and `table` blocks as to widgets. Media URLs are checked or signed (`docs/security.md`). Example: `detail/valid/blocks.json`.

## Access

The page URL (`/items/12`) loads the record through the actor's scope. A record outside the scope is `404`, never `403` (§6a.2): to an Inertia visit the server answers its framework's 404 page, so a record that exists elsewhere is indistinguishable from a missing one. A record the actor may see but not a part of it lacks that part (items, sections, blocks, `meta` items, `status`, commands, widgets), with no placeholder and no access key on the wire.

## Relation to `form` and `table`

- The **list** is a table page; a row link (`rows[].links`, a `link` command) leads to the detail page.
- The **edit** page is a form with the same `model.key`; the detail page links to it or opens it as a modal.
- A modal "view" of a record (a detail payload in a modal) is not defined in this version; open a detail page instead.

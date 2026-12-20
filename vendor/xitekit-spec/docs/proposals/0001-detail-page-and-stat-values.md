# Proposal 0001: a detail page kind and richer stat values

**Status: implemented in 0.4.0-alpha.0 by D54 (detail page, `docs/detail.md`), D55 (stat value types) and D56 (lazy stats) in `docs/decisions.md`, which answer the open choices below. Kept as the record of the proposal; where it differs, the decisions and the schemas win.**

~~Status: proposal, not part of the contract. No schema, fixture or type exists for anything below.~~ It records D49 (`docs/decisions.md`), which answers question INT-c with a proposal instead of a decision: the change is too large for 0.3.0-alpha.2 (a new page kind, a new stat value model, renderer and backend work). Items 6, 20 and 21 of the numbered "Still open" list in `docs/decisions.md` track it (open questions 6, 20 and 21 of 0.3.0-alpha.2, not the `Q`-numbered questions of 0.1.0-alpha.1).

## 1. A page `kind: "detail"` for one record

Today a record is shown either as a table row or as a form with `readonly` fields. Neither fits a read-only record page with related lists and commands.

**On the wire (sketch).** A new page payload next to `form`, `table` and `dashboard`, carried by the Xitekit page (D16) like every other kind:

```jsonc
{
  "$v": 1, "kind": "detail", "id": "admin.items.show",
  "title": "Alpha Widget",
  "back": { "href": "/items" },
  "model": { "key": 12, "updatedAt": "2026-12-01T09:00:00Z" },
  "sections": [
    { "id": "main", "title": "Item", "items": [
      { "name": "status", "label": "Status", "value": { "v": "draft", "text": "Draft", "color": "gray" } },
      { "name": "phone", "label": "Phone", "value": { "v": "•••• •• 4567", "masked": true } }
    ] }
  ],
  "buttons": [ /* command.schema.json; see "Commands" below */ ],
  "widgets": [ /* dashboard table widgets for relations, D14/D17 */ ]
}
```

- **Values** reuse the cell shape of `table-data.schema.json` (`v`, `text`, `format`, `formatted`, `href`, `color`, …), so one renderer component formats both. A hidden value is absent (§6a.2); a masked value is `{v: mask, masked: true}` with the B1/Q3 restrictions; reveal uses the existing `POST {endpoint}/reveal`.
- **Commands** reuse `command.schema.json` and the existing request shapes; which one is an open choice. (a) The record's commands are `scope: "row"` commands on the endpoint of the resource's table, posted to `POST {endpoint}/buttons/{key}` with `buttonRequest` `{rowKey}`, `rowKey` = `model.key` (D25, D40). (b) The detail page has its own `endpoint` that already names the record (`/_xk/items/12`), and its commands are `scope: "global"` commands posted with `globalButtonRequest` `{}` (D39). A global command never carries the record key in its body: D39's body is `{return?}`, and a `rowKey` is used only to select a row command when one of that key exists (otherwise it is ignored and the global command runs).
- **Relations** are embedded or lazy table widgets of the dashboard model (D14), each with its own table id (D17) and `features`.
- **`back`** is a display link (`href`, D46).
- **`model.updatedAt`** is the optimistic-lock token (Q22), so an edit opened from the page can detect a conflict.
- **Access.** A record outside the actor's scope is 404, never 403 (§6a.2); a record the actor may see but not a section of it simply lacks that section.
- **Transport.** Inertia `schema` (structure and values) like a form page; a later split into `schema` + `data` (as D16 does for tables) is possible if values must reload without the structure.

**Open choices.** Whether sections may nest; whether a value may carry an inline edit (or edits always open a form); how a detail page and a modal "view" share one payload; whether `widgets` may contain stats.

**Risks.** A second way to render a record next to readonly forms; value formatting must stay identical to table cells or two renderers diverge.

## 2. Stat values beyond number and money

Dashboard `stat.value` (D14, D19) is a safe integer, a canonical decimal string or money. Cards that show a date, a status or a short text cannot be expressed.

**First priority: `date` and `datetime`.** The use case that comes up first is the "most recent record" card (last order, last sign-in, last import). `date` is `YYYY-MM-DD`; `datetime` is an RFC 3339 UTC instant with `Z` (Q5). The server sends no pre-formatted text: the client formats the value in the display locale (and, for `datetime`, the display time zone), like a date cell. A card with no record yet has no value to show; whether that is `value: null` or an absent widget is an open choice. The other variants can follow in a later stage.

**Sketch.** New `stat` variants discriminated by a `valueType` key, while a stat without it keeps today's meaning, so every current stat stays valid:

| `valueType` | `value` | Notes |
| --- | --- | --- |
| absent (today) | safe integer, decimal string, money | D19 and the money rules unchanged |
| `text` | `plainText`, not empty | no `delta` |
| `date` / `datetime` (first) | `YYYY-MM-DD` / RFC 3339 UTC `Z` instant (Q5) | formatted by the client in the display locale; `delta` in days or seconds? (open) |
| `badge` | `{label, color}` | `color` from the existing color tokens |
| `link` | `{label, href}` | `href` is `localHref` only (as D21 for notifications) |

Masking rules stay: a stat the actor would see only masked is absent.

**Open choices.** The discriminator name (`valueType` or a new widget `type`); whether `delta` exists for non-numeric values; whether a `link` stat duplicates the card `href`.

## 3. A lazy stat

Today only table widgets are lazy (`url`, D14). A heavy single aggregate (a sum over a large table, a figure from another service) must be computed before the page is sent, or be disguised as a one-row table widget.

**Sketch.** A `stat` widget may carry `url` instead of `value`:

- `url` is a `dashboard.schema.json#/$defs/widgetUrl` (a same-origin path under `/_xk/`, D14), loaded by the same lazy `GET` as a table widget: plain JSON, `Accept: application/json` and `X-Xitekit: 1` (D24), credentials included, no `X-Inertia`.
- The answer is exactly the stat's value part, `{value, delta?}` (value-only, D19 safe integers, decimal strings and the money rules), nothing else. The structure (`id`, `label`, `icon`, `href`, `span`) stays in the page payload.
- The same actor scoping and the same answers as a table widget: 400 without `X-Xitekit: 1`, 403 or 404 with an empty body or `errorBody`, 401/419 to the session-expiry handling.
- The client shows a skeleton in the card until the answer arrives; a failure shows the widget's error state, never a page error. No polling: refresh stays open question 5.

**Open choices.** Does a lazy stat carry its `label` and `icon` eagerly (proposed: yes, only the value is lazy)? What is `value` while loading (absent, so `value` and `url` are mutually exclusive)? May the answer be cached (`ETag`, `Cache-Control: private, max-age`)? May several lazy stats share one request? Does a lazy stat take the `date`/`datetime` variants of section 2?

## 4. Not a change: a fixed sort for a lazy table widget

A lazy table widget that must always show, say, the newest rows first needs no spec change. `table.sort.default` already exists, and with `features.sort` off (or no `features`) the server serves the table's default sort and ignores any `sort` parameter as `disabled` (`docs/dashboard.md`, "Features"). How an application declares that default for a widget table is a matter of the backend's API.

## 5. Next steps

- A separate stage after 0.3.0, with owner decisions for each open choice above; the `date`/`datetime` stat and the lazy stat first.
- Adding a page kind is new optional schema surface; if `page.schema.json` must list `detail` in `props.schema`, the release is `0.4.0-alpha.0`. New stat variants and a lazy stat are additive (new optional keys and `oneOf` branches that leave today's stats valid).
- A backend needs a record builder (scope, visibility, masks, commands, relation widgets) and the reveal and command endpoints it already has, plus a lazy stat endpoint; a renderer needs a detail view built from the cell renderer and the dashboard grid, and a stat card with skeleton and error states.
- Fixtures first: a valid detail page per actor in an access case (hidden and masked values, a record outside the scope answering 404), a lazy stat step in `access/dashboard-widgets`, then the schemas.

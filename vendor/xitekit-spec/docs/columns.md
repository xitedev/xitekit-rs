# Column primitives and legacy presets

`schema/column.schema.json` has ten primitives (§2.2): `text`, `badge`, `relation`, `media`, `link`, `stack`, `actions`, `checkbox`, `drag_handle`, `component`. Older column names from the PHP packages are **presets**: a backend may accept them in its DSL, but the wire always carries the primitive below. No preset name appears in a schema payload.

Common keys on every primitive: `name`, `title`, `titleIcon`, `sortable` (bool or sort path), `filterable`, `searchable`, `width`, `class`, `center`, `noWrap`, `bold`, `small`, `decorations[]`, and the sensitivity keys `masked`, `mask`, `revealable`, `dependsOnSensitive` (§6a).

| Legacy preset | Wire primitive | Preset keys become |
| --- | --- | --- |
| ActionColumn | `actions` | none; row commands come from `buttons.row`, per-row visibility from `rows[].buttons` |
| BadgeColumn | `badge` | `small` (common key) |
| BatchUuidColumn | `text`, `format: "uuid"` | `icon` and `copy` are decorations; `showValue: false` means the server sends a short `cell.text` instead of the full id |
| BelongsToColumn | `relation` | `icon`, `modal`; `copy` is a decoration; the quick filter is the `quick_filter` decoration |
| BooleanColumn | `text`, `format: "boolean"` | none |
| ButtonColumn | `link`, `appearance: "button"` | `style` is `color`, `outline`, `modal` |
| CheckboxColumn | `checkbox` | none |
| DateTimeColumn | `text`, `format: "datetime"` | `format` is `formatOptions.pattern` (CLDR pattern, not PHP `d.m.Y`) |
| EnumColumn | `badge` or `text` with `format: "enum"` | label in `cell.text`, color in `cell.color` |
| FileDownloadColumn | `media`, `display: "file"` | `collection` |
| GalleryColumn | `media`, `display: "gallery"` | `collection`, `thumbnail`, `count` |
| HasManyColumn | `relation`, `many: true` | `limit`; per-row link in `cell.href` or `cell.items[].href` |
| HasManyCountColumn | `relation`, `many: true`, `count: true` | per-row link in `cell.href` |
| IdColumn | `text`, `format: "id"` | `showRoute` becomes the per-row `cell.href` |
| ImageColumn | `media`, `display: "image"` | `thumbnail`, `innerClass` |
| LinkColumn | `link` | `target` |
| MoneyColumn | `text`, `format: "money"` | `formatOptions.hideSymbol`, `hideZero`, `showSign`; cell `v` is `{amount, currency}` and `formatted` is always present |
| PhoneColumn | `text`, `format: "phone"` | `formatOptions.asLink`; `copy` is a decoration; cell `v` is `{number, country}` |
| SortableColumn | `drag_handle` | none |
| StackColumn | `stack` | `columns[]`, `asRow`; `center` is a common key |
| StateColumn | `badge` | `paintOverText`, `hideText` |
| TextColumn | `text` | none (`format` defaults to `plain`) |
| ViewColumn | `component` | `component` (registered client name), `props` (JSON only) |

Interactions (D90): badge and relation `variant` (`soft`, `solid`, `outline`, `subtle`, `dot`), many-relation `display` (`chips`, `text`), stack children, relation and counter links to the related table filtered by this record, and click to filter through the `quick_filter` decoration and `cell.filter`.

Removed: the `html` type (§8.2). Arbitrary markup is only possible through `component`.

## Cells

A cell is JSON, never HTML (`schema/table-data.schema.json#/$defs/cell`). The server sends `v` (raw value) and any of `text`, `formatted`, `href`, `color`, `icon`, `tooltip`, `popover`, `copy`, `filter`, `highlight`, `items`, `more`, `media`, `props`. A masked cell is `{v: mask, masked: true}` plus, at most, `class`, `color` and `icon`. Every other key is rejected by the schema, because each of them could carry or rebuild the raw value: `formatted`, `text`, `format`, `href`, `tooltip`, `popover`, `copy`, `filter`, `highlight`, `items`, `more`, `media`, `props`, `id`.

A masked column (`masked: true`) is never `sortable`, `filterable` or `searchable`, and it must not declare the `copy`, `link` or `quick_filter` decorations. `tooltip`, `popover`, `icon`, `prefix` and `suffix` stay allowed; their per-row content would live in the cell, where the allowlist above already rejects it.

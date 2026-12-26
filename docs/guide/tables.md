# Tables

Filters and the table query, column types, reorder, selection, bulk actions and reveal, relation loading, external search engines.

## Table filters and the table query

A table declares its filters (`filter.schema.json`) with `Table::filter`, and a column that a
filter applies to says so with `.filterable()` (the filter has the column's name) or
`.filterable_by("name")`:

```rust
let table = Table::new("items")
    .endpoint("/_xk/table/items")
    .column(Column::badge("status").title("Status").filterable())
    .column(Column::text("price").title("Price").filterable())
    .filter(Filter::select("status").option("active", "Active").option("draft", "Draft").multiple())
    .filter(Filter::number_range("price"))
    .filter(Filter::date_range("updatedAt"))
    .filter(Filter::boolean("archived"))
    .filter(Filter::async_select("owner", "owners").searchable())
    .per_page_options([10, 25, 50]);
```

Every filter type of the spec has a constructor (`text`, `number`, `boolean`, `select`,
`async_select`, `date`, `date_range`, `number_range`), with `title`, `placeholder`, `options` /
`option`, `multiple` (state `list`, strategy `in`), `state`, `strategy`, `size`, `searchable`,
`nullable`, `fill_on_create`, `source`, `reset_on_change` and `default_value`. Filters are
checked both ways like columns: a range type is state `range` and never `multiple`, an
`async_select` names its options source, option values are strings, safe integers or booleans,
names are unique, and a masked column cannot carry a filter. A filter gated off with
`.can(..)` / `.visible_if(..)`, or named after a hidden column, is absent from the schema, from
`meta.filters`, from every column's `filterable` and from the other filters' `resetOnChange`.
An `async_select` filter adds its options target (`{endpoint}/options/{name}`) to the D25 checks.
`per_page_options` (or `Table::pagination(Pagination::new(25).options([..]))`) sets
`perPageOptions`.

`TableQuery::parse(&table, raw_query)` reads the renderer's query string (Spatie style) against
the table **as the actor sees it** (call it after `authorize`), with `table_query(&request,
&table)?` as the laravel-rust helper:

- `page` (1 or more), `perPage` (a size the table offers; another one falls back to the
  table's size and is reported as `not_allowed` with its value, and on a table without
  `perPageOptions` every `perPage` is `disabled`, D42), `sort=-a,b` (sortable
  visible columns only, else the table's default sort), `search=`, `search[field]=` (the
  table's search allowlist), `strict=1` (when the table offers the toggle; strict searches
  root fields only, so a relation key such as `search[brand.name]` is then dropped as
  `disabled`, spec S5);
- `filter[x]=v`, `filter[x][]=a&filter[x][]=b` (a `multiple` filter), `filter[x][from]=` /
  `filter[x][to]=` (ranges), a boolean filter's value (D32: without `options` exactly `1` or
  `0`, any other value such as `true`, `yes`, `2`, a list or a range a `422` on `filter.x`; with
  `options`, one of their values, anything else the same `422`; always one value, as the
  renderer sends it; the applied state in `meta.filters` is `true` / `false`, D38; `0` matches
  false only, never NULL, also on a `nullable` filter, D35), typed per filter
  (`FilterInput`: text, a decimal number (an integral one must be a safe integer, |n| <=
  2^53 − 1, D19), a `Date`, the matching option value, lists, ranges). No wire value stands for NULL on
  any filter type (D61): `nullable` adds no value, so the `exact`, `prefix`, `in` and `range`
  strategies never match NULL; a "not set" choice is a declared option (`none`) with
  `strategy: "custom"`, which the application's scope turns into `IS NULL`;
- everything it does not apply goes to `ignored` (`meta.ignored`) with the spec's reason
  (Q13): `unknown` (no such column or filter, a hidden one, the legacy `filter=a:1;b:2`; a
  hidden filter named by a key of a visible column, its name or its `filterable_by` key, gets
  that key's `not_allowed`, as without the filter),
  `masked`, `not_allowed` (a visible column that is not sortable / searchable / filterable),
  `disabled` (a control the table does not offer; it does not depend on the key, so a hidden
  key keeps it too);
- a filter's **`default`** (`Filter::default_value`) is applied when the query has no
  `filter[x]` parameter of any shape, and reported in `meta.filters`; a blank `filter[x]=` (or
  `filter[x][]=`, `filter[x][from]=&filter[x][to]=`) clears it (D36). A widget applies it only
  with `features.filters` on; a gated filter has none. The default must be a valid value of
  its filter, exactly as typed (`3`, not `"3"`, for an integer option): a table with an
  invalid one fails to serialize, so it is never sent;
- an **invalid filter value** (`InvalidFilters`, spec S9) has the Q7 keys `filter.x`,
  `filter.x.from`, `filter.x.to` (and `filter.x` for an inverted range), never a silent drop.
  The answer follows the client (D48): `table_query(&request, &table)?` answers a plain-JSON
  client (`X-Xitekit: 1`) with `422` (register `table_query_errors(errors)` for the
  validation-error body), and gives an Inertia visit (full or partial) or a document request
  the query with the invalid filter dropped (`InvalidFilters::query`, `TableQuery::invalid`):
  render the page as usual and add `Page::query_errors(&query)`, so the messages go to
  `props.errors` of that response only (`TableQuery::page_errors`). `Client::of(&request)`
  tells the three classes apart.

Values are never interpolated into SQL by the library: the application gets typed values
(`query.filter("status")`, `query.sort`, `query.search`, `query.offset()`, `query.per_page`)
and builds its query with bindings. `query.meta(total)` fills `TableMeta` (pagination, sort,
search, applied filters, ignored). Limits, so no request can blow up memory or a query: at most
`MAX_QUERY_PAIRS` (1000) parameters are read; search terms are cut at `MAX_VALUE_CHARS` (255
characters), while a longer text or async-select filter value is a `422` (`filter.x`; `filter.x.from` /
`filter.x.to` for a bound of a text range); a list filter takes at most `MAX_LIST_ITEMS` (100) values (more is a `422`);
`ignored` keeps at most `MAX_IGNORED` (50) entries, each echoed value cut at 255 characters;
numbers have at most 40 characters; no input panics. No value handed to the application holds a
control character (U+0000 to U+001F, U+007F to U+009F; PostgreSQL rejects U+0000 in a bound
text parameter): one in a text, async-select or text-range filter value is a `422`, and in a
`search` / `search[key]` term (and the options request's `search` and `values[name]`) it becomes
a space before the term is trimmed and cut; an options `cursor` with one is dropped. An empty
value or one of only whitespace (Unicode White_Space: `filter[x]=`, `filter[x][from]=%20`,
`filter[x][]=`, `filter[x]=%C2%A0`) is no value in any shape, also one the filter does not
take (`filter[flag][]=` on a boolean): nothing is applied or reported (D37). The blank test runs
on the value as sent, then text values (and text range bounds) are trimmed of Unicode
White_Space, then the control-character test runs: `filter[name]=%09` is blank,
`filter[name]=%09Alpha%0A` is `Alpha`, `filter[name]=Al%09pha` is a `422`. Other values are
read as sent (`filter[qty]=%205` is a `422`). Blank list items are dropped; a range with one
blank bound is half-open. The spec's `access/table-query-rules` case is replayed in
`crates/xitekit-core/tests/query_rules.rs`.

**Select options from an enum.** Implement `FilterEnum` for a fieldless enum (`VARIANTS`,
`value` as a `Scalar`, `label`; override `option` for a description, icon or color) and build
the filter with `Filter::select_enum::<Status>("status")`: the options are the variants, in
order, exactly as `Filter::select(..).option(..)` would write them. Read the applied value back
with `query.choice::<Status>("status")` (`Ok(None)` without a value) or, for a `multiple`
filter, `query.choices::<Status>("status")`. A value that is not a variant is a `422` like any
select value; an applied value that does not map back (the filter was built from another enum)
is an `UnknownChoice` error, never "no filter". An enum without variants, or with two variants
that share a URL value (`"1"`, `1` and `true` are all `filter[x]=1`), panics when the filter is
declared.

```rust
#[derive(Clone, Copy, PartialEq)]
enum Status { Active, Draft }

impl FilterEnum for Status {
    const VARIANTS: &'static [Self] = &[Self::Active, Self::Draft];
    fn value(&self) -> Scalar {
        match self { Self::Active => "active", Self::Draft => "draft" }.into()
    }
    fn label(&self) -> String {
        match self { Self::Active => "Active", Self::Draft => "Draft" }.to_owned()
    }
}

let table = Table::new("items").filter(Filter::select_enum::<Status>("status").multiple());
let query = TableQuery::parse(&table, "filter[status][]=draft")?;
assert_eq!(query.choices::<Status>("status")?, [Status::Draft]);
```

**Lazy widgets with a fixed sort.** A lazy table widget reads its query with
`table_widget_query(&request, &table, features)` (`TableQuery::parse_widget`): controls its
`features` do not switch on are ignored as `disabled`, and the sort is the table's default.
When the widget needs another order than the table page (the list by `-updatedAt`, a "top
items" widget by `-qty`), use `table_widget_query_sorted(&request, &table, features, "-qty")`
(`TableQuery::parse_widget_sorted`) instead of assigning `query.sort` after the parse: the
applied sort and `meta.sort` are the pinned expression, and a client `sort` is ignored as
`disabled` even when `features.sort` is on. The pinned keys follow the rule of a table's default
sort: in `sort.allowed`, or a key the application sorts by that is not a hidden or masked
column's key. Any other pin (a masked column, a column the actor cannot see, not a sort
expression) is an `InvalidSort`, a `500` from the adapter, so nothing is sorted by it.

## Typed column references (XIT-570)

Every constructor and method that takes a column, field, filter or sort-key name takes a
`ColumnRef`: a string as before, or, with the adapter feature `typed` (on in the facade's
`laravel-rust` feature), a laravel-rust model column. Renaming or removing the model field
then breaks the build instead of the page. The wire name is the database column's name, so
the payload is the same as with the string.

```rust
use xitekit_core::{Cell, Column, Row, Table};

#[model]
pub struct Product { pub id: i64, pub name: String, pub price: Decimal }

let table = Table::new("products")
    .column(Column::text(Product::name).sortable_by(Product::id).title("Name"));
let row = Row::new(1).cell(Product::name, Cell::new("Bolt"));
```

`xitekit_laravel_rust::typed` also checks the field's type and returns the same core builders,
with every check, gate and mask unchanged:

| Constructor | Field types |
|---|---|
| `typed::Column::money`, `typed::Field::money` | `laravel::numeric::Decimal`, `xitekit_core::Decimal`, `Money` |
| `typed::Column::number` / `percent`, `typed::Field::number`, `typed::Filter::number` / `number_range` | integers, floats, decimals |
| `typed::Column::boolean`, `typed::Field::boolean` / `checkbox`, `typed::Filter::boolean` | `bool` |
| `typed::Column::date`, `typed::Field::date` | `civil::Date` |
| `typed::Column::datetime` | `Timestamp`, `ZonedDateTime`, `civil::DateTime` |
| `typed::Column::time`, `typed::Field::time` | `civil::Time` |
| `typed::Filter::date` / `date_range` | a date or any date-and-time type |
| `text`, `badge`, `link`, `textarea`, `email` | any |

Each accepts `Option<..>` of its types. `typed::Column::money(Product::name)` over a `String`
does not compile and names the field types money takes. A wire name that differs from the
column (`updatedAt`) or a dotted relation path (`brand.title`) stays a string; for a plain
string where a `&'static str` is needed, `Product::name.name()` gives it.

## Column types

Besides `text`, `badge`, `link`, `actions`, `checkbox` and `drag_handle`: `Column::relation`
(`cell.v` + `cell.href`), `Column::relation_many(name, limit)` (`cell.items`, `count` as a
flag), `Column::media(name, MediaDisplay)` (`count` as a number of items, `thumbnail`,
`collection`), `Column::component(name, "ColorSwatch")` with `props`, and
`Column::stack(name, children)`. A stack's child cells are keyed by child name in the row;
each child has its own gate, a hidden child's cell is dropped, and a stack the actor sees no
child of is hidden whole (`columns` has `minItems: 1`).

## Reorder (D34, D52)

A table with `Table::sortable_rows_by("position")` lets the client post `table.schema.json#/$defs/reorderRequest`
to `{endpoint}/reorder`: `{op: "up" | "down", key}` (moveUp, moveDown) or `{op: "order", keys}`
(drag and drop). `xitekit_core::ReorderRequest` reads and writes it, checked both ways: each key
a `common.schema.json#/$defs/key` (a safe integer, or a string of 1 to 191 characters that is
not `.` or `..` and has no `/` or `\`), an `order` with 2 to `MAX_REORDER_KEYS` (500) keys,
none twice (`1` and `"1"` count as one row). In a handler,
`reorder_request(&mut request, &table, &scope).await?` checks in the order of D52: `400` without
`X-Xitekit: 1` (D24), `400` `{message}` for a body that is not a reorder request (not JSON, an
unknown `op`, `[1, "1"]`, more than 500 keys), then `404` for a table without an order column (D93),
then every key through the actor's scope (any key outside it: `404` for the whole call), and
returns a `Reorder` with the reached `rows()`. The body is read from the bytes as sent, so input
transforms such as `TrimStrings` never change a string key. Nothing is moved: the handler then
follows S9: the reorder ability (`403`), the move (`up` / `down` swap with the neighbour
among the rows the actor can see; `order` reassigns the order values the rows already hold,
ascending, in the given order), and `204` without a body. The `table` passed to `reorder_request`
carries `sortableRows` as declared for the resource, never derived from the actor's reorder
ability (even when the page shows drag handles only to actors who may reorder): an actor without
the ability must reach the handler's `403`, as the spec's `access/reorder-policy` expects for its
`readonly` actor, not the helper's `404`. The tests replay `access/reorder-policy` and
`access/reorder-invalid`.

A lazy table widget with `TableFeatures::reorder_for` posts to `{widget.endpoint}/reorder`
(D92, D136): route it through the same `reorder_request` with the widget's table, then answer
`403` without the widget's `see` or the reorder ability, and move inside the widget rows'
scope (the demo's `tests_access/dashboard.rs`, `access/widget-reorder`).

Default order only (D93): a table reorders only in its default order, so
`sortable_rows_by("position")` names the order column and the table declares it as its default
sort, one plain key, ascending (`.sort("position", [..])`; the key tiebreak belongs in the query,
which is stricter than the spec). Otherwise `Table::order_column` is `None`: `sortableRows` is
not sent, and `reorder_request` answers `404` to every actor, including those who used to get
`403`. A default hidden from the actor also keeps `sortableRows` out of that actor's page (the
endpoint still reads the table as declared, so the handler's `403` stays); a masked default fails
to serialize. `sortable_rows()` is deprecated: it names no order column and takes the default
sort at its word.
The application lists the rows without a `sort` parameter by the order column, then key, with
distinct order values among the actor's rows. Renderers now send only `{op: "order", keys}` for
the rows on screen; `up` and `down` are still accepted.

Lazy table widgets (D92): `TableFeatures::new().reorder_for(&table, "position")` sends
`features.reorder` only when the widget's table can be reordered by that order column: the table
has `sortableRows` and a visible `Column::drag_handle` column, its declared default sort is
exactly the order column (ascending, usable for this actor: allowed, not hidden or masked), and no
filter has a `default` (a filtered or reversed list would renumber the hidden rows). The key
tiebreak belongs in the query, not in `sort.default`. A widget answered with a pinned sort
(`table_widget_query_sorted`) cannot reorder, and setting `features.reorder` by hand skips
these checks. `Table::reorder_problem` names what is missing. An embedded `Widget::table`
with `reorder` fails to serialize (D92: lazy widgets only). Still the application's duty, since
the core cannot see the data: the widget's rows come back ordered by the order column, then key;
the order values are distinct within the rows the widget shows; and the widget table's reorder
endpoint reaches rows through the same scope as the widget rows (on a detail page, the record's
scope, never the whole table), so `reorder_request(&mut request, &table, &scope)` gets that
scope; and `reorder` goes only to renderers on spec 0.6.0-alpha.14 or later (`tableFeatures`
is closed, an older renderer refuses the page).

## Selection, bulk actions and reveal

Every command needs an icon (D251): `Command::row_action("archive", "Archive").icon("i-lucide-archive")`. A command built without one fails to serialize, because on a phone the renderer shows one or two commands as icon buttons and folds more into one menu.

The table declares the targets (`Table::selectable()`, a `CommandScope::Bulk` action, a masked
column with `.revealable()`); the library reads the requests and checks what it can, in the
spec's order, reaches the rows through the actor's scope (XIT-158), and leaves ability and the
work to the handler. Pass each helper the table
**as declared for the resource** (the action and `revealable` whatever the actor may do), so an
actor without the ability reaches the handler's `403`, as the spec's `access/locked-selection`
and `access/reveal-audit` expect for their `readonly` actor, not the helper's `404`.

- **Selection** (`POST {endpoint}/selection`). `selection_request(&mut request, &table, &scope).await?`
  answers `400` without `X-Xitekit: 1`, `404` for a table without a selection target
  (`Table::has_selection`: `selectable` or a bulk action), `400` `{message}` for a body that is
  not a `SelectionRequest` (`add` / `remove` with 1 to 1000 keys, `all`, `clear`,
  `toggleShowSelected`), and keeps only the keys the scope reaches (the others are dropped, not
  an error). The handler applies the request to the
  `SelectedRows` it stores per table id and actor (session, cache; never by `Referer`) and
  answers `rows.selection(total)` (`{count, showSelected}`; after `all`, `total` minus the rows
  taken out). Keys compare as the client writes them in a URL, so `1` and `"1"` are one row.
- **Bulk runs** (`POST {endpoint}/actions/{key}`, `GET {endpoint}/actions/runs/{runId}`).
  `run_request(&mut request, &table, &key).await?` answers `400` without the header, `404` for a
  key that is not a bulk action the actor is sent (`Table::bulk_action`), `400` for a body that
  is not a `RunRequest`, and returns the action and the request. Other keys of the body (a forged
  `keys` list, a `filter`) are dropped (`RunRequest::from_body`), so the run can only take the
  stored selection. The handler checks the ability (`403`), validates `fields` (`422`), reaches
  the stored selection again with `reach_selected(&scope, &rows, &candidates).await?` (after
  "select all", `candidates` are the keys under the current filters from your query, minus the
  rows taken out; a row no longer in scope is left out, never `failed`), runs row by row through the policy (`failed` counts refusals) and answers `RunStarted`
  (`runId`, and `progress` for a foreground run). `run_id(&request, &table, &id)?` reads the
  progress URL (`400`, `404` for a table without bulk actions or an id outside
  `^[A-Za-z0-9_-]{1,64}$`); the handler answers `RunProgress` for this actor's run, `404` for
  anyone else's.
- **Reveal** (`POST {endpoint}/reveal`). `reveal_request(&mut request, &table, &scope).await?` answers
  `400` without the header or for a body that is not `{key, column}`, `404` for a column that is
  not a revealable masked column the actor is sent (`Table::revealable_column`) or a row outside
  the actor's scope, and returns a `Reveal` with the reached `row()`. The handler checks the
  reveal right
  (`403`), and answers with `reveal.answer(actor, resource, at, value, audit).await`: the value
  (`RevealValue`: null, boolean, safe integer, text, `Money`, `Phone`) is checked, the
  `AuditEntry` (`{action: "reveal", actor, resource, key, column, at}`) is handed to the
  application's async `audit` hook, and only when the hook succeeds does `{value}` go out. A hook
  error or an entry that breaks the schema is a `500` without the value. There is no other way to
  build the answer from a `Reveal`, so a reveal handler cannot forget the audit.

The demo serves all three on its items table (a fictional supplier phone is the revealable
column), and the adapter tests replay both spec cases for their three actors.

**Locked state tokens (D66).** A table's `state` (selection and run) and a form's `locked` are
handles issued by the backend that owns the table or form. `issue_locked_state(&request,
&LockScope::table(actor, table_id))?` (or `LockScope::form(actor, form_id, Some(&key))`, `None`
for a create) returns a `LockedState` with 40 random letters and digits and an `expiresAt` 12
hours out. Tokens live in the session, under the actor: a request from another actor (sign-in,
sign-out, impersonation) replaces them all, a session-id regeneration keeps them, and
`revoke_locked_states(&request)?` ends them: call it right after every sign-in (the session data
survives `auth.login`) and impersonation change, and after a password change. Use a
server-side session driver (`database`, `redis`): with the `cookie` driver an older cookie
brings revoked tokens back.
Issuing again for the same scope keeps the older tokens for five minutes at most (and four per
scope). After session, ability and scope, and before validating `fields` or `values`,
`check_locked_state(&request, &scope, sent)?` says `Absent` (use the stored state), `Resolved`
or `Refused`; answer a refusal with `refuse_locked_state(key)`, `422` under the command key of a
run or a key of your choice on a form (the `303` of D20 behind `PageForm`), never a `409`.
`LockedState`'s `Debug` leaves the token out; never log it or put it in a URL.

## Relation loading and `include=` (D120)

Load every relation the declared columns read for the whole page, never per row: one query per
relation, keyed by the page's foreign keys, so a page of 1 row and a page of `perPage` rows run
the same number of queries. `Table::relations()` names the relation columns (stack children
included); add the relations row links and confirms read yourself. The demo's
`/_xk/table/admin.models` shows it, and its test counts queries with `laravel::db::listen`.

A table may also offer up to 10 relations to API clients: `.include("brand")` or
`.include(TableInclude::new("sellers").can("sellers.view"))`, gated per actor like columns
(offer only relations the actor may see). `TableQuery::parse_json` (and `table_query` for a
plain-JSON client, and the lazy widget readers) reads `include=a,b`; an Inertia visit never
does. Answer the applied `query.includes` with `TableData::include(name, [(row key,
Included::one(record) | Included::many(records))])`: an entry for every row, `None` for a
to-one record that is missing or outside the actor's scope, and for to-many only records in
scope (`Included::many` orders them by key and keeps the first 100). Build each record with
`RelatedRow::for_table(&related_table.authorize(&actor), key, cells)`, so the related table's
hidden columns are dropped and a masked cell must be masked. Build the data's meta with
`query.meta(total)`: `Table::visible_data` (and so every answer) fails when `included` lacks
a name the query applied or holds one it did not (an Inertia visit applies none), and drops
names the actor is not offered. A database collation may order string keys differently from
the contract's UTF-16 order, so cut a to-many list after `Included::many` sorted it. The 100 count only records in scope and per parent row (D186): apply the relation's scope in the query first, and in a batched query cut per parent (`ROW_NUMBER() OVER (PARTITION BY fk ORDER BY key) <= 100`), never with one `LIMIT` for the whole query.

## External search engines (D124)

`SearchSpec::fields(["name", "sku"]).relation(..).engine()` declares an engine search: hybrid
over `fields` and `relations` only (any other control fails the render and the read), and each
searched field and relation names a declared column that is not gated, masked, revealable or
derived from sensitive columns for anyone, because one index serves every actor of the table
(a relation path is a column name, so a dotted path is refused). The wire does not change and
the rank is never sent. `rank_models` also refuses a model whose `#[search]` text is not a
declared `fields` name (or `<path>_<field>` for a related value copied onto the model) and a
model with embeddings; the related fields themselves must be searchable by every actor of the
related resource.

The engine only proposes keys. `search::rank(cap, engine, recheck)` runs the two-phase query:
`engine(limit)` returns the best candidate keys **already filtered by the actor's scope** (a
per-tenant index or a filterable tenant attribute), `recheck(keys)` reads them back through SQL
with the full scope and the applied filters (`WHERE key IN (…) AND scope AND filters`), and the
engine is paged until `cap` (at most 1000) rows passed. With laravel-rust's model search
(feature `search-engine`, `SEARCH_ENGINE=meilisearch` and the like):

```rust,ignore
// `in_reach(team, &query)`: the rows the actor may see in this answer (see below).
let ranked = search::rank_models(&table, &query, 1000,
    |term| Part::search(term),
    EngineScope::filter(move |search| search.filter(Part::team_id.eq(team))),
    |keys| in_reach(team, &query).filter(col("parts.id").is_in(keys)).pluck("parts.id"),
).await?;
let Some(ranked) = ranked else { /* no term: the rows as without search */ };
let total = ranked.total(); // meta.total, at most the cap
let page = if query.rank_order(&table) {
    let keys = ranked.page(query.page, query.per_page).to_vec();
    ranked.in_rank_order(in_reach(team, &query).filter(col("parts.id").is_in(keys)).get().await?, |row| row.0)
} else {
    // `sort=` wins: the same keys, read in that order through the same reach.
    in_reach(team, &query).filter(col("parts.id").is_in(ranked.keys().to_vec()))
        .order_by(..).for_page(query.page, query.per_page).get().await?
};
```

The re-check (`in_reach`) has three duties. It applies the scope and the applied filters. For
each searched relation it requires the related row in the actor's reach (`fk IS NULL OR EXISTS
(related row AND related scope)`, D90), since the engine does not say which field matched. And
it excludes held rows: when a searched value becomes masked, hidden or redacted, set a hold
(`search_hold`) in the same transaction and filter it out in the re-check and in
`Searchable::indexed`, so the row leaves every answer at commit while the engine applies its
delete later (D124 item 3; laravel-rust does not wait, gap 20). Lift the hold once the engine no
longer returns the key for the old value. A redacted related value (a supplier's name) holds
every row indexed with it. A column that becomes gated or masked by a deploy cannot be held per
row: drop it from the index and reimport before the deploy (the table refuses it anyway). While ranked, `meta.sort` is `""`; the rank and engine
snippets are never sent, and highlights come from the cells the actor gets. Engines that cap
their own hits (Meilisearch `maxTotalHits`, 1000 by default) must allow the largest window
(`search::MAX_ENGINE_WINDOW`) or fewer rows than the cap may be answered. `search::sql_condition(&spec, term,
is_integer)` (feature `model-options`) is the `sql` driver's condition over root columns (no
relations, allowlist or normalizers yet), the one `ModelOptions` uses; model options refuse an
`engine` spec.

## Export to CSV and XLSX (D245)

`Table::export(TableExport::new([ExportFormat::Csv, ExportFormat::Xlsx]).max_rows(5000).can("items.export"))`
offers `GET {endpoint}/export?format=csv|xlsx` with the table's own query. The export ability is
its own: an actor who sees the table but lacks it gets no `export` key and a `403`. The handler
checks the table's ability and scope first, as for the data call, then:

```rust,ignore
let export = xitekit_laravel_rust::export_request(&request, &table, &actor_key).await?;
let rows = query_rows(&scope, &export.query, export.query.order(&table, "id")); // no page
export.check_count(&table, rows.len() as u64)?; // 422 under `export` over maxRows
let mut file = export.file(&table)?;
file.push(&TableData::new(build_rows(rows), export.query.meta(total)))?;
log(export.audit(&table, &actor_key, tenant, file.rows()));
Ok(export.answer(file))
```

With `selection=1` (`export.selection`) read each selected key again through the scope and the
query: a key the actor no longer reaches gives no row. The file holds exactly what
`Table::visible_data` sends: hidden columns are absent, masked cells are their mask, and a
`sensitive` column is written as its `Column::sensitive_mask` for every actor (a file leaves the
application's access control). CSV text cells that start like a formula get a leading `'`; XLSX
cells are values only. The file is built in memory, bounded by `maxRows`.

## Saved views (D246)

`Table::views(TableViews::new().max(10))` with the adapter feature `table-views`. Create the
table in a migration with `xitekit_laravel_rust::views::schema::migrate(tx)`, then route
`GET`/`POST {endpoint}/views` and `GET`/`PUT`/`DELETE {endpoint}/views/{id}` (under the web
middleware, so writes need the CSRF token) to:

```rust,ignore
let owner = ViewOwner::new("App\\Models\\User", user.id.to_string()).tenant(tenant_id);
views_answer(&mut request, &table, &owner, &DbViews, id.as_deref()).await
```

Views are personal: a view of another user, tenant or table, an unknown or a deleted id are the
same bare `404`. A save keeps only the pairs the actor may use now and lists the others in
`meta.ignored`; every answer reduces the stored state again. On the page visit fill the default
view: `views.default_state(&table, &default_view_state(&DbViews, &owner, &table.id).await?)`.
Implement `ViewStore` to keep views elsewhere. Use `trim_strings()`, which leaves `state.*`
untrimmed so a value ending in a NUL byte is refused rather than trimmed.

## Order and accent folding (D247)

Order every data call, widget table and export by `query.order(&table, key)`: the sort keys with
NULLs last in both directions (`Column::sort_nulls_first()` opts a column out), then the key
ascending, so pages never overlap. `OrderKey::sql(expr, SqlDialect::Postgres)` writes the
`ORDER BY` term for PostgreSQL, MySQL or SQLite. `SearchSpec::folds_accents()` asks for
accent-insensitive search over Latin letters; `xitekit_core::fold_accents` folds a term or a
stored value the same way (Cyrillic `й`, `ї`, `ё`, `ў` are kept).


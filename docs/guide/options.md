# Options

Async filter options, model options and trees.

## Async filter options

`GET {endpoint}/options/{name}?search=&limit=&cursor=` (`options.schema.json`, Q6) answers the
options of an `async_select` filter, through an `OptionsScope` (XIT-158).
`filter_options(&request, &table, &name)?` checks
`X-Xitekit: 1` (400, D24) and that `name` is the options of a filter the actor is sent (404 for
an unknown or hidden one), and returns the filter with the bounded `OptionsRequest` (`search`
up to 255 characters; `limit` 1 to 100, default 20, leniently (D42: not an integer or below 1
is 20, above 100 is 100, never a 422); `cursor` up to 512, else the first page; `values[name]`;
no control characters, see [Tables](tables.md#table-filters-and-the-table-query)). Check
the ability next (403), then answer `options_answer(&scope, &query).await` with the option
source's `OptionsScope`: its `options` gives the page (`OptionsResponse::page(items,
next_cursor)` or `OptionsResponse::last(items)`) within the actor's scope, cut to `limit`, empty
for invalid dependency values. The same scope's `labels` gives the labels of a stored value:
`Field::async_select(..).selected(selected(&scope, &value).await?)`, so a value outside the
scope shows no label.

The `async_select` fields of a form (`Field::async_select(name, options)`) load the same way
from the form's endpoint: `field_options(&request, &form, &name)?` answers 400 without the
header and 404 for a name that is not the options of a field the actor is sent, and returns
the field and the `OptionsRequest`. A dependent field's renderer sends the values of its
`dependsOn` fields with the encoding of D58: `values[name]=..` for one value,
`values[name][]=..` per item of a list, booleans as `1` / `0`, and `null`, an absent value and
an empty list sent empty. Read them with `query.value(name)`, `query.list(name)` and
`query.flag(name)`; scope the options by them, answer empty items (never a 422) when
`query.has_invalid_values()` or a value is invalid for its field, and check them again on
save.

On an edit form the renderer adds the record (D94): `key=` after `search`, `limit` and `cursor`.
Read such a request with `field_options_request(&request, &scope).await?`: `400` without the
header, then the record through the actor's scope (`404` outside it, unknown, or a `key` that
is no key: empty, `.`, `..`, too long, with `/` or `\`, repeated or bracketed; never the first
page or an empty list), then check the form's ability (`403`), then `options.field(&form,
&name)?` (`404` for a field the actor is not sent, after the ability). The record may narrow the
options (leave out itself and its descendants, or use stored values the actor sees unmasked),
never widen them, and never depend on a stored value the actor cannot see:
`query.for_field(&form, field, record)` (D150) keeps only the field's `dependsOn` values, drops
a value its `select` does not offer, reads a seen `readonly` dependency from the record when a
key reached one, and never uses one the actor cannot see; each refused value gives empty items
(never `422`). `query.values_for_options(&form, field, &stored)` gives the same values as a map. Narrowing by
the record is the handler's. `field_options` (create-only forms; an edit form that still uses
it answers as without `key`, D94 item 5) and `filter_options` ignore `key`. In a child form
(D73) check the child ability and resolve the parent first.

## Model options (XIT-162)

`options::ModelOptions` (feature `model-options`, with a laravel-rust database driver) is an
`OptionsScope` over one table: it writes the options page, the search, the paging and the
labels once, so a source cannot forget the tenant filter, escape a `LIKE` wrongly or label a
foreign key. It plugs into `options_answer` and `selected` unchanged.

```rust
use laravel::db::{self, col};
use xitekit_laravel_rust::options::{ModelOptions, ValueType};

/// The customers of the actor's tenant (options and labels share this scope).
fn customers(tenant: i64) -> ModelOptions {
    ModelOptions::scoped(move || {
        db::table("customers").filter(col("tenant_id").eq(tenant) & col("deleted_at").is_null())
    })
    .label("name")                        // NULL or empty: the value as text; cut at 255
    .description("city")
    .search_spec(&search)                 // the field's own SearchSpec (`hybrid` subset)
    .min_search(2)                        // a shorter term answers empty items
}

/// Global reference data: every actor sees every row.
let countries = ModelOptions::unscoped("countries").value("code", ValueType::Str).label("name");

/// A key dependency: the parent key goes through the parent's scope.
let contacts = ModelOptions::scoped(move || db::table("contacts").filter(col("tenant_id").eq(tenant)))
    .label("name")
    .depends_on_scoped("customer_id", "customer_id", &customers(tenant));
```

- **Constructors:** only `scoped(|| query)` (built from the actor alone, it never sees the
  request; select from the table itself and leave `select` and `order_by` to the source) and
  `unscoped(table)`, the greppable opt-out for global data.
- **Values:** `value(column, ValueType::Int | Str)`, default `id` as `Int`. The column must be
  unique within the scope: a page or a label lookup that finds a value twice is a server error
  (a join that repeats rows). Values of the other JSON type never reach a query (`10` is not
  `"10"`), and an integer outside the safe range skips its row.
- **Display:** `label` / `label_with`, `description` / `description_with`, `icon_with`,
  `color_with` (tokens that are not icon or color tokens are dropped), `disabled_when`. The
  closures read only the value, label and description columns and the `columns([..])` they
  declare (label and description columns are text; a value column is an integer or text) (`row.get::<T>(column)`, `row.text(column)`); nothing else is selected or sent.
- **Search:** `search_spec(&field.search)` follows the field's SearchSpec in `hybrid` mode
  (tokens on Unicode White_Space, AND between tokens, OR between columns; `like` and `prefix`
  per column with `%`, `_` and `\` literal; `exact` columns with `=`, integer ones listed in
  `integers([..])`; `minLength` adds no constraint below it; `enabled: false` ignores the
  term). A filter has no SearchSpec: use `search([columns])`. `search_with(|query, term| ..)`
  replaces the column match with bound conditions of your own. `engine_hits(keys)` (D152)
  backs a non-empty term with a search engine: pass every candidate the engine returns for
  the label column inside the actor's scope attributes; only those whose current row is in the
  source's scope are offered, labelled from the row (stale, deleted and out-of-scope hits
  drop out), in the source's order (set `.order(key)` for key order), while no or a blank term
  stays the SQL list and a `key` is reached through the scope first. Build the source per
  request; at most `MAX_ENGINE_HITS` keys of the value type. Any other SearchSpec feature
  (`strict`, `exact` mode, `relations`, `splitByComma`, `keyExact`, `normalize`, `allowlist`)
  fails the source closed. Case folding is the driver's case-insensitive `LIKE`: `ILIKE` on
  PostgreSQL (non-ASCII letters fold only under a non-`C` ctype or an ICU collation, spec Q9;
  a `pg_trgm` GIN index serves `%token%`), the column collation on MySQL (avoid `_bin` and
  `_ai`; under `NO_BACKSLASH_ESCAPES` a `%` or `_` in a term is a wildcard again, within the
  scope), ASCII only on SQLite. A term is at most 255 characters, so at most about 128 tokens.
- **Order and paging:** `order(column, Direction)`, default the label, always ending with the
  value. The cursor is a decimal offset (`0` to `MAX_OPTIONS_OFFSET` = 5000) inside the scoped
  query: malformed, huge or replayed cursors are the first page or a position in the actor's
  own rows, and no cursor past the cap is issued (`hasMore: false`); rows further down are
  reached by searching. `NULL` labels sort first on SQLite and MySQL and last on PostgreSQL. The
  scope's own `order_by` is dropped; it must set no `limit` or `offset`.
- **Dependencies:** `depends_on(name, |query, dependency| Option<query>)` for values that are
  not keys (a flag, an enum; `None` answers empty items), `depends_on_scoped(name, column,
  &parent)` for keys: `column IN (parent scope WHERE parent value = ?)`, typed as the parent's
  value. A missing or empty value answers empty items unless followed by `.optional()`.
- **`exclude(values)`:** values never offered (the edited record itself); take them from a
  reached record, typed as the value column (a value of the other type fails the source
  closed). Labels still name them.
- **Labels** use the scope only: no search, dependency or exclusion, so a stored value keeps
  its label whatever the other fields hold now.
- **Fail closed:** a column that is not a plain identifier (`column` or `table.column`,
  lowercase) or a secret-looking value, label, description, search, order or closure column without
  `.not_secret(column)` fails every query; `problem()` names it.
- **Tests:** `testing::assert_field_source(&field, &source)` checks that the source is well
  formed, follows the field's `search` and reads exactly its `dependsOn` names;
  `assert_filter_source` for a filter. A misconfigured source only fails at request time, so
  call one of them in a test for every source.

Still the handler's job: `field_options` / `filter_options` first (`404` for a name the actor
is not sent), then the ability check (`403`), then `options_answer`. A search column the actor
may not see (an email, a note) is a value oracle: do not search it for such actors. The save
reaches the chosen value through the same scope (`reach`, `reach_all`) and re-checks
exclusions. Put the options routes behind the application's throttle (D50). Index the scope
columns plus the label (order) column.

### Trees (nested set)

```rust
use xitekit_laravel_rust::options::{Context, ModelOptions, NestedSet};

let parents = ModelOptions::scoped(move || db::table("categories").filter(col("tenant_id").eq(tenant)))
    .label("name")
    .search_spec(&search)
    .tree(NestedSet::new("categories", "lft", "rgt").scope(["menu_id"]))
    .label_path(" / ")                 // "Vehicles / Cars" as the description (no description column)
    .exclude_subtree([category.id]);   // the node's own edit form: not itself, not a descendant
```

The field is built with `tree: true` (`assert_field_source` checks it; a tree on a filter is
refused). Options come in pre-order (tree scope columns, `lft`, value) with `depth` = the number
of **in-scope** ancestors, clamped at `MAX_TREE_DEPTH` (32): the actor's visible roots are `0`
even when the scope starts inside a bigger tree (`depth_column(col)` reads a stored depth
instead, only for scopes that see whole trees). A search answers the rows that match or have a
matching in-scope descendant, each once, ancestors before descendants, paged as one sequence
(`limit` counts ancestors). Ancestors shown only for context are selectable by default,
`ancestors(Context::Disabled)` disables them, and one that fails a dependency or an exclusion
is always disabled. An out-of-scope row is never sent, not even as an ancestor or in a path.
Every subquery limits its aliased copy of the table to the scope's rows by the tree's row key
(`NestedSet::key`, default `id`, unique in the **whole** table: the option value may be a code
unique per tenant), never re-using the closure on an alias. So the scoped base selects from the
tree table itself: no alias, and a join only with qualified columns.
`testing::assert_tree_source(&source).await` checks this on seeded data (a first page runs,
no `NULL` tree scope column, a unique key). A tree page runs four to five queries. `order` is not allowed with a tree. Index (tree scope
columns, `lft`) and (tree scope columns, `rgt`); the tree scope columns must be non-null. The
save checks the chosen parent again (reach it, and refuse a descendant). Adjacency lists
(`parent_id`) are a follow-up.

When a source needs more than this (a union of two tables, a label from another table), pass
closures, or implement `OptionsScope` by hand as above.

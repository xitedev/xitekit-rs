# How to add a filter type

Same order as a field (`docs/agents/howto-add-field.md`): the spec defines the type, its
query encoding and its `meta.filters` state first; this repository follows the pin.

## In this repository

1. Repin the spec (`docs/agents/commands.md`).
2. Type: a `FilterType` variant (`wire_enum!` in `crates/xitekit-core/src/filter.rs`) and its
   `FilterState` / `FilterStrategy` where the schema adds one.
3. Builder: `Filter::<type>(name)` with the right state and strategy (a range sets both, as
   `Filter::date_range`), and its setters. `Filter::shape` / `FilterShape` decide whether it
   takes one value, a list or a range: add the type there.
4. Checks: `Filter::problem` for what the schema cannot express (state and strategy pairs,
   ranges never `multiple`, option values, `default` shape, D36). A filter on a masked column
   or with a secret-looking name must keep failing.
5. Query: `TableQuery::parse`, `parse_widget` and `parse_widget_sorted`
   (`crates/xitekit-core/src/query.rs`) all type values in the private `fn apply`: add the
   type's arm to both its scalar and range matches and a `FilterInput` variant. Both matches
   have `_` arms, so a forgotten type compiles and is read as another type: add a test that
   fails without the arm. Invalid values become `InvalidFilters` (422, or `props.errors` on an
   Inertia visit, D48); blank values follow D37; control characters never reach the
   application. The library never builds SQL: the application binds the typed value.
6. Meta: `FilterInput::to_value` maps the input to a `FilterValue`
   (`crates/xitekit-core/src/table_data.rs`), which `TableQuery::meta` reports in
   `meta.filters` (D38); ignored parameters go to `meta.ignored` (D44).
   Check the interactions: `nullable` (D61), `fill_on_create` (D80), `Cell::quick_filter` and
   `Table::related_href` (D90), and the refusal on masked columns.
7. Options: if the filter has options from the server, the options endpoint goes through
   `OptionsScope` / `options_answer` or `ModelOptions` (`crates/xitekit-laravel-rust/src/options.rs`).
8. Tests: `crates/xitekit-core/tests/filters.rs` and `query_rules.rs` (valid, invalid, blank,
   hidden filter absent from schema and meta), golden tests in `fixtures.rs`, and for
   `ModelOptions` `crates/xitekit-laravel-rust/tests/model_options.rs` on every engine
   (`scripts/test-db.sh postgres|mysql`).
9. Demo: the demo's in-memory matcher for the items table (`examples/demo/src/pages.rs`) and
   the spec's table-query case replay.
10. Docs: "Table filters and the table query" in `docs/guide/tables.md`, `CHANGELOG.md`, backlog row,
   `docs/agents/contract-map.md`, and "Every new type" in `docs/agents/howto-add-field.md`.

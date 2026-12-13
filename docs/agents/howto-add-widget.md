# How to add a widget kind

Same order as a field (`docs/agents/howto-add-field.md`): the spec defines the widget in
`dashboard.schema.json` (and `detail.schema.json` when it can be a detail block) first.

## In this repository

1. Repin the spec (`docs/agents/commands.md`).
2. Type: a `WidgetKind` variant in `crates/xitekit-core/src/dashboard.rs` (a plain enum, not a
   `wire_enum!`), with its own struct when it has more than a few keys (as `ChartWidget` in
   `crates/xitekit-core/src/chart.rs`). `Widget` has hand-written serialization and reading
   and its own rules (in `dashboard.rs`, and `authorize_widget` for gates): extend each.
3. Builder: `Widget::<kind>(id, title, ..)`. A new kind-specific setter called on the wrong
   kind records a misuse (as the chart setters and `refresh_every` do), so serialization fails
   instead of sending a broken widget. Older setters (`title`, `delta`, `features` and
   `icon` / `href` on the wrong kind) panic in debug builds and do nothing in release; do not
   copy that.
4. Checks: ids unique on the page, `span` within the grid (D62), gates resolved by
   `Dashboard::authorize` / `Detail::authorize`, embedded tables and lazy variants where the
   spec allows them (D56, D110).
5. Lazy data: a lazy kind needs a source enum (as `StatSource`, `ChartSource`) and a
   response type in the core (as `StatWidgetResponse`, `ChartWidgetResponse`). The endpoint
   builds the widget with the same function as the page, re-checks the policy and scope on
   every request, and answers through a helper in `crates/xitekit-laravel-rust/src/lib.rs`
   (`stat_answer`, `chart_answer`, `list_answer`, `progress_answer`, all over the private
   `live_answer`) with private caching.
   A refreshed URL must be listed in the application's `IdleTimeout::passive_paths`; say so in
   `docs/guide/dashboards-and-detail.md`.
6. Detail pages: `DetailBlock::Widget` carries stat, table and chart widgets; list and
   progress widgets are refused there (D119 item 5). Decide per the spec whether a new kind
   is a block, and extend the kind handling in `crates/xitekit-core/src/detail_block.rs`. Widgets with URL state follow D72 (`crates/xitekit-core/src/widget_query.rs`).
7. Tests: one file per decision in `crates/xitekit-core/tests/` (as `charts.rs`), golden tests
   in `fixtures.rs`, and a demo page plus feature test in `examples/demo/src/tests.rs` when
   there is an endpoint (denials: 403 without permission, 404 out of scope).
8. Docs: the widget's section in `docs/guide/dashboards-and-detail.md`, `CHANGELOG.md`, backlog row,
   `docs/agents/contract-map.md`, and "Every new type" in `docs/agents/howto-add-field.md`.

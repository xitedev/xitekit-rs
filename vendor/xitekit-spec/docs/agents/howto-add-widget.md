# How to add a dashboard widget type

Widgets live in `schema/dashboard.schema.json` (`$defs/widget` and one `$def` per type). A lazy widget also has a `<type>WidgetResponse`. Prose lives in `docs/dashboard.md`. Detail pages reuse widgets as blocks (`schema/detail.schema.json`, D77).

## Steps

1. **Decision.** In `docs/decisions.md`, write a new `D<n>` that states:
   - the embedded shape and the lazy shape (`url`, the answer schema, `refreshMs` if live: D78 item 7, D110);
   - the limits;
   - how values are typed: `valueType`, money at the ISO 4217 minor unit (D55, D68);
   - the security rules: values come only from the actor's scope, and masked values never appear.

   Look at D119 (list and progress) for a recent complete example.
2. **Schema.**
   - Add `$defs/<type>` and `$defs/<type>WidgetResponse` with `unevaluatedProperties: false`.
   - Add the type to the widget union.
   - Cross-field rules go in `scripts/lib.mjs`, with `dashboardProblems` (one branch per widget type) as the model. Examples: span within `grid.cols`, unique widget ids, and data fitting the kind.
3. **Detail blocks.** If the widget may also be a detail block, extend `schema/detail.schema.json` and the block set in `scripts/lib.mjs`.
4. **Fixtures.**
   - Under `fixtures/dashboard/defs/<type>/{valid,invalid}/`, add one invalid file per rule.
   - Add the `<type>WidgetResponse` fixtures.
   - Add a whole dashboard under `fixtures/dashboard/valid/`.
   - Run `npm run fix:canonical`.
5. **Access case.** If the widget shows data, pin its scope in `fixtures/access/dashboard-widgets`:
   - add the widget to `input.json` `dashboard.widgets`;
   - add the steps to `request.json` and to every `expected.<actor>.protocol.json`.

   The oracle in `scripts/check-cases.mjs` (dashboard section) recomputes the figures from `seed.sql` inside each actor's scope.
6. **Dictionaries.** Add renderer text, such as an empty state, to `i18n/en.json` and `i18n/uk.json` only.
7. **Gate, version, generate.** In this order:
   - add the gates;
   - do the version bump and the `CHANGELOG.md` heading (`AGENTS.md`, "Version bump");
   - run `npm run gen:types && npm run fix:canonical && npm run gen:agents`.
8. **Check and commit.** Commit with the reviews named in the body and no AI trailers (`docs/agents/howto-add-field.md`, step 9).

   ```sh
   XK_STRICT_DATA=1 npm run check && npm run check:links && npm run check:agents && sh scripts/check-scrub.sh
   ```

## Traps

- **Lazy URLs.** A lazy `url` is a `widgetUrl`: local, without credentials (D56).
- **Refusals.** A lazy load answers `400` without `X-Xitekit` first, then `403` without the ability (D56, D78).
- **Live refresh.** A refreshing widget's HTTP `max-age` is below `refreshMs` (D110). Table widgets have no timer.
- **Scope on every load.** Figures are scoped on every load, not only the first one (`access/dashboard-widgets`).

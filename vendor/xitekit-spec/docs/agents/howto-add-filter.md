# How to add a table filter type

Filter types live in `schema/filter.schema.json`. The type list is `properties.type.enum`; per-type rules are `allOf` `if`/`then` blocks. Query rules are in the schema `description` (D35–D38, D41, D48, D61). The case oracle checks defaults and blank values (`lintFilterDefaults`, `lintBlankFilters` in `scripts/check-cases.mjs`; `filterDefaultProblems` and `scalarFits` in `scripts/lib.mjs`).

## Steps

1. **Decision.** In `docs/decisions.md`, write a new `D<n>` that states:
   - the URL form, which is Spatie style: `filter[name]=…`, `filter[name][]=…`, `filter[name][from]=…`;
   - the typed `meta.filters` state (D38);
   - blank values (D37) and invalid values: a JSON client gets `422` under `filter.<name>`, and an Inertia visit drops the filter (D48);
   - `default` (D36) and `nullable` (D61).
2. **Schema.**
   - Add the type to the enum.
   - Add its `if`/`then` rules, for example `state` and `multiple`.
   - If it has a scalar value kind, teach `scalarFits` in `scripts/lib.mjs` the value kind, so that `default` validation (D36) covers it.
3. **Table data.**
   - If `meta.filters` reports a new state shape, extend `schema/table-data.schema.json`.
   - Add valid and invalid fixtures under `fixtures/table-data/`.
4. **Fixtures.**
   - Add `fixtures/filter/valid/<type>.json`, plus variants with a default, nullable and options.
   - Add one invalid fixture per rule.
   - Run `npm run fix:canonical`.
5. **Cases.**
   - If backends must apply the filter in queries, extend a scenario case that declares filters in `input.json`, such as `fixtures/access/table-query-rules`.
   - Teach `scripts/check-cases.mjs` the type wherever it applies filter values to the seed.
6. **Dictionaries.** Add renderer text, such as range labels, to `i18n/en.json` and `i18n/uk.json` only.
7. **Gate, version, generate.** In this order:
   - add the gates (`"D<n>: …"`);
   - do the version bump and the `CHANGELOG.md` heading (`AGENTS.md`, "Version bump");
   - run `npm run gen:types && npm run fix:canonical && npm run gen:agents`.
8. **Check and commit.** Commit with the reviews named in the body and no AI trailers (`docs/agents/howto-add-field.md`, step 9).

   ```sh
   XK_STRICT_DATA=1 npm run check && npm run check:links && npm run check:agents && sh scripts/check-scrub.sh
   ```

## Traps

- **Filter names.** A filter `name` is unique within a table (D41).
- **Control characters.** A text value with a control character is a `422` (D41). Whitespace alone is blank, not a `422` (D37).
- **Booleans.** `0` never matches NULL (D35). NULL never matches an applied filter (D61).
- **Masked and secret columns.** They are never filterable, searchable or sortable (D112).

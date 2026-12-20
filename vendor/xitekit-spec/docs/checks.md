# Checks

What each check script verifies. How to read a failure, and the traps that cause one: [`agents/commands.md`](agents/commands.md). The pinned Node.js version and the manual CI workflow: [`ci.md`](ci.md).

Requires Node.js 22.13 or later (`node:sqlite`).

```sh
npm ci
npm run check
```

| Script | Checks |
| --- | --- |
| `check:schema` | Ajv (draft 2020-12): every schema compiles, every fixture passes or fails as its path says, every schema has valid and invalid fixtures, fixtures pinned by name exist; rules JSON Schema cannot express (SearchSpec keys, unique dashboard widget and table ids, widget `span` within `grid.cols`, money stats and lazy stat answers at the ISO 4217 minor unit, detail section and block ids, item names and media ids unique and spans within their columns (D54, D77), chart data fitting its kind (D78), unique palette module and result ids (D79), unique page tab and user menu ids and at most one active tab (D85, D86), no value on password inputs, a form's computed update target `endpoint + "/" + encodeURIComponent(String(model.key))` is a `localHref` (D25); also inside Xitekit pages) |
| `check:canonical` | fixtures and `i18n/` are canonical JSON |
| `check:version` | `SPEC_VERSION`, `package.json`, `CHANGELOG.md` and schema `$id` agree |
| `check:cases` | scenario cases are complete, consistent and free of leaks; seeds run on SQLite; filter defaults applied when the parameter is missing and cleared by a blank one, and a blank filter never named in a 422 (D36, D37); action calls answered per client and widget actions as JSON calls (D40); an Inertia visit of a table page never answered 422 (D48); dashboard cases: widgets per actor, in-scope stats, lazy widget statuses; page forms: Inertia submits 303 to the form page with errors in the next visit, never 302, 422 or 429, JSON clients 422, a 429 carries exactly `{message}` (D20, D22, D26); declared rate limits reached with 429 + `Retry-After` or 303 without it, a command's throttle key is its command key, expected response headers (D47); a step under `/_xk/` with headers but no `X-Xitekit: 1` expects 400 (D24); a reorder 400 for a broken body carries `{message}`, its text ignored (D52); no submitted password echoed, `Location` included; a reorderable case table default-sorts by its order column (D93) |
| `check:vectors` | reference oracle for search, money, phone, mask and widget query cases; skips CLDR/libphonenumber-dependent strings with a warning when the recorded data versions differ (`XK_STRICT_DATA=1` fails instead, as `check:all` and CI set it) |
| `check:i18n` | every locale has the keys and placeholders of `en.json` |
| `check:types` | `types/` is up to date and compiles |
| `check:gates` | negative tests for the gates: breaks a temporary copy of the repo (masked cells, formatted leaks, missing access cases, wrong search ids, CLDR drift, snake_case keys, non-canonical JSON, dashboard fixtures, unsafe links and widget URLs, stat encodings, detail page rules, lazy stat money scale, auth layout and links, the Xitekit page, the dashboard access case, off-site action URLs, path-like keys, auth and notification links, partial reloads, money scale, password echo, page-form errors, rate-limited submits and the `X-Xitekit` header, filter defaults and blank values, action-call answers and widget actions, Inertia visits over a bad filter, expected response headers and declared rate limits) and expects each gate to fail; a few gates also check that an allowed variant passes |
| `check:licenses` | dependency licences in `package-lock.json` are on the allowlist |
| `check:scrub` | no private names in the tree (`scripts/check-scrub.sh`) |
| `check:links` | relative Markdown links and backticked repository paths in the top-level Markdown files and all Markdown under `docs/` exist (`scripts/check-links.mjs`) |
| `check:agents` | `docs/agents/contract-map.md` matches `npm run gen:agents`, every decision from D35 has a row, and the paths named in `AGENTS.md` and `llms.txt` exist (`scripts/gen-agents.mjs`) |
| `check:all` | everything above with `XK_STRICT_DATA=1`, plus the `LICENSE` checksum and gitleaks when installed: the local mirror of CI ([`ci.md`](ci.md); CI runs only when started by hand) |

`npm run gen:types` regenerates `types/`; `npm run fix:canonical` rewrites fixtures into canonical form.

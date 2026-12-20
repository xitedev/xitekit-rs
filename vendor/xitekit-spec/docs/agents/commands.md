# Commands and what their failures mean

What each check verifies, for humans: `docs/checks.md`. All commands run from the repository root after `npm ci` (Node.js 22.13 or later; `check:all` also needs ripgrep and `sha256sum`).

| Command | Runs | A failure means |
| --- | --- | --- |
| `npm run check:schema` | `scripts/validate.mjs` | a schema does not compile, a fixture under `valid/` fails or one under `invalid/` passes, a schema lacks valid or invalid fixtures, or a rule JSON Schema cannot express is broken (unique ids, spans, money scale, chart data, `localHref` targets). The message names the fixture and the Ajv errors or the rule. |
| `npm run check:canonical` | `scripts/check-canonical.mjs` | a fixture or dictionary is not canonical JSON: run `npm run fix:canonical`. |
| `npm run check:version` | `scripts/check-version.mjs` | `SPEC_VERSION`, `package.json`, every schema `$id` and a `CHANGELOG.md` heading for the version disagree: redo the version bump (`AGENTS.md`). |
| `npm run check:cases` | `scripts/check-cases.mjs` | a scenario case breaks a lint or its oracle. Examples: step lists differ between files, an expected answer is not what the decision requires, a leak value is undeclared, or a required access case is missing. The message starts with the file and the step id and ends with the decision number to read. |
| `npm run check:vectors` | `scripts/check-vectors.mjs` | a codec or rule vector (search, money, phone, mask, widget query, title, CSP, cookies) disagrees with the reference oracle in `scripts/lib.mjs`. Without `XK_STRICT_DATA=1`, CLDR or libphonenumber data drift only warns. |
| `npm run check:i18n` | `scripts/check-i18n.mjs` | `i18n/uk.json` lacks a key or a placeholder of `i18n/en.json`, or has an extra one. |
| `npm run check:types` | `scripts/gen-types.mjs --check`, `tsc` | `types/index.d.ts` is stale (run `npm run gen:types`), or the generated types do not compile. |
| `npm run check:gates` | `scripts/check-gates.mjs` | a negative gate passed: its break of a temporary copy no longer makes the named check fail, or fails with other text. Either the checker lost a rule, or the fixture the gate edits changed (fix the gate's step ids). A crash (`TypeError`) usually means a gate edits a step that no longer has the shape it expects. |
| `npm run check` | all of the above | the first failing check stops the chain. The run takes a few minutes, and `check:gates` is the slow part. |
| `npm run check:links` | `scripts/check-links.mjs` | a relative link or a backticked repository path in a top-level or `docs/` Markdown file does not exist. |
| `npm run check:agents` | `scripts/gen-agents.mjs --check` | `docs/agents/contract-map.md` or `docs/case-dsl-reference.md` is stale (run `npm run gen:agents`), a case DSL key is used by no valid fixture (D139), a decision from D35 on has no heading, `AGENTS.md` is over 200 lines or names a missing path, `README.md` is over 60 lines (move prose into `docs/` and its index `docs/README.md`), or `llms.txt` links a missing file. |
| `sh scripts/check-scrub.sh` | forbidden-term scan | a private name or a term on the forbidden list is in the tree: replace it with "Acme" or "a downstream app". |
| `npm run check:licenses` | `scripts/check-licenses.mjs` | a dependency licence is not on the allowlist. |
| `npm run build:pages` | `scripts/build-pages.mjs` | a published schema whose `$id` is not the URL it would be served at, a release tag whose `SPEC_VERSION` differs from its name, `schema/` that differs from the tag of the same version, or no released version to publish. Builds `_site/` for `.github/workflows/pages.yml`. |
| `npm run check:all` | `scripts/check-all.sh` | any of the above with `XK_STRICT_DATA=1`, the `LICENSE` checksum, the changelog guard (a contract path changed against `origin/main` without `CHANGELOG.md`), or gitleaks when installed. |

## Fast loops

These scripts can run on their own while you iterate. Run the full chain once before you commit.

- `node scripts/check-cases.mjs` checks cases only, in seconds.
- `node scripts/check-vectors.mjs` checks vectors only.
- `node scripts/validate.mjs` checks schemas and fixtures.

CI (`.github/workflows/ci.yml`) runs only when started by hand. Never start it without being asked: run `npm run check:all` locally instead (`docs/ci.md`).

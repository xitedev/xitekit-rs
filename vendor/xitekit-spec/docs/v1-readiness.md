# 1.0 readiness

**Released as `1.0.0` on 2026-12-08.** This file is kept as the record of the gate; items it lists as open or deferred are 1.x work (`docs/security.md` §9 rows marked 1.1, `docs/backlog.md`).

It recorded what stood between the alpha line (the file was started at `0.6.0-alpha.15`) and `1.0.0`, with a proposed resolution for each item and who decided it. It was a working checklist (XIT-194), not part of the contract; `docs/decisions.md` is the record of what is decided. Text below keeps the wording it had while the gate was open.

**Exit rule (owner, 2026-12-07).** The spec leaves alpha when the whole xitekit plan is done for **xitekit-spec, xitekit-rs and xitekit-vue**: the task indexes of their `docs/backlog.md`, the open items of this document (§1 to §6), a green run of every required access case against xitekit-rs (the reference backend), and green renderer tests in xitekit-vue. **xitekit-php is not part of the 1.0 gate**: it is deferred and conforms to 1.x later by running the same cases. Its gaps are fixed in 1.x as additive changes; a gap that needs a rejected-JSON change waits for 2.0. After `1.0.0` every change that rejects previously valid JSON is a major bump (`docs/versioning.md`), so every such change should land before it.

Legend for **Who**: *spec* = decided in this repository as an additive decision (decision, fixtures, gates, cross-review); *owner* = a product or contract-break call for the owner; *owner (confirm)* = the spec proposes, the owner confirms because `docs/backlog.md` (SPEC-2) names it a product choice; *packages* = work in xitekit-rs or xitekit-vue (xitekit-php follows in 1.x).

## 1. Versioning rules that must be settled first

These decide what "1.x is compatible" means; the rest of the list depends on them.

| Item | Problem | Proposed resolution | Who |
| --- | --- | --- | --- |
| Closed objects and minor releases | **Done**: D115 (owner 2026-12-07, option (a)): consumers ignore unknown keys, discriminators fail closed or show a placeholder, producers stay strict, no version header. | | |
| "Behaviour to adopt" after 1.0 | **Done**: D116 (owner 2026-12-07): every SEC case lands before 1.0; after it, a case for an existing rule is a minor with "Behaviour to adopt", a new requirement is a major; required cases carry `since`. | | |
| Data versions | **Done**: D117 (owner 2026-12-07): display-only and wider-validity updates are minors (`### Data`), narrower validity is a major unless a standard's own correction; verdicts are never skipped. | | |
| Release path | **Done**: D118 (owner 2026-12-07): straight to `1.0.0`, schemas published at their `$id` and never changed, packages on their own semver. | | |

## 2. Open questions

From "Still open" in `docs/decisions.md` (resolved ones are not listed). Q15 (the case DSL, D139), Q20 (`include=`, D120 with the access case of D141) and Q21 (the `uk` review, owner 2026-12-08) are closed.

| Item | Topic | Proposed resolution | Kind | Who |
| --- | --- | --- | --- | --- |
| 6 | More widget types (lists, progress) | Not in 1.0: `component` blocks (D77) and charts (D78) cover the known cases; new types stay additive. | Decide "not in 1.0" | owner (confirm) |
| 27 | Other second factors (WebAuthn and passkeys, passwordless enrollment, SMS / email / messenger, push) | Product scope. Proposal: passkeys in 1.x, no SMS; 1.0 ships TOTP and recovery codes. Note that passkeys relax D76 (a `profile.twofactor` form without a password or `code` field is invalid today, `twoFactorResponse` is "exactly one of", the challenge refuses "both or neither"), so they are additive only for renderers pinned on that version. | Scope | **owner** |
| — | Sign-in through external identity providers (OAuth, "Socialite"-style) | **Done**: D215 (owner 2026-12-11, strict v1): optional `providers` on `auth.login` (`localHref` start endpoints, built-in marks), the `profile.social` preset, a server-side flow record, one refusal for every cause and no path past the two-factor challenge; only existing accounts, links only from the re-authenticated profile. | Scope | owner |
| — | An MCP server for AI agents with OAuth 2.1 and personal tokens | **Done** (contract): D241 to D243 (owner 2026-12-13): the `auth.consent` and `profile.mcp` presets, levels read, write and full within the actor's permissions, the security profile in `docs/security.md` §10; the server side ships in xitekit-rs. | Scope | owner |

## 3. The breaking batch (before 1.0)

Done: D112 in 0.7.0-alpha.0 (XIT-216). `up`/`down` kept, both detail layouts kept in 1.x. Deviations: the column half of open question 25 needs nothing new (a column marks a secret only by `masked`, already checked); the cell-name check also rejects two plain columns with one name; the D51 and D76 autocomplete rules also cover a command's `fields`. Open questions 25 and 29 are resolved and left §2.

Each item rejects JSON that validates today. The proposal is one marked breaking release (`0.7.0-alpha.0`) with a migration note per item; the project rules make that an owner call.

| Item | Change |
| --- | --- |
| Open question 25 | Secret query sources rejected by `check:schema`. |
| Open question 29 | `table.createForm` / `table.editForm` removed (their descriptions say "Deprecated (D80)"). `can` stays a free map, so `can.create` / `can.update` remain valid command keys. |
| D29, D51 | A field a server adds to a preset form without a dictionary row and without `label`: checkable only at page level (the form plus `xk.i18n`), so the check runs on Xitekit pages, not on bare forms. Otherwise it stays review-only (§4). |
| D51 | `autocomplete: "current-password"` required on `current_password`. |
| D76 item 9 | `autocomplete: "one-time-code"` on the challenge `code` field and `"off"` on `recovery_code` of `auth.twofactor` forms. |
| D52 | Reorder `keys` unique by `String(key)` (`[1, "1"]` invalid). |
| D92, D93 | Keep or remove `{op: "up" \| "down"}`: renderers no longer send them; servers accept them. Proposal: keep (harmless, used by scripts). |
| D72 | A `history` widget id of `filter`, `search`, `sort`, `page` or `strict` invalid (the page-query half stays review-only). |
| D90 | Stack child names unique among the table's cell names, checked where `table` and `table-data` travel together (`tableWidgetResponse`, Xitekit table pages, cases). |
| `tags.suggestions` | Unique, non-empty, at most 255 (the field description says it is not machine-checked to avoid rejecting older fields). |
| D77 | Record the decision to keep both detail layouts (`sections` + `widgets`, and `blocks`) in 1.x, or retire `sections`. |

## 4. Rules that hold only through review

MUSTs and SHOULDs no checker or case enforces today (`docs/security.md` §9, `docs/fixtures.md`, decisions). Each gets a case, a checker, or an explicit "stays review-only".

| Rule | Plan |
| --- | --- |
| SEC-1 two-factor (D76) | **Done**: D91, seven `two-factor-*` required cases. |
| Options, resolve and validate oracles (options done by D101, validate by D102, resolve by D103); palette scope (D79; done by D105); notifications and `menuBadges` scope (D75; done by D104) | Case: one DSL extension for plain-JSON steps with expected bodies and `leaks`, then one case per endpoint group (SEC-1). |
| Account enumeration (`docs/security.md` §2: login, forgot, register, reset) | **Done** for login, forgot and reset: D106, required case `access/account-enumeration`; registration done by D107; timing stays review-only. |
| Phone accounts (D109: one answer per number, code rules, silent per-number limits) | **Done**: D111, required case `access/phone-enumeration`; the rest is in the `docs/security.md` §9 table (number changes and code-page leftovers: Case, SEC-4; timing, budgets and SMS text: Accepted) |
| Detail blocks other than activity (D77; activity entries and pages are `access/detail-activity`), charts derived from masked values (D78; figure scope and refresh are in `access/dashboard-widgets`) | Case (SEC-4), per the `docs/security.md` §9 table; the rest of D90 is **done** (D145, `access/relation-counts`) |
| Run progress and channel authorization (D82; the generate endpoint D81 is `access/generate-scope`) | Own-session runs are `access/action-per-row-policy` (D132), the notifications channel per actor is `access/notifications-scope` (D137); subscribe after sign-out: Case (SEC-4); another actor's run: done (D151, step `as`); closing an open socket: Accepted (package test) |
| Widget and page reorder (D92, D93): a widget table's own endpoint (pending); a page table without `sortableRows` (404) is pinned by the required case `access/scoping` (XIT-251) | **Done** for the widget endpoint (D136, `access/widget-reorder`) and page tables (`access/scoping`); a widget on a detail page (D144, `access/detail-widget-reorder`) |
| D93 default order of `sortableRows` tables on real servers; the renderer's default-order and on-screen-keys rule | Server half: a case with a table `GET` without `sort`; renderer half: review-only (accepted). |
| `leaks` for `action-per-row-policy`, `hidden-not-saved`, `locked-selection`; upload and media access; child-form handles | SEC-2: fixtures, multipart steps, `X-Xitekit-Parent` steps. |
| D91 remainder (`no-store` on two-factor answers is pinned in the `two-factor-*` cases, XIT-251; remember-device is the required case `access/two-factor-remember-device`, D138): concurrent recovery-code use, a successful confirm or disable, the challenge page title | Per the `docs/security.md` §9 table: replayed attempt counter, lock `Retry-After`, challenge document `no-store`: Case (SEC-4); setup, confirm and disable: Case + DSL, 1.1 (scope freeze); concurrency: Accepted; the title is in the D125 Case row |
| D76 item 4 recovery-code entropy; item 9 `autocomplete` of challenge fields | Entropy: review-only (accepted); `autocomplete`: checked on `auth.twofactor` forms (done, D112). |
| D72 page handler echoes the query unchanged; app parameters never start with `{id}[` | Review-only (accepted); a case could pin the echo. |
| D17 widget table ids distinct from page tables across pages | Review-only (accepted): it spans pages. |
| D78 time buckets evenly spaced; an embedded chart block with no data left out | Checker for the second (detail payload); the first stays review-only. |
| D108 fitted value axis (no zero crossing, bounds as axis ends) and distinct tick labels | Renderer tests in xitekit-vue; review-only here (accepted). |
| Search on PostgreSQL and MySQL collations (vectors run on SQLite only) | Package conformance in xitekit-rs (xitekit-php in 1.x). |
| Two-factor one-time setup values and codes never logged or kept (`docs/security.md` §9) | Review-only (accepted). |
| `docs/security.md` §9 remainder (XIT-303) | **Classified** in the §9 table: each rule is a Case (SEC-4, DSL as it is), a Case + DSL (SEC-5, a case to write before 1.0 after one DSL extension: cross-actor capture (done, D151), mid-case access change (done, D153), server-generated two-factor secret (done, D155), recorded mail (done, D158), `at` and cursor and idle lifetimes outside `auth` (done, D161); the rest, a richer rule vocabulary and `419` among it, marked 1.1 by the scope freeze of 2026-12-08) or Accepted (review-only through 1.x, with its reason). SEC-4 and SEC-5 are 1.0 work |
| `docs/security.md` §8 renderer duties (no persistence of handles, escaping, fail closed) | Renderer tests in xitekit-vue; review-only here (accepted). |
| D51 renderer MUST NOT render a form whose input names repeat (`docs/fixtures.md`) | Renderer test in xitekit-vue; review-only here (accepted). |
| D115 renderer duties: ignore unknown keys outside commands, drop commands with unknown keys, placeholder for unknown types, fail closed on an unknown field type | Renderer tests in xitekit-vue against the consumer fixtures; review-only here (accepted). |
| SEC-3: response headers, history keys, CORS, the one-time secret dialog, signed media URLs | Spec cases `access/security-headers` (D133) and `access/signed-media` (D134); the rest is package work. |

## 5. Conformance, tooling and documents

| Item | Why it matters for 1.0 | Proposed resolution | Who |
| --- | --- | --- | --- |
| A case runner against real backends | The required access cases are checked for consistency here; a backend proves conformance only by running them. | xitekit-rs test adapter (D91: credentials, limits) and a runner that passes every required case; xitekit-php runs the same cases in 1.x. | packages |
| CI | Workflow prepared for the xitedev self-hosted runners, on push to `main` and same-repository pull requests since 2026-12-15 (`docs/ci.md`, XIT-246); `npm run check:all` mirrors it locally. | Owner starts runs when wanted; a green manual run on `main` before the 1.0 tag. | **owner** |
| `docs/02-schema-contract.md` | **Done** (XIT-304): kept as a non-normative overview (XIT-197) with stable section numbers; an errata table lists what changed, the §2, §2.1 and §4 examples are schema-valid copies of fixtures, the preset map moved to `docs/columns.md`, and §7 points to `docs/fixtures.md`. | — | spec |
| README | **Done** at `1.0.0`: the status line names the 1.x stability promise. | — | spec |

## 6. Owner calls

1. ~~Forward compatibility in 1.x~~: owner 2026-12-07, renderers ignore unknown keys (D115).
2. ~~Versioning of new required cases and behaviour changes after 1.0~~: owner 2026-12-07, D116.
3. ~~Release path and the data-version rule~~: owner 2026-12-07, D118 and D117.
4. ~~The breaking batch of §3~~: owner 2026-12-07, yes, as one `0.7.0-alpha.0` release before 1.0.
5. Open question 27: owner 2026-12-07, TOTP and recovery codes in 1.0, passkeys in 1.x (phone codes are a first factor only, D109). Still open: external identity providers, including whether an IdP sign-in may skip the two-factor challenge.
6. ~~Confirm the proposals for Q20 and open questions 1, 4, 5 and 6.~~ Owner 2026-12-07: open question 4 = `full` and `partial` masks, no `email` mask; Q20, 1 and 6 go into 1.0 (`include=`, non-geographic numbers, list and progress widgets); 5 decided by D110 in the spec (the owner may revisit).
7. ~~Q21~~: owner 2026-12-08 reviewed the `uk` catalog and accepted all 14 questions (XIT-277); `ru` and `ka` were removed by D129.
8. ~~Un-defer xitekit-php~~: owner 2026-12-07, xitekit-php is not part of the 1.0 gate; it conforms to 1.x later and its gaps are additive (a rejected-JSON gap waits for 2.0). CI before the tag stays in §5.
9. ~~Open question 32~~: decided by D107 (a sign-up never signs in).

## 7. Proposed order of work

This checklist is XIT-194. Numbers issued by the coordinator: XIT-195 (open questions 24 and 30), XIT-196 (a downstream gap, D95), XIT-197 to XIT-199. SPEC-2 says one question per PR, so a numbered group lands as one PR per open question or rule.

| Number | Group | Items |
| --- | --- | --- |
| XIT-195 | Additive form and table protocol | Open questions 24 (D94) and 30 (D96): done |
| XIT-197 | Decisions without new wire, and documents | Open question 26 (done, D97); the `$v` rule (done, D98); §5 document clean-up: banner, backlog sections, CI notes (done); the `02-schema-contract.md` sections done in XIT-304 |
| XIT-198 | Additive widgets and blocks | Open question 28 (done, D99) |
| XIT-199 | Security cases, first group | SEC-1 plain-JSON oracles: options scope (done, D101); validate (done, D102); resolve (done, D103); notifications and `menuBadges` (done, D104); palette (done, D105); account enumeration (done, D106, D107) |
| later numbers | Security cases, rest | SEC-4 (every **Case** row of the `docs/security.md` §9 table, one group per commit) and SEC-5 (the DSL extensions D151, D153, D155, D158, D161; the remaining rows are marked 1.1 by the scope freeze of 2026-12-08) |
| XIT-216 | Breaking batch | §3: done (D112, 0.7.0-alpha.0) |
| XIT-217, XIT-218, XIT-219, XIT-220 | Owner-confirmed additive items (2026-12-07) | Open question 4 (`full`, `partial` masks, XIT-217: done, D113), open question 1 (non-geographic numbers, XIT-218: done, D114), open question 6 (list and progress widgets, XIT-219: done, D119), Q20 (`include=`, XIT-220: done, D120); open question 5 done (D110) |
| XIT-241 | Roadmap P1.1 | Exit rule: 1.0 without xitekit-php (done) |
| XIT-242 | Roadmap P1.2 | Compatibility in 1.x: consumers ignore unknown keys (done, D115) |
| XIT-243 | Roadmap P1.2 | "Behaviour to adopt" after 1.0 and `since` on required cases (done, D116) |
| XIT-244 | Roadmap P1.2 | Data updates: CLDR, ICU, libphonenumber, ISO 4217 (done, D117) |
| XIT-245 | Roadmap P1.2 | Release path (done, D118) |
| XIT-246 | Roadmap P1.3 | CI on self-hosted runners, manual runs only (done) |
| XIT-247 | Roadmap P1.4 | `SECURITY.md`, `CONTRIBUTING.md`, README status, link check (done) |
| XIT-227 | Owner ask (2026-12-07) | Document head metadata: title, description, theme colour, robots, Open Graph on guest pages (done, D125) |
| after owner word | Scoped features | Open question 27 (passkeys in 1.x, owner 2026-12-07); external identity providers |
| done | Q15 freeze | D139 (`0.8.0-alpha.1`): `$v: 1`, `docs/case-dsl.md` (freeze rules, runner profile), `docs/case-dsl-reference.md` |

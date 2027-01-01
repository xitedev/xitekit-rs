# Backlog

Self-sufficient briefs for work that has not started yet. Paste one task into Claude Code (or follow it yourself). Do not treat this file as permission to merge, tag, or publish.

Related package repositories: [xitekit-vue](https://github.com/xitedev/xitekit-vue), [xitekit-rs](https://github.com/xitedev/xitekit-rs). The PHP package is deferred and not part of the 1.0 gate (see the last row of the index).

## Current state

`1.0.0` is released (2026-12-08, tag `v1.0.0`, schemas on Pages). Read `SPEC_VERSION` and `CHANGELOG.md` for the current version; `docs/v1-readiness.md` is the record of the 1.0 gate, and its open or deferred items are 1.x work. The task index below marks which briefs are done.

Task ids recorded after the fact (2026-12-08; `main` history is not rewritten): D136–D138 (`dc58720`, `b31adc7`, `a6752ff`) are XIT-306; the agent docs of roadmap P5.1 (`128bb3e`) are XIT-307; the case DSL freeze D139 (`43f2204`, with the follow-up `5f5d823`) is XIT-308; the breaking notifications-channel fix (`b441e5b`, `0.8.0-alpha.0`) belongs to XIT-296 with open question 33. Every commit title carries its `XIT-NNN` from now on.

## How to run a task

1. Take **one** task from the index. If `Can start` is not "now", wait for the dependency.
2. Request a new task id from the register in [xitedev/tasks](https://github.com/xitedev/tasks) if you do not already have one. Ids are issued only into that register. **Do not invent an `XIT-NNN`. Do not edit `REGISTER.md` yourself.**
3. Branch from a fresh `origin/main`: `xit-NNN-short-slug` (lowercase, for example `xit-079-detail-page`).
4. Open a pull request titled `[XIT-NNN] …` (English body: What / Why / How verified / Deferred / Open questions). No private names, no AI trailers.
5. Review loop: fix, then re-review, until the review is **clean (0 blocker, 0 should)** before asking to merge. Cheap, safe nits may be fixed in the same loop.
6. Merge only on the owner's explicit word for that specific merge. Squash unless the owner says otherwise. No tags, no GitHub releases, no package publish, no new repository or reserved package name, without a separate word. When you squash through the API, pass `commit_title` and a non-empty `commit_message` you wrote yourself, then check the resulting commit: GitHub's default squash message adds a `Co-authored-by` trailer for every PR commit author other than the squash commit's author.
7. Git identity **only in this repository** (never `git config --global`): `user.name=xitedev-cyber`, `user.email=364788883+xitedev-cyber@users.noreply.github.com`.
8. Commits: small conventional commits. No `Co-Authored-By`, `Made-with`, `Generated-with`, or similar trailers.
9. Never print environment secrets or access tokens. Never weaken hooks or skip secret scans to hide a finding.

## Security and contract checklist

Walk the whole `git diff origin/main...HEAD` against this list before every hand-off and before every push.

1. **Contract.** Follow `SPEC_VERSION` on `main` and every decision merged in `docs/decisions.md`. Do not silently diverge. A payload that validated before must keep validating, or the change is marked Breaking in `docs/versioning.md` and `CHANGELOG.md`. Update every place a rule appears: `docs/decisions.md`, `docs/security.md`, the overview in `docs/02-schema-contract.md` where it states the rule, `docs/dashboard.md`, `docs/detail.md`, `docs/fixtures.md`, schemas, fixtures, case DSL, checkers and their gates, i18n in both locales (`en`, `uk`; D129), generated `types/`, `SPEC_VERSION` / `$id` / `package.json` / `CHANGELOG.md` when the version changes.
2. **URLs.** Same-origin rules stay intact (`localHref`, `navHref`, `endpoint`). No new open redirect. Computed targets stay `endpoint + "/" + encodeURIComponent(String(key))` (D25).
3. **Secrets and XSS.** No password or secret echo in fixtures, examples, or error bodies. Fixture data is synthetic only (`example.test`, never real people or tenants).
4. **Names.** No private application, company, host, or person names in this public repository or in the PR body. Say "a downstream app".
5. **Checks.** `npm ci && npm run check` (all of `check:schema`, `check:canonical`, `check:version`, `check:cases`, `check:vectors`, `check:i18n`, `check:types`, `check:gates`). CI also runs gitleaks on the full history, a dependency-license allowlist and a `LICENSE` checksum (`.github/workflows/ci.yml`). The workflow runs only by hand (`docs/ci.md`); before every push run `npm run check:all` locally. A contract-path change against `main` needs a `CHANGELOG.md` entry; follow `docs/versioning.md` when `SPEC_VERSION` changes.
6. **Tests.** Every new or changed rule has valid and invalid fixtures as claimed, and a checker change has a gate in `scripts/check-gates.mjs`. Hostile fixtures stay invalid.

## Task index

| Id | Title | Priority | Dependencies | Can start |
| --- | --- | --- | --- | --- |
| *(XIT-077)* | D35+: answers to the open questions (D35–D53, `0.3.0-alpha.2`) | P0 | — | **Done** in `0.3.0-alpha.2`. |
| SPEC-1 | Detail page kind, richer stat values, lazy stat widget | P1 | — | **Done** in `0.4.0-alpha.0` (XIT-088, #7): D54 detail page, D55 stat value types, D56 lazy stats. Follow-up: access cases once the case DSL can declare them. |
| SPEC-2 | Remaining still-open contract questions | P2 | Several need an owner decision first; some are touched by XIT-077 | One question per PR. **Done so far:** D57 integer keys ≤ 2^53−1 (XIT-091, #8, `0.5.0-alpha.0`, breaking); D58 options `values[name]=` encoding (XIT-096, #9, `0.5.0-alpha.1`); D59 modal commands (XIT-097, #10, `0.5.0-alpha.2`); D60 tags / text_list values, Q18 (XIT-099, #11, `0.5.0-alpha.3`); D61 `nullable` on every filter (XIT-100, #12, `0.5.0-alpha.4`); D62 default widget `span`, question 12 (XIT-101, #13, `0.5.0-alpha.5`); D63 `attrs` on `select`, question 19 (XIT-102, #14, `0.5.0-alpha.6`); D64 `delta.label`, question 8 (XIT-103, #15, `0.5.0-alpha.7`); D65 layout default `guest`, question 9 (XIT-104, #16, `0.5.0-alpha.8`); D66 `state.token` issue and rotation, Q16 (XIT-105, #17, `0.5.0-alpha.9`); D67 `model.version`, question 2 (XIT-106, #18, `0.5.0-alpha.10`); D68 breaking batch, questions 10 (rest), 13, 15, 18, 22, 23 (XIT-107, #19, `0.6.0-alpha.0`, **breaking**, owner approved); D69 upload answer and `file` / `media_gallery` value (XIT-121, #20, `0.6.0-alpha.1`); D70 `key` in `validateRequest` and D71 translatable values of every type (XIT-138, `0.6.0-alpha.2`). |
| XIT-151 | Several interactive tables on one page: opt-in query namespace per lazy table widget (D72) | P1 | — | **Done** in `0.6.0-alpha.3` (D72): `features.history`. Additive on the wire; amends D14. |
| XIT-152 | Child forms: open a related form from a form, pass parameters, return the created record, guard unsaved changes | P1 | — | **Done** in `0.6.0-alpha.4` (D73): `fillFrom`, `parent` handle in `X-Xitekit-Parent`, answer back, depth 3, `page.confirmDirtyLeave`. Additive. |
| XIT-153 | Security model chapter (secure by default, D74), then live menu badge counts (D75, own PR) | P1 | — | **Done**: D74 in `0.6.0-alpha.5` (`docs/security.md`, `saveResponse.secret`, serialized widget queries), D75 in `0.6.0-alpha.6` (`menuBadges` on the notifications poll). |
| XIT-164 | Two-factor authentication in the core: TOTP challenge, recovery codes, profile settings (D76) | P1 | — | **Done** in `0.6.0-alpha.7` (D76). Package work: xitekit-rs primitives and guard, xitekit-vue challenge toggle and settings flow (their backlogs). |
| XIT-165 | Chart widget: ten kinds, value-only data, live refresh (D78) | P1 | — | **Done** in `0.6.0-alpha.9` (D78). Package work: xitekit-rs data builder (XIT-166), xitekit-vue renderer (XIT-167). |
| XIT-168 | Detail pages built from typed blocks, header status and meta (D77) | P1 | — | **Done** in `0.6.0-alpha.8` (D77). Package work: xitekit-rs block builders (XIT-169), xitekit-vue blocks rendering (XIT-170). |
| XIT-178 | Renderer gaps from the vue audit: palette server search, `createForm`/`editForm`/`fillOnCreate`, `generator` protocol, realtime events, chart table keys, `rulesClient` vocabulary (D79–D84) | P1 | — | **Done** in `0.6.0-alpha.10` (D79–D84). Package work: xitekit-rs endpoints and builders, xitekit-vue renderer (their backlogs). |
| XIT-181 | Profile area and safe actions: page tabs, server-driven user menu, one-click actions confirmed by default, app version next to the brand (D85–D87, D89) | P1 | — | **Done** in `0.6.0-alpha.11`. Package work: xitekit-vue tab bar, user menu, default dialog; xitekit-rs builders. |
| XIT-183 | Time zone and hour cycle for instants, `xk.datetime` (D88) | P1 | — | **Done** in `0.6.0-alpha.11`. Package work: xitekit-vue formatting and datetime input; xitekit-rs setting; apps store the choice. |
| XIT-182 | Table column variants: stack, relations, counters, badge and status variants, click to filter, related-table links (D90) | P1 | — | **Done** in `0.6.0-alpha.12`. Package work: xitekit-vue cells, xitekit-rs builders for related-table links and scoped counts. |
| XIT-189 | Row reordering in lazy table widgets, `features.reorder` (D92) | P2 | — | **Done** in `0.6.0-alpha.14`. Package work: xitekit-vue VUE-20 (XIT-177). |
| XIT-191 | Page tables reorder only in the default order, with on-screen keys (D93, answers open question 31) | P2 | — | **Done** in `0.6.0-alpha.15`. Package work: xitekit-vue page-table reorder; servers check the default order of `sortableRows` tables. |
| XIT-195 | Additive form and table protocol from the 1.0 readiness list: the record on `/resolve` and options (open question 24), row-specific confirmation text (open question 30), one PR each | P2 | — | **Done**: open question 24 in `0.6.0-alpha.16` (D94), open question 30 in `0.6.0-alpha.18` (D96). Package work: xitekit-vue sends `key` and shows row confirmations; xitekit-rs loads the record on resolve and options and builds `confirms`. |
| XIT-196 | Owner-scoped create forms as modals from detail pages, `formRef.keyless` (D95) | P1 | — | **Done** in `0.6.0-alpha.17`. Package work: xitekit-vue skips the key; xitekit-rs builder flag. |
| XIT-197 | Decisions without new wire and document clean-up from the 1.0 readiness list: open question 26, the `$v` rule, stale documents, one PR each | P2 | — | Open question 26 **done** (D97, no schema change); the `$v` rule **done** in `0.6.0-alpha.19` (D98); stale documents cleaned up (`02-schema-contract.md` marked as overview, this file's current-state and open-question sections, CI notes). Fixing the contradicting sections of `02-schema-contract.md` stays in `docs/v1-readiness.md` §5. |
| XIT-198 | Older entries of an activity block, "load more" (D99, answers open question 28) | P2 | — | **Done** in `0.6.0-alpha.20`. Package work: xitekit-vue "load more"; xitekit-rs activity page builder. |
| XIT-203 | Page commands on dashboards, `buttons` (D100) | P1 | — | **Done** in `0.6.0-alpha.21`. Package work: xitekit-rs `Dashboard` commands; xitekit-vue header commands on dashboards. |
| XIT-199 | SEC-1 first group: options, resolve and validate oracles, palette and notifications scope, account enumeration (one PR per case group) | P1 | — | Options scope **done** in `0.6.0-alpha.22` (D101, `access/options-scope`); live validation **done** in `0.6.0-alpha.23` (D102, `access/validate-scope`); resolve **done** in `0.6.0-alpha.24` (D103, `access/resolve-scope`); notifications and `menuBadges` **done** in `0.6.0-alpha.25` (D104, `access/notifications-scope`); palette **done** in `0.6.0-alpha.26` (D105, `access/palette-scope`); account enumeration **done** for login, forgot and reset in `0.6.0-alpha.27` (D106, `access/account-enumeration`); registration in `0.6.0-alpha.28` (D107, #52, a follow-up under the same number). Done. |
| XIT-214 | Fitted value axis for unstacked line and scatter charts, bounds as axis ends, distinct tick labels (D108) | P2 | — | **Done** in `0.6.0-alpha.29` (#53). Package work: xitekit-rs `y_scale` / `y_min` / `y_max` (XIT-211), xitekit-vue axis (XIT-212). |
| XIT-210 | Phone accounts: phone sign-in and sign-up by code, reset by code (D109), and the required case `access/phone-enumeration` (D111) | P1 | — | **Done** in `0.6.0-alpha.30` (#55) and `0.6.0-alpha.32` (#57). Package work: xitekit-rs phone flows and test adapter (XIT-215), xitekit-vue code pages. |
| XIT-216 | The breaking batch before 1.0 (D112): secret `dependsOn` sources, `createForm`/`editForm` removed, preset labels, autocomplete tokens, reorder keys, history ids, cell names, tag suggestions | P1 | owner approval (2026-12-07) | **Done** in `0.7.0-alpha.0`. Package work: repin; drop the table form builders (rs), drop `createForm`/`editForm` handling (vue). |
| SEC-1 | Access cases for the review-only security items: run progress and channels (D82: own-session runs done, D132; the notifications channel per actor done, D137, `access/notifications-scope`; another actor's run done, D151), the two-factor remember-device cookie (D138, `access/two-factor-remember-device`: attributes, recovery-code exclusion, reset and `recovery-codes` revocation and expiry done; actor binding, other revocations and the validity oracle pending), the generate endpoint (done, D81, `access/generate-scope`, XIT-251), options scoping (done, D101), resolve and validate oracles (done, D102, D103), palette scope (done, D105), notifications and `menuBadges` scope (done, D104), account enumeration (done, D106, D107), detail blocks (D77: activity entries done, `access/detail-activity`, XIT-251; absent blocks and component props pending), charts (D78: figures inside the scope on every load done, `access/dashboard-widgets`, XIT-251; re-check after a revocation between loads, `max-age` below `refreshMs` and idle-session pending; data dropped on 403/401 is renderer review), relation counters and related-table links (D90: scoped counts and links independent of row existence done, `access/relation-counts`, XIT-251; single-relation scope pending), widget-table reorder endpoints (done, D136, `access/widget-reorder`; a detail-page widget scoped to its record pending), a page table without `sortableRows` answering 404 (done, D93, XIT-251), a `keyless` form load whose endpoint names an owner outside the actor's scope answering 404 (done, D95, XIT-251), row confirmation text without masked or reveal-only values (done, D96, XIT-251), activity pages (done, D99, XIT-251: filtering, record and session binding, scope, `no-store`; actor binding done, D151; another block's cursor, block re-check `404`, page-ability `403` done, D157; pending: expired cursors), dashboard page commands (done, D100, XIT-251), document head (D125: same head on `auth` pages for every visitor, `X-Robots-Tag`, `data-xk-head` ownership) | P1| case DSL support for those endpoints | After D74. One PR per group. Remaining items: see `docs/security.md` §9 table, SEC-4 and SEC-5. |
| XIT-174 | SEC-1 subset: access cases for the two-factor endpoints (D76: expired challenge, attempt cap, per-actor throttle, replayed code, no bypass through reset or remember-me, `actions` enforced, enrollment guard) | P1 | — | **Done** in `0.6.0-alpha.13` (D91: case DSL `session`, `at`, `restart`, `factor`, `auth`; seven `access/two-factor-*` cases). Package work: xitekit-rs test adapter and a runner that passes them. |
| XIT-599 | Active sign-ins in the profile, `profile.sessions`, and the password counter per sign-in (D254) | P1 | — | **Done**, unreleased. Package work: xitekit-rs registry, page and limiter (XIT-600), xitekit-vue page (XIT-601). |
| XIT-602 | A remembered browser: remember-me per browser, rotated, listed and ended in `profile.sessions` (D255) | P1 | XIT-599 | **Done**, unreleased. Package work: XIT-603 (xitekit-rs), XIT-604 (xitekit-vue). |
| XIT-605 | Confirmation of a new browser: the app code, or a mailed one-time code (D256) | P1 | XIT-602 | **Done**, unreleased. Package work: XIT-606 (xitekit-rs), XIT-607 (xitekit-vue). |
| SEC-2 | `leaks` for `action-per-row-policy`, `hidden-not-saved`, `locked-selection` (done, XIT-252); upload tokens `access/upload-token` (done, D128); media access `access/media-access` (done, D130); child-form handles `access/child-handle` (done, D131); run polls and run channels in `access/action-per-row-policy` (done, D132; another actor's run done, D151); the notifications channel for its own actor only in `access/notifications-scope` (done, D137; its login-session binding stays a review item) | P1 | case DSL multipart and nested forms | After D74. Remaining items: see `docs/security.md` §9 table, SEC-4 and SEC-5. |
| SEC-3 | Package follow-ups of `docs/security.md`: headers, history keys, CORS (spec case `access/security-headers`, D133, XIT-253), signed media URLs (spec case `access/signed-media`, D134), session cookies, `clearHistory` and secret answers (D135 in the `auth` cases), the one-time secret dialog and sign-out clearing (xitekit-rs, xitekit-vue backlogs) | P1 | — | Now, in the package repositories. |
| SEC-4 | Required access cases for the §9 rules marked **Case** in `docs/security.md` (XIT-303 classification): detail-page widget reorder, D90 rest, notifications channel session binding, generate `422`/handle, D95 owner re-check on every endpoint, palette cursors, options/resolve rest, upload caps, media cells and blocks, child handles on every endpoint, notifications pages, detail blocks, D99 rest, masked charts and `max-age`, sign-out and cookie rules, created-secret `no-store`, more header answers, login and palette throttles, twin `Set-Cookie`, phone leftovers, remember-device validity, two-factor replayed counter, signed URL end on sign-out and lifetime above 15 minutes, channel subscribe after sign-out, `include=` and engine rest, D125 head, nested forms beyond D142 | P1 | XIT-312 | In progress, one commit per group: detail-page widget reorder **done** (D144, `access/detail-widget-reorder`); D90 rest **done** (D145, `access/relation-counts`); generate `422` and suffix **done** (D146, `access/generate-scope`); D95 owner re-check on every call **done** (D147, `access/owner-form-calls`); palette cursors **done** (D148, `access/palette-scope`); options `search`, `key` and the `403` order **done** (D149, `access/options-scope`); options dependency values **done** (D150); engine-backed options **done** (D152, `access/search-engine-scope`); upload caps, twin form, hidden file field and list values **done** (D154, `access/upload-token`); notifications pages and one `404` **done** (D156, `access/notifications-scope`); D99 rest **done** (D157, `access/detail-activity`); created-secret `no-store` **done** (D160, `access/created-secret`). |
| SEC-5 | Case DSL extension and the cases marked **Case + DSL** in `docs/security.md` §9: cross-actor capture (done, D151, step `as`), a mid-case change of an actor's access (done, D153, step `becomes`; a value masked while indexed remains), a server-generated two-factor secret (done, D155, `factor.uri`), recorded mail (done, D158, `effects.mail`), `at` and declared cursor and idle lifetimes outside `auth` cases (done, D161, `cursorMinutes`, `idleSession`), a richer validation-rule vocabulary and `419` steps (deferred to 1.1 by the 1.0 scope freeze, owner 2026-12-08, with the other remaining rows: marked 1.1 in §9) | P1 | XIT numbers (coordinator) | Done for 1.0 (XIT-313); the rest is 1.1 work. |
| — | xitekit-php | — | — | **Deferred, not part of the 1.0 gate** (owner 2026-12-07, `docs/v1-readiness.md` exit rule): it conforms to 1.x later by running the same cases. Do not start package work. Keep this repo's docs accurate if a contract change mentions language packages; no PHP code here. |

Priority: **P0** is what a downstream Rust app needs to launch the auth flow and the dashboard (for the spec, that work is XIT-077). **P1** is the next contract slice those apps already workaround. **P2** can wait.

## Open questions and their status

The questions decided by XIT-077 are recorded in D35–D53 of `docs/decisions.md`. Open questions are the "Still open" list there; `docs/v1-readiness.md` gives each a proposed resolution and an owner.

---

## XIT-151 — Several interactive tables on one page

- **Priority:** P1 (owner requirement: several tables with filters, search, sort and pagination on one page is a must).
- **Dependencies:** none. **Can start:** now. Decision **D72**, `0.6.0-alpha.3`.

### Context

A dashboard or detail page can already hold several lazy table widgets with `features` (filters, search, sort, pagination). Their state is sent only on the lazy `url`: the Features section of `docs/dashboard.md` says "the page's own query string is never touched", and still-open question 7 of `docs/decisions.md` is marked resolved by D14 with "never on the page's query string". So a reload, a back/forward navigation or a shared link loses every widget's filters, page and search. Embedded widgets cannot paginate at all.

### Scope

D72 amends D14 (and the resolution of question 7). Additive on the wire; renderers change behaviour only for widgets that opt in (`### Behaviour to adopt` per `docs/versioning.md`).

- **Opt-in.** A new optional `features` flag (for example `history`, default `false`) puts a lazy widget's state into the page URL. Without it nothing changes.
- **Keys are flat strings.** A namespaced key is the literal prefix `{widgetId}[` followed by the bare key rewritten (`filter[x]` → `{id}[filter][x]`, `sort` → `{id}[sort]`, `search[sku]` → `{id}[search][sku]`). A client matches and rewrites keys as strings and never decodes them as nested objects, so `{id}[search]` and `{id}[search][field]` coexist as they do bare. Widget ids may contain `.` and `-`. Bare keys keep their meaning for the one page table of a table page; a table page keeps exactly one page table, and extra tables go on a dashboard or detail page. An app's own query parameters on such a page MUST NOT start with `{id}[` of a history widget (backend requirement; no new schema rejection).
- **Write and restore.** The renderer replaces the current history entry and the Inertia page object `url` (no request to the page URL), so D40 and D59 "full visit of the current page URL" and a reload keep the state; `return` path matching ignores the query. On load, reload and back/forward it reads the namespaced keys of each history widget and sends them to the lazy `url` as bare parameters. A blank parameter that clears a filter default (D36, D37) stays in the URL. After each answer the URL is rewritten from `meta` (D40, D42): `meta.ignored` entries dropped, page and perPage as applied. Keys of an absent or unknown widget id, or of a feature that is off, are dropped and never sent anywhere. Define a fallback for an over-long URL (state kept in memory only).
- **Server.** The page handler ignores namespaced parameters (never a 4xx because of them). The widget endpoint keeps all its checks (D41, D42, D48): a bad restored value is a 422 the widget shows with its filter errors, then the renderer drops that parameter; the page stays usable.
- Mapping vectors (page query + widget id + features → lazy request query, and the rewrite back) in `check:vectors`, including ids with `.` and `-`.
- Update `docs/dashboard.md` (features), `docs/detail.md`, §3 of `docs/02-schema-contract.md`, still-open question 7, CHANGELOG, version.

Out of scope: embedded widgets with pagination, sort, filters or search (use a lazy widget); table widget refresh (not in 1.0, D110; charts and lazy stats refresh by D78 and D110).

### Security

URL state holds only what a page table already puts in its URL (filter values, search terms, sort, page), so it reaches the address bar, history, shared links and access logs. That is why it is opt-in per widget. No token, selection or locked state ever goes into the URL (D66). A namespaced value is untrusted input to the widget endpoint exactly like a bare one. A shared link confers nothing: a widget the actor may not see is absent and its parameters are dropped silently, with no existence signal. `Referrer-Policy` and the post-login intended URL are covered by XIT-153.

---

## XIT-152 — Child forms and the unsaved-changes guard

- **Priority:** P1 (owner requirement).
- **Dependencies:** none. **Can start:** now. Decision **D73**, `0.6.0-alpha.4`.

### Context

`async_select` `create` / `edit` open a related form, and §5 of `docs/02-schema-contract.md` still shows `GET {endpoint}?…&parent=…` and says the saved `{value, label}` goes back into the parent field, but D59 left `parent` out of the contract. There is no way to pass the parent's current values, no depth limit, and `confirmDirtyClose` covers only closing a modal: leaving a page form with unsaved changes is unguarded.

### Scope

- **Presentation.** Child forms open as a modal stack over the parent form (page or modal); the parent stays mounted with its values, so closing the child returns to it unchanged. Page-to-page navigation to a child form and back is out of scope (it would need the parent's unsaved values stored across visits); the modal stack is the "back". In scope: `async_select` `create` and `edit`. Out of scope: `select` (static options), form-level commands, a table's `createForm` inside a form, and a child that needs the key of a parent that is not saved yet (the server offers `create` only when what the child needs exists).
- **Parameters.** `formRef.fill` as today, plus a map child field → parent field whose current values the client sends as fill (D58 encoding). Only key-like fields are mapped (D73's allowlist); a renderer sends nothing for a field locked by D66. Mapped values are untrusted fill and go through the §6a.6 allowlist.
- **`parent` handle.** An opaque server-issued handle on the child `formRef`, with D66 hygiene: at least 128 bits or a MAC, bound to actor, login session, parent form, field, parent record (or one create instance: issued per load, so two create forms open at once never share one) and depth. It is never in a URL, `return`, `Location`, toast, storage or log: the child sends it in a request header on every call (D73 chose the header for the save too, so the body schema stays closed). Session, CSRF, ability and scope run first; the handle is not a credential. One uniform refusal for a handle that cannot be resolved.
- **Trust.** Identity context (parent form, field, record, depth) comes only from resolving the handle; parent values are untrusted fill.
- **Answer back.** A save that carries `parent` MUST answer `saveResponse.model` `{key, label}`. `key` becomes the parent field's value (single) or is added (multiple); an `edit` child updates the label; dependent fields resolve as after a user change. The parent's own save re-validates the value against the field's options source and scope: a key is never trusted because a child returned it.
- **Depth.** A fixed maximum (for example 3 children). The server derives depth from the handle, never from a client counter, and offers no `create` / `edit` at the maximum; the client refuses to open deeper.
- **Unsaved-changes guard.** A named key for page forms (for example `page.confirmDirtyLeave`, with a stated default) next to `modal.confirmDirtyClose`; a modal stack asks for each dirty form it would close. Define "dirty" (values vs. the loaded ones, pending uploads of D69; locked values excluded). Exemptions: `auth.*` presets, navigation caused by the form's own successful save or `redirect`, session-expiry handling (401, 419) and the D30 409 reload. `beforeunload` shows the browser's own text; `ui.state.unsaved_changes` applies to in-app navigation.
- **Compatibility.** `formRef`, `loadRequest` and `saveRequest` are closed objects: as with D67, a server sends the new keys only to clients on `0.6.0-alpha.4` or later.
- Update §5 of `docs/02-schema-contract.md` (the `parent` query), CHANGELOG, version.

### Security

See the handle and trust bullets. Fill values are still filtered by the allowlist (§6a.6). Access is re-checked on every load and save, of the child and of the parent.

---

## XIT-153 — Security model chapter, then live menu badges

- **Priority:** P1 (owner: the UI goes to a client cabinet for ordinary users; key leaks and access checks must be rock-solid and live in the core).
- **Dependencies:** best after XIT-151 and XIT-152. **Can start:** now. Decision **D74** (`0.6.0-alpha.5`); live badges are a separate decision **D75** in their own PR.

### Scope (D74)

- `docs/security.md`: one normative chapter that collects and completes the rules spread over §6a, D20, D24, D25, D66, D69, D70 and the rest.
- **No secret leaves the server unasked:** not in page props, shared props (`xk.user` minimal; no permission or policy names), Inertia `history.state` and the inlined page HTML, URLs, client storage, logs, telemetry or error bodies. History is cleared or encrypted on logout.
- **Authorization on every endpoint, deny by default** (an endpoint without a declared ability is refused), with tenant and owner scoping: page visits and partial reloads, table data, lazy widgets, options, resolve, validate, load, save, upload, media and file download URLs, reveal, commands, run progress (`actions/runs/{runId}`) and its broadcast channel, selection, reorder, palette, notifications, the locale switch, row links.
- Uniform refusals that do not reveal existence; `Cache-Control: no-store` on authenticated pages and JSON; `Referrer-Policy`; a CSP baseline; no raw HTML, sanitising `rich_text`, `markdown` and `component` props; the post-login intended URL never restores another actor's state.
- **One-time display of a created secret** (an API key shown once): only in a plain-JSON answer with `no-store`, never in Inertia props, `xk.notify` or a 303 flash (they land in `history.state` and the page HTML), never persisted or logged. If that needs more than a small additive key, it stays an open question.
- **Machine conformance:** access cases and negative fixtures per endpoint (`fixtures/access`, `check:cases`), and follow-up tasks in the renderer and backend backlogs for enforcement, so "in the core" is checked, not only written.

### Scope (D75, separate PR)

Live menu badge counts refreshed without a full reload, reusing the notifications poll (no new timer, the no-hammering rule of D56), counted only within the actor's scope, and absent for absent menu items.

### Security

This is the security task. An independent security review is required.

---

## XIT-164 — Two-factor authentication in the core

- **Priority:** P1 (owner: 2FA for every xitekit app, security first, in the core).
- **Dependencies:** D74. **Can start:** now. Decision **D76**, `0.6.0-alpha.7`.

### Scope

- **Challenge.** `auth.twofactor` after a correct password: pending challenge in the guest session, fields `code` / `recovery_code` (toggle) / optional `remember_device`, answers, lifetime, attempts, per-actor throttle, sign-in on success, no bypass through reset, remember-me, verification, invitation or registration.
- **Settings.** New preset `profile.twofactor` with `twoFactor` state; enable (setup shown once, QR drawn locally from the `otpauth://` URI) → confirm with a code → recovery codes shown once; regenerate codes; disable; re-authentication on every action.
- **Primitives.** TOTP verification (RFC 6238, window, replay guard), recovery codes (generate, hash, consume atomically), remember-device tokens, the enrollment guard.
- **Boundary.** xitekit: contract, flows, renderer duties, verification helpers and guard. Application: storage of the secret (encrypted) and code hashes, policy (who must use 2FA, grace, remember-device lifetime), audit, notifications, admin reset.

### Security

Secrets never in props, URLs, logs or the Inertia history; setup and codes only in `no-store` plain-JSON answers, shown once (D74 §5); codes never echoed (`check:schema`). An independent security review is required.

---

## XIT-165 — Chart widget

- **Priority:** P1 (owner: charts that render well, a standard backend data builder, live update).
- **Dependencies:** D56, D77. **Can start:** now. Decision **D78**, `0.6.0-alpha.9`.

### Scope

Widget and detail block `chart`: ten base kinds, value-only data contract (labels, series, points, gauge), value formats, lazy loading, live refresh bounded by visibility and backoff, accessible table view. xitekit: contract, rendering rules, data builder in the packages; the application: which figures.

### Security

No code, markup or CSS from the server; figures in the actor's scope; no chart derived from masked or hidden values; lazy endpoint re-checked on every refresh.

---

## XIT-168 — Detail pages from typed blocks

- **Priority:** P1 (owner: record pages assembled from standard reusable blocks, quickly and uniformly).
- **Dependencies:** D54. **Can start:** now. Decision **D77**, `0.6.0-alpha.8`.

### Scope

Optional `blocks` on a detail page instead of `sections` + `widgets`: `fields`, `stat`, `table`, `media`, `activity`, `component`, with `span` on the grid; `chart` reserved for XIT-165. Header `status` and `meta`. Checks for unique ids and names and span bounds. xitekit side only: block contract and rendering rules; which blocks a record page shows is the application's.

### Security

Absent, not hidden: no placeholder for a block the actor may not see; activity entries scoped; plain text only; component props JSON only; media URLs checked or signed.

---

## XIT-178 — Renderer gaps from the vue audit

- **Priority:** P1 (the renderer could not implement six features the contract named).
- **Dependencies:** D59, D70, D74, D75, D78. **Can start:** now. Decisions **D79–D84**, `0.6.0-alpha.10`.

### Scope

D79 palette search answer, paging and opt-in (`xk.palette`); D80 `createForm`/`editForm` deprecated in favour of modal commands, `fillOnCreate` mapped to `fill` of global modal commands; D81 `POST {endpoint}/generate/{name}`; D82 event names and payloads of `private-xk.run.{runId}` and the notifications channel; D83 chart table keys; D84 `rulesClient` vocabulary and messages.

### Security

Palette results scoped, never matching masked or secret values, `no-store`; edits through commands with per-row policy; fill only from applied filters, through the server allowlist; generate authorized like the save, secrets left out, CSPRNG; socket payloads without content (counts, `{}`), HTTP stays the authority; client rules never reveal data (no `in:`, `regex:`, `unique`, `exists`). Review items are listed in `docs/security.md` §8 until SEC-4 and SEC-5 cover them (`docs/security.md` §9).

---

## XIT-181 and XIT-183 — Profile area, user menu, safe actions, time zone

- **Priority:** P1 (owner layout review 2026-12-06: tabs Profile / Password / Two-factor, Profile in the user dropdown, misclick protection, 24-hour Europe/Kyiv).
- **Dependencies:** D43, D55, D68, D73, D78. **Can start:** now. Decisions **D85–D89**, `0.6.0-alpha.11`.

### Security

Tabs and user menu entries are same-origin `get` links, absent when not allowed; one-click actions confirmed unless the server says `confirm: false`; the time zone is the actor's own setting.

---

## XIT-599 — Active sign-ins in the profile

**Problem.** A user who is signed in on several devices cannot see where, and cannot end one of those sign-ins. They can only change the password, which ends all the others unseen.

**Goal.** A page of the profile lists the user's own active sign-ins: browser and system, address, when signed in, last active, which one is this one. Two actions: end one, and sign out everywhere else. Several sign-ins at once stay normal.

### Scope (D254)

- Preset `profile.sessions` with the closed `sessions` state, the two calls and their answer, dictionary keys, fixtures with invalid twins, `check:schema` rules with gates.
- D253 item 5 amended: the password counter per sign-in with a ceiling per actor.
- Packages: the registry of sign-ins, the calls and the limiter in xitekit-rs (XIT-600); the page in xitekit-vue (XIT-601).
- Left out: an administrator who ends other users' sign-ins, a history of sign-ins, tokens and connected agents (D242 has them).

### Security

Own sign-ins only; no session id, no part or hash of one and no user agent string anywhere; both actions re-authenticate, and an id is judged only after that; an ended sign-in is refused at its next request on every server and never comes back; refused when in doubt. Details and accepted limits: D254.

---

## XIT-602 — A remembered browser

**Problem.** A session ends when it is idle or too old, also on the user's own computer. A framework's remember-me has one token per user: it cannot be listed, ended for one browser or seen to be copied.

**Goal.** "Remember me" on the sign-in page (the optional field `remember`, D31) keeps one browser signed in for a fixed time after its session ended. The list of D254 shows it, and ending it there ends the token. Off unless the application turns it on.

### Scope (D255)

- The rules in D255; `signIn.rememberedUntil`, one dictionary line, fixtures with invalid twins. No other wire change.
- Packages: token, return, rotation and ends in xitekit-rs inside the registry of D254 (XIT-603); the line on the page in xitekit-vue (XIT-604).
- Left out: remembering a browser from a settings page; an administrator's view.

### Security

D255, all items. **Denial tests (xitekit-rs, required).** No tick: no cookie; off: a cookie is ignored; only hashes in the store, nothing in logs or the list, and the list's `id` is not the name; no token before the second factor. The old secret after 59 seconds (the same sign-in) and 61 (both end); parallel returns make one sign-in with session ids of their own; a copy used while the owner is signed in ends the owner's session but leaves its cookie, and then both end; a secret two generations old; a wrong secret, a name of another actor or kind, an expired one; a store error removes no cookie. Password change here and elsewhere, reset, block, two-factor on, off and reset, `end`, `end-others`, sign-out, a sign-in without the tick, with it (one item stays) and with it over a replaced secret (reuse); `end`, `end-others`, a sign-out, a block and an unlinked provider between the swap and the new sign-in. No return on a write, a plain call, a poll, a partial reload, a prefetch, with a pending challenge, on an excepted route. Sign-out with a dead session, with a secret replaced over a minute ago (reuse), a stale CSRF token, a silent store; not by `GET`, from another origin or with a wrong secret. The hard end on days 29 and 31 after rotations. `signin`, `current_password`, `code` and D253 after a return; the password counter across returns. A new session id. Impersonation. The framework's cookie is neither issued nor accepted.

---

## XIT-605 — Confirmation of a new browser

**Problem.** Whoever learns a password signs in from anywhere, unseen, unless the actor has two-factor.

**Goal.** A sign-in from a browser the actor has not confirmed needs one more thing: the app code for an actor with two-factor (D76 already asks for it), a one-time code sent by mail for one without. A browser the actor trusted, or a remembered one (D255), is not asked again. Off unless the application turns it on.

### Scope (D256)

- Preset `auth.browser`: a page form in the `auth` layout under `/_xk/auth/` with `code` (`one-time-code`, never echoed) and optional `remember_device` ("Trust this device"), and the plain-JSON call `{endpoint}/resend` with its answer `{status: "sent"}`. Inertia and JSON answers of both, `no-store`, CSRF; a `GET` without an attempt goes to the sign-in page. Dictionary keys, fixtures with invalid twins, `check:schema` rules with gates, `docs/security.md` §2 and §9.
- Packages: the step in xitekit-rs, opened by the same `sign_in` as the D76 challenge and usable without two-factor, its trusted browsers in the store of D254 (XIT-606); the page in xitekit-vue (XIT-607).
- Left out: other channels, notices about a sign-in, rules by country or address.

### Security

D256, all items.

**Denial tests (xitekit-rs, required).** Off: no page. A code of another attempt or actor, used twice, after 10 minutes, the old one after a resend, still good after a resend that sent nothing; the sixth try; parallel wrong codes each count; parallel right codes make one sign-in; first mails and resends over their limits; locked: same page, no mail, a right code refused; a completed reset lifts both, a requested one neither; no mail for a wrong password or an unknown account; an enrolled actor gets no mail; password changed or actor blocked during the attempt; trusted or remembered browser of another actor; a wrong password with and without a trusted token; trust by mail, then two-factor on, then challenged; `remember` makes no token before the code; the session id changes twice; an unverified address; a provider sign-in asked, a phone code not; no code in logs or answers; a failing mail lets nobody in; the operator's pass: for an actor locked, locked again after the call, or refused for want of a verified address, and after ten wrong long entries; the same answers with and without a live pass; password alone is not enough; once, one actor, not enrolled, no trust, expires, over after a block.

---

## SPEC-1 — Detail page kind, richer stat values, lazy stat widget

- **Priority:** P1
- **Dependencies:** Prefer a merged XIT-077 (D35+) so this work branches from the new contract and does not collide with `xit-077-spec-d35`. If that PR already added a proposal document, implement *that* proposal (or amend it with a new decision); do not invent a second, conflicting shape.
- **Can start:** When `SPEC_VERSION` on `main` is `0.3.0-alpha.2` (XIT-077 has landed), or only if the owner parks that work first.

### Context and motivation

`page.schema.json` has `kind: "form" | "table" | "dashboard"`. There is no kind for a single record (a show / detail page). `stat` widgets accept only number or money values, so a "last updated at" or a status badge cannot be a stat. Only table widgets can be lazy (`url`); a stat is always embedded in the page payload.

A downstream app currently has to fake a record card as a dashboard that embeds a one-row table, and cannot show dates or badges as stats. That is enough to ship an auth flow and a dashboard, but it is a contract gap those apps already feel.

### Scope

Write a complete, implementable contract slice (schemas, fixtures, docs, decisions, i18n, types, checkers) for all three of the following, in one PR unless a mid-work split is documented in the PR body:

1. **A page kind for one record** (name it in the decision; likely `detail` or `show`). It must say: the Inertia component and props (`schema`, `xk`, `errors`, and whether `data` exists), how the record is represented (fields, a header, related tables or widgets), how links and commands work, authorization (`can`, hidden = absent), and how it relates to `form` (edit) and `table` (the list). Do not overload `dashboard` with a one-row table as the canonical shape.
2. **Richer `stat` values:** at least `date`, `datetime`, `text`, and `badge` (and a safe link if the existing stat link rule can apply). Keep D19 for numeric and money stats. Define the wire encoding, locale display, empty/missing values, and invalid fixtures. Do not put HTML in the value.
3. **A lazy stat widget:** a `url` under `/_xk/`, `X-Xitekit: 1` (D24), the response schema, loading / forbidden / not-found / error states, and a rule against hammering the URL (still-open item 5 may stay separately, but a lazy stat must not invite unbounded polling). Chart, list and progress widgets stay out of scope unless they fall out of the same decision for free.

Also update still-open items 5–6 so they no longer claim that lazy stats are undefined, and add a numbered decision (the next free D-number after whatever XIT-077 merged).

Out of scope: Vue and Rust implementations (they get their own tasks after this merges); widget types that are not stats or tables; notifications inbox; PHP.

### Acceptance criteria

- `npm run check` is green. New schemas have valid and invalid fixtures. `check:gates` covers every new checker rule. Both locale files (`en`, `uk`; D129) contain any new dictionary keys.
- `docs/decisions.md`, `docs/dashboard.md`, `docs/02-schema-contract.md`, `docs/fixtures.md`, `CHANGELOG.md`, and `docs/versioning.md` (if `SPEC_VERSION` changes) tell the same story. Generated `types/` are committed and `check:types` is clean.
- No previously valid fixture changes verdict. If a previously valid payload becomes invalid, it is explicitly Breaking and the version bump follows `docs/versioning.md`.
- A backend author can implement the page and the lazy stat from the docs and schemas alone; a renderer author can render them without guessing status codes or prop names.
- Gitleaks (history and tree) clean. No private names. Synthetic fixtures only.
- Review is 0 blocker, 0 should. PR title `[XIT-NNN] …`.

### Files and modules to start from

- `schema/page.schema.json`, `schema/dashboard.schema.json`, `schema/common.schema.json`
- `docs/dashboard.md`, `docs/decisions.md` (still-open 5–6 and the D14 widget rules), `docs/02-schema-contract.md`
- `fixtures/page/`, `fixtures/dashboard/`, access cases if a new kind has actors
- `scripts/check-gates.mjs`, `scripts/validate.mjs`, `i18n/`, `types/`
- After XIT-077: any `docs/proposals/` (or equivalent) file that PR added for this topic

### Process and checklist

Follow [How to run a task](#how-to-run-a-task) and [Security and contract checklist](#security-and-contract-checklist) at the top of this file.

---

## SPEC-2 — Remaining still-open contract questions (not one PR)

- **Priority:** P2
- **Dependencies:** Wait until XIT-077 has merged, then re-read `docs/decisions.md`. Several of today's still-open rows may already be answered or moved.
- **Can start:** Only as a **single-question** (or a tight, named group) PR after an owner decision. Do not bundle "all still-open items" into one change.

### Context

`docs/decisions.md` § Still open lists contract questions that are not required to launch auth and a dashboard. They should not be answered in passing inside an unrelated PR.

### How to take one

1. Pick **one** still-open item (or a group that is really one decision, such as "which display links stay `href`").
2. Get the owner's word on the rule if the item is a product choice (Q20, Q21, phone, masks, polling, charts, safe integers outside the dashboard, outbound links).
3. Write it as the next D-number, with schemas / fixtures / checkers only where the rule is machine-checkable, and a Breaking mark where it rejects previously valid JSON.
4. Follow the process and checklist at the top of this file.

Done: the key part of question 10 (D57, XIT-091), the options encoding (D58, XIT-096), modal commands (D59, XIT-097), Q18 (D60, XIT-099), filter `nullable` (D61, XIT-100), question 12 (D62, XIT-101), question 19 (D63, XIT-102), question 8 (D64, XIT-103), question 9 (D65, XIT-104), Q16 (D66, XIT-105), question 2 (D67, XIT-106), questions 10, 13, 15, 18, 22, 23 (D68, XIT-107, breaking); see the task index. Still open after D68: Q15 (the case DSL draft), Q20 (`include=`), Q21 (native review of `ka` / `ru`, human review, not a schema change), questions 1, 4, 5 and 6 (new features: non-geographic phones, mask kinds, widget refresh, more widget types).

### Out of scope here

Anything XIT-077 decides (D35–D53) or SPEC-1 covers. The PHP package.

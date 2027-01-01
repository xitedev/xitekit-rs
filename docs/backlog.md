# Backlog

Self-sufficient briefs for xitekit work. Finished briefs stay for history and carry a **Status** line; open work is in the task index. Paste one task into Claude Code (or follow it yourself). Do not treat this file as permission to merge, tag, or publish.

Related repositories: [xitekit-spec](https://github.com/xitedev/xitekit-spec), [xitekit-vue](https://github.com/xitedev/xitekit-vue). Framework gaps: [`laravel-rust-gaps.md`](laravel-rust-gaps.md). Consumer setup: [`consumer-setup.md`](consumer-setup.md).

## Current state (as of 2026-12-09)

| Pin | Value |
| --- | --- |
| Pinned spec | `1.13.0` at `58d3733` (`spec.lock`, D35–D256) |
| Toolchain | Edition 2024, MSRV 1.99, laravel-rust 0.7 |

Released: 1.6.0 (tag `v1.6.0`, the spec 1.5 set, D241–D243, with the new crate `xitekit-mcp`), after 1.0.0 to 1.5.0; 1.6.1 (a PageForm redirect fix) and 1.6.2 (spec 1.6.0, D244 idle-session warning, XIT-550/551) are released; 1.6.3 (a MediaField rollback fix, XIT-547), 1.7.0 (laravel-rust 0.4, XIT-553) and 1.7.1 (spec 1.7.0, D245–D247 export, saved views, ordering, XIT-556/558) are released; 1.7.2 (spec 1.9.0, D248 development MCP server, D249 change log, typed column references, XIT-565/570/573/576) was tagged but its release check failed on the facade, so it was never published; 1.7.3 (the facade `database-*` driver features, same content) is released; 1.8.0 (laravel-rust 0.5, XIT-579) is released; 1.8.1 (server texts in the request's language, XIT-580) is released; 1.8.2 (runtime media disks and named activity logs on the newer spatie crates, XIT-581) is released; 1.8.3 (spec 1.10.0, D250, XIT-583; client documents with other grant types, XIT-585) is released; 1.9.0 (laravel-rust 0.7, XIT-595; D251 command icons, XIT-590; D252 date locale, XIT-594) is released; 1.9.1 (spec 1.12.0, D253 password confirmation, XIT-597) is released; 1.9.2 (Ukrainian lines for the D253 messages) is released; 1.9.3 (spec 1.13.0, D254 active sign-ins, D255 remembered browsers, D256 confirmation of a new browser, XIT-600/603/606) is prepared, not tagged. The development snapshots 1.4.0 to 1.14.0 that `main` carried before were never tagged.

Done: RS-1 to RS-108 (see the task index; each row names its `XIT-NNN`). Earlier repins:
XIT-086 (D35–D53), XIT-095 (D54–D57), XIT-098 (D58–D59), XIT-111 (D60), XIT-112 (D61–D62),
XIT-115 (D64), XIT-116 (D66–D67), XIT-117 (D68, breaking), XIT-124 (D69), XIT-141 (D70–D71).
Since then: secure builder defaults (XIT-154), breadcrumbs (XIT-155), D72–D75 (XIT-156), data
scoping (XIT-158), `ModelOptions` (XIT-162), two-factor (XIT-171, XIT-173), charts (XIT-166,
XIT-184, D108 axis XIT-211), detail blocks (XIT-169), D79–D90 (XIT-186, XIT-188), the D91 case
runner (XIT-190), D92–D96 (XIT-192, XIT-193, XIT-200, XIT-202), D99 (XIT-204), D100 (XIT-206),
the SEC-1 access cases D101–D106 (XIT-208), D107 enumeration-safe registration (XIT-209), phone
accounts D109 and D111 (XIT-215), live lazy stats D110 (XIT-221), the D112 breaking batch
(XIT-224), D113 masks (XIT-226), D114 non-geographic numbers (XIT-229), CI (XIT-233), repo
hygiene (XIT-234), the D125 document head (XIT-248), the PostgreSQL/MySQL matrix (XIT-235), the agent docs (XIT-163, brought current in XIT-276) and D119 list and progress widgets (XIT-256). See `CHANGELOG.md`. Re-read `origin/main` and the pinned vendor before starting.

## How to run a task

1. Take **one** open task from the index. If `Can start` is not "now", wait.
2. Get a task id before you start. The coordinator issues the next free `XIT-NNN` and records it in the register in [xitedev/tasks](https://github.com/xitedev/tasks) (`REGISTER.md`). **Do not invent an `XIT-NNN`.**
3. Work sequentially on a fresh `main` (owner rule since 2026-12-07: no task branches, one task at a time). Name the task in the commit subject, e.g. `feat(core): … (XIT-NNN)`. No private names. Say "a downstream app", never a private application name.
4. Before pushing: `scripts/check-all.sh` (or the checks of the parts you touched), then an independent review of the diff; fix or decline each finding and record the outcome in the commit body.
5. Push to `main` once every review finding is fixed or declined with a reason (no blocker left). No tags, no crates.io publish, no reserved package name, without a separate word from the owner. CI runs only when a maintainer starts it ([`ci.md`](ci.md)); never start it per change.
6. Git identity **only in this repository** (never `git config --global`): `user.name=xitedev-cyber`, `user.email=364788883+xitedev-cyber@users.noreply.github.com`.
7. Commits: small conventional commits. No `Co-Authored-By`, `Made-with`, `Generated-with`, or similar trailers.
8. Never print environment secrets or access tokens. Toolchain: `export PATH="$HOME/.cargo/bin:$PATH"` when needed. MIT-compatible crates only; commit `Cargo.lock` when it changes.

## Security and contract checklist

Walk the whole diff from `origin/main` through [`agents/security-checklist.md`](agents/security-checklist.md), part A, before every push.

## Checks (every task)

Run `scripts/check-all.sh` before every push (fmt, clippy and test on 1.99, cargo-deny, spec, scrub, licence, links, trailers, gitleaks); CI runs the same jobs on the self-hosted runner when started by hand ([`docs/ci.md`](ci.md)). The `canary (laravel-rust 0.x)` job is informational (`continue-on-error`); do not "fix" it by changing `Cargo.lock`.

```sh
export PATH="$HOME/.cargo/bin:$PATH"
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
cargo test --workspace --all-features --locked
cargo +1.99 check --workspace --all-targets --all-features --locked   # if that toolchain is installed
bash scripts/check-spec.sh
bash scripts/check-scrub.sh
cargo deny check licenses
```

Plus gitleaks on the history (`detect --source . --redact`) and on the tree (`dir` / `--no-git`).

## Task index

| Id | Title | Priority | Dependencies | Can start |
| --- | --- | --- | --- | --- |
| RS-1 | Re-export `rust_decimal` from `xitekit-core` | P0 | None | Done (XIT-079) |
| RS-2 | `PageForm` analogue of `saves` for a row command's JSON answer | P0 | None (D22-style; D35+ may refine action answers — design so a later change is small) | Done (XIT-079) |
| RS-3 | Select filter options from a Rust enum | P0 | None | Done (XIT-079) |
| RS-4 | Fixed-sort API for a lazy table widget | P0 | None (no spec change: `table.sort.default` + `features.sort: false` already define the wire) | Done (XIT-079) |
| RS-5 | Document `PageForm::on_throttle` against D27 (`email` on `auth.*`) | P1 | None | Done (XIT-079) |
| RS-6 | Repin to D35+ and implement the library side | P0 | XIT-077 merged | Done (XIT-086) |
| RS-7 | Protocol helpers for selection, bulk actions, and reveal | P2 | Spec already has the shapes. D35+ may refine statuses; follow the merged rule if it has landed. | Done (XIT-084) |
| RS-8 | Remaining field and column types | P2 | None | Done (XIT-089, XIT-092, XIT-111) |
| RS-9 | D69 uploads: `UploadResponse`, value reading, token store, single-use consume | P1 | Spec 0.6.0-alpha.1 (XIT-121) | Done (XIT-124) |
| RS-10 | Adapter feature `spatie-permission`: `PermissionSet` for `spatie-laravel-permission` (teams, wildcards); the design doc is part of XIT-130 | P1 | Design in [`spatie-packages.md`](spatie-packages.md) | Done (XIT-130) |
| RS-11 | Adapter feature `spatie-media`: `file` / `media_gallery` values and D69 uploads into `spatie-laravel-medialibrary` | P1 | RS-10 | Done (XIT-131) |
| RS-12 | Adapter features `spatie-translatable` and `spatie-tags` | P2 | RS-10 | Done (XIT-133, XIT-134; sluggable needs no bridge) |
| RS-13 | Repin 0.6.0-alpha.2: D70 live validation with `key`, D71 translatable values per type | P1 | Spec 0.6.0-alpha.2 (XIT-138) | Done (XIT-141) |
| RS-14 | Secure builder defaults: secrets never in props, history encryption, security headers | P0 | None (renderer side done in vue XIT-150) | Done (XIT-154) |
| RS-15 | Breadcrumbs registry in the style of PHP `tabuna/breadcrumbs` | P1 | None | Done (XIT-155) |
| RS-16 | Catch-up repin to spec 0.6.0-alpha.6: D72 history widgets, D73 child forms, D74 security rules, D75 menu badges | P1 | Spec D72–D75 | Done (XIT-156) |
| RS-17 | Server-side data scoping: audit and core guards for what reaches the JSON | P0 | None | Done (XIT-158) |
| RS-18 | `ModelOptions`: a customisable, scoped options source over a model (search, multiple, nested-set trees, labels; `parent_id` trees a follow-up) | P1 | RS-17 | Done (XIT-162, rs#34, rs#35) |
| RS-19 | Two-factor authentication, library side of D76 (repin 0.6.0-alpha.7): challenge, `profile.twofactor` endpoints, TOTP and recovery-code primitives, remember-device, per-actor throttle, enrollment guard; storage and policy behind an application trait | P1 | Spec 0.6.0-alpha.7 (XIT-164) | Done (XIT-171, rs#37, rs#38) |
| RS-20 | Escalating two-factor lockout: lengthen the lock after repeated lockouts (D76 SHOULD; RS-19 keeps a fixed 15 min window from the first failure) | P2 | RS-19 | Done (XIT-173, rs#41) |
| RS-21 | Chart widget (D78, repin 0.6.0-alpha.9): ten typed builders, `ChartData` data builder (time buckets, label alignment, exact figures), `ChartWidgetResponse`, `chart_answer` | P1 | Spec 0.6.0-alpha.9 (XIT-165) | Done (XIT-166) |
| RS-22 | D77 detail blocks (`blocks`, header `status` and `meta`); a chart block reuses `ChartWidget` | P1 | Spec 0.6.0-alpha.8 (XIT-168) | Done (XIT-169) |
| RS-23 | D78 item 7 idle window: a `GET` to a refreshed chart's `url` must not extend the idle session; laravel-rust 0.2 rewrites the session on every request (gap 19) | P2 | RS-21 | Done (XIT-184): `IdleTimeout`, `Passive` |
| RS-24 | Repin 0.6.0-alpha.12: D90 column variants, related links and quick filters; D79 palette search, D80 deprecations, D81 generators, D82 realtime names, D84 `rulesClient`, D85 page tabs, D86 user menu, D87 `confirm: false`, D88 time zone, D89 brand version | P1 | Spec 0.6.0-alpha.10–.12 (XIT-178, XIT-181, XIT-183, XIT-182) | Done (XIT-186, rs#44) |
| RS-25 | D82 adapter helpers: broadcast `xk.run.progress` and `xk.notifications.changed`, authorize `private-xk.run.{id}` and the notifications channel bound to actor and login session | P2 | RS-24 | Done (XIT-188, rs#45) |
| RS-26 | Repin 0.6.0-alpha.13 and D91: sign-in case runner (`testing::cases`), backend test adapter (provisioning, flow limits), demo passes the seven `access/two-factor-*` cases | P1 | Spec 0.6.0-alpha.13 (XIT-174) | Done (XIT-190) |
| RS-27 | Repin 0.6.0-alpha.14 and D92: `tableFeatures.reorder` on lazy table widgets only when the default order is the order column, refused on embedded widgets | P1 | Spec 0.6.0-alpha.14 | Done (XIT-192) |
| RS-28 | Repin 0.6.0-alpha.15 and D93: page tables send `sortableRows` only with the order column as the ascending default sort, else the reorder endpoint is `404` | P1 | Spec 0.6.0-alpha.15 (XIT-191) | Done (XIT-193) |
| RS-29 | Repin 0.6.0-alpha.16/.17: D94 optional `key` on `resolveRequest` and field options, record loaded through the scope before any rule (D70 order); D95 `formRef.keyless` on global command modals | P1 | Spec 0.6.0-alpha.16 (XIT-195), 0.6.0-alpha.17 (XIT-196) | Done (XIT-200) |
| RS-30 | Repin 0.6.0-alpha.18 and D96: per-row `rows[].confirms` builder, reword only, text from the row key and sent unmasked cells, no placeholders | P1 | Spec 0.6.0-alpha.18 | Done (XIT-202) |
| RS-31 | Repin 0.6.0-alpha.20 and D99: activity block "load more", page builder and sealed cursor bound to actor, login session, record and block; filter before paging; bad cursor = empty end; `no-store` | P1 | Spec 0.6.0-alpha.20 (XIT-198) | Done (XIT-204) |
| RS-32 | Repin 0.6.0-alpha.21 and D100: dashboard `buttons` builder, global link and modal only, keyless allowed, unique keys, at most 50 | P1 | Spec 0.6.0-alpha.21 (XIT-203) | Done (XIT-206) |
| RS-33 | Repin 0.6.0-alpha.23 and SEC-1 access cases: resource case runner and backend test adapter, D101 `access/options-scope`, D102 `access/validate-scope` D103 `access/resolve-scope`, D104 `access/notifications-scope`, D105 `access/palette-scope` and D106 `access/account-enumeration` done; new SEC-1 cases get their own rows | P1 | Spec 0.6.0-alpha.27 (XIT-199) | Done (XIT-208) |
| RS-34 | Repin 0.6.0-alpha.28 and D107 enumeration-safe registration: sign-up never signs in, an existing email answers like a new one, register pairs and `effects.db` in the auth case runner, demo sign-up | P1 | Spec 0.6.0-alpha.28 | Done (XIT-209) |
| RS-35 | Repin 0.6.0-alpha.29 and D108 chart value axis: `y_scale` (`auto`, `zero`), `y_min`, `y_max` on unstacked line and scatter charts, validated both ways | P2 | Spec 0.6.0-alpha.29 | Done (XIT-211) |
| RS-36 | Repin 0.6.0-alpha.30 and D109 phone accounts: phone forms and the `auth.otp` code page with the identifier rules (part 1); code store, pluggable sender with test fake, limits, sign-in by code, phone sign-up, reset by code and number change (part 2) | P1 | Spec 0.6.0-alpha.30 (XIT-210) | Done (XIT-215) |
| RS-37 | Repin 0.6.0-alpha.31 and D110 live lazy stats: `refresh_every` on lazy stats, `stat_answer`, HTTP `max-age` below `refreshMs` for stats and charts | P2 | Spec 0.6.0-alpha.31 | Done (XIT-221) |
| RS-38 | Repin 0.6.0-alpha.32 and D111 `access/phone-enumeration`: phone pairs and `effects.sms` in the auth case runner, `AuthFlow::otp_limits`, `FakeOtpSender::codes`, rolling 24-hour daily cap, no all-zero codes, demo adapter | P1 | Spec 0.6.0-alpha.32 | Done (XIT-215 follow-up) |
| RS-39 | Repin 0.7.0-alpha.0 (breaking, D112): remove `Table::create_form` / `edit_form`; `current_password` and two-factor autocomplete tokens, one-time `dependsOn` sources, tag suggestions, page-row labels | P1 | Spec 0.7.0-alpha.0 | Done (XIT-224) |
| RS-40 | Repin 0.7.0-alpha.1 and D113 masks: `Mask::full`, `Mask::partial`, `Mask::apply` / `cell` / `fits`, the narrower phone mask, mask vectors, shape checks on masked cells and form values | P1 | Spec 0.7.0-alpha.1 | Done (XIT-226) |
| RS-41 | Repin 0.7.0-alpha.2 and D114 non-geographic numbers: `Phone::country` optional, `Field::non_geographic`, stray-value checks on forms and resolve patches, no non-geographic phone accounts or code destinations | P1 | Spec 0.7.0-alpha.2 | Done (XIT-229) |
| RS-42 | CI on self-hosted runners, started by hand: toolchain 1.99, pinned actions, `scripts/check-all.sh`, `docs/ci.md` runbook | P1 | — | Done (XIT-233) |
| RS-43 | Repo hygiene: `SECURITY.md` (GitHub private vulnerability reporting), `CONTRIBUTING.md`, stale README and backlog lines | P1 | — | Done (XIT-234) |
| RS-44 | Repin 0.7.0-alpha.3 and D125 document head: `Head` builder, title chain against the vectors, `DocumentHead` (title and `data-xk-head` tags in the first visit's HTML, `X-Robots-Tag`) | P1 | Spec 0.7.0-alpha.3 | Done (XIT-248) |
| RS-45 | Database tests on PostgreSQL and MySQL: `TestDatabase`, `scripts/test-db.sh`, CI jobs `db-postgres` / `db-mysql`, engine differences in `docs/ci.md` | P1 | — | Done (XIT-235) |
| RS-46 | Documentation for coding agents: `AGENTS.md`, `llms.txt`, `docs/agents/` (building apps, contract map, how-tos, commands, security checklist), `scripts/check-agents.sh` | P2 | — | Done (XIT-163) |
| RS-47 | Repin 0.7.0-alpha.7: D119 list and progress widgets (builders, lazy answers, checks), D115 consumer fixtures test, D116 `since` on cases | P1 | Spec 0.7.0-alpha.7 | Done (XIT-256) |
| RS-48 | D116/D118 conformance statement: README names the spec minor this package conforms to and a package ↔ spec 1.x table; the case runner reports passes per `since` minor | P2 | Spec 0.8.0-alpha.1 | Done (XIT-299): README statement and table; failures name `since`, and a pass of every demo case test with `since` ≤ 1.N is the 1.N claim; the table gains 1.x rows at the 1.0 release |
| RS-49 | Repin 0.7.0-alpha.8: D120 relation loading (`Table::relations`, demo query-count test) and `include=` (`Table::include`, `TableQuery::parse_json`, `TableData::include`, `RelatedRow::for_table`) | P1 | Spec 0.7.0-alpha.8 | Done (XIT-258) |
| RS-50 | Repin 0.7.0-alpha.9: D121 groups, D122 repeaters (per-actor children, readonly when partial, value shapes, `nested_errors`, `values_for_rules` merge), D123 wizard steps | P1 | Spec 0.7.0-alpha.9 | Done (XIT-260) |
| RS-51 | Repin 0.7.0-alpha.10: D124 engine search driver (checked `SearchSpec`, engine index check, rank order, adapter two-phase `rank` / `rank_models`, `sql_condition` extracted from `ModelOptions`) | P1 | Spec 0.7.0-alpha.10 | Done (XIT-262) |
| RS-52 | Repin 0.7.0-alpha.11: D126 case DSL in the case runners (`vars` / `{{name}}`, `capture`, `multipart` synthetic files, `OPTIONS` preflight, `restart` with a new sign-in, statuses 401/405/413/415) | P1 | Spec 0.7.0-alpha.11 | Done (XIT-263) |
| RS-53 | `DocumentHead` drops `data-inertia` from the root `<title>` so Inertia's head manager does not remove it on the first visit | P0 | — | Done (XIT-267) |
| RS-54 | Repin 0.7.0-alpha.19: D127 error pages (`ErrorProps`, adapter `ErrorPages`), `access/generate-scope` in the demo case adapter (`generate_answer` exactly `no-store`); the other XIT-251 cases follow in XIT-264 | P1 | Spec 0.7.0-alpha.19 | Done (XIT-269) |
| RS-55 | Repin 0.7.0-alpha.20 and pass every SEC-1 required case (XIT-251): two-factor `no-store` (batch 1), table cases `scoping` / `masked-sort-blocked` / `relation-counts` (batch 2), `dashboard-widgets` (batch 3), `detail-activity` (batch 4) in the demo case adapter | P1 | Spec 0.7.0-alpha.20 | Done (XIT-264) |
| RS-56 | XIT-264 follow-up: older SEC-1 cases in the demo case adapter: table batch `column-hidden` / `table-query-rules` / `filter-invalid-422` / `action-per-row-policy`, then form batch `fill-ignores-masked` / `form-readonly` / `hidden-not-saved` / `page-form-errors` | P1 | RS-55 | Done (XIT-264 follow-up) |
| RS-57 | SEC-2 duties (XIT-252): repin 0.7.0-alpha.27; leak declarations, upload tokens (D128), en/uk catalogs only (D129), media access (D130), child-form handles (D131), run polls and channels (D132) in the demo case adapter | P1 | Spec 0.7.0-alpha.27 | Done (XIT-274): rs main c94d9e4, a70dbcf, b2800f7, 57b8227 |
| RS-58 | SEC-3 duties (XIT-253), part 1: repin 0.7.0-alpha.28; D133 security headers and CORS (`access/security-headers`): runner `headersLike`, `csp: "strict"`, `document`, `bodyValues`, `statusIn`; demo case adapter (rs main cf0405d). Part 2: repin 0.7.0-alpha.29; D134 signed media URLs (`access/signed-media`): `SignedMedia`, `signed_media_answer`, runner `tamper`, `queryFrom`, `anonymous`. Part 3 (XIT-292): repin 0.7.0-alpha.32; D135 strict session cookies, session id change and history clearing at sign-in: runner `setCookies: "strict"` (`set_cookies_strict_problems`), `jarFrom`; `TwoFactor::guard` clears the history of a remember-me sign-in's first page; the demo's cases run over HTTPS. All SEC-3 cases pass | P1 | Spec 0.7.0-alpha.32 | Done (XIT-275, XIT-292) |
| RS-59 | Agent docs current through D134: `docs/agents/building-apps.md` (middleware order with `ChannelAuthNoStore`, `ErrorPages`, CORS; list/progress widgets; groups, repeaters, steps; uploads, media, signed media; child forms and run polls in the scope table; exactly `no-store` answers; access cases), security checklist parts A and B, `AGENTS.md` map, `llms.txt`, field how-to | P1 | — | Done (XIT-276) |
| RS-60 | Demo as a copy-safe example: `SecurityHeaders::strengthen`, `ChannelAuthNoStore` and the run channel, random runs bound by `bind_run` / `run_is_bound`, signed manual URLs (D134) on the item detail page, docs caveat removed | P1 | — | Done (XIT-290) |
| RS-61 | crates.io readiness without publishing: crate READMEs and `LICENSE` copies, `keywords` / `categories`, `include` (sources only), exact version on the `xitekit-core` path dependency, `scripts/check-package.sh` in `check-all.sh`, `docs/release.md` (steps and owner decisions); `publish = false` stays | P2 | — | Done (XIT-291) |
| RS-62 | SEC-1 deferred cases: repin 0.7.0-alpha.35; D136 widget reorder (`access/widget-reorder`), D137 notifications channel per actor (`access/notifications-scope`: `ChannelAuthNoStore` answers a `400` as the bare `403`, `trim_strings()` keeps `channel_name` / `socket_id`), D138 remember-device cookie (`access/two-factor-remember-device`: `TwoFactor::device_cookie`, default `__Host-xk_2fa_device`; runner `rememberDevice`, `remember_device_problems`, kept device cookie) | P1 | Spec 0.7.0-alpha.35 | Done (XIT-294) |
| RS-63 | Repin 0.8.0-alpha.0 (breaking, D137 amended): `NotificationSettings::channel` refuses `private-xk.run.…` and `private-encrypted-…` with a check equivalent to the schema's lookahead; golden tests read `notifications#/$defs/settings` fixtures | P1 | Spec 0.8.0-alpha.0 | Done (XIT-297) |
| RS-64 | Repin 0.8.0-alpha.1 (D139 case DSL frozen): the runner validates every case file against its schema before running (unknown keys fail), refuses expected files of unlisted actors, compares `effects.audit` (complete, in order), and names `since` and the spec version in failures; the demo runs all 40 access cases (`reorder-policy`, `reorder-invalid`, `reveal-audit`, `rate-limited-submit`, `locked-selection` added) and checks the `unknown-*` controls | P1 | Spec 0.8.0-alpha.1 | Done (XIT-299) |
| RS-65 | Repin 0.8.0-alpha.3 (D140, D141): the demo passes `access/search-engine-scope` with an in-memory engine (index built from the seed by its indexer, `engine.stale` documents written over it, engine query filtered by the actor's scope, candidates re-checked through `rank` against the SQL read with the full scope, only columns without `see` or `sensitive` indexed) and `access/include-scope` (`include=` related rows in the relation's own scope, hidden related columns dropped, sensitive ones masked, includes gated by `see`), with failing-adapter controls | P1 | Spec 0.8.0-alpha.3 | Done (XIT-300) |
| RS-66 | Repin 0.8.0-alpha.4 (D142): the demo passes `access/form-nested-scope` (group children in `<group>_<child>` columns, a repeater as JSON text; hidden children absent from the template and the values; a group child without its update ability readonly; a repeater readonly unless the actor sees and updates every child; stored values stand in for readonly and absent children before the rules; unknown row keys dropped; dotted `422` keys), the runner compares a repeater column in `effects.db` as parsed JSON; failing-adapter controls | P1 | Spec 0.8.0-alpha.4 | Done (XIT-302) |
| RS-67 | Repin 0.8.0-alpha.5 (D143): `MediaRedirect` and `TemporaryOverrides` (a `302` to the media library's temporary URL after the D134 checks, at most 60 s and never past the signed URL, `no-store`, `no-referrer`, signed overrides, no grant forwarded), `SignedMedia::verified` (`VerifiedMedia`); runner `temporaryLocation`; the demo passes `access/signed-media-redirect` with a fake storage, with failing-adapter controls | P1 | Spec 0.8.0-alpha.5 | Done (XIT-311) |
| RS-68 | Repin 0.8.0-alpha.6 (D144): the demo passes `access/detail-widget-reorder` (a detail page's table widget from `detail.widgets`; its reorder checks the record through the scope first, then every named row among that record's rows in the scope, one bare `404` for the whole call, then `see` and the reorder ability; `up` and `down` move among the record's rows only), with failing-adapter controls | P1 | Spec 0.8.0-alpha.6 | Done (XIT-312 part 1) |
| RS-69 | Repin 0.8.0-alpha.7 (D145): the demo passes the grown `access/relation-counts` (many relations: the first `limit` related rows inside the relation's scope by key, `more` for the rest, the list link `filter[x][]=` with blank defaulted filters; single relations `{id, v, href?}` only when the related record is in scope, no cell otherwise), with failing-adapter controls | P1 | Spec 0.8.0-alpha.7 | Done (XIT-312 part 2) |
| RS-70 | Repin 0.8.0-alpha.8 (D146): `GenerateRequest::input` (`422` under a missing or blank input after the scope, ability and field checks), adapter `generate_invalid`, `unique_value` (suffix over rows inside the actor's scope, the record left out); the demo passes the grown `access/generate-scope` with failing-adapter controls | P1 | Spec 0.8.0-alpha.8 | Done (XIT-312 part 3) |
| RS-71 | Repin 0.8.0-alpha.9 (D147): the demo passes the required `access/owner-form-calls` (owner check on options, resolve, validate, generate, upload and save before the ability and any validation, canonical ids only, the owner stored from the path), with failing-adapter controls | P1 | Spec 0.8.0-alpha.9 | Done (XIT-312 part 4) |
| RS-72 | Repin 0.8.0-alpha.10 (D148): runner reads `palette.pageSize`; the demo pages palette modules with sealed cursors (last key, `pageSize + 1` rows inside the scope, every page re-scoped) and passes the grown `access/palette-scope`, with failing-adapter controls | P1 | Spec 0.8.0-alpha.10 | Done (XIT-312 part 5) |
| RS-73 | Repin 0.8.0-alpha.11 (D149): runner reads `source.excludeSelf`; the demo options search the label only (`ModelOptions::search`), leave the reached record out under `excludeSelf` (`ModelOptions::exclude`) and pass the grown `access/options-scope` with its `viewer`, with failing-adapter controls | P1 | Spec 0.8.0-alpha.11 | Done (XIT-312 part 6) |
| RS-74 | Repin 0.8.0-alpha.12 (D150): core `OptionsRequest::for_field` (only the field's dependencies, select values checked, readonly from the record, unseen never) and `values_for_options` checking select values; runner reads `source.filter`; the demo passes the grown `access/options-scope`, with failing-adapter controls | P1 | Spec 0.8.0-alpha.12 | Done (XIT-312 part 7) |
| RS-75 | Repin 0.8.0-alpha.13 (D151): runner sends `as` steps in another actor's own login session (signed in before its first `as` step, never restarted, shared placeholder store, no `vars` fallback for its captures, answer out of the leak scan); the demo passes the grown upload-token, child-handle, action-per-row-policy, signed-media, signed-media-redirect, detail-activity and palette-scope cases | P1 | Spec 0.8.0-alpha.13 | Done (XIT-313 part 1) |
| RS-76 | Repin 0.8.0-alpha.14 (D152): `ModelOptions::engine_hits` (engine candidates re-checked in the scope, labels from rows, no/blank term in SQL); runner reads `source.engine`; the demo builds `related_id` of `access/search-engine-scope` on its engine, with failing-adapter controls | P1 | Spec 0.8.0-alpha.14 | Done (XIT-312 part 8) |
| RS-77 | Repin 0.8.0-alpha.15 (D153): runner applies `becomes` through `ResourceCaseBackend::change_access` before the step (session kept); the demo reads access from its user store on every request and passes the grown dashboard-widgets, signed-media, signed-media-redirect, child-handle and search-engine-scope cases, with runner self-tests and an `AccessFromSignIn` controls on all five cases | P1 | Spec 0.8.0-alpha.15 | Done (XIT-313 part 2) |
| RS-78 | Repin 0.8.0-alpha.16 (D154): `Uploads::max_pending`; the demo builds `maxSize`, `multiple`, `maxFiles` file fields, configures `maxPending`, serves the twin form's uploads and the stored media of a list field, and passes the grown `access/upload-token`, with failing-adapter controls (cap, size, kept ids of another record or field) | P1 | Spec 0.8.0-alpha.16 | Done (XIT-312 part 9) |
| RS-79 | Repin 0.8.0-alpha.17 (D155): runner replaces the `TOTP` marker of a `totp` factor with `uri` by the RFC 6238 code of the captured setup URI (its `algorithm` and `digits`, step time plus `offset`), failing the step on a missing capture, a secret unlike `/setup/secret` or not base32, a `period` other than 30, an unknown `algorithm`; `TwoFactor` ends a pending setup at the actor's next sign-in in any session; the demo passes `access/two-factor-setup`, with controls | P1 | Spec 0.8.0-alpha.17 | Done (XIT-313 part 3) |
| RS-80 | Repin 0.8.0-alpha.18 (D156): core `notifications_page` and adapter `notifications_page` (a decimal page from 1 without leading zeros, else a bare `400`); runner reads `notifications.perPage` and compares `sameAs` read twins of notifications cases on the wire (documented divergence: `X-Request-Id` and CSP nonces left out); the demo pages `access/notifications-scope` with menu badges on every page, with failing-adapter controls | P1 | Spec 0.8.0-alpha.18 | Done (XIT-312 part 10) |
| RS-81 | Repin 0.8.0-alpha.19 (D157): adapter `bare_refusal` (403/404 with no body, no type, `Cache-Control: no-store`), `ActivityPaging::answer` answers a hidden block with it; runner requires bare refusals in a detail case with a page ability; the demo checks the page ability before the record and the block's `see` after it on the page and every activity call, serves the `notes` block of `access/detail-activity` and runs the outsider, with failing-adapter controls | P1 | Spec 0.8.0-alpha.19 | Done (XIT-312 part 11) |
| RS-82 | Repin 0.8.0-alpha.20 (D158): runner reads the backend's mail fake after every step (`CaseBackend::sent_mail`, `SentMail`), compares `effects.mail`, captures each link as a `localHref`, fails a link off the application origin and any answer that echoes a mailed link or a link page's token, compares sign-up and reset-request answers whole; adapter `mail_link` (from `APP_URL`) and `link_page_answer` (`no-store`, `no-referrer`); the demo mails sign-up and reset links, finishes a sign-up on the reset page with the latest link only (single use, `linkMinutes`, bound to its email) and passes `access/sign-up-link`, with failing controls | P1 | Spec 0.8.0-alpha.20 | Done (XIT-313 part 4) |
| RS-83 | Repin 0.8.0-alpha.21 (D159): the read-twin comparison compares header lines per name (case-insensitive names, trimmed values, order across names free), lets a fresh `X-Request-Id`/`X-Trace-Id` of one shape and CSP nonces of one length at one position differ, and keeps every other header; the D156 divergence ends; runner self-tests for each D159 case and a demo control with a request id of another shape | P1 | Spec 0.8.0-alpha.21 | Done (XIT-312 part 12) |
| RS-84 | Repin 0.8.0-alpha.22 (D160): the runner compares the captured created secrets of a case (a string of 16 or more characters, never in its own answer's headers, equal to or inside an earlier one, a submitted value or the created key) and scans later answers, headers included, for them; the demo serves the `api-keys.create` form of `access/created-secret` (bare `403` without `keys.create` on the load and every create, `422` for a blank name, a hashed key answered once through `save_answer`), with failing controls | P1 | Spec 0.8.0-alpha.22 | Done (XIT-312 part 13) |
| RS-85 | Repin 0.8.0-alpha.23 (D161, SEC-5): `CursorLifetime` (issue time under the MAC of activity and palette cursors, `ActivityPaging::cursor_lifetime`, `palette_request_within`); `IdleTimeout` redirects an ended session's page visits (`302`/`303`); runner keeps cleared cookies in `idleSession` cases and lifts submit limits in mail cases (`AuthCase::lifts_submit_limits`); the demo passes `access/idle-session` and the grown `detail-activity` and `palette-scope`; compensating tests with `TwoFactor::revoke_devices` (`DeviceRevocation`) and `ScopedUnique` | P1 | Spec 0.8.0-alpha.23 | Done (XIT-313 part 5) |
| RS-86 | Repin 0.8.0-alpha.24 (D162–D167, the frozen 1.0 set): `signed_out` answers `303` (D162); `DocumentHead` marks every redirect and error `noindex` (D163); `MediaRedirect` redirects `HEAD` (D164); refreshing figures `no-store` (D167); `resolve_parent_call` takes a field's `create` or `edit` handle (D166); runner sends `HEAD`, `jarFrom` after a sign-out, `anonymous` media steps, `statusIn` on a foreign-origin `POST`, and fails a repeated CSP nonce; the demo passes `detail-blocks`, `media-cells`, `child-depth` and the grown cases | P1 | Spec 0.8.0-alpha.24 | Done (XIT-312 part 14) |
| RS-87 | Repin spec 1.0.0 (the cases and schemas of 0.8.0-alpha.24, one case description corrected; `SPEC_VERSION`, schema `$id`s); README conformance row for 1.0 | P1 | Spec 1.0.0 | Done (XIT-312) |
| RS-88 | Release 1.0.0: workspace version and exact `xitekit-core` requirement `1.0.0`, crates publishable (demo keeps `publish = false`), docs say 1.0 | P1 | Spec 1.0.0 | Done (XIT-312) |
| RS-89 | Release workflow: `release.yml` publishes both crates to crates.io by trusted publishing (tag `v*`, `check` then `publish` in environment `crates-io` with owner approval; skip versions already published); `scripts/check-release.sh`; 1.0.0 published by hand | P1 | Release 1.0.0 | Done (XIT-328) |
| RS-91 | Repin laravel-rust 0.3 (owner 2026-12-09): `laravel::db::Row`/`Transaction`/`AssertSqlSafe` instead of the removed `Any*` and `db::sqlx` types; spatie bridges at the releases on 0.3 (permission 0.1.5, medialibrary 0.1.8, translatable 0.1.5, tags 0.1.4); `csrf_errors` keeps the contract's `419` for a CSRF token mismatch (0.3 answers `403`); released as 1.1.0 (owner: at most a minor, not 2.0.0) although it changes the adapter's public types | P1 | laravel-rust 0.3.0 | Done (XIT-329) |
| RS-92 | Repin spec 1.1.0 (D168–D171, the first 1.1 batch): `SessionBeforeCsrf` (session before CSRF on signed-in plain-JSON calls under `/_xk/`, guest endpoints keep CSRF); runner sends `anonymous` steps without a CSRF token, takes `statusIn` on a `null`-origin `POST`, reads `notifications.page`; the case app redirects signed-out page visits, names the actor's channel on every page, and its D171 control signs past 15 minutes; release 1.2.0 | P1 | Spec 1.1.0 | Done (XIT-352) |
| RS-93 | Repin spec 1.2.0 (D172, remember-device validity, actor binding and revocations): runner sends `deviceOf` steps with another actor's token (earned in its own jar and shown skipping its owner's challenge first), applies `account` changes through `CaseBackend::change_account` (`AccountChange::Password`, `OtherSessions`) and compares device pairs whole; the demo revokes remembered devices on both changes, with failing controls; release 1.3.0 | P1 | Spec 1.2.0 | Done (XIT-355) |
| RS-94 | Repin spec 1.3.0 (D173, two-factor counts, locks and the challenge document): the runner sends a challenge submit's `jarFrom` with the cookies from before the named submit (no sign-in rotation check there); `TwoFactor` already keeps the count and lock on the server, sends `Retry-After` and accepts confirm codes one step either side; the demo's `NoStore` on the challenge routes gives the document exactly `no-store`; part of release 1.4.0 | P1 | Spec 1.3.0 | Done (XIT-357) |
| RS-95 | Repin spec 1.3.0 (D174, sign-in page head, robots and twin cookie names): the runner compares `props.xk.head` in D106 pair visits and `twin_cookie_names` (each `Set-Cookie` name, `; cleared` when the line clears it) in every `sameAs` pair, D106, D156 and D172; vectors `fixtures/cookies/twin-names`; the demo already sends `X-Robots-Tag` on sign-in pages, document loads included; part of release 1.4.0 | P1 | Spec 1.3.0 | Done (XIT-359) |
| RS-96 | Repin spec 1.3.0 (D175, an activity block that becomes unseen): the runner accepts `sameAs` in detail cases (an unknown block call against another block of the same record with the same query) and compares the twins' wire answers like notifications twins; the demo runs `becomes` in `access/detail-activity` through its access store; failing control for a cursor trusted after the block became unseen; part of release 1.4.0 | P1 | Spec 1.3.0 | Done (XIT-361) |
| RS-97 | Repin spec 1.3.0 (D176, media refusals pin `no-store`): the demo's media endpoint already answers every refusal, the cookieless one and a cookieless `Range` included, with the bare `404` and `Cache-Control: no-store`; part of release 1.4.0 | P1 | Spec 1.3.0 | Done (XIT-363) |
| RS-98 | Repin spec 1.3.0 (D177, the two-factor challenge page's title and `X-Robots-Tag` on sign-in redirects): the runner compares `pageTitle` against every source of the page's own title; the demo passes unchanged; part of release 1.4.0 | P1 | Spec 1.3.0 | Done (XIT-365) |
| RS-99 | Repin spec 1.3.0 (D178, the optional login limit case): the runner reads `auth.loginThrottle` (`FlowLoginThrottle`), the demo sets its login limit (per email and IP) from it and passes `access/login-throttle`; a control that checks the password before the limit fails; part of release 1.4.0 | P1 | Spec 1.3.0 | Done (XIT-367) |
| RS-100 | Repin spec 1.3.0 (D179, every refusal cause on every child call): the demo passes the grown `access/child-handle` unchanged; controls whose child calls skip the parent re-check, or only the record scope, fail; part of release 1.4.0 | P1 | Spec 1.3.0 | Done (XIT-369) |
| RS-101 | Repin spec 1.3.0 (D180, a created secret after a replayed create and in a new login session): the demo passes the grown `access/created-secret` unchanged; a control whose key is a digest of the body fails; part of release 1.4.0 | P1 | Spec 1.3.0 | Done (XIT-371) |
| RS-102 | Repin spec 1.3.0 (D181, money and phone columns in a detail fields block): the demo builds those items as the table cells of their format; a control sending them as plain text fails; part of release 1.4.0 | P1 | Spec 1.3.0 | Done (XIT-373) |
| RS-103 | Repin spec 1.3.0 (D182, date, datetime and number columns in a detail fields block): the demo builds those items as the table cells of their format (`format` and the canonical `v`); the plain-text control covers them; part of release 1.4.0 | P1 | Spec 1.3.0 | Done (XIT-375) |
| RS-104 | Repin spec 1.3.0 (D183, the detail header status and meta): the demo builds `meta` items with the fields block's item builder and the `status` badge behind its `see` and the column's; a control ignoring the status's `see` fails; part of release 1.4.0 | P1 | Spec 1.3.0 | Done (XIT-377) |
| RS-105 | Repin spec 1.3.0 (D184, bracketed include forms and a masked empty related cell; the release renumbering of the spec 1.3 set): the demo passes unchanged; versions renumbered to 1.4.0 with one CHANGELOG entry | P1 | Spec 1.3.0 | Done (XIT-379) |
| RS-106 | Repin spec a72b99a (D185, no header status over a masked column): the demo leaves the status out for a masked column; control adapter `HeaderMaskedStatus`; `Detail::status` documents `status_can(unmask)` | P1 | Spec 1.3.0 + D185 (unreleased) | Done (XIT-381) |
| RS-107 | Repin spec a21ae18 (D186, the include cap counts only related rows in scope): the demo passes unchanged; control adapter `IncludeCapBeforeScope`; `Included::many` documents the duty | P1 | Spec 1.3.0 + D186 (unreleased) | Done (XIT-383) |
| RS-108 | Repin spec d957751 (D187, a wrong-token reset for a pending email answers like an unknown one): the demo passes unchanged; control `MailFault::PendingResetTold` | P1 | Spec 1.3.0 + D187 (unreleased) | Done (XIT-385) |
| RS-109 | Repin spec 08c126a (D188, an Inertia partial reload with `include=` reads nothing): the demo passes unchanged; control adapter `InertiaReadsInclude` | P1 | Spec 1.3.0 + D188 (unreleased) | Done (XIT-387) |
| RS-110 | Repin spec 28ce148 (D189, a full Inertia visit with `include=` reads nothing): the demo passes unchanged; control adapter `VisitReadsInclude` | P1 | Spec 1.3.0 + D189 (unreleased) | Done (XIT-389) |
| RS-111 | Repin spec 2c3c4ee (D190, a document request with `include=` reads nothing): the demo passes unchanged; control adapter `DocumentReadsInclude` | P1 | Spec 1.3.0 + D190 (unreleased) | Done (XIT-392) |
| RS-112 | Repin spec 0e239fa (D191, owner: a successful second-factor check clears the failure count): `TwoFactor` clears the window count and the failures toward the next lockout on success, served lockouts kept; new required case `two-factor-shared-lock`; control `KeepsFailures` | P1 | Spec 1.3.0 + D191 (unreleased) | Done (XIT-394) |
| RS-113 | Repin spec fc6494e (D192, `include=` names trimmed of Unicode White_Space, not U+FEFF): `read_includes` already trims with `str::trim`; control adapter `AsciiTrimsInclude` | P1 | Spec 1.3.0 + D192 (unreleased) | Done (XIT-396) |
| RS-114 | Repin spec 11f91ac (D193, related rows only for the parents of the answered page): `TableData` already refuses an entry for a key that is not a row; control adapter `IncludeEveryParent` | P1 | Spec 1.3.0 + D193 (unreleased) | Done (XIT-398) |
| RS-115 | Repin spec a3c94f4 (D194, a to-one include: the related row, `null` outside the scope as for none): the demo reads `belongs_to` includes with `Included::one`; control adapter `ToOneUnscoped` | P1 | Spec 1.3.0 + D194 (unreleased) | Done (XIT-400) |
| RS-116 | Repin spec 22b9544 (D195, a table over the created rows repeats no secret): the demo serves the `api-keys` table unchanged; control adapter `SecretOnList` | P1 | Spec 1.3.0 + D195 (unreleased) | Done (XIT-411) |
| RS-117 | Repin spec 945bb08 (D196, the challenge page's head is the login page's but its title): the runner compares `headAs` pairs; demo control `challenge_description` | P1 | Spec 1.3.0 + D196 (unreleased) | Done (XIT-413) |
| RS-118 | Repin spec d81a45e (D197, an Inertia submit of a secret form is `400` and creates nothing): the demo's secret form checks the client class before the ability; control adapter `InertiaSavesSecret` | P1 | Spec 1.3.0 + D197 (unreleased) | Done (XIT-415) |
| RS-119 | Repin spec 147da59 (D198, percent, time, boolean, email, uuid and id cells defined and in detail fields blocks): the demo builds them as table cells; control adapter `PercentAsFraction` | P1 | Spec 1.3.0 + D198 (unreleased) | Done (XIT-417) |
| RS-120 | Repin spec b2a792f (D199, a signed-in visit of a sign-in page: `statusIn [200, 302, 303]` with the robots rule): runner accepts `statusIn` on a plain Inertia visit; demo control `refuse_signed_in_guest_pages` | P1 | Spec 1.3.0 + D199 (unreleased) | Done (XIT-419) |
| RS-121 | Repin spec 1f7787d (D200, the detail page of a created row in `access/created-secret`): the demo serves it from stored columns; control adapter `SecretOnDetail` | P1 | Spec 1.3.0 + D200 (unreleased) | Done (XIT-421) |
| RS-122 | Repin spec 70fd782 (D201, the child's edit save refuses a create or forged handle): demo `PUT {child.endpoint}/{key}`; control adapter `ChildEditSaveAsCreate` | P1 | Spec 1.3.0 + D201 (unreleased) | Done (XIT-423) |
| RS-123 | Repin spec b559e61 (D202, the child's edit ability): demo `edit` ref and handle check on `child.editAbility`, edit save served; controls `ChildEditRefWithoutAbility`, `ChildEditWithoutAbility` | P1 | Spec 1.3.0 + D202 (unreleased) | Done (XIT-425) |
| RS-124 | Repin spec 7a3f370 (D203, the edit save refuses a peer's and an earlier session's `edit` handle): demo passes unchanged (the handle seal binds actor and login session); library test of the binding on a `PUT` edit save | P1 | Spec 1.3.0 + D203 (unreleased) | Done (XIT-427) |
| RS-125 | Repin spec 3a84861 (D204, the bodies of the child calls): demo passes unchanged; control `ChildOptionsFromParent` | P1 | Spec 1.3.0 + D204 (unreleased) | Done (XIT-429) |
| RS-126 | Repin spec e413698 (D205, the child's own scope on an `edit` handle): demo reads child rows through `child.scope`; control `ChildEditUnscoped` | P1 | Spec 1.3.0 + D205 (unreleased) | Done (XIT-431) |
| RS-127 | Telegram sign-in for D215: own OIDC client (HTTP Basic token exchange, JWKS RS256/ES256, `openid profile`, two-factor required), `SocialProviderConfig::telegram`; demo tests with the HTTP fake | P1 | Spec 1.3.0 + D215 (unreleased) | Done (XIT-406) |
| RS-128 | Repin spec db030ab (D219, the D218 range shapes on a signed media URL): demo unchanged; control `SignedRangeTailBeforeVerify`, the media range controls on the signed case | P1 | Spec 1.3.0 + D219 (unreleased) | Done (XIT-457) |
| RS-129 | Repin spec c6f8c07 (D220, suffix/open-ended/multi-range and If-Range on media): `media_range_answer` serves suffix and open-ended ranges as a part; runner computes `file.range` of those headers; five controls | P1 | Spec 1.3.0 + D220 (unreleased) | Done (XIT-459) |
| RS-130 | Repin spec b9d8ea5 (D221, the D220 forms on a signed media URL): demo unchanged; control `SignedShapedBeforeVerify`, the D220 controls on the signed case | P1 | Spec 1.3.0 + D221 (unreleased) | Done (XIT-461) |
| RS-131 | Repin spec 96b1e23 (D222, an Inertia sign-up in the mail case): demo unchanged; controls `InertiaNoMail`, `InertiaSentHome` | P1 | Spec 1.3.0 + D222 (unreleased) | Done (XIT-463) |
| RS-132 | Repin spec 5f6748a (D223, a child's keyed resolve and validate through the child scope): demo `child_call` reads the key through the child scope; control `ChildCallKeyIgnored` | P1 | Spec 1.3.0 + D223 (unreleased) | Done (XIT-465) |
| RS-133 | Repin spec bb85b00 (D224, a child's keyed generate through the child scope): demo `child_call` reads the key on generate too; control `ChildGenerateKeyIgnored` | P1 | Spec 1.3.0 + D224 (unreleased) | Done (XIT-467) |
| RS-134 | Repin spec d5a4bc5 (D225, CSRF enforced in the access cases): runner sends `csrf` steps cross-site without a valid token and accepts `419`; controls `XkWithoutCsrf`, `LoginWithoutCsrf` | P1 | Spec 1.3.0 + D225 (unreleased) | Done (XIT-469) |
| RS-135 | Repin spec 21e8843 (D226, CSRF on the challenge, sign-up and reset submits): demo unchanged; controls `WithoutCsrf(path)`, `Mailing::without_csrf` | P1 | Spec 1.3.0 + D226 (unreleased) | Done (XIT-471) |
| RS-136 | Repin spec (D227, CSRF on the forgot submit and the phone code request): demo unchanged; runner compares the sender fake across phone `csrf` steps; controls `WithoutCsrf` on the forgot and code request paths, `CODE_BEFORE_CSRF` | P1 | Spec 1.3.0 + D227 (unreleased) | Done (XIT-473) |
| RS-137 | Repin spec (D228): `FlowBlock` and its parts as a `DetailBlock::Flow` (gated nodes take their edges and lanes along), `ChartKind::Waterfall` with `ChartData::waterfall` / `WaterfallStep` and exact totals | P1 | Spec 1.3.0 + D228 (unreleased) | Done (XIT-491) |
| RS-138 | Repin spec (D229, CSRF on a form save `PUT`): demo unchanged; control `XkWithoutCsrf` fails `access/form-readonly` | P1 | Spec 1.3.0 + D229 (unreleased) | Done (XIT-475) |
| RS-139 | Repin spec (D230, CSRF on the sign-out): `csrf_errors` answers an Inertia token mismatch with `{message}`; control `SignOutWithoutCsrf` fails `access/security-headers` | P1 | Spec 1.3.0 + D230 (unreleased) | Done (XIT-477) |
| RS-140 | Repin spec (D231, CSRF on the phone code submit): demo unchanged; control `WithoutCsrf("_xk/auth/code")` fails `access/phone-enumeration` | P1 | Spec 1.3.0 + D231 (unreleased) | Done (XIT-479) |
| RS-141 | Repin spec (D232, CSRF on the code reset submit): demo unchanged; control `WithoutCsrf("_xk/auth/reset-password")` fails `access/phone-enumeration` | P1 | Spec 1.3.0 + D232 (unreleased) | Done (XIT-481) |
| RS-142 | Repin spec (D233, a code page visited before any request redirects): library unchanged; control `CodePageUnrequested` fails `access/phone-enumeration` | P1 | Spec 1.3.0 + D233 (unreleased) | Done (XIT-483) |
| RS-143 | Repin spec (D234, a wrong code after a phone sign-up): library unchanged; control `SignUpCodeTells` fails `access/phone-enumeration` | P1 | Spec 1.3.0 + D234 (unreleased) | Done (XIT-485) |
| RS-144 | Repin spec (D235, a repeated sign-up to one new number): library unchanged; control `RepeatSignUpTells` fails `access/phone-enumeration` | P1 | Spec 1.3.0 + D235 (unreleased) | Done (XIT-487) |
| RS-145 | Password change as an actor change (D236): `password_changed` (revoke locked states + clear history), demo `update_password` calls it, testing `AuthFlow.password`; control `PasswordKeepsHistory` | P1 | Spec 1.3.0 + D236 (unreleased) | Done (XIT-489) |
| RS-146 | Repin spec (D237, Range on the signed URLs of cells and blocks): library unchanged; control `SignedRangeSkipsChecks` fails both cases | P1 | Spec 1.3.0 + D237 (unreleased) | Done (XIT-501) |
| RS-147 | Repin spec (D238, Range on spliced, peer and expired signed URLs of cells and blocks): library unchanged; control `SignedRangeSkipsChecks` fails both cases at each new step | P1 | Spec 1.3.0 + D238 (unreleased) | Done (XIT-503) |
| RS-148 | Repin spec (D239, shaped ranges on a signed URL of an earlier login session and past its lifetime): library unchanged; `SignedRangeSkipsChecks` fails `access/signed-media` at each of the twelve new steps, `SignedRangeTailBeforeVerify` and `SignedShapedBeforeVerify` at the tail, suffix and open-ended ones | P1 | Spec 1.3.0 + D239 (unreleased) | Done (XIT-505) |
| RS-149 | Repin spec (D240, ranges on a signed URL after a sign-out and an access change, and past the end on an earlier-session and an expired URL): library unchanged; a sample of controls (`RangeSkipsAccess`, `SignedRangePastEndBeforeVerify`) fails `access/signed-media`; no control for the signed-out steps or `If-Range` after an access change | P1 | Spec 1.3.0 + D240 (unreleased) | Done (XIT-507) |
| RS-150 | Repin spec 1.4.0 at 3cb44b6 (D241 `auth.consent`, D242 `profile.mcp`, D243 MCP server security): `ConsentState`, `McpState`, `ConsentResponse`, `McpResponse`, `auth::consent`, `auth::profile_mcp` in `xitekit-core`; new crate `xitekit-mcp` (levels and scopes, token secrets, redaction, tools with write guards, registry decision); not published yet | P1 | Spec 3cb44b6 | Done (XIT-521, part 1) |
| RS-151 | Adapter feature `mcp` (D243): Streamable HTTP transport over `xitekit-mcp` (`McpApp`, `McpServer`), adapter-owned tables (`mcp::schema::migrate`), personal token storage (`mcp::tokens`: create, re-level with rotation and clamp, revoke, `revoke_all`), bearer `401` and step-up `403`, `Guards` on laravel-rust (database, crypt, cache), budgets per principal and actor, one-slot concurrency, audit with throttled calls aggregated; `xitekit-mcp` into `release.yml` before the adapter | P1 | RS-150 | Done (XIT-521, part 2a) |
| RS-153 | `profile.mcp` handlers (D242: list, create, change level, revoke with re-authentication, refused while impersonated), revocation wiring on password and 2FA changes in the demo, demo end-to-end over `/mcp` | P1 | RS-151 | Done (XIT-521, part 2b) |
| RS-154 | MCP operations: console commands (create, list, revoke, prune), signed cursors for list tools, an audit intent written before a write runs (so an aborted request still leaves a trace), the throttled entry with a count of the minute's refused calls | P2 | RS-153 | XIT-521 follow-up |
| RS-152 | OAuth 2.1 authorization server for MCP (D241, D243): metadata (RFC 8414, RFC 9728), CIMD clients, PKCE S256, consent, grants, rotating refresh tokens, revocation, resource binding | P1 | RS-151 | XIT-522: part a (framework-free core) and part b-1 (tables, clients, grants, token and revocation endpoints, metadata, access tokens on `/mcp`) done; b-2a (authorization endpoint, CIMD fetch, consent page and decision, demo e2e) done; b-2b (connected apps in the profile: list, level, revoke) done; c (console, pruning schedule, OAuth audit hook, redirect-host restriction) done. Done |
| RS-155 | Idle-session warning (D244): `xk.session`, `/_xk/session` status and keep-alive, notifications poll passive; clock tolerance for future marks | P1 | spec 1.6.0 | XIT-550, XIT-551 |
| RS-156 | Table export CSV/XLSX (D245), saved views with a store and endpoints (D246), NULLS last + key tie-break and accent folding (D247); runner `export` step and `reissue`; denial tests the cases cannot pin | P1 | spec 1.7.0 | XIT-558 |
| RS-157 | Development MCP server for coding agents (D248): `xitekit:mcp` over stdio, docs index, page runs on read-only connections, redaction, doctor; `xitekit_core::describe` | P2 | spec 1.8.0 | XIT-565 |
| RS-158 | Change log (D249): `changes` detail block, adapter `change-log` (registry, visibility in SQL, list, entry, history, origin), `spatie-activitylog` writer bridge, case `access/change-log` | P1 | spec 1.9.0 | XIT-573 |
| RS-159 | Typed column references: `ColumnRef` in the core, feature `laravel-rust-columns`, adapter `typed::*` with type checks, demo | P2 | none | XIT-570 |
| RS-160 | Typed row values: fill a row cell or detail item from a model column and record (`row.cell_of(Post::title, &post)`), once a model value maps to a `Cell` without a second set of formatting rules; typed relation paths (`brand.title`) if laravel-rust exposes relation names as constants | P3 | RS-159 | — |
| RS-161 | Server texts in the request's language (XIT-580): `xitekit_core::lang` (`text`, `choice`, `set_translator`), adapter `XitekitServiceProvider` (`lang/uk.json`, translator over laravel-rust `lang`), validation, refusal, auth-flow, upload, error-page and MCP-profile texts; protocol and MCP JSON-RPC texts stay English | P2 | laravel-rust 0.5 | XIT-580 |
| RS-162 | Runtime media disks and named activity logs (XIT-581, #219): activitylog `=0.2.6` and newer spatie minimums, `DiskProvider` test and docs, `ChangeLog::log`/`event`/`reach`, `ChangeLogged::LOG`, request-id skip in the leak scan; release 1.8.2 | P2 | laravel-rust 0.5 | XIT-581 |
| RS-163 | Spec 1.10.0 (D250): repin, `change_log_name`, `record`/`LOG`/`ChangeLog::event`/`log` refuse names outside `ownEvent` | P2 | spec 1.10.0 | XIT-583 |
| RS-164 | A client metadata document may list grant and response types this server does not have, as long as ours are among them; release 1.8.3 | P1 | RS-152 | XIT-585 |
| RS-165 | laravel-rust 0.7 (0.6 skipped): dependency range, docs and canary; the demo checks passwords itself because `Auth::validate` now throttles logins (gap 25); release 1.9.0 | P1 | laravel-rust 0.7 | XIT-595 |
| RS-166 | Active sign-ins in the profile (D254): the registry `SignIns` with its Redis and memory stores, `profile.sessions` state and calls, failed passwords counted per actor and sign-in, demo page; brief below | P1 | spec D254 | XIT-600 |
| RS-167 | Remembered browsers (D255): one token per browser in the registry of sign-ins, rotation with reuse detection, every end of it, sign-out without a session; brief below | P1 | RS-166 | XIT-603 |
| RS-168 | Confirmation of a new browser (D256): a mailed one-time code for actors without two-factor, trusted browsers, the operator's pass; brief below | P1 | RS-167 | XIT-606 |
| RS-90 | Facade crate `xitekit` (owner 2026-12-09): `pub use xitekit_core::*`, the adapter as `xitekit::laravel_rust` behind feature `laravel-rust`; exact `xitekit-laravel-rust` version in the workspace; release 1.1.0 publishes core → adapter → facade; README and consumer setup lead with `cargo add xitekit` | P1 | RS-89 | Done (XIT-328) |

Priority: **P0** is what a downstream Rust app still needs to launch and operate the auth flow and dashboard cleanly (RS-1..RS-4 and RS-6, all done). **P1** is documentation and work a downstream app needs next (RS-9..RS-11). **P2** can wait.

RS-1..RS-5 shipped as one PR (XIT-079).

---

## RS-1 — Re-export `rust_decimal` from `xitekit-core`

> **Status:** Done (XIT-079, rs#6). The brief below is kept as written.

- **Priority:** P0
- **Dependencies:** None.
- **Can start:** Now.

### Context and motivation

`xitekit-core` uses `rust_decimal::Decimal` in public types: money, dashboard stat values, table cells, and **number filters on `TableQuery`** (`crates/xitekit-core/src/query.rs`, `filter.rs`, `number.rs`, `money.rs`, `dashboard.rs`, `table_data.rs`). The crate does not re-export the type. A downstream app that only depends on `xitekit-core` / `xitekit-laravel-rust` cannot name `Decimal` in its own filter or stat code without adding a direct `rust_decimal` dependency and hoping the versions match the workspace pin (`rust_decimal` version `1`, `default-features = false`, `features = ["std"]` in the workspace `Cargo.toml`).

### Scope

- Re-export the crate (or at least `Decimal`) from `xitekit-core` so an application can write `use xitekit_core::Decimal` or `use xitekit_core::rust_decimal::Decimal`. Prefer a `pub use rust_decimal::{self, Decimal}` (or the equivalent that stays stable) from `crates/xitekit-core/src/lib.rs`.
- Do not change the workspace pin or turn on extra features (`serde-float`, arbitrary precision, and the like) without a documented need. Do not re-export from `xitekit-laravel-rust` only — the types live in core, and `TableQuery` is used without the adapter.
- Document it in the README section "Numbers and money" and in rustdoc on the re-export. Mention it in CHANGELOG.
- A small test (or a doc-test) that a consumer crate can name `Decimal` through `xitekit_core` only. The demo may switch its `use rust_decimal::Decimal` to the re-export so the path stays the supported one; do not require applications to drop a direct dependency if they already have one, but the versions must stay compatible (same workspace pin).

### Acceptance criteria

- `use xitekit_core::Decimal` (or the documented path) compiles in a test or the demo without a direct `rust_decimal` import.
- The checks in [Checks](#checks-every-task) are green, including MSRV 1.99 and `cargo deny`.
- Review is 0 blocker, 0 should.

### Files and modules to start from

- `crates/xitekit-core/src/lib.rs`, `crates/xitekit-core/Cargo.toml`, workspace `Cargo.toml`
- `README.md` ("Numbers and money"), `CHANGELOG.md`
- Call sites that already `use rust_decimal::Decimal` (update rustdoc examples so they show the public path)

### Process and checklist

Follow the process and checklist at the top of this file.

---

## RS-2 — `PageForm` analogue of `saves` for a row command's JSON answer

> **Status:** Done (XIT-079, rs#6). The brief below is kept as written.

- **Priority:** P0
- **Dependencies:** None to start. If XIT-077 has merged, follow its rule for a command's JSON body (proposed around D40 / D46). If not, keep `buttonResponse` as it is today (`redirect`, `notify`) and list any remainder as a question.
- **Can start:** Now.

### Context and motivation

`command_answer(&request, CommandResponse, back)` already answers a row or global command: a JSON client gets `buttonResponse`, an Inertia visit gets 303 to `redirect` or `back`, with `.flash` for a toast (`crates/xitekit-laravel-rust/src/answer.rs`, README "Saves and commands"). The demo's archive handler calls it explicitly.

`PageForm::saves(SaveStatus)` does the same job for a **form** handler that only redirects: a JSON client gets `{"status", "redirect"}` instead of a bare `{"redirect"}` (auth presets keep `{"redirect"}`). There is no analogue for a command. A downstream app that puts `PageForm` in front of a row-command route (or returns a framework redirect from the handler) currently answers a JSON client with a bare `{"redirect"}`, which is not a `buttonResponse`.

### Scope

- Add a `PageForm` builder (name it clearly, for example `PageForm::commands(back)` or `PageForm::command_answer(back)`) — or a sibling middleware if `PageForm` cannot stay honest — that, when the handler redirects, answers a JSON client with a checked `CommandResponse` (`buttonResponse`) and an Inertia visit with 303 + optional flash, the same as `command_answer`.
- A target that is not a `localHref` must not be forwarded (same 500-or-fail-closed rule as `command_answer`). Never use a raw `Location` from the framework for a JSON client (D22: JSON clients do not get a redirect).
- Document when to use `command_answer` in the handler vs the middleware (handler when you have `notify` / a structured body; middleware when the handler only redirects).
- Tests in `crates/xitekit-laravel-rust/tests/` (and the demo if a route can illustrate it): Inertia 303, JSON 200 with a valid `buttonResponse`, refused off-site target, no password or input echo. Mutation-check the JSON body so a bare `{"redirect"}` is no longer what a command route under this helper emits.
- README "Saves and commands" and CHANGELOG. Do not change auth preset `{"redirect"}` behaviour.

### Acceptance criteria

- A command route that only redirects, wrapped in the new helper, answers a JSON client with a schema-valid `buttonResponse` and an Inertia visit with 303 to a `localHref`.
- The checks in [Checks](#checks-every-task) are green.
- Review is 0 blocker, 0 should.

### Files and modules to start from

- `crates/xitekit-laravel-rust/src/lib.rs` (`PageForm`, `saves`, rustdoc)
- `crates/xitekit-laravel-rust/src/answer.rs` (`command_answer`, `save_answer`, `Answer`)
- `crates/xitekit-core/src/command.rs` (`CommandResponse`)
- `crates/xitekit-laravel-rust/tests/adapter.rs` (`saves_and_commands_answer_json_clients_with_the_spec_bodies`)
- `examples/demo/src/pages.rs` (`archive_item`), `examples/demo/src/main.rs` (route groups)
- `README.md` ("Saves and commands")

### Process and checklist

Follow the process and checklist at the top of this file.

---

## RS-3 — Select filter options from a Rust enum

> **Status:** Done (XIT-079, rs#6). The brief below is kept as written.

- **Priority:** P0
- **Dependencies:** None.
- **Can start:** Now.

### Context and motivation

`Filter::select("status").option("active", "Active").option("draft", "Draft")` is manual. A downstream app that already has a domain enum writes the options and the query mapping twice, and they drift. There is no derive or helper that builds the filter's `options` (and, ideally, parses `FilterInput` back into the enum) from one definition.

### Scope

- Add a documented way to build a `select` filter's options from a Rust enum (and the reverse mapping from an applied filter value). Acceptable shapes, in order of preference if they stay small and MIT-only:
  1. A helper in `xitekit-core` such as `Filter::select_enum::<Status>("status")` plus a focused trait (`SelectFilter` / `FilterEnum`) implemented by the application or by a tiny derive in a separate optional crate / feature, **or**
  2. A derive macro in a new crate under `crates/` if a trait alone is too awkward — only if the macro is small, documented, and does not pull a large extra dependency.
- Option **values** must be the wire values the spec allows (strings, safe integers, or booleans — see the current `Filter::option` checks). Labels are plain text. `multiple` remains a separate builder flag.
- The helper must fail closed on an enum that cannot be represented (non-unit variants, values that are not valid option values).
- Tests: options serialize like a hand-written `Filter::select`, `TableQuery` applies a value and rejects a value that is not a variant (422 `filter.x`), hidden / authorized tables still drop a gated filter. Demo may use it for the items `status` filter if that stays synthetic.
- README "Table filters and the table query" and CHANGELOG. No new crate published to crates.io (the workspace crate can exist; publishing needs a separate word).

### Acceptance criteria

- An application enum can populate a select filter and map an applied `TableQuery` value without a hand-maintained parallel list.
- The checks in [Checks](#checks-every-task) are green, including MSRV 1.99.
- Review is 0 blocker, 0 should.

### Files and modules to start from

- `crates/xitekit-core/src/filter.rs` (`Filter::select`, `option`, `options`)
- `crates/xitekit-core/src/common.rs` (`SelectOption`)
- `crates/xitekit-core/src/query.rs` (`FilterInput`)
- `crates/xitekit-core/tests/filters.rs`
- `examples/demo/src/pages.rs` (status filter)

### Process and checklist

Follow the process and checklist at the top of this file.

---

## RS-4 — Fixed-sort API for a lazy table widget

> **Status:** Done (XIT-079, rs#6). The brief below is kept as written.

- **Priority:** P0
- **Dependencies:** None. The spec already defines this on the wire: `table.sort.default` plus `features.sort: false` (client `sort` is ignored as `disabled`). This task is a library API so an application does not mutate `query.sort` after `table_widget_query`.
- **Can start:** Now.

### Context and motivation

`table_widget_query(&request, &table, features)` (`parse_widget`) ignores `sort` when the widget's `features.sort` is not on, and the parser's defaults come from the **table**. A dashboard widget often needs a sort that is not the table page's default (for example the list is `-updatedAt`, the "top items" widget is `-qty`). Downstream apps parse, then overwrite `query.sort`. That is easy to get wrong (it can also overwrite `ignored`, or apply a client `sort` that should have been dropped).

### Scope

- Add a first-class API to pin the sort when parsing a widget query, for example `TableQuery::parse_widget_with_sort(...)` and `table_widget_query_sorted(&request, &table, features, sort)`, or a builder on the result that is the only supported way to set it (`query.pin_sort(...)`) and that refuses a sort key the table would not allow.
- When the sort is pinned: the client `sort` is still ignored as `disabled` if `features.sort` is off; the applied `query.sort` and `meta.sort` are the pinned expression; keys must be in the table's sortable allowlist (or a documented, fail-closed alternative for application-only keys that are not columns — if you allow that, tests and README must say so, and it must not accept a masked or hidden column).
- Do not change the wire contract. Do not require applications to change the shared `Table::sort` default just to feed one widget.
- Tests in `crates/xitekit-core/tests/` and an adapter test if a new helper is public from `xitekit-laravel-rust`. The demo's lazy widget should use the API instead of assigning `query.sort` after parse, if it currently does that (`examples/demo/src/pages.rs`).
- README (table query / widgets) and CHANGELOG.

### Acceptance criteria

- A widget can be given a fixed sort without assigning `query.sort` after `table_widget_query`. A hostile client `sort` is ignored, not applied. An illegal pin fails closed.
- The checks in [Checks](#checks-every-task) are green.
- Review is 0 blocker, 0 should.

### Files and modules to start from

- `crates/xitekit-core/src/query.rs` (`parse_widget`, `defaults`, the `"sort"` arm)
- `crates/xitekit-laravel-rust/src/lib.rs` (`table_widget_query`)
- `crates/xitekit-core/src/dashboard.rs` (`TableFeatures`)
- `examples/demo/src/pages.rs` (lazy widget around `table_widget_query`)
- `README.md`

### Process and checklist

Follow the process and checklist at the top of this file.

---

## RS-5 — Document `PageForm::on_throttle` against D27

> **Status:** Done (XIT-079, rs#6). The brief below is kept as written.

- **Priority:** P1
- **Dependencies:** None.
- **Can start:** Now.

### Context and motivation

D27: the throttle message key is `email` on `auth.*` presets; on other forms it is a field path the server chooses; a key that no rendered field shows goes to the form-level alert, never dropped. `PageForm::on_throttle` already defaults to `email` (`THROTTLE_FIELD`) and panics when the key is not a field path (`is_path`). A review nit asked for the rustdoc (and the README throttle section) to state the D27 rule explicitly, including that `profile.*` and non-preset forms should not blindly reuse `email` if that field is absent (`profile.password` has no `email`).

This is documentation (and, if a rustdoc example is wrong, a doc-test). Do not change the default key of auth login.

### Scope

- Extend `PageForm::on_throttle`, `THROTTLE_FIELD`, and the README (submits / throttle) so an application author sees: use `email` on `auth.*`; pick a real field path (or accept the alert) on `profile.*` and other forms; never put submitted input in the message; Inertia 303 vs JSON 429 (D26) is unchanged.
- If `docs/laravel-rust-gaps.md` mentions throttle keys, keep it consistent.
- CHANGELOG under Fixed or Changed (docs). No behaviour change unless you find a rustdoc example that compiles to the wrong key — then fix the example only.

### Acceptance criteria

- rustdoc and README state the D27 rule. The checks in [Checks](#checks-every-task) are green (doc-tests included).
- Review is 0 blocker, 0 should.

### Files and modules to start from

- `crates/xitekit-laravel-rust/src/lib.rs` (`PageForm::on_throttle`, `THROTTLE_FIELD`, module rustdoc)
- `README.md`, `docs/laravel-rust-gaps.md` if it speaks of D27
- `examples/demo/src/main.rs` (login `.on_throttle("email", …)`)

### Process and checklist

Follow the process and checklist at the top of this file.

---

## RS-6 — Repin to D35+ and implement the library side

> **Status:** Done (XIT-086, rs#8). The brief below is kept as written.

- **Priority:** P0
- **Dependencies:** XIT-077 merged on xitekit-spec `main`.
- **Can start:** After that merge only.

### Context and motivation

The crates are pinned to 0.3.0-alpha.1. XIT-077 will answer the open questions. Two of them already hurt downstream dashboards:

- **INT-a / RS3:** a `perPage` that is not in `perPageOptions` falls back to the default **silently** (nothing in `meta.ignored`). The in-flight proposal (not yet on `main`) is: keep the fallback and list it in `meta.ignored` (not 422). Implement whatever actually merges.
- **INT-b:** an invalid filter value is `InvalidFilters` → 422 with Q7 keys. `table_query_errors` renders that 422 as JSON. A partial Inertia reload can show it; a **full** Inertia visit or a plain document request currently gets raw JSON, not a page. The in-flight proposal is: for those visits, render the page at 200 with `props.errors`, drop the bad filter; keep 422 for plain-JSON clients. Implement the merged rule. This is P0 for a usable table on a typed URL.

Until the spec merges, both are **pending D35+**. Do not ship a guess.

### Scope

1. **Repin.** `scripts/sync-spec.sh` so `spec.lock` and `vendor/xitekit-spec` match the new spec `main`. No hand-edited vendored files. Update pin mentions (README, CHANGELOG, rustdoc `SPEC_VERSION`, tests).
2. **Implement every merged D35+ rule that constrains these crates.** Expected areas (drop a bullet if the merged decision differs):
   - Nullable boolean filters (U1); who applies `default` (U2 / D36); empty `filter[x]=` (U3) — today empty is "no value"; boolean `meta.filters` (question 16); unique filter names (already enforced both ways); `async_select` value typing; options-request leniency; `filter[k]` vs `filterable_by`; control characters.
   - `perPage` not in options → follow the merged ignored / fallback / 422 rule (`query.rs` `"perPage"` arm, tests `query_applies_what_the_table_offers` / `query_drops_what_the_table_does_not_offer`).
   - 422 vs page on a full Inertia or document request (`table_query`, `table_query_errors`, `page_form_errors` if that is the right hook, demo items table, adapter + demo tests). Inertia partial reloads and plain-JSON clients must keep the behaviour the decision describes. No password echo. `errors` remains one string per key (D23, D33).
   - `page.back.href`; JSON answer to a non-preset redirect (may interact with RS-2 if that has merged).
   - Reorder: invalid body status and order of checks; table without `sortableRows`; `maxItems`; `1` vs `"1"`; key trimming (RR3–RR6, RR12).
   - D29 on read vs write, dictionary list, `ui.password.current`, whether `xk.i18n` counts (RR1–RR2) — already stricter than the schema on write; change only as the decision says, and keep the Breaking note accurate.
   - D26 / D27: keeping email after a throttled Inertia submit (gap 5, RR7); throttle keys on non-preset forms (RR8); `X-Inertia-Error-Bag` (RR11 / gap 18).
3. **Demo and README** ("Table filters", "Not covered yet", throttle, reorder) follow the new rules. CHANGELOG lists Breaking behaviour (for example a newly populated `meta.ignored`, or a 200 page where a 422 JSON body used to appear).

Out of scope: RS-7 / RS-8 unless a D35+ rule forces a type you were going to add anyway. Editing the spec repo.

### Acceptance criteria

- `scripts/check-spec.sh` green against the new pin. The checks in [Checks](#checks-every-task) are green, including MSRV and fixture sweeps.
- Tests pin: `perPage` not in options; a full Inertia visit with a bad filter (page vs JSON, no raw document for the Inertia case if the spec forbids it); empty and boolean filters; any new 4xx order for reorder.
- Review is 0 blocker, 0 should.

### Files and modules to start from

- `spec.lock`, `scripts/sync-spec.sh`, `scripts/check-spec.sh`, `vendor/xitekit-spec/`
- `crates/xitekit-core/src/{query.rs,filter.rs,form.rs,auth.rs,reorder.rs,options.rs,table.rs}`
- `crates/xitekit-laravel-rust/src/{lib.rs,answer.rs}`
- `crates/xitekit-core/tests/{filters.rs,decisions.rs,fixtures.rs}`, `crates/xitekit-laravel-rust/tests/{adapter.rs,decisions.rs}`
- `examples/demo/src/{pages.rs,tests.rs,main.rs}`
- `README.md`, `docs/laravel-rust-gaps.md`, `CHANGELOG.md`

### Process and checklist

Follow the process and checklist at the top of this file.

---

## RS-7 — Protocol helpers for selection, bulk actions, and reveal

> **Status:** Done (XIT-084, rs#7). The brief below is kept as written.

- **Priority:** P2
- **Dependencies:** Spec already defines the request and response types. If D35+ has merged, follow any new status / header rules.
- **Can start:** Now (or after RS-6 if you want one pin).

### Context and motivation

README "Not covered yet": the table already declares and checks selection, bulk, and reveal targets, but there is no request type or adapter helper. Reorder already has `ReorderRequest` and `reorder_request`. A downstream app has to hand-parse those bodies. The Vue renderer (see its VUE-2) will need compatible endpoints.

### Scope

In `xitekit-core`, request/response types checked both ways against the schemas; in `xitekit-laravel-rust`, helpers that enforce the documented order of checks (`X-Xitekit` 400, then scope 404, then ability 403, then the success body), with an application-supplied store or hook:

- `POST {endpoint}/selection` → `{count, showSelected}`, state keyed by table id + actor.
- `POST {endpoint}/actions/{key}` → `runStarted`, `GET {endpoint}/actions/runs/{runId}` → `runProgress`.
- `POST {endpoint}/reveal` → `{value}`, only for `revealable` masked columns; the API must take an audit hook (the spec requires an audit trail; the library should make "no hook" hard). Never return a masked value when the reveal is refused.

Demo: one synthetic implementation each, with tests for 200/204, 400, 403, 404, 422. README and CHANGELOG. "Not covered yet" updated.

### Acceptance criteria

- The checks in [Checks](#checks-every-task) are green. Hostile bodies and missing `X-Xitekit` do not panic and do not leak values.
- Review is 0 blocker, 0 should.

### Files and modules to start from

- `crates/xitekit-core/src/{table.rs,command.rs}` and new modules as needed
- `crates/xitekit-laravel-rust/src/lib.rs` (mirror `reorder_request`, `filter_options`)
- Vendored `selection.schema.json`, `reveal.schema.json`, `command.schema.json`
- `examples/demo/`, `README.md` ("Not covered yet")

### Process and checklist

Follow the process and checklist at the top of this file. Item 3 of the checklist (no secret / masked leak on a refused reveal) is mandatory.

---

## RS-8 — Remaining field and column types

> **Status:** Done (XIT-089 rs#11, XIT-092 rs#12, `tags` / `text_list` XIT-111 rs#15). The brief below is kept as written.

- **Priority:** P2
- **Dependencies:** `tags` / `text_list` wait on spec Q18. Reading an unknown type today fails instead of dropping keys — keep that fail-closed rule while adding support.
- **Can start:** Later, one type or a tight group at a time.

### Context

README "Not covered yet": column types `relation`, `media`, `stack`, `component`; field types `async_select`, `datetime`, `time`, `money`, `phone`, `rich_text`, `markdown`, `key_value`, `file`, `media_gallery`, `tags`, `text_list`, `component`. (Money *values* already exist; a money *field* is what is missing.) Also `table/valid/full.json` is skipped because it uses some of these columns.

### How to take one

Add builders and serde both ways, golden tests against the spec fixtures, README / CHANGELOG, follow the process and checklist. Prefer `money` / `phone` / `datetime` / `async_select` first (they unblock downstream forms). Do not silently accept keys the schema rejects.

---

## RS-9 — D69 uploads (server side)

> **Status:** Done (XIT-124). Kept as written for history.

- **Priority:** P1
- **Dependencies:** spec 0.6.0-alpha.1 (D69, XIT-121); the renderer side is xitekit-vue.

### Scope

Repin to 0.6.0-alpha.1. Core: `UploadResponse`, `UploadToken`, `FileItem` / `FileValue`,
`sent_files` (the D69 value rules: shape, `maxFiles`, repeats by resolved key, ids outside
`existing`, readonly and disabled untouched), field rules (`maxFiles` only on upload fields, no
mask on them, one `existing` on a single file). Adapter: `Uploads::receive` (404 / 403 / 422
under `<name>`, type from the content, `accept`, `maxSize`, pending cap, random storage name),
`Uploads::sent` (uniform refusal of every unresolvable token, no early exit),
`Uploads::consume` (atomic per token through `cache::forget`, all or nothing), `prune_uploads`,
`revoke_locked_states` ending upload tokens too. Demo: the new-item form's `manual` field.

### Open

- The spec has no access case for uploads yet (no multipart in the case DSL).
- Moving a consumed file into a media library and detaching media stay the application's job (see RS-11 for the spatie medialibrary bridge).

---

## RS-10..RS-12 — Bridges to spatie's Rust packages

- **Priority:** P1 (RS-10, RS-11), P2 (RS-12)
- **Design:** [`spatie-packages.md`](spatie-packages.md). xitekit adopts spatie's official Rust
  ports (`spatie-laravel-permission`, `-medialibrary`, `-translatable`, `-tags`,
  `-sluggable`) instead of writing its own roles and media crates. The bridges are optional
  Cargo features of `xitekit-laravel-rust`, one per bridged package.
- **RS-10 (XIT-130, with the design doc):** feature `spatie-permission`: `PermissionSet`
  implementing `xitekit_core::Permissions` from an application-built spatie `User` (guard and
  team), wildcard-aware, `allow_all` and `load_checked` for the registrar's `before`; SQLite
  tests for direct, role, wildcard, team isolation, global roles and no team.
- **RS-11 (XIT-131):** feature `spatie-media`: `file` / `media_gallery` values from a model's
  collection (temporary URLs for private disks, available thumbnails), and attaching D69
  consumed uploads on save (rules checked before consume, owner-checked keep and remove,
  reorder, one transaction); SQLite tests with a fake disk.
- **RS-12 (XIT-133, XIT-134):** features `spatie-translatable` (`translation_value`,
  `apply_translations`, core `sent_translations`) and `spatie-tags` (`TagsField`: value,
  suggestions, D60-cleaned save per namespace). Sluggable needs no bridge, so XIT-135 is not
  used.

## RS-13 — Repin 0.6.0-alpha.2 (D70, D71)

- **Priority:** P1. **Dependencies:** spec 0.6.0-alpha.2 (XIT-138). **Status:** Done (XIT-141).
- D70: `ValidateRequest` / `ValidateResponse` in core (`read`, `read_ignoring_key`, `target`,
  `values_for_rules`, `for_field`); adapter `validate_request` and `validate_create_request`.
- D71: translatable values per field type (`translates`, `translations_value`,
  `sent_translations` per locale with D60 for lists); the spatie-translatable bridge follows.

## RS-14 — Secure builder defaults (XIT-154)

- **Priority:** P0. **Dependencies:** none; the renderer audit is vue XIT-150 (its README
  "Security model" lists the server duties this task makes the default).
- **Status:** Done (XIT-154, rs #27).

### Context

Owner, 2026-12-06: xitekit UI goes into a client cabinet for ordinary users. Key-leak
protection and access checks must be rock-solid and live in the core, so every application that
migrates onto xitekit gets them without extra work.

### Scope

1. Core: `Secret<T>` (never serializes, redacted `Debug` / `Display`); `looks_secret(name)`;
   `.not_secret()` on columns, filters, fields and detail items.
2. Serializing refuses an unmasked secret-looking column or detail value, a secret-looking
   filter or search key, a secret-looking form value that is neither empty nor masked (the
   `auth.*` reset `token` passes), and a `dependsOn` on a password, masked, `sensitive` or
   secret-looking field.
3. Adapter: `render` sets `encryptHistory`; `signed_out(to)` clears history and answers `303`
   to a checked `LocalHref`; `SecurityHeaders` middleware with a per-request CSP nonce, `no-store`,
   `X-Frame-Options: DENY`, `nosniff`, `Referrer-Policy`, COOP, `Permissions-Policy`, HSTS.
4. Demo, README "Secure defaults", CHANGELOG.

### Security

- Fail closed: a refused page is a server error, never a page with the secret.
- Reading payloads stays as it was, so other servers' payloads and the spec fixtures still parse.
- Name heuristics are a safety net; the explicit opt-out is per entry, never global.
- Out of scope (application duties, documented): authorization on every endpoint, server-side
  session driver, `SESSION_ENCRYPT`, cookie flags, masks for every value an actor may not see raw.

### Acceptance

- Tests: every refusal and its opt-out (`crates/xitekit-core/tests/secrets.rs`), headers and a
  fresh nonce per request, `clearHistory` after sign-out, `encryptHistory` on pages (demo).
- Fable security review fixed or answered in the PR.

## RS-15 — Breadcrumbs registry (XIT-155)

- **Priority:** P1. **Dependencies:** none (output is the existing spec `Breadcrumb`, D68
  `localHref`).
- **Status:** Done (XIT-155).

### Context

Owner, 2026-12-06: breadcrumbs are required and standardized. PHP projects use
`tabuna/breadcrumbs`; the Rust API should read the same, so migrating a project means
translating definitions line by line.

### Scope

1. Core `Breadcrumbs`: `define(name, |trail, params: &P| ..)` (PHP `Breadcrumbs::for`), `has`,
   `generate(name, &params)`; `Trail::parent(name, &params)`, `push(title, href)`,
   `push_title(title)`; `trail` / `chrome` unlink the current page for `Page::chrome` and the
   page builders' `breadcrumbs(..)`.
2. Typed parameters (`P: Any`, downcast; a wrong type is an error, not a panic);
   `RouteParams` for route-bound definitions, adapter `route_params(&request)`.
3. Errors: undefined name, wrong parameter type, depth over `MAX_BREADCRUMB_DEPTH` (loops end
   there; a definition may be its own parent with other parameters, as nested categories), an
   empty title, an `href` that is not a same-origin `localHref`. Defining a name twice panics.
4. Demo: registry in the container, items table and item detail pages use it. README, CHANGELOG.

### Security

- Every `href` is checked as a `localHref` when the trail is built: no external, `javascript:`,
  protocol-relative or dot-segment link reaches a page.
- Parameters come from the handler (records it already loaded and authorized), so a crumb
  never names a record the actor may not see; `RouteParams` values are untrusted input.
- Work per request is bounded: depth (`MAX_BREADCRUMB_DEPTH`), crumbs (`MAX_BREADCRUMBS`) and
  definition calls (`MAX_BREADCRUMB_CALLS`); titles have no control characters and at most
  4000 characters.
- `RouteParams::segment` encodes a route value for a link and refuses `/`, `\` and dot
  segments; `get` is for titles only.

### `current()`

laravel-rust 0.2 routes have no names, so the adapter's `current_breadcrumbs(&breadcrumbs,
&request)` takes the definition named after the matched route's URI pattern and passes
`route_params`. Handlers may still name the definition themselves.

---

## RS-16 — Catch-up repin to spec 0.6.0-alpha.6 (XIT-156)

- **Priority:** P1. **Dependencies:** spec D72 (0.6.0-alpha.3) to D75 (0.6.0-alpha.6).
- **Status:** Done (XIT-156).

### Context

Owner, 2026-12-06: several tables on one page, child forms with values passed from the
parent and back, an unsaved-changes guard, and a client cabinet for untrusted users where
key-leak protection and access checks are rock-solid and live in the core. The spec settled
them in D72–D75; one catch-up repin brings all four (batch policy).

### Scope

1. Repin `spec.lock` and the vendored spec; `SPEC_VERSION`.
2. D72: `TableFeatures::history`, `widget_query` (read, write, serialize) against the spec's
   vectors; page `url` and `landing` keep the page query as sent.
3. D73: `FormRef.fillFrom` / `parent`, `FormPage.confirmDirtyLeave`, sealed parent handles in
   the adapter with the D73 order of checks and one refusal per call type.
4. D74: `saveResponse.secret`, `Clear-Site-Data` on sign-out, history cleared on sign-in,
   `Referrer-Policy: same-origin`, `Vary: Cookie` on private cached answers, upload headers,
   no secret as a `fillFrom` source.
5. D75: the notifications answer with `menuBadges`, limited to the actor's menu.

### Security

- The parent handle is AES-256-GCM over its whole binding under a key derived from `APP_KEY`,
  the actor and a per-login secret: no identifier in clear, any change fails, another actor or
  login session cannot use it, and it ends with the login session (`signed_in`,
  `revoke_locked_states`, sign-out). Malformed handles still run one decryption, so format and
  MAC failures answer alike; every refusal is one `404` (load, options, resolve, validate,
  upload) or one `422` (save), never a `409`. The parent is re-checked through the
  application's `reach` closure on every call.
- Answers to calls with `X-Xitekit-Parent` are `no-store` whatever the handler set.
- `fillFrom` sources are key-like, visible, unmasked, not `sensitive` and not secret-looking;
  a gated source is dropped, never sent. `fillFrom` and `parent` cannot appear on commands,
  columns or table forms.
- A created secret travels only as `saveResponse.secret`, is checked, and never appears in
  `Debug`.
- Menu badges name only entries of the actor's own menu after its gates.
- Widget history is opt-in; its keys are flat strings and the serializer percent-encodes `&`,
  `=`, `#`, `%` and `+`, so no name or value injects a parameter. Options and load queries read
  literal and percent-encoded brackets as the same key.

## RS-17 — Server-side data scoping (XIT-158)

- **Priority:** P0. **Dependencies:** none (builds on RS-14 and RS-16). **Breaking:** yes,
  because adapter helpers return scoped types instead of raw client keys.
- **Status:** Done (XIT-158: #31, #32).

### Context

Owner, 2026-12-06: be careful with the data that reaches the JSON, because it can hold data
the user has no access to; filter it well on the server. xitekit UI goes into a client cabinet
for ordinary, untrusted users, and the protection must live in the core so other projects
migrate with less effort.

What the core already guarantees, once the page is built with `authorize` (an unresolved
gate fails serialization):
- gated columns, fields, filters, commands, widgets and menu entries are absent;
- table cells are an allowlist of the columns that are sent;
- masked cells and secret-looking names are refused when serialized;
- detail items carry gate and secret-name checks;
- form `values` are an allowlist of the fields that are sent (XIT-156);
- `Notification` rejects unknown fields and links only as `LocalHref`;
- menu badges are limited to the actor's menu, but only when the handler calls
  `NotificationsPage::for_menu`.

What the core cannot know today is which **records** and which **option items** the actor may
see. The adapter helpers are parsers: they hand the raw client key to the handler
(`form_load` → `LoadRequest.key`, `Button::row_key`, `Reveal::request`, selection keys), and
the handler chooses the scope. One missed scope leaks a row.

### Scope

1. **Audit.** List every entry point that takes a client key or answers with application data,
   and say who chooses the scope today. Record it in `docs/security.md` (new) as a table with
   these columns: entry point, client input, data returned, scope owner, guard.

   It covers at least these groups.
   - Pages and widgets:
     - page tables and lazy table widgets, including history widgets (D72);
     - stats;
     - detail pages and detail items;
     - breadcrumbs (`current_breadcrumbs`);
     - shared props (`share`: user, toasts).
   - Options and selected labels:
     - `field_options` and `filter_options` items;
     - `Field::selected` labels, which is how `async_select` labels leave; there is no
       `/resolve` helper today.
   - Forms:
     - `form_load` with `key` and `fill`;
     - `validate_request` (live validation, D70);
     - save with a key (`save_lock`, `save_conflict`, `child_saved`).
   - Commands and selections:
     - `reorder_request`;
     - `Button::row_key` and row commands;
     - `SelectionRequest` / `SelectedRows`, `run_request` / `run_id`;
     - `Reveal::request`.
   - Uploads and spatie bridges:
     - `Uploads::receive` / `sent` / `consume`;
     - `spatie::MediaField::existing` / `save`;
     - `TagsField::suggestions` (every tag of a type).
   - Other:
     - `resolve_parent` reach;
     - notifications, where the remaining risk is title and message content and there is no
       adapter helper.
2. **Scoped types.** These are the core guards, where the library can enforce the rule without
   knowing the domain.
   - A `Scope` trait, or a closure set, that the application implements once per resource:
     `reach(actor, key) -> Option<Record>` and `options(actor, query) -> items`.
   - Helpers that take a client key return only a scoped value, such as `Reached<K>`, built
     through `reach`. No public path hands the raw key to the handler. This includes `form_load`,
     validate and save with a key, row buttons, reveal, reorder, selections and runs.
   - Out of scope gives the same answer as not found: `404` with the shared not-found body.
   - Options and selected labels share the one `options` scope. A label is shown only for a
     key the options scope would list, and other keys resolve to nothing. If the spec settles
     a `/resolve` endpoint, its helper uses the same scope.
   - Keep the documented per-call contracts and say so:
     - selections drop out-of-scope keys silently (`retain`);
     - reorder answers `404` for the whole call;
     - runs count out-of-scope keys as not found, never as `failed`, because a `failed` count
       would show the key exists.
   - Tag suggestions take a scope; the default is no suggestions, not every tag.
   - Uploads and media: `existing` and `consume` check the record through `reach`.
3. **Denial tests per actor.** Use two actors with disjoint data. For each audited entry point,
   actor A asks for B's key, B's option, B's tag, B's upload or B's notification. Each case
   asserts two things:
   - the status and body equal those of a key that does not exist;
   - B's data (a unique marker string per record) appears nowhere in the body or headers.

   Put a reusable `assert_no_leak(response, &needles)` in the test support.
4. **Validation oracles.** A uniqueness rule that runs across all records can show that a value
   exists elsewhere. Document that such rules must be scoped to the actor's tenant or answer a
   generic message, and add a demo test.
5. **Docs.** Add a README "Data scoping" section with the split between what the core filters
   and what you scope. Add a CHANGELOG entry with the breaking changes, and a migration note
   for downstream apps.

### Security

- Fail closed at the type level: a handler cannot get a client key without going through a
  scope.
- Out of scope is indistinguishable from not found in status and body, which tests check
  byte for byte. Timing is best effort and not an acceptance item.
- Keys from the client (query, body, selection, fill, parent, upload token) are never used
  before the scope check.
- Errors and 422 bodies never echo a record the actor cannot see.
- Fable security review of the diff, with this brief, before merge.

### Acceptance

- The `docs/security.md` audit table covers every entry point above, plus any found during the
  work.
- The scoped types and helpers exist, are used in the demo, and no public helper returns a raw
  client key.
- Two-actor denial tests pass for every entry point, with byte-equal not-found answers and no
  leaked markers.
- README section, CHANGELOG with the breaking changes, and a migration note.

### Separately in downstream apps (not this repository)

A downstream app adopting this must still:
- implement the scopes per resource, scoping by tenant or owner, because the library cannot
  write those queries;
- move its handlers onto the scoped helpers;
- scope uniqueness rules and notification content;
- check custom page props, which the core does not see;
- add the same two-actor denial tests to its own feature tests for every resource.

---

## RS-18 — `ModelOptions`: a customisable, scoped options source over a model (XIT-162)

- **Priority:** P1. **Dependencies:** RS-17 (XIT-158, `main` 441bb36). **Breaking:** no
  (additive; `OptionsScope` stays the contract, `ModelOptions` is one implementation of it).
- **Status:** Done (XIT-162: part 1 rs#34, part 2 rs#35). LIKE goes through the builder's `contains` / `starts_with`, not raw `LOWER(..)`: see rs#34. The brief below is kept as written.

### Context

Owner, 2026-12-06: a model select with search, nested set, multiple and so on, and under all of
it a customisable application API. The renderer side is done in xitekit-vue XIT-160 (chips for
`multiple`, tree connectors drawn from `depth`, depth capped at 8 when drawn; pages are appended
without deduping by value).

Today every application writes each `async_select` source by hand: an `OptionsScope` with
`options` (search, limit, cursor, `dependsOn` values) and `labels` (the stored value). RS-17
made that contract safe, but each hand-written copy is a chance to forget the tenant filter,
escape a `LIKE` wrongly, page without a stable order, or label a foreign key. This task adds
one builder that writes the query once, with the actor's scope as a required input, and stays
open to per-source customisation through closures.

What exists and must be reused, not duplicated:
- `xitekit_core::OptionsScope` (`options`, `labels`), `options()` (empty items for an invalid
  dependency value, never a `422`; cut to `limit` ≤ 100), `selected()` (labels only for values
  the scope lists, ≤ `MAX_SELECTED`, typed values only), `Selected` as the only way to fill
  `Field::selected`;
- `xitekit_laravel_rust::{field_options, filter_options, options_answer, selected}`;
- `OptionsRequest` (bounded `search`, `limit`, `cursor` ≤ 512, `values[name]` per D58);
- `SelectOption` with `description`, `disabled`, `depth`, `icon`, `color`; `Field` `tree`,
  `multiple`, `limit`, `min_input_length`; the core's secret-looking-name check for columns;
- laravel-rust 0.2 query builder (`docs/queries.md`, `docs/models.md` in the installed crate):
  bound values, `contains` / `starts_with` with `%` and `_` escaped, subqueries, `db::raw!`
  with bound values.

### Scope

1. **`ModelOptions`** in `xitekit-laravel-rust` (module `options`), implementing `OptionsScope`
   so it plugs into `options_answer` and `selected` unchanged. Read the installed laravel-rust
   docs first and choose the base type: a typed model query if the model API allows a generic
   builder, else a `db::table` query. Record the choice in the PR. Names below are a proposal;
   keep the semantics.
   - **Constructors.** Only two: `ModelOptions::scoped(|| Query)` and
     `ModelOptions::unscoped(table)`. The `scoped` closure is built from the actor alone (tenant,
     owner, soft-deleted rows out, ability-specific filters) and takes **no request**, so the
     options and the labels always share one scope (`OptionsScope::labels` has no request).
     `unscoped` is the explicit, greppable opt-out for global reference data, documented as
     "every actor sees every row".
   - `value(column, ValueType::{Int, Str})`: the option value, default the primary key as
     `Int`. The column must be unique and non-null within the scope (the primary key, or a
     unique code). Values of the other JSON type are dropped before any query (`10` is not
     `"10"`, as `selected()` already says), and `options` and `labels` emit the same type. An
     integer outside the safe range skips the row (logged), never fails the page.
   - `label(column)` or `label_with(|row| String)`; `description(column)` or
     `description_with(..)`; optional `icon_with`, `color_with`, `disabled_when(|row| bool)`.
     A null or empty label falls back to the value as text; a label or description is cut at
     255 characters.
   - **Search follows the spec's SearchSpec** (`search.schema.json`, `hybrid` mode subset),
     given explicitly: `search_spec(&SearchSpec)` (the handler passes the `search` of the field
     that `field_options` returned; the test helper asserts the source's spec equals the
     field's), else `search(..)` on the builder (filters have no SearchSpec). Pipeline:
     control characters to spaces and trim (already done by `OptionsRequest::parse`), then
     `min_search`, then `minLength` in code points, then tokenize. `enabled: false` ignores the
     term (no constraint). Rules: the term is tokenized on White_Space, every token must match (AND), columns are
     OR-ed; `fields` use the per-field strategy `like` (default) or `prefix`, `exact` columns
     compare with `=` (for an `Int` column a token that does not parse matches nothing);
     `LOWER(column) LIKE ? ESCAPE '\'` through `db::raw!` on validated identifiers, the token
     escaped (`%`, `_`, `\` literal) and lowercased in Rust (Unicode); the per-driver rule for
     Unicode `LOWER` is in xitekit-spec `docs/decisions.md` at the pinned tag (on sqlite record
     what the tests can show). `strategy: full_text` falls back to `like` for now.
     A term shorter than `minLength` adds no constraint (spec). `strict`, `exact` mode,
     `relations`, `splitByComma`, `keyExact`, normalizers and `search[key]=` are a follow-up;
     listed under Spec check. The term comes only from `OptionsRequest::search`. Optional
     `search_with(|query, term| query)` for a custom condition built from bound values.
   - `min_search(n)`: a server guard distinct from `minLength`: a non-empty term shorter than
     `n` answers empty items, whatever the client's `min_input_length`.
   - `order(column, direction)`, repeatable; the default is the `label(column)` column, or the
     value when only `label_with` is set. The value column is always appended as the
     tie-breaker.
   - `depends_on(name, |query, value| Option<Query>)`: maps one `dependsOn` value (read with
     `OptionsRequest::value` / `list` / `flag`) to a condition; `None` means the value is
     rejected and the answer is empty items (D58). A missing or empty value also answers empty
     items unless the dependency is marked `.optional()` (then no condition). Names the field
     does not depend on are ignored. The dependency value is a client key, so it must be
     scoped too: `depends_on_scoped(name, column, &parent)` takes the parent `ModelOptions`
     (its scope, value column and `ValueType`) and adds
     `column IN (parent.scoped().filter(parent.value = ?).select(parent.value))`. The value is
     typed before binding (wrong type: empty items); a list value (`values[name][]`) binds as
     `IN (..)` after the same typing; missing, empty and `.optional()` behave as for
     `depends_on`. A foreign parent id gives empty items even on an `unscoped` or wider child
     table. The free-form
     closure is for values that are not keys (a flag, an enum) and is documented as such.
   - `exclude(values)`: values never offered (the record being edited, so it cannot pick
     itself). The values come from the server (a `Reached` record), never from the options
     request. `exclude` does not affect labels: a stored value that is excluded still gets its
     label (the one stated exception to "a label only for a value the actor could pick").
   - `tree(..)`: item 3.
   - Column names are validated when the builder is built: plain identifiers only
     (`^[a-z_][a-z0-9_]*$`, optionally `table.column`), and the core's secret-looking-name
     check applies to label, description, search and order columns, with an explicit opt-out
     as in the core.
2. **Paging.** The cursor is an **offset** into the ordered sequence, written as a decimal
   string matching `^(0|[1-9][0-9]{0,5})$` (short, carries no row data, no scope, no tenant
   id). Anything else, or a value above `MAX_OPTIONS_OFFSET` (proposal 5000), is the first
   page (D42). Every page reads at most `limit + 1` rows to decide `hasMore`; the next cursor
   is `offset + rows read` (the limit, not the items emitted, since skipped rows still count).
   If that next offset would pass `MAX_OPTIONS_OFFSET`, the answer is `hasMore: false,
   cursor: null`, so the server never issues a cursor it would read as the first page. Rows
   past the cap are reachable only by search; the docs say so. The
   offset is applied inside the scoped query, so a forged or replayed cursor (another actor,
   another search, other dependency values) only moves the position within the actor's own
   rows. The offset strictly increases, so a changed table between pages can repeat or skip a
   row but never loops. Keyset paging over the order values was rejected: laravel-rust's
   `cursor_paginate` re-reads the raw request `cursor` when given `None`, puts the order values
   in clear base64 (leaking columns that are not sent) and overflows 512 characters on long
   labels.
3. **Trees: nested set only in this task.** `tree(NestedSet { table, lft, rgt, scope:
   [columns] })`; `table` names the table for the aliased copies (or the model type gives it).
   Tree scope columns must be non-null (the test helper checks the schema or a sample), since
   "same tree" compares with `=`.
   An adjacency list (`parent_id`) needs a recursive CTE that laravel-rust 0.2 does not build,
   or a bounded in-memory tree; it is a follow-up task (with cycle handling).
   - The field must be built with `tree: true`; a test helper asserts that a tree source sits
     on a tree field, and that the field's `dependsOn` names equal the source's `depends_on`
     names.
   - Order: the tree scope columns, then `lft`, then the value. `order(..)` is not allowed
     with a tree.
   - The scope reaches every copy of the table: correlated subqueries (the descendant
     `EXISTS`, the depth count, the label path) use aliased copies and apply the scope as
     `value IN (scoped().select(value))`, never by re-using the closure's unaliased columns.
   - `depth` is the number of the row's **in-scope** ancestors (rows with `lft < row.lft` and
     `rgt > row.rgt` in the same tree, inside the scope). So the nearest in-scope ancestor is
     the visible parent, and the actor's visible roots are `0` even when the scope starts
     inside a bigger tree or skips a level. `depth_column(col)` is an explicit opt-in to read a
     stored depth instead, documented as wrong for scopes that start inside a tree. Depth is
     clamped at `MAX_TREE_DEPTH` (proposal 32), never used to drop rows.
   - **Match.** A row matches when it passes the search, every `depends_on` condition and
     `exclude`. Without a search, every row passes the search. The match set is built once on
     the plain table, `M = scoped + search + depends_on + exclude`, and every subquery uses
     `d.value IN (M.select(value))`, never the closures against an aliased copy (a qualified
     column in a closure would bind to the outer row). The same set gives each row's "is
     itself a match" flag.
   - **Search on a tree.** The answer is the pre-order sequence of in-scope rows that match
     **or** have a matching in-scope descendant (an `EXISTS` on an aliased copy with
     `lft BETWEEN row.lft AND row.rgt`). Paging is over that one sequence, so with an unchanged
     tree an ancestor is sent exactly once, before its first matching descendant, never
     repeated on a later page. `limit` counts every row, ancestors included.
   - **Context ancestors** (shown only because a descendant matches): ordinary options by
     default (a nested-set select usually lets you pick a parent); `ancestors(Context::Disabled)`
     sends them as `disabled: true`. A context ancestor that fails `depends_on` or `exclude` is
     always `disabled: true`. An out-of-scope ancestor is never sent.
   - `exclude_subtree(value)`: drop a node and all its descendants, for a "parent" picker on the
     node's own edit form (prevents a cycle). The value comes from a `Reached` record; the save
     must check it again.
   - `label_path(separator)`: optional, puts the in-scope ancestor path into `description`, in
     the options and in the labels, so chips of a `multiple` field stay readable outside the
     tree. One query for the whole page or label set; bounded by `MAX_TREE_DEPTH` and the
     255-character cut.
   - Index advice in the docs: (tree scope columns, `lft`) and (tree scope columns, `rgt`).
4. **Labels.** `labels(values)` uses the scoped base query with `value IN (..)` (bound, typed per
   item 1), at most the values `selected()` passes. It applies no `depends_on`, no search, no
   `exclude`, and gets no request. It sends no `depth`; it does apply `disabled_when` and
   `label_path`. A value outside the scope or that names nothing gets no label (RS-17;
   `selected()` drops it).
5. **Authorization.** The ability check stays in the handler, before `options_answer` and
   before `selected` (as the RS-17 docs say: `field_options` / `filter_options` answer `404`
   for a field or filter the actor is not sent, then the handler checks its ability, `403`).
   `ModelOptions` adds no second ability system; the demo and tests show the order, with a
   denial test.
6. **Customisation beyond the builder.** `ModelOptions` stays a thin, readable struct. An
   application that needs more (a join, a union of two sources, a label from another table)
   passes closures (`scoped`, `search_with`, `depends_on`, `label_with`) or implements
   `OptionsScope` itself, as today. Document both paths with one example each.
7. **Filters.** A flat `ModelOptions` serves an async table filter through `filter_options` +
   `options_answer`. A tree source on a filter is refused by the test helper (filters have no
   `tree` in the spec); a filter that matches a node's descendants is a follow-up.
8. **Demo and docs.** In `examples/demo`: a flat `multiple` source with search over two
   columns and a `dependsOn` value, and a nested-set category tree with search, `label_path`
   and `exclude_subtree` on the category's own edit form. README "Model options" section; a
   `docs/security.md` row for `ModelOptions`; CHANGELOG entry.

### Spec check (0.6.0-alpha.6)

Nothing blocks this task; the wire already has `tree` on `async_select`, `depth` (≥ 0) on
options and `disabled`. Gaps to raise with the spec owner, not to fix here:
- The order of tree options is not stated. This task sends pre-order with `depth`, which is
  what the renderer draws. Proposal: say so in the options contract.
- Search: this task implements the `hybrid` subset of SearchSpec (tokens, `like` / `prefix`,
  `exact` columns, `minLength`); `strict`, `exact` mode, `relations`, `splitByComma`,
  `keyExact`, normalizers and `search[key]=` on options are a follow-up. A field whose
  SearchSpec uses them is refused by the test helper until then.
- There is no way to mark a context ancestor as "not a match" other than `disabled`. Proposal
  (additive, optional): an option flag such as `context: true` that a renderer may style.
- The contract does not say that a value is sent at most once across the pages of one search.
  This task guarantees it for an unchanged table. Proposal: state it as a server rule, with
  that limit.
- `depth` has no maximum; the renderer caps drawing at 8. This task clamps at
  `MAX_TREE_DEPTH`.
- Filters (`filter.schema.json`) have no `tree`, so a tree filter source cannot be drawn as a
  tree.

### Security

- **Fail closed on scope.** Only the two constructors exist (`scoped`, `unscoped`). Every query
  `ModelOptions` runs (page, tree `EXISTS`, depth count, label path, labels) applies the scope,
  subqueries included, through aliased copies. The scope closure never sees the request.
- **No SQL from the request.** The search term, the cursor and the `dependsOn` values are bound
  values only, typed before binding. Column names come from the application at build time and
  are validated as plain identifiers; `db::raw!` only with bound values, `AssertSqlSafe` only
  on those validated identifiers. Every `LIKE` is `LOWER(column) LIKE ? ESCAPE '\'` with the
  token escaped in Rust.
- **Bounded work.** `limit` ≤ 100 (the core cut stays), `limit + 1` rows per query, offset ≤
  `MAX_OPTIONS_OFFSET`, `search` ≤ 255 characters, `min_search`, `MAX_TREE_DEPTH`, labels ≤
  `MAX_SELECTED`, cursor ≤ 512 and short by construction. Document the indexes and that the
  options route sits behind the application's throttle (D50 `429` shape).
- **No oracle.** An out-of-scope value or dependency answers exactly as one that names nothing
  (empty items; no label); key dependencies go through `depends_on_scoped`. The cursor holds no row data. Document that a searchable column the
  actor cannot see (an email, a note) is a value oracle and must not be a search column for
  such actors; secret-looking search and order columns are refused without the opt-out.
- **Only declared data leaves.** The answer carries only value, label, description, disabled,
  depth, icon and color from declared columns or closures; never a whole row.
- **Writes still check.** Options are a hint. Document that the save reaches the chosen
  value(s) through the same scope (`reach` / `reach_all`) and re-checks `exclude_subtree`.
- Fable security review of the diff, with this brief, before merge.

### Acceptance

- `ModelOptions` implements `OptionsScope`; `options_answer` and `selected` work with it
  unchanged.
- Tests (sqlite in the adapter tests, as the spatie bridges do):
  - builder: bad identifiers and secret-looking columns refused; `unscoped` path;
  - flat search: tokens ANDed, `like` / `prefix` / `exact`, `%`, `_` and `\` literal,
    case-insensitive (ASCII on sqlite; Cyrillic where the driver allows), `minLength` adds no
    constraint, `min_search` answers empty, an `Int` `exact` search with a non-numeric token,
    a SearchSpec from `Field::search`;
  - value typing: wrong-type values dropped before the query, same JSON type in options and
    labels; null or empty label; non-unique value column documented and caught by a debug
    assertion or a test helper;
  - paging: stable order with ties, last page of exactly `limit` rows has `hasMore: false`,
    malformed / huge / replayed cursors (another actor, search or dependency) stay in scope
    without error, a row deleted between pages causes no loop, the last page before
    `MAX_OPTIONS_OFFSET` answers `hasMore: false, cursor: null`;
  - `depends_on`: rejected, missing and empty values answer empty items; `.optional()`;
    `depends_on_scoped` with a scoped parent and an `unscoped` child: a foreign parent id
    answers empty items;
  - labels: `multiple` in value order, duplicates once, foreign and missing values unlabelled,
    `depends_on` / `exclude` / search not applied;
  - nested set: pre-order, multi-tree table, in-scope depth with a scope hole, search with
    ancestors sent once across pages, `limit` counts ancestors, a qualified search column and a
    `search_with` closure on a tree, ancestors failing
    `depends_on` disabled, `exclude_subtree`, `label_path`, `ancestors(Context::Disabled)`,
    depth clamp;
  - the test helper refuses a tree source on a non-tree field or a filter, and a `dependsOn`
    mismatch;
  - authorization order with a denial test;
  - two-actor denial tests with `assert_no_leak` for every query shape above.
- Demo sources, README section, `docs/security.md` row, CHANGELOG entry.

### Follow-ups (not this task)

- Adjacency-list trees (`parent_id`): bounded in-memory tree or raw recursive CTE, cycle
  handling.
- Full-text search strategy with PostgreSQL / MySQL tests; the rest of SearchSpec on options.
- Tree filters matching descendants.

### Separately in downstream apps (not this repository)

- Move hand-written option sources onto `ModelOptions` where it fits, keeping the scope per
  resource.
- Add the two-actor denial tests for each source.

## RS-19 — Two-factor authentication, library side of D76 (XIT-171)

- **Priority:** P1 (owner: 2FA for every xitekit app, security first, in the core).
  **Dependencies:** spec `0.6.0-alpha.7` (XIT-164, D76, `fcccae4`). **Breaking:** no
  (additive; the preset enum gains `profile.twofactor`).
- **Status:** Done (XIT-171, rs#37, rs#38).

### Context

D76 fixes the two-factor flow once for every backend and renderer: a TOTP (RFC 6238) challenge
after a correct password, recovery codes, a `profile.twofactor` settings preset with plain-JSON
actions, optional remember-device, a per-actor throttle and an enrollment guard. The renderer
side is xitekit-vue's task. This task ships the Rust library side. **Boundary (owner rule):**
xitekit ships the contract types, the flows, the primitives and the guard; the application owns
storage (encrypted secret, code hashes, last accepted step, device-token hashes), policy (who
must use 2FA, remember-device lifetime, issuer), audit, notifications and an administrator's
reset. Nothing product-specific goes into this repository.

### Scope

1. **Repin** `spec.lock` and `vendor/` to `0.6.0-alpha.7`. Core: `FormPreset::ProfileTwoFactor`,
   `Form::two_factor(TwoFactorState)` (`twoFactor`, required on `profile.twofactor`, refused on
   every other form), `TwoFactorState {status, actions, recoveryCodesLeft?}`,
   `TwoFactorResponse` (`setup {secret, otpauthUri}` | `recoveryCodes` | `status: disabled`)
   with the `check:schema` rules (whole unpadded base32 secret, URI parameters decoded and
   limited, `secret` equal; 8–16 recovery codes, ≥ 10 letters or digits with both kinds, not one
   repeated character, unique after normalization); a two-factor preset form never carries a
   value for `code`, `recovery_code` or a `one-time-code` input; `profile.twofactor` needs a
   current-password input or a `code` field, a disabled one a current-password input, and an
   endpoint under `/_xk/profile/`. Builders `auth::two_factor()` (challenge: `code`,
   `recovery_code`, optional `remember_device`) and `auth::profile_two_factor(state)`.
   Dictionary names `recovery_code`, `remember_device`.
2. **Primitives** (adapter, module `two_factor`): TOTP secret generation (160 bits, CSPRNG),
   base32, `otpauth://` URI, verification (SHA1/6/30 s default, steps `t-1..t+1`, digits only
   after removing spaces, constant time) returning the accepted step; recovery codes (10 per set,
   ≥ 50 bits, `xxxxx-xxxxx`), HMAC-SHA-256 hashes under the application key (previous keys
   accepted), normalized input; remember-device tokens (128 bits, stored as SHA-256).
3. **Application trait** `TwoFactorStore<U>`: find the enrollment, enable, disable, accept a
   step atomically (`last_step < step`), consume one recovery code atomically, replace codes,
   load a user by id (inactive users are `None`), and policy hooks with safe defaults: `required`
   (false), `issuer`, account name, `remember_device_for` (None = not offered), device-token
   store, `on_event` (audit and notifications), `on_lockout`.
4. **Flows** (adapter):
   - `sign_in`: called after the password check in the app's login handler. Without 2FA (or with
     a valid remember-device token) it signs in as today; otherwise it regenerates the session
     id, stores a pending challenge server-side in the cache under an opaque id (actor, the
     login form's `remember`, issue time, a credentials version), keeps only the id in the
     session, and redirects to the challenge page. The login step answers the same whether the
     actor is locked or not.
   - Challenge page and submit: live challenge only (else back to login), one 422 message for
     every wrong / reused / malformed code under the submitted field, both-or-neither is a 422
     under `code`, 15 minutes and 5 failures per challenge (the fifth discards it), success
     re-checks the actor and the credentials version, records the step, signs in (new session
     id, `remember` applied now, `clearHistory`, full load to the intended page), and issues the
     remember-device cookie only after a TOTP code.
   - Per-actor throttle: one cache counter per actor, 10 failures per 15 minutes, shared by the
     challenge, `confirm` and `code` re-authentication; checked before any code is evaluated;
     `on_lockout` hook; Inertia message under `email`, JSON `429` with `Retry-After`.
   - `profile.twofactor` endpoints `enable`, `confirm`, `recovery-codes`, `disable`: plain JSON
     only (`400` with `X-Inertia` or without `X-Xitekit`), `Cache-Control: no-store`,
     `actions` recomputed and enforced (`403`), re-authentication with `current_password`
     (throttled per actor) or `code` for an actor without a password, pending setup bound to the
     actor and the login session (15 minutes, 5 failed confirms, encrypted in the cache, `409`
     when missing), confirm turns 2FA on, issues codes, revokes device tokens and ends the
     actor's other sessions; regenerate and disable revoke device tokens.
   - **Session binding and guard** `TwoFactorGuard`: each session carries the two-factor
     version it was signed in under; a session of an enrolled actor without a matching version
     (another device after `confirm`, a remember-me cookie issued before enrollment, a session
     the app opened with a bare `auth.login`) is signed out. A remember-me sign-in keeps working
     through an encrypted companion cookie issued with it. When `required` and not enrolled, the
     session is confined to the settings page, its endpoints, sign-out and allow-listed paths
     (pages redirect, other calls `403` with `errorBody`).
5. Demo wiring with an in-memory store, README section, `docs/security.md` rows, CHANGELOG.

### Security

- Secrets (TOTP secret, URI, recovery codes, device tokens) only in the `setup` /
  `recoveryCodes` answers, once, `no-store`; never in props, flashes, logs, `Debug`, errors or
  cache entries in plain text (pending setup encrypted with the app key).
- Attempt counters live only server-side (cache), never in a client-side session; parallel
  challenges and new logins share the per-actor counter.
- No path signs a two-factor actor in without the second factor: the guard closes the bare
  `auth.login`, pre-enrollment sessions and remember-me cookies; password reset, verification,
  invitation and registration flows of the app must call `sign_in` or end at the login page
  (documented duty).
- Fail closed: a missing store answer, a broken secret or an undecryptable setup refuses.
- Independent security review (Fable) before merge; two-actor and denial tests.

### Acceptance

- Unit: RFC 6238 vectors (SHA1/SHA256/SHA512), window edges, replay refused, base32 round
  trip, URI matches the spec check, recovery codes pass the spec check and verify once.
- Core: every new fixture under `auth/` and `auth/defs/twoFactorResponse/` parses or is refused
  as the spec says; builders serialize to valid schema.
- Feature tests (demo): login without 2FA unchanged; with 2FA the login opens a challenge and
  is not signed in; wrong code, reused code, recovery code once, 5 failures discard, expired
  challenge, per-actor throttle across two challenges, remember-me applied only after the
  challenge, remember-device skip and revocation; settings: `400` with `X-Inertia`, `403` for
  unlisted actions, wrong password `422`, expired setup `409`, confirm ends a second session,
  disable and regenerate; guard confinement; no secret or code in any page or log body; a
  second actor cannot use the first actor's challenge or setup.

### Follow-ups (not this task)

- WebAuthn / passkeys, passwordless enrollment (spec open question 27).
- SEC-1 cases: done, the spec's `access/two-factor-*` cases run against the demo (XIT-190, RS-26).
- Escalating lockout: done, RS-20 (XIT-173).

## RS-20 — Escalating two-factor lockout (XIT-173)

- **Priority:** P2. **Dependencies:** RS-19 (rs#37, rs#38). **Breaking:** no (adapter
  behaviour only; the wire is unchanged).
- **Status:** Done (XIT-173, rs#41).

### Context

D76 item 2: one server-side counter per actor counts every failed second-factor code (the
challenge, `confirm`, `code` re-authentication); at most 10 failures per 15 minutes, then every
check is refused until the window passes, "and repeated lockouts SHOULD lengthen it". RS-19
ships the fixed window only: an attacker who holds the password gets 10 guesses every 15
minutes, forever. The lock must never confirm a password (the login step answers the same) and
must not let anyone lock the actor out for good.

### Scope

1. **Levels.** The D76 window stays (10 failures per 15 minutes, then refused until it
   passes). On top, a cumulative per-actor failure count: every 10th failure is a lockout of
   level `n = count / 10`, which locks for `15 min × 2^(n − 1)` from that failure, capped at
   4 hours (15 min, 30 min, 1 h, 2 h, 4 h, 4 h …). The atomic increment makes exactly one
   failure the lockout, also under parallel submits. (Fable review: driving the level from
   "the failure that fills the window" let an attacker stop at 9 per window forever.)
2. **Decay.** The count is forgotten 24 hours after the last failure (cache TTL refreshed on
   every failure), so the escalation always ends: never a permanent lock. (*Changed by D191,
   owner 2026-12-11: an accepted code clears the window count and the failures toward the
   next lockout; served lockouts are kept, so the next lockout still lengthens.*) An accepted code
   does not give failures back (an attacker with the password must not regain the fast rate
   when the real user signs in between bursts); the window counter keeps giving back the
   attempt of an accepted code as today. Trade-off: 10 typos within a day of each other cost
   the real actor a 15-minute lock.
3. **While locked** every second-factor check of the actor is refused before evaluation and is
   not counted: `429` with `Retry-After` up to the end of the lock (JSON), the throttle message
   under `email` (Inertia), as today. The login step is unchanged (a correct password still
   opens a challenge).
4. **Hook.** `TwoFactorEvent::LockedOut` fires once per lockout (not once per racing failure).
5. **Reset.** `TwoFactor::reset_lockout(&user)` clears the window, the lock and the level, for
   an administrator's reset of the actor's two-factor or a password change that proved the
   actor (current password in a session that passed the second factor, or a mailbox reset);
   app duty, documented next to `forget_devices`.
6. Constants `LOCKOUT_MAX_SECONDS` (4 h) and `LOCKOUT_MEMORY_SECONDS` (24 h); state stays in
   the application's cache (as the RS-19 counters), never in the session cookie; nothing new in
   `TwoFactorStore`.

### Security

- Attempt state server-side only; a new login, a new challenge or a new session buys no extra
  guesses and no lower level.
- Bounded: the longest lock is 4 hours and the level decays, so a stolen password cannot lock
  the actor out permanently through the guard; the app is told (`LockedOut`) and should prompt
  a password change.
- No oracle: the login answer, the challenge page and the refusal shape do not depend on the
  level; `Retry-After` reveals only the lock the caller already hit.
- Fable cross-review before merge; denial tests below.

### Acceptance

- Demo feature tests: second lockout in a row is longer than the first (`Retry-After` > 15 min)
  and refuses even the right code after the window passed; after the lock ends the right code
  signs in; the level decays after 24 hours (back to a 15-minute window); `reset_lockout` lifts
  a lock; `LockedOut` recorded once per lockout; the cap holds at 4 hours.
- Unit: the lock duration per level and the cap.
- `cargo fmt`, `cargo clippy --all-targets`, the two-factor tests (CI disabled; local checks).

## RS-22 — Detail page blocks (XIT-169)

- **Priority:** P1. **Dependencies:** spec 0.6.0-alpha.8 (D77, XIT-168), RS-21 (charts).
  **Breaking:** no (additive; `Detail` gains public fields, it is `#[non_exhaustive]`).
- **Status:** Done (XIT-169).

### Context

D77: a record page is assembled from standard blocks (fields, stats, tables with their own
filters, media, a timeline, application components, and D78 charts) on the dashboard grid,
with a status badge and key facts under the title. The Vue renderer draws them already; the
library rejected every page with `blocks`, so applications could only place charts and tables
as `widgets` below the sections.

### Scope

1. `DetailBlock` (`Fields`, `Widget` for `stat`/`table`/`chart`, `Media`, `Activity`,
   `Component`) with builders `FieldsBlock`, `MediaBlock`, `ActivityBlock` + `ActivityEntry`,
   `ComponentBlock`; `Detail::block`, `blocks`, `status`, `meta`. Blocks and sections (or
   widgets) never together.
2. Access: block and entry gates; hidden blocks absent; empty blocks (fields without a visible
   item, media without a file, activity without a visible entry, an embedded chart without
   data) left out; meta left out when none is visible; at most 100 visible entries sent.
3. Rules of `check:schema` (`detailProblems`) checked on send and read; reading rejects every
   vendored invalid D77 fixture and round-trips the valid ones.
4. Secure defaults: secret-, handle-, cookie- or signature-looking component prop keys
   refused at any depth (`not_secret(path)` clears one path); safe numbers in props; media
   `mime` and `name` checked; `status_can` / `status_visible_if` gate the status;
   `revealable_item` limits reveal targets to sent masked items; no `null` keys on read.
5. Demo item page on blocks; tests for absence (every block type), nested table columns, props,
   page rules, entry cap, reveal targets, round-trip.

### Not in scope

- Activity paging inside the block (spec open question 28).
- Machine checks that activity text names no hidden value: the builder cannot know; it is an
  application duty, stated in the docs (spec `docs/security.md`, D77 item 6).

## RS-164 — Client metadata documents with other grant types (XIT-585)

- **Priority:** P1. **Dependencies:** RS-152. **Breaking:** no (behaviour note in `CHANGELOG.md`).
- **Status:** Done (XIT-585).

### Context

An agent has one client metadata document for every MCP server it talks to. A widely used agent
added `urn:ietf:params:oauth:grant-type:jwt-bearer` to `grant_types` beside
`authorization_code` and `refresh_token`. `cimd::parse_document` refused any type outside ours
(`DocumentRefusal::Types`), so `GET /oauth/authorize` answered the `400` page and nobody could
connect that agent. `grant_types` says what the client may use somewhere (RFC 7591 §2), not what
it asks of this server; the authorization server metadata already names the types served here.

### Scope

1. `parse_document`: `grant_types` absent, or an array of strings with `authorization_code`;
   `response_types` absent, or an array of strings with `code`. Other entries are ignored.
   Anything else is `DocumentRefusal::Types`; this tightens lists without ours, such as `[]` or
   only `refresh_token`, which passed before.
2. Tests: a document in the present shape of that agent (unit, and the demo's flow from consent to
   token); documents without our types and malformed lists refused; `jwt-bearer` at the token
   endpoint still `unsupported_grant_type`.
3. Release 1.8.3 prepared (tag and publishing are the owner's).

### Security

- The other types are neither stored nor served: `ClientDocument` has no field for them,
  the token endpoint accepts only `authorization_code` and `refresh_token`, the authorize
  endpoint only `response_type=code`, and the server metadata is unchanged.
- Every other document rule stays: `client_id` equal to the URL, redirect URIs, `none` as the
  only authentication method, size, SSRF guard, sign-in before the fetch. Spec D243 items 4 and 5
  name no rule on these two lists, so no spec change.

### Not in scope

- Serving the JWT bearer grant.

## RS-166 — Active sign-ins in the profile (XIT-600)

> **Status:** Done, unreleased. The contract is spec D254; the guide is `docs/guide/auth.md`, "Active sign-ins".

### Problem

A user who is signed in on several devices cannot see where, and cannot end one of those sign-ins. They can only change
the password, which ends all the others unseen.

### Goal

A page of the profile lists the user's own active sign-ins: browser and system, address, when signed in, last active, which
one is this one. Two actions: end one, and sign out everywhere else. Several sign-ins at once stay normal.

### What is there (laravel-rust 0.7.0, xitekit-rs 1.9.2, read in the sources)

| Piece | What it does | What is missing |
|---|---|---|
| Redis session driver | one key per session, deleted at sign-out; a request still running cannot store it again (`SET XX`) | gets the user, address and user agent at each write and drops them; no list by user; `destroy_others` does nothing |
| Database session driver | rows with user, address, user agent, last activity; `destroy_others` deletes | the id in the row is the session id itself; last activity counts background polls too |
| Password fingerprint in the session | a new password ends every other session at its next request | all or nothing |
| `TwoFactor::end_other_sessions` and its guard | ends every other session without a new password, also remember-me and remembered devices | all or nothing; no list |
| `IdleTimeout` | knows active requests from background polls | keeps the time inside the session only |
| `profile.mcp` | a list with "revoke" and re-authentication by code, password or a recent sign-in | the model for this page |

So the list and "end this one" are new; "everywhere else" has its base.

### Side (xitekit vs app)

General: the contract, the registry, the page, the classification of user agents. The application's: routes, the menu item,
its audit, an optional place. Nothing changes in laravel-rust; that its Redis driver ignores `destroy_others` goes into
`docs/laravel-rust-gaps.md`.

### Part 2: xitekit-rs

**The registry.** A middleware, `SignIns`, and a store for it.

1. At a sign-in (a guest before the handler, a user after it, or another user than before) the session gets a random
   handle of 128 bits and the store one entry under it. The entry has a second random value, the `id` of the page. The
   handle never leaves the session and the store; neither of the two lets anybody in.
2. Each later request of a signed-in session looks its entry up **before** the handler. No entry: the sign-in was ended, so
   the session is invalidated and answered exactly as `IdleTimeout` answers (`401` for a plain call, the login page for a
   visit). Nothing is kept in the process, so the end holds on every replica from the next request on.
3. An entry is created only "if it is not there" and updated only "if it is still there", so a request that was running while
   the sign-in was ended cannot bring it back. Ending one first leaves a stone under its handle (a key of its own, kept for
   the session's lifetime and an hour), then deletes the entry. A handle with a stone never gets an entry again.
4. Last activity follows `IdleTimeout` (`IDLE_SESSION_KEY`), so an open tab that only polls does not look active. It is written at most
   once a minute. Without `IdleTimeout` every request counts. The entry's expiry is moved by every request, polls too, at most
   once a minute, or an entry would end a session that still lives.
5. A sign-out, and an end by the idle window, delete the entry. So the middleware stands outside `IdleTimeout` and every other
   middleware that ends sessions, and inside `StartSession` and Inertia's.

**The store** is a trait with two implementations: Redis, and memory for tests. Redis uses the session's own connection
(`SESSION_CONNECTION`) and the framework's prefix, so clearing the cache signs nobody out: one key per entry, which expires by
itself, and one set of handles per user. No Lua, no table. An entry is encrypted with the application's key like the session.
It expires five minutes after the session itself would. The handle goes into the user's set **before** the entry is written, and the
set's expiry moves with the entry's; a failed write fails the request. So no live entry is missing from the set. The keys have a
`:` in them, which no session id has. The encryption is always on, whatever `SESSION_ENCRYPT` says. Applications with sessions in a database need an
implementation over a table: a follow-up when the first one asks. With the `cookie` driver the middleware refuses to start.

**What an entry holds:** user, sign-in time, last activity, last address, browser, system, kind of device, and a keyed digest of
the user's password hash. The user agent is reduced to those three at once and neither stored nor logged. The list leaves out
and deletes entries whose digest is not the current one (a password changed anywhere, also by another application on the same
table) or whose last activity is more than a minute past the idle window, or whose sign-in is older than the application's limit.

**A new password keeps this browser.** After each request the middleware compares the digest with the user **the guard accepts** (not the id in the session)
and writes the new one into the current entry. Without that, changing the own password would sign the user out.

**Settings:** the session's lifetime comes from the configuration. The application gives its `IdleTimeout` and, if it has one, its limit
by age; both only shorten the list, they end nothing.

**Ending the others** does three things in this order: writes a mark "no sign-in without a handle from before now" for the
user (kept as long as a session), calls `TwoFactor::end_other_sessions` where the application has it, and deletes the other
entries. The mark closes a gap: a session from before the registry that has not come back yet is in no list.
`TwoFactor` itself, when it ends the other sessions (the factor turned on, an account linked or unlinked), deletes their entries too.

**Sessions from before the registry** have no handle. The first request takes them in, with a handle made from the session
id by a keyed hash (the `id` of the page is random here too), so that two parallel first requests make one entry. The release
signs nobody out. Laravel-rust does not save the session after a `Precognition` request, and while a release rolls out an old replica saves it
without the handle; so such a session may come again without one. The stone is there for that: it is looked up before the
entry is made and once more after.

**Remember-me.** An ended browser with a remember-me cookie would be back at once. So an application that offers remember-me
must rotate the user's remember token when it ends a sign-in, and give this browser a new cookie if it had one; the other
devices then lose the cookie, not their session. The
registry asks for that hook when it is built, or for the statement that there is no remember-me.

**Also:** `SignIns::state` and `SignIns::action`, a ready limiter with the counter of part 1 for the application's own password prompts, re-authentication by the same code as `profile.mcp`, a hook `on_ended` for the
application's audit, a hook `place`, a classifier of user agents without a new dependency (Chrome, Safari, Firefox, Edge,
Opera, Samsung Internet; Windows, macOS, Linux, Android, iOS, ChromeOS; anything else stays unknown), a guide page, the demo.

### Security

- **Own sign-ins only.** The store is asked for the signed-in user's set; an id is looked up in that set, never alone. No
  parameter names a user.
- **Nothing to steal.** No session id, no part or hash of one, no handle, no user agent string and no token in the page, in an
  error, in the audit or in a log.
- **Re-authentication for both actions.** With only a stolen session, a thief could otherwise push the owner out again and
  again. Asking only for "everywhere else" would not help: the rows can be ended one by one. A user with a second factor
  gives a code, others the password, and a user with neither needs a fresh sign-in. Passwords count per user and login session,
  so a thief cannot spend the owner's tries; three or more stolen sessions together can reach the ceiling, which is accepted. Wrong codes lock the user as today (D76); a new password lifts that lock and ends all the others.
- **Closed when in doubt.** No entry, an entry that cannot be read or one of another user ends the session. A Redis that does
  not answer fails the request, as it does for the session already. An evicted entry is a sign-out, so the existing advice
  `noeviction` covers it.
- **At once** means the next request. A request already running ends normally. What the other browser already shows stays
  on its screen until then; its next page clears the history and the cache. A websocket that is already open stays
  open: an application with channels closes the user's connections in `on_ended`.
- **What it does not end:** personal tokens, connected agents and API keys. The page says so and links there.
- **The address** comes from `request.ip()`. Without trusted proxies it is the proxy's: then the list shows none.
- **The user agent** is the client's word. It is a hint, never used for a decision, and only known names reach the page.
- **Roll back:** a sign-in ended alone, whose browser has not come back since, lives again under a version without the registry until its session
  expires. Ended by "everywhere else" it stays ended where the two-factor guard is in place.
- **Kept:** nothing after a sign-in is over. No history of sign-ins; that would be another task.

### Tests (denial first)

- Another user's id, an unknown one and an ended one: the same answer, byte for byte, and nothing changes.
- A guest `401`, no `X-Xitekit` `400`, a stale CSRF token `419`, impersonated `403`, the current one `403`.
- No or a wrong password or code: `422` and nothing ended; too many: `429`, on the counter of the other prompts.
- Two clients of one user, two applications on one Redis: ended on one, `401` from the other at the next request.
- A slow request that began before the end and finishes after it does not revive the sign-in.
- "Everywhere else": this one stays, all others go, also one from before the registry that is in no list.
- Ended, then remember-me: still out. A new password, the idle end and a sign-out leave no entry in the list.
- Changing the own password keeps this browser and ends the others.
- A session from before the registry, seen only by `Precognition` requests and then ended, does not come back; nor does one
  that an older version saved again without its handle.
- The store does not answer, an entry that cannot be read, an entry of another user: the handler does not run.
- Two sign-ins that end each other at the same moment: both are out.
- A store that fails between its two writes leaves no live sign-in that the list does not show.
- A thief's wrong passwords leave the owner's own tries untouched. A new session id does not reset the counter, and many login
  sessions together stop at the ceiling.
- An ended session with a stale CSRF token gets `419`, as after the idle end.
- Two parallel first requests of an old session make one entry. A poll moves the expiry and not the last activity.
- The page, the answers and the logs hold neither the session id nor the user agent.
- Signing in from a second browser leaves the first signed in.

### Order

Spec, then xitekit-rs and xitekit-vue, then one release of each. Sonnet reviews all, Fable the security of parts 1 and 2.

## RS-167 — Remembered browsers (XIT-603)

> **Status:** Done, unreleased. The contract is spec D255; the guide is `docs/guide/auth.md`, "Remembered browsers".

### Problem

The framework's remember-me is one token per user, in clear in the database and valid for 400 days. It is in no list, cannot
be ended for one browser, and a copy of it is never noticed.

### Goal

The tick "Remember me" keeps one browser signed in for a fixed time after its session ended. The list of RS-166 shows it
and ends it. Off unless the application turns it on.

### Scope

- `SignIns::remembered(Remembered)`: token, return, rotation, ends, in the middleware of the registry. One record per browser
  in the same store, sealed, replaced only by an atomic compare-and-set (`SignInStore::swap_browser`).
- `TwoFactor::sign_in` passes the tick on and never uses the framework's remember-me beside it; its guard ends a returned
  session whose two-factor state is another one.
- `SignIns::forget_on_sign_out`, a middleware before the session and the CSRF check.
- Side: all general. The application's: who may sign in, which pages are excepted, how long.

### Security

The denial tests are the list of XIT-602 in the spec's backlog: `tests/remembered_browsers.rs`, and two servers over one
Redis in `tests/sign_ins_redis.rs`. Order of every end: the marker under the name first, then the sign-in of the record, then
the record; a return writes its sign-in and looks for the marker after it.

## RS-168 — Confirmation of a new browser (XIT-606)

> **Status:** Done, unreleased. The contract is spec D256; the guide is `docs/guide/auth.md`, "Confirmation of a new browser".

### Problem

Whoever learns the password of an actor without two-factor signs in from anywhere, and the actor never hears of it.

### Goal

A sign-in from a browser the actor has not confirmed needs a one-time code sent to their verified address. Off unless the
application turns it on, and nobody is locked out by it.

### Scope

- `new_browser::{NewBrowser, NewBrowserAccounts}`: attempt, code, mail limits, tries and lock (those of D76, counted apart),
  trusted browsers in the registry of RS-166, the operator's pass, what a completed reset lifts.
- `TwoFactor::{new_browser, confirm_browser, sign_in_after_code}`. An actor with two-factor never meets the step.
- Side: all general. The application's: the accounts, the mail, the audit, the console command, its other paths that a
  password opens.

### Security

The denial tests are the list of XIT-605 in the spec's backlog: `tests/new_browser.rs`.

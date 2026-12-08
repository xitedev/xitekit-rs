# Contract map (xitekit-rs)

One row per spec decision from D35 on, at the pinned spec (`spec.lock`): where the rule lives
in the schemas (`vendor/xitekit-spec/schema/`), where xitekit-rs implements it, and where it
is tested. The renderer side (Vue components) is in xitekit-vue's `docs/agents/contract-map.md`.
The decision texts are in xitekit-spec `docs/decisions.md` at the pinned commit.

`scripts/check-agents.sh` fails when a decision of the pinned spec has no row here, when a row
names a decision the pinned spec does not have, or when a path in this file does not exist.
"No rs code" means the rule binds the renderer, the case DSL or the process only. The script checks
that paths exist, not that a symbol lives in the named file: keep names exact by hand.

Paths: `core/` is `crates/xitekit-core/`, `adapter/` is `crates/xitekit-laravel-rust/`,
`demo/` is `examples/demo/src/`. Schemas are named without `schema/`.

| D | Topic | Schema | rs implementation | rs tests |
|---|---|---|---|---|
| D35 | Boolean filter: three states | `filter.schema.json` | `Filter::boolean`, `TableQuery::parse` in `core/src/filter.rs`, `core/src/query.rs` | `core/tests/query_rules.rs` |
| D36 | Filter `default` checked and applied by the server | `filter.schema.json` | `Filter::default_value`, `Filter::problem`, `TableQuery::parse` | `core/tests/query_rules.rs`, `demo/tests_access/table.rs` (`access/table-query-rules`) |
| D37 | Blank filter values | `filter.schema.json`, `search.schema.json` | `TableQuery::parse` (`core/src/query.rs`) | `core/tests/query_rules.rs`, `demo/tests_access/table.rs` (`access/table-query-rules`) |
| D38 | `meta.filters` reports the typed state | `table-data.schema.json` | `TableQuery` meta in `core/src/query.rs`, `core/src/table_data.rs` | `core/tests/query_rules.rs` |
| D39 | Global `action` commands | `command.schema.json` | `Command` in `core/src/command.rs`; `button_request` in `adapter/src/button.rs` | `demo/tests.rs`, `demo/tests_access/table.rs` (`access/action-per-row-policy`) |
| D40 | Answers to row and global action calls | `command.schema.json` | `CommandResponse` (`core/src/command.rs`); `command_answer` in `adapter/src/answer.rs` | `demo/tests.rs` |
| D41 | Filter query rules | `filter.schema.json` | `TableQuery::parse`, `OptionsRequest` (`core/src/options.rs`) | `core/tests/query_rules.rs`, `demo/tests_access/table.rs` (`access/filter-invalid-422`, `access/table-query-rules`) |
| D42 | `perPage` and the options request | `table-data.schema.json` | `TableQuery::parse`, `core/src/options.rs` | `core/tests/query_rules.rs`, `core/tests/filters.rs`, `demo/tests_access/table.rs` (`access/table-query-rules`) |
| D43 | Commands in the renderer | `command.schema.json` | `Command` (wire only); rendering is the renderer's | `core/tests/fixtures.rs` |
| D44 | The `meta.ignored` notice | `table-data.schema.json` | `IgnoredParam` in `core/src/table_data.rs`; keys are the renderer's | `core/tests/query_rules.rs` |
| D45 | Values of a `select` field | `field.schema.json` | `Field::select` options (`core/src/field.rs`) | `core/tests/fixtures.rs` |
| D46 | Two confirmations | `form.schema.json` | `Field::confirmation`, auth presets in `core/src/auth.rs` | `core/tests/fixtures.rs` |
| D47 | Response headers and rate limits in the case DSL | `case-protocol.schema.json` | No rs code beyond the case runner (`adapter/src/testing/cases.rs`) | `adapter/tests/decisions.rs` |
| D48 | Invalid filter values and Inertia visits | `page.schema.json` | `table_query` in `adapter/src/lib.rs`, `InvalidFilters` in `core/src/query.rs` | `core/tests/query_rules.rs`, `demo/tests.rs`, `demo/tests_access/table.rs` (`access/table-query-rules`) |
| D49 | Proposal (detail page, richer stats), superseded by D54–D56 | `dashboard.schema.json` | No rs code | — |
| D50 | Rate limits beyond submits, throttle key, kept email | `validation-error.schema.json` | `json_call_errors`, throttled submits in `adapter/src/lib.rs` | `adapter/tests/adapter.rs`, `adapter/tests/decisions.rs` |
| D51 | Form rules for renderers and backends | `form.schema.json` | `Form::problem` (`core/src/form.rs`), `IgnoreErrorBag` (`adapter/src/lib.rs`) | `core/tests/decisions.rs` |
| D52 | Reorder request failures | `table.schema.json` | `reorder_request` (`adapter/src/lib.rs`), `ReorderRequest` (`core/src/reorder.rs`) | `adapter/tests/decisions.rs`, `adapter/tests/scope.rs`, `demo/tests_access/table.rs` (`access/scoping`) |
| D53 | Text corrections to earlier decisions | — | No rs code | `core/tests/fixtures.rs` |
| D54 | Detail page kind | `detail.schema.json` | `Page::detail`, `Detail` (`core/src/detail.rs`) | `core/tests/detail.rs` |
| D55 | Stat value types | `dashboard.schema.json` | `Widget::stat`, `StatValue` (`core/src/dashboard.rs`) | `core/tests/detail.rs` |
| D56 | Lazy stats | `dashboard.schema.json` | `Widget::lazy_stat`, `stat_answer` (`adapter/src/lib.rs`) | `core/tests/detail.rs`, `demo/tests.rs` |
| D57 | Integer keys are safe integers | `common.schema.json` | `Key` (`core/src/common.rs`) | `core/tests/fixtures.rs` |
| D58 | Dependency values in an options request | `options.schema.json` | `OptionsRequest` (`core/src/options.rs`), `OptionsScope` (`core/src/scope.rs`) | `core/tests/filters.rs` |
| D59 | Modal commands: load, save, refresh | `form.schema.json` | `Command::row_modal`, `Command::global_modal`, `Form::modal`, `FormRef`, `LoadRequest` (`core/src/load.rs`), `save_answer` | `demo/tests.rs`, `demo/tests_access/form.rs` (`access/fill-ignores-masked`, `access/form-readonly`) |
| D60 | `tags` and `text_list` values | `field.schema.json` | `Field::tags`, `Field::text_list`; `TagScope` (`adapter/src/spatie/tags.rs`) | `core/tests/builders.rs` |
| D61 | `nullable` on every filter type | `filter.schema.json` | `Filter::nullable` | `core/tests/filters.rs` |
| D62 | Default widget `span` | `dashboard.schema.json` | `Widget::span` (`core/src/dashboard.rs`) | `core/tests/fixtures.rs` |
| D63 | `attrs` on `select` and `async_select` | `common.schema.json` | `Field::attr`, checked in `Field::problem` (`core/src/field.rs`) | `core/tests/fixtures.rs` |
| D64 | `delta.label` | `dashboard.schema.json` | `StatDelta` (`core/src/dashboard.rs`) | `core/tests/builders.rs` |
| D65 | Layout without `shared.xk.layout` | `layout.schema.json` | `SharedProps`, `Layout` (`core/src/shared.rs`, `core/src/layout.rs`) | `core/tests/fixtures.rs` |
| D66 | Who issues and rotates `state.token` | `common.schema.json` | `adapter/src/locked.rs` | `adapter/tests/locked.rs` |
| D67 | `model.version` | `form.schema.json` | `FormModel::version` (`core/src/form.rs`) | `adapter/tests/locked.rs`, `demo/tests_access/form.rs` (`access/fill-ignores-masked`) |
| D68 | Numbers, display links, machine checks, partial `errors`, reorder bound | `common.schema.json` | `core/src/number.rs`, `LocalHref` (`core/src/common.rs`) | `core/tests/decisions.rs`, `core/tests/builders.rs` |
| D69 | Upload answer, `file` and `media_gallery` values | `upload.schema.json` | `core/src/upload.rs`, `Uploads` (`adapter/src/upload.rs`), `adapter/src/spatie/media.rs` | `core/tests/upload.rs`, `adapter/tests/upload.rs` |
| D70 | The record of a live validation | `validation-error.schema.json` | `ValidateRequest` (`core/src/validate.rs`), `validate_request` | `adapter/tests/decisions.rs` |
| D71 | Translatable values of every field type | `field.schema.json` | `core/src/translatable.rs`, `adapter/src/spatie/translatable.rs` | `adapter/tests/spatie_translatable.rs` |
| D72 | Widget state in the page URL | `dashboard.schema.json` | `core/src/widget_query.rs` | `core/tests/widget_query.rs` |
| D73 | Child forms, `parent` handle, unsaved-changes guard | `form.schema.json` | `FormRef::fill_from` (`core/src/common.rs`), `adapter/src/parent.rs` | `core/tests/children.rs`, `adapter/tests/parent.rs` |
| D74 | Security model, secret shown once, serialized widget queries | `form.schema.json` | `CreatedSecret` (`core/src/form.rs`), `SecurityHeaders` (`adapter/src/security.rs`) | `core/tests/children.rs`, `adapter/tests/security_headers.rs` |
| D75 | Menu badge counts through the notifications poll | `notifications.schema.json` | `NotificationsPage::for_menu` (`core/src/notifications.rs`) | `adapter/tests/protocol.rs` |
| D76 | TOTP two-factor | `auth.schema.json` | `core/src/two_factor.rs`, `TwoFactor` (`adapter/src/two_factor.rs`) | `core/tests/two_factor.rs`, `demo/tests_two_factor.rs` |
| D77 | Detail pages from typed blocks, status, meta | `detail.schema.json` | `DetailBlock` (`core/src/detail_block.rs`), `Detail::status` | `core/tests/detail_blocks.rs` |
| D78 | Chart widget | `dashboard.schema.json` | `ChartData` (`core/src/chart.rs`), `chart_answer`, `IdleTimeout` (`adapter/src/idle.rs`) | `core/tests/charts.rs`, `adapter/tests/idle.rs` |
| D79 | Server search of the command palette | `search.schema.json` | `PaletteSettings` (`core/src/palette.rs`), `palette_request` (`adapter/src/palette.rs`) | `core/tests/chrome_palette.rs`, `adapter/tests/palette.rs` |
| D80 | `createForm`, `editForm`, `fillOnCreate` (forms removed by D112) | `filter.schema.json` | `Filter::fill_on_create` | `core/tests/filters.rs`, `core/tests/breaking_d112.rs` |
| D81 | Server value generators | `field.schema.json` | `Field::generator`, `core/src/generate.rs`, `generate_request` | `core/tests/chrome_palette.rs` |
| D82 | Realtime channels | `notifications.schema.json` | `core/src/run.rs`, `adapter/src/realtime.rs` | `adapter/tests/realtime.rs` |
| D83 | Dictionary keys of the chart table view | `i18n.schema.json` | No rs code | — |
| D84 | `rulesClient` vocabulary | `field.schema.json` | `core/src/rules.rs` | `core/tests/builders.rs` |
| D85 | Page tabs | `layout.schema.json` | `PageChrome::tabs` (`core/src/layout.rs`) | `core/tests/chrome_palette.rs` |
| D86 | Server-driven user menu | `menu.schema.json` | `UserMenu` (`core/src/menu.rs`) | `core/tests/chrome_palette.rs` |
| D87 | One-click actions confirmed by default | `command.schema.json` | `Command::no_confirm` (`core/src/command.rs`) | `core/tests/chrome_palette.rs` |
| D88 | Time zone and hour cycle for instants | `shared-props.schema.json` | `DatetimeSettings` (`core/src/shared.rs`) | `core/tests/chrome_palette.rs` |
| D89 | Application version next to the brand | `layout.schema.json` | `Layout::brand_version` | `core/tests/chrome_palette.rs` |
| D90 | Stack, relations, counters, badges, click to filter, related tables | `column.schema.json` | `Column`, `Cell` (`core/src/column.rs`, `core/src/table_data.rs`), `Table::related_href` | `core/tests/columns_d90.rs`, `demo/tests_access/table.rs` (`access/relation-counts`) |
| D91 | Case DSL for sign-in flows | `case-input.schema.json` | `run_auth_case` (`adapter/src/testing/cases.rs`) | `demo/tests_cases.rs` |
| D92 | `features.reorder` in lazy table widgets | `table.schema.json` | `TableFeatures::reorder_for` (`core/src/dashboard.rs`) | `core/tests/reorder_d92.rs` |
| D93 | Page tables reorder only in the default order | `table.schema.json` | `Table::sortable_rows_by` | `core/tests/reorder_d93.rs` |
| D94 | The record of `/resolve` and options requests | `options.schema.json` | `core/src/resolve.rs`, `resolve_request`, `field_options_request` | `core/tests/resolve_d94.rs` |
| D95 | Create forms from a detail page, `formRef.keyless` | `common.schema.json` | `FormRef::keyless`, `Command::global_modal` | `core/tests/keyless_d95.rs` |
| D96 | Row-specific confirmation text | `table-data.schema.json` | `Table::row_confirm`, `RowNames` (`core/src/table.rs`) | `core/tests/row_confirms_d96.rs`, `demo/tests_access/table.rs` (`access/masked-sort-blocked`) |
| D97 | Created secrets stay single-line | `form.schema.json` | `CreatedSecret::new` checks | `core/tests/children.rs` |
| D98 | What `$v` means | `common.schema.json` | No rs code beyond the wire types | — |
| D99 | Older entries of an activity block | `detail.schema.json` | `ActivityBlock` (`core/src/detail_block.rs`), `adapter/src/activity.rs` | `core/tests/activity_d99.rs`, `adapter/tests/activity.rs`, `demo/tests_access/detail.rs` (`access/detail-activity`) |
| D100 | Page commands on dashboards | `dashboard.schema.json` | `Dashboard::button` | `core/tests/dashboard_buttons_d100.rs`, `demo/tests_access/dashboard.rs` (`access/dashboard-widgets`) |
| D101 | Options scoping access case | `options.schema.json` | `run_resource_case` (`adapter/src/testing/cases.rs`) | `demo/tests_access.rs` |
| D102 | Live validation access case | `validation-error.schema.json` | `validate_answer` (`adapter/src/lib.rs`), case runner | `demo/tests_access.rs` |
| D103 | Resolve access case | `options.schema.json` | `ResolveResponse::for_form` (`core/src/resolve.rs`) | `core/tests/resolve_d94.rs`, `demo/tests_access.rs` |
| D104 | Notifications and menu badges access case | `notifications.schema.json` | `notifications_answer` (`adapter/src/lib.rs`) | `adapter/tests/protocol.rs`, `demo/tests_access.rs` |
| D105 | Palette search access case | `search.schema.json` | `palette_answer`, `RequireXitekitHeader` | `adapter/tests/adapter.rs`, `demo/tests_access.rs` |
| D106 | No account enumeration (login, reset link, reset) | `auth.schema.json` | `AuthFlow.forgot` (`adapter/src/testing/cases.rs`); answers are the app's | `demo/tests_cases.rs` |
| D107 | Enumeration-safe registration | `auth.schema.json` | `AuthFlow.register`; the demo's sign-up (`demo/pages.rs`) | `demo/tests_cases.rs` |
| D108 | Chart value axis | `dashboard.schema.json` | `Widget::y_scale`, `YScale` | `core/tests/charts.rs` |
| D109 | Phone accounts | `phone.schema.json` | `FormPreset::Otp` (`core/src/auth.rs`), `PhoneAuth` (`adapter/src/phone.rs`) | `core/tests/phone_d109.rs`, `demo/tests_phone.rs` |
| D110 | Live refresh of lazy stats | `dashboard.schema.json` | `Widget::refresh_every`, `stat_answer` | `core/tests/live_stats_d110.rs` |
| D111 | Phone accounts access case | `phone.schema.json` | `FakeOtpSender` (`adapter/src/testing.rs`), case runner | `demo/tests_cases.rs`, `demo/tests_phone.rs` |
| D112 | The breaking batch before 1.0 | `form.schema.json` | `core/src/form.rs`, `core/src/table.rs`, `core/src/auth.rs` | `core/tests/breaking_d112.rs` |
| D113 | `full` and `partial` masks | `common.schema.json` | `Mask` (`core/src/common.rs`) | `core/tests/mask_d113.rs` |
| D114 | Non-geographic numbers | `phone.schema.json` | `Phone` (`core/src/money.rs`), `Field::non_geographic` (`core/src/field.rs`), `adapter/src/phone.rs` | `core/tests/phone_d114.rs` |
| D115 | Renderers ignore unknown keys in 1.x | — | No rs code: the types stay strict producers and readers | `core/tests/consumer_d115.rs` |
| D116 | "Behaviour to adopt" after 1.0, `since` on cases | `case.schema.json` | `AuthCase::since`, `ResourceCase::since` (`adapter/src/testing/cases.rs`) | `adapter/src/testing/cases.rs` (unit test) |
| D117 | Updates of CLDR, ICU, libphonenumber, ISO 4217 data | — | No rs code (process; `core/src/money.rs` holds the ISO 4217 table) | — |
| D118 | Release path | — | No rs code (process) | — |
| D119 | List and progress widgets | `dashboard.schema.json` | `ListItem`, `ListWidget`, `ProgressReading`, `ProgressWidget` (`core/src/list_progress.rs`), `Widget::list`, `Widget::progress`; `list_answer`, `progress_answer` (`adapter/src/lib.rs`) | `core/tests/list_progress_d119.rs` |
| D120 | Relation loading and `include=` | `table.schema.json`, `table-data.schema.json` | `TableInclude`, `Included`, `RelatedRow` (`core/src/include.rs`), `Table::include`, `Table::relations`, `TableQuery::parse_json`, `TableData::include`; `table_query` (`adapter/src/lib.rs`) | `core/tests/include_d120.rs`, `demo/tests.rs` |
| D121 | Field groups and nested-field rules | `field.schema.json`, `form.schema.json` | `Field::group`, `Field::nested_errors` (`core/src/nested.rs`); `values_for_rules` (`core/src/validate.rs`) | `core/tests/nested_d121.rs` |
| D122 | Repeater | `field.schema.json`, `command.schema.json` | `Field::repeater`, `min_rows`, `max_rows`, `sortable_rows`, `add_row_label` (`core/src/nested.rs`) | `core/tests/nested_d121.rs` |
| D123 | Wizard forms | `form.schema.json` | `Form::step`, `FormStep` (`core/src/form.rs`) | `core/tests/nested_d121.rs` |
| D124 | External search engines | `search.schema.json` | `SearchDriver`, `SearchSpec::engine`, `SearchSpec::applies` (`core/src/search.rs`), engine index check (`core/src/table.rs`), `TableQuery::rank_order` (`core/src/query.rs`); `rank`, `rank_models`, `RankedKeys`, `engine_term`, `sql_condition` (`adapter/src/search.rs`) | `core/tests/search_d124.rs`, `adapter/tests/search_engine.rs` |
| D125 | Document head metadata | `shared-props.schema.json` | `Head` (`core/src/head.rs`), `DocumentHead` (`adapter/src/document_head.rs`) | `core/tests/head_d125.rs`, `demo/tests.rs` |
| D126 | Case DSL for the security cases | `case-request.schema.json`, `case-protocol.schema.json` | placeholders, `capture`, `multipart`, `OPTIONS`, `restart` in `run_auth_case` / `run_resource_case` (`adapter/src/testing/cases.rs`) | `adapter/src/testing/cases.rs` (unit tests), `demo/tests_access.rs` |
| D127 | Error page props | `page.schema.json` | `ErrorProps`, `generic_error_message`, `is_error_reference` (`core/src/error_page.rs`), `ErrorPages` (`adapter/src/error_page.rs`) | `core/tests/fixtures.rs`, `adapter/tests/error_page.rs`, `demo/tests.rs` |
| D128 | Upload tokens on save | `upload.schema.json`, `case-input.schema.json` (`accept`) | `Uploads::receive`, `UPLOAD_REFUSED_MESSAGE` (`adapter/src/upload.rs`) | `adapter/tests/upload.rs`, `demo/tests_access/form.rs` (`access/upload-token`), `demo/tests.rs` |
| D129 | Only en and uk catalogs ship | `i18n.schema.json` | No rs code (rs bundles no catalog) | — |
| D130 | Media access | `case-input.schema.json` (`media`), `case-protocol.schema.json` (`file`) | `media_answer`, `media_not_found`, `content_disposition` (`adapter/src/media.rs`); runner `file` steps and `synthetic_file` (`adapter/src/testing/cases.rs`) | `adapter/src/media.rs` (unit), `demo/tests_access/media.rs` (`access/media-access`) |
| D131 | Child-form parent handles | `case-input.schema.json` (`child`) | `issue_parent_handles`, `resolve_parent`, `ChildCallNoStore` (`adapter/src/parent.rs`), `SecurityHeaders` child calls | `adapter/tests/parent.rs`, `demo/tests_access/form.rs` (`access/child-handle`) |
| D132 | Run polls and run channels | `case-input.schema.json` (`auth`), `command.schema.json` (`runProgress`) | `run_id` (`adapter/src/protocol.rs`), `bind_run`, `run_is_bound`, `authorize_run_channel`, `ChannelAuthNoStore` (`adapter/src/realtime.rs`) | `adapter/tests/realtime.rs`, `demo/tests_access/table.rs` (`access/action-per-row-policy`) |
| D133 | Security headers and CORS | `case-protocol.schema.json` (`headersLike`, `csp`, `document`, `bodyValues`, `statusIn`), `fixtures/csp/strict` | `SecurityHeaders`, `DocumentHead` (`adapter/src/security.rs`, `adapter/src/document_head.rs`); runner `header_problems`, `csp_strict_problems` (`adapter/src/testing/cases.rs`) | `adapter/src/testing/cases.rs` (CSP vectors), `demo/tests_access/table.rs` (`access/security-headers`) |
| D134 | Signed media URLs | `case-input.schema.json` (`media.field`, `media.signed`), `case-request.schema.json` (`tamper`, `queryFrom`, `anonymous`, `at`) | `SignedMedia`, `signed_media_answer` (`adapter/src/signed_media.rs`); runner `tampered`, `queryFrom`, `anonymous` (`adapter/src/testing/cases.rs`) | `adapter/src/signed_media.rs` (unit), `demo/tests_access/media.rs` (`access/signed-media`) |
| D135 | Session cookies, session id change and history clearing at sign-in | `case-protocol.schema.json` (`setCookies`), `case-request.schema.json` (`jarFrom`), vectors `fixtures/cookies/strict` | `TwoFactor::sign_in`, `signed_in`, `TwoFactor::guard` (remember-me first page), session config (`adapter/src/two_factor.rs`, `adapter/src/security.rs`); runner `set_cookies_strict_problems`, `jarFrom` (`adapter/src/testing/cases.rs`) | `adapter/src/testing/cases.rs` (vectors), `demo/tests_cases.rs` (`access/two-factor-*`, `access/*-enumeration`) |
| D136 | Table widget reorder in the access cases | — (case `access/widget-reorder`) | `reorder_request` on `{widget.endpoint}/reorder`, `TableFeatures::reorder_for` (`adapter/src/lib.rs`, `core/src/dashboard.rs`) | `demo/tests_access/dashboard.rs` (`access/widget-reorder`) |
| D137 | Notifications channel per actor (amended in 0.8.0-alpha.0: no `private-xk.run.` or `private-encrypted-` channel) | `case-input.schema.json` (`realtime.notifications`) | `NotificationSettings::channel` check without lookaround (`core/src/shared.rs`), `authorize_notifications_channel`, `ChannelAuthNoStore` (400 as 403), `CHANNEL_AUTH_FIELDS` in `trim_strings` (`adapter/src/realtime.rs`, `adapter/src/lib.rs`) | `adapter/tests/realtime.rs`, `demo/tests_access.rs` (`access/notifications-scope`) |
| D138 | Two-factor remember-device cookie | `case-input.schema.json` (`auth.rememberDevice`), `case-protocol.schema.json` (`rememberDevice`), vectors `fixtures/cookies/remember-device` | `TwoFactor::device_cookie` (default `__Host-xk_2fa_device`), `TwoFactorStore::remember_device_for` / `forget_devices` (`adapter/src/two_factor.rs`); runner `remember_device_problems`, kept device cookie (`adapter/src/testing/cases.rs`) | `adapter/src/testing/cases.rs` (vectors), `demo/tests_cases.rs` (`access/two-factor-remember-device`) |
| D139 | Case DSL frozen at version 1, runner profile | `case.schema.json`, `case-input.schema.json`, `case-actors.schema.json`, `case-request.schema.json`, `case-protocol.schema.json`; the spec's case-dsl page | runner `run_resource_case` / `run_auth_case`: case files validated first (`case_files_problems`), `effects.audit` via `ResourceCaseBackend::audit_entries`, failures name `since` and `SPEC_VERSION` (`adapter/src/testing/cases.rs`) | `demo/tests_access.rs` (`every_access_case_runs_d139`, `the_runner_refuses_invalid_case_files_d139`, `a_case_file_with_an_unknown_key_fails_d139`) |
| D140 | External search engine scope case | `case-input.schema.json` (`engine.stale`) | engine search as D124: `search::rank` with the engine query scoped and the SQL re-check (`adapter/src/search.rs`), `Column::sensitive` refused by the engine check (`core/src/table.rs`) | `demo/tests_access.rs` (`search_engine_scope_d140` and its failing-adapter controls), engine in `demo/tests_access/table.rs` |
| D141 | `include=` scope case | `case-input.schema.json` (`table.includes`) | `Table::include(TableInclude::new(..).can(..))`, `TableQuery::includes`, `TableData::include`, `Included::many`, `RelatedRow::for_table` (`core/src/include.rs`) | `demo/tests_access.rs` (`include_scope_d141` and its failing-adapter controls), related rows in `demo/tests_access/table.rs` |
| D142 | Nested form scope case | `case-input.schema.json` (form field `fields`, `max`), `case-protocol.schema.json` (`effects.db` repeater columns as JSON) | `Field::group` / `Field::repeater` (`.max_rows`), `SaveRequest::values_to_write` / `values_for_rules` (stored values for children not written, template keys only) (`core/src/nested.rs`); runner `repeater_columns`, `same_json` (`adapter/src/testing/cases.rs`) | `demo/tests_access/form.rs` (`form_nested_scope_d142` and its failing-adapter controls), nested fields in `demo/tests_access.rs` |
| D143 | Signed media through a media library: stream or short redirect | `case-input.schema.json` (`media.signed.redirect`), `case-protocol.schema.json` (`temporaryLocation`) | `MediaRedirect`, `TemporaryOverrides`, `MAX_MEDIA_REDIRECT_SECONDS`, `SignedMedia::verified` (`VerifiedMedia`) (`adapter/src/signed_media.rs`); runner `temporary_location_problems` (`adapter/src/testing/cases.rs`) | `adapter/src/signed_media.rs` (unit), `demo/tests_access/media.rs` (`signed_media_redirect_d143` and its failing-adapter controls) |
| D144 | Detail page table widget reorder case | `case-input.schema.json` (`detail.widgets`, `detail.activity` optional) | `reorder_request` with a `Scope` narrowed to the record's rows inside the actor's scope, the record reached first (`adapter/src/lib.rs`) | `demo/tests_access/detail.rs` (`detail_widget_reorder_d144` and its failing-adapter controls) |
| D145 | Relation lists and single relations in the access cases | `case-input.schema.json` (column `many`, `limit`, `item`; link `list`, `blank`; relation `label`) | `Column::relation_many`, `Column::relation`, `Cell::items`, `CellItem`, `Cell::relation` (+ `id`), `Table::related_href` (list form, blank defaulted filters) (`core/src/column.rs`, `core/src/table_data.rs`, `core/src/table.rs`) | `demo/tests_access/table.rs` (`relation_counts_d90` and its failing-adapter controls) |
| D146 | Generator `422` and uniqueness suffix in the access cases | `case-input.schema.json` (`generator.unique`) | `GenerateRequest::input`, `unique_value` (`core/src/generate.rs`), `generate_invalid` (`adapter/src/lib.rs`) | `demo/tests_access.rs` (`generate_scope_d81` and its failing-adapter controls) |
| D147 | Owner re-check on every call of an owner-scoped form | `case-input.schema.json` (button `owner.store`) | `FormRef::keyless`, `resolve_create_request`, `validate_create_request`, `generate_request` with `NoRecords`, `Uploads::receive` / `sent` / `consume` (`adapter/src/lib.rs`, `adapter/src/upload.rs`) | `demo/tests_access/dashboard.rs` (`owner_form_calls_d147` and its failing-adapter controls) |
| D148 | Real palette cursors as a required access case | `case-input.schema.json` (`palette.pageSize`) | `PaletteSearch::wants` / `next_page` / `answer`, `palette_request` (`adapter/src/palette.rs`), `CasePalette::page_size` (`adapter/src/testing/cases.rs`) | `demo/tests_access.rs` (`palette_scope_d105` and its failing-adapter controls) |
| D149 | Options search and record key as a required access case | `case-input.schema.json` (`source.excludeSelf`) | `field_options_request` (key through the scope first), `ModelOptions::search` / `exclude` (`adapter/src/lib.rs`, `adapter/src/options.rs`), `CaseSource::exclude_self` (`adapter/src/testing/cases.rs`) | `demo/tests_access.rs` (`options_scope_d101` and its failing-adapter controls) |
| D150 | Options dependency values as a required access case | `case-input.schema.json` (`source.filter`) | `OptionsRequest::for_field` / `values_for_options` (`core/src/options.rs`), `ModelOptions::depends_on` (`adapter/src/options.rs`), `CaseSource::filter` (`adapter/src/testing/cases.rs`) | `core/tests/resolve_d94.rs`, `demo/tests_access.rs` (`options_scope_d101` and its failing-adapter controls) |

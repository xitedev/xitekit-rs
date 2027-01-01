//! Golden tests against the vendored spec fixtures (`vendor/xitekit-spec`, see `spec.lock`).
//!
//! 1. Every unit fixture validates (or fails) against the vendored schemas as the spec says.
//! 2. Every valid fixture of a schema the Rust types cover round-trips:
//!    deserialize -> serialize -> the same JSON value. Fixtures the types do not cover yet are
//!    listed in `DEFERRED`; the test fails if the list and reality drift apart.

mod support;

use std::collections::BTreeSet;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use support::{UnitFixture, errors, read_json, unit_fixtures};
use xitekit_core as xk;

/// Invalid fixtures whose rule JSON Schema cannot express (the spec's `check:schema` enforces
/// them in code, `scripts/validate.mjs` / `scripts/lib.mjs`): SearchSpec keys that must be
/// declared in `fields`, `exact` or a relation, and unique widget and embedded table ids on a
/// dashboard, spans within `grid.cols`, and the SearchSpec rules of tables inside a dashboard.
/// `xitekit_core::Dashboard` and `Table` enforce them instead (see
/// `types_reject_invalid_fixtures_they_can_see`). Since D20 also: a password input on a form
/// carries no value (`Form` fails to serialize one). Since spec 372ed21: money stats at exactly
/// the ISO 4217 minor unit, the computed update target of a form (D25), and the dashboard and
/// SearchSpec rules of a Xitekit page's `schema`.
const SCHEMA_CANNOT_REJECT: &[&str] = &[
    // D246: 4096 bytes of UTF-8 over all keys and values of a view state is a `check:schema`
    // rule; `TableView` and `TableViews` refuse more.
    "table/defs/view/invalid/state-4097-bytes.json",
    "table/invalid/views-default-state-4097-bytes.json",
    // D228: flow ids, lanes, edges and drawer rows, and waterfall kind rules and totals are
    // `check:schema` rules.
    "dashboard/defs/chart/invalid/totals-on-bar.json",
    "dashboard/defs/chart/invalid/waterfall-gap.json",
    "dashboard/defs/chart/invalid/waterfall-gauge.json",
    "dashboard/defs/chart/invalid/waterfall-total-past-labels.json",
    "dashboard/defs/chart/invalid/waterfall-totals-unsorted.json",
    "dashboard/defs/chart/invalid/waterfall-two-series.json",
    "dashboard/defs/chart/invalid/waterfall-wrong-total.json",
    "detail/invalid/flow-1050-drawer-rows.json",
    "detail/invalid/flow-duplicate-lane.json",
    "detail/invalid/flow-duplicate-node.json",
    "detail/invalid/flow-edge-duplicate.json",
    "detail/invalid/flow-edge-self.json",
    "detail/invalid/flow-edge-unknown-node.json",
    "detail/invalid/flow-node-without-lane.json",
    "detail/invalid/flow-unknown-lane.json",
    // D121–D123: nested-field rules, depth, nested values and wizard steps are `check:schema`
    // rules.
    "form/invalid/nested-child-depends-on.json",
    "form/invalid/nested-child-one-time-code.json",
    "form/invalid/nested-depth-4.json",
    "form/invalid/nested-duplicate-name.json",
    "form/invalid/nested-file.json",
    "form/invalid/nested-generator.json",
    "form/invalid/nested-hidden-input.json",
    "form/invalid/nested-password.json",
    "form/invalid/nested-repeater-in-repeater.json",
    "form/invalid/repeater-invisible-child.json",
    "form/invalid/repeater-min-over-max.json",
    "form/invalid/repeater-readonly-child.json",
    "form/invalid/values-group-not-object.json",
    "form/invalid/values-repeater-too-many-rows.json",
    "form/invalid/values-unknown-nested-key.json",
    "form/invalid/wizard-duplicate-id.json",
    "form/invalid/wizard-field-missing.json",
    "form/invalid/wizard-field-twice.json",
    "form/invalid/wizard-unknown-field.json",
    // D120 item 3: entries per row, one shape per name, key order and no applied name in
    // meta.ignored are `check:schema` rules.
    "table-data/invalid/included-also-ignored.json",
    "table-data/invalid/included-duplicate-related.json",
    "table-data/invalid/included-missing-row.json",
    "table-data/invalid/included-mixed-shapes.json",
    "table-data/invalid/included-unknown-row.json",
    "table-data/invalid/included-unordered.json",
    // D119: money at its minor unit and `value <= max` (exact) are `check:schema` rules.
    "dashboard/defs/list/invalid/money-scale.json",
    "dashboard/defs/listWidgetResponse/invalid/money-scale.json",
    "dashboard/defs/progress/invalid/decimal-over-max.json",
    "dashboard/defs/progress/invalid/max-zero.json",
    "dashboard/defs/progress/invalid/over-max.json",
    "dashboard/defs/progressWidgetResponse/invalid/over-max.json",
    // D112: gated `check:schema` rules (0.7.0-alpha.0).
    "auth/invalid/twofactor-code-without-autocomplete.json",
    "auth/invalid/twofactor-depends-on-code.json",
    "auth/invalid/twofactor-recovery-code-autocomplete.json",
    "command/invalid/bulk-fields-depends-on-password.json",
    "dashboard/invalid/history-id-filter.json",
    "dashboard/invalid/history-id-page.json",
    "dashboard/invalid/history-id-search.json",
    "dashboard/invalid/history-id-sort.json",
    "dashboard/invalid/history-id-strict.json",
    "form/invalid/current-password-autocomplete-off.json",
    "form/invalid/current-password-without-autocomplete.json",
    "form/invalid/depends-on-masked.json",
    "form/invalid/depends-on-password.json",
    "page/invalid/auth-login-blank-label.json",
    "page/invalid/auth-login-unlabelled-field.json",
    "page/invalid/form-depends-on-sensitive.json",
    "table/defs/reorderRequest/invalid/order-same-row-twice.json",
    "table/invalid/command-fields-depends-on-password.json",
    "table/invalid/duplicate-column-name.json",
    "table/invalid/stack-child-name-duplicate.json",
    // D100: unique dashboard command keys is a gated `check:schema` rule.
    "dashboard/invalid/buttons-duplicate-key.json",
    "auth/invalid/login-password-value.json",
    "auth/invalid/profile-password-confirmation-value.json",
    "auth/invalid/profile-password-current-value.json",
    "page/invalid/auth-login-errors-password-echo.json",
    "case/invalid/search-allowlist-undeclared.json",
    "search/invalid/allowlist-relation-undeclared.json",
    "search/invalid/allowlist-undeclared.json",
    "search/invalid/normalize-undeclared.json",
    "dashboard/invalid/duplicate-table-id.json",
    "dashboard/invalid/duplicate-widget-id.json",
    "dashboard/invalid/span-exceeds-cols.json",
    "dashboard/invalid/stat-span-exceeds-cols.json",
    "dashboard/invalid/embedded-table-search-allowlist.json",
    "dashboard/defs/tableWidgetResponse/invalid/search-normalize-undeclared.json",
    "dashboard/invalid/delta-money-scale.json",
    "dashboard/invalid/stat-money-scale-jpy.json",
    "dashboard/invalid/stat-money-scale-long.json",
    "dashboard/invalid/stat-money-scale-short.json",
    "form/invalid/model-target-too-long.json",
    "page/invalid/dashboard-span-exceeds-cols.json",
    "page/invalid/form-model-target-too-long.json",
    "page/invalid/table-search-allowlist-undeclared.json",
    // Spec 0.4.0-alpha.0: money scale of stat values and lazy answers (D55, D56), and the
    // detail page rules (D54): unique section ids and item names, spans, widget rules.
    "dashboard/defs/stat/invalid/money-scale.json",
    "dashboard/defs/statWidgetResponse/invalid/money-delta-scale.json",
    "dashboard/defs/statWidgetResponse/invalid/money-scale.json",
    "dashboard/invalid/stat-text-money-scale.json",
    "detail/invalid/duplicate-item-name.json",
    "detail/invalid/duplicate-section-id.json",
    "detail/invalid/duplicate-widget-id.json",
    "detail/invalid/item-span-exceeds-columns.json",
    "detail/invalid/widget-span-exceeds-cols.json",
    "page/invalid/detail-duplicate-item-name.json",
    // Spec 0.6.0-alpha.0 (D68): unique names and filter defaults are checked by `check:schema`,
    // not by JSON Schema; the types reject them.
    "detail/invalid/duplicate-button-key.json",
    "filter/invalid/boolean-default-string.json",
    "filter/invalid/date-range-default-not-date.json",
    "filter/invalid/default-outside-options.json",
    "filter/invalid/number-default-fraction.json",
    "filter/invalid/number-range-state-default-text.json",
    "filter/invalid/select-empty-options-default.json",
    "filter/invalid/text-default-blank.json",
    "form/invalid/duplicate-confirmation-name.json",
    "form/invalid/duplicate-input-name.json",
    "table/invalid/duplicate-action-key.json",
    "table/invalid/duplicate-filter-name.json",
    "table/invalid/duplicate-global-key.json",
    "table/invalid/duplicate-row-key.json",
    "table/invalid/filter-default-invalid.json",
    // Spec 0.6.0-alpha.4 (D73): `fillFrom` sources and the placement of `fillFrom` and
    // `parent` are checked by `check:schema`; `Form`, `Command` and the other types reject them.
    "command/invalid/row-modal-parent.json",
    "form/invalid/child-fill-from-component.json",
    "form/invalid/child-fill-from-file.json",
    "form/invalid/child-fill-from-hidden.json",
    "form/invalid/child-fill-from-invisible.json",
    "form/invalid/child-fill-from-masked.json",
    "form/invalid/child-fill-from-media.json",
    "form/invalid/child-fill-from-password.json",
    "form/invalid/child-fill-from-sensitive.json",
    "form/invalid/child-fill-from-text.json",
    "form/invalid/child-fill-from-textarea.json",
    "form/invalid/child-fill-from-unknown.json",
    "page/invalid/form-child-fill-from-unknown.json",
    // Spec 0.6.0-alpha.7 (D76): setup consistency, recovery-code entropy and normalization, and
    // one-time inputs that carry a value are checked by `check:schema`; the types reject them.
    "auth/defs/twoFactorResponse/invalid/recovery-code-low-entropy.json",
    "auth/defs/twoFactorResponse/invalid/recovery-codes-normalized-duplicate.json",
    "auth/defs/twoFactorResponse/invalid/setup-duplicate-secret.json",
    "auth/defs/twoFactorResponse/invalid/setup-encoded-secret-name.json",
    "auth/defs/twoFactorResponse/invalid/setup-encoded-weak-params.json",
    "auth/defs/twoFactorResponse/invalid/setup-image-param.json",
    "auth/defs/twoFactorResponse/invalid/setup-proto-param.json",
    "auth/defs/twoFactorResponse/invalid/setup-secret-mismatch.json",
    "auth/defs/twoFactorResponse/invalid/setup-secret-partial-group.json",
    "auth/defs/twoFactorResponse/invalid/setup-uri-without-secret.json",
    "auth/defs/twoFactorResponse/invalid/setup-weak-params.json",
    "auth/invalid/profile-twofactor-code-value.json",
    "auth/invalid/profile-twofactor-otp-value.json",
    "auth/invalid/profile-twofactor-password-value.json",
    "auth/invalid/twofactor-code-value.json",
    "auth/invalid/twofactor-recovery-code-value.json",
    // D215: unique provider ids, `account` as display text and no echoed re-authentication
    // value are `check:schema` rules; `Form` and `SocialState` reject them.
    "auth/invalid/profile-social-account-subject.json",
    "auth/invalid/profile-social-account-token.json",
    "auth/invalid/profile-social-account-url.json",
    "auth/invalid/profile-social-code-value.json",
    "auth/invalid/profile-social-duplicate-id.json",
    "auth/invalid/profile-social-password-value.json",
    "auth/invalid/providers-duplicate-id.json",
    // D241, D242: allowed levels, loopback and verified, unique ids, the item actions against
    // `maxLevel`, `create` at the limit, the re-authentication field and the secret's prefix
    // are `check:schema` rules; `Form`, `ConsentState`, `McpState` and `McpResponse` reject
    // them.
    "auth/defs/mcpResponse/invalid/secret-other-prefix.json",
    "auth/invalid/consent-code-value.json",
    "auth/invalid/consent-loopback-only-public-host.json",
    "auth/invalid/consent-password-value.json",
    "auth/invalid/consent-requested-not-allowed.json",
    "auth/invalid/consent-verified-loopback.json",
    "auth/invalid/profile-mcp-connection-above-max.json",
    "auth/invalid/profile-mcp-create-at-limit.json",
    "auth/invalid/profile-mcp-create-at-none.json",
    "auth/invalid/profile-mcp-duplicate-token-id.json",
    "auth/invalid/profile-mcp-level-at-none.json",
    "auth/invalid/profile-mcp-password-value.json",
    "auth/invalid/profile-mcp-without-reauth.json",
    // Spec 0.6.0-alpha.9 (D78): the per-kind chart rules, unique keys and labels, date and
    // instant labels and the gauge bounds are checked by `check:schema` (`chartProblems`);
    // `Widget` and `ChartWidgetResponse` reject them.
    "dashboard/defs/chart/invalid/category-series-points-only.json",
    "dashboard/defs/chart/invalid/date-label-impossible.json",
    "dashboard/defs/chart/invalid/date-label-not-date.json",
    "dashboard/defs/chart/invalid/date-labels-unsorted.json",
    "dashboard/defs/chart/invalid/datetime-label-offset.json",
    "dashboard/defs/chart/invalid/duplicate-labels.json",
    "dashboard/defs/chart/invalid/duplicate-series-key.json",
    "dashboard/defs/chart/invalid/gauge-min-above-max.json",
    "dashboard/defs/chart/invalid/gauge-value-above-max.json",
    "dashboard/defs/chart/invalid/line-without-labels.json",
    "dashboard/defs/chart/invalid/pie-51-labels.json",
    "dashboard/defs/chart/invalid/pie-negative.json",
    "dashboard/defs/chart/invalid/pie-two-series.json",
    "dashboard/defs/chart/invalid/radar-two-labels.json",
    "dashboard/defs/chart/invalid/scatter-series-values-only.json",
    "dashboard/defs/chart/invalid/scatter-values.json",
    "dashboard/defs/chart/invalid/scatter-with-labels.json",
    "dashboard/defs/chart/invalid/values-length-mismatch.json",
    "dashboard/defs/chartWidgetResponse/invalid/duplicate-series-key.json",
    "dashboard/defs/chartWidgetResponse/invalid/values-length-mismatch.json",
    "dashboard/invalid/chart-values-length-mismatch.json",
    // D108: yMin below yMax and a positive yMax with yScale zero are `check:schema` rules.
    "dashboard/defs/chart/invalid/y-min-above-y-max.json",
    "dashboard/defs/chart/invalid/y-min-equals-y-max.json",
    "dashboard/defs/chart/invalid/y-zero-with-y-max-not-positive.json",
    // Spec 0.6.0-alpha.8 (D77): detail block rules are `check:schema` rules; `Detail` enforces
    // them (XIT-169).
    "detail/invalid/block-duplicate-id-with-chart.json",
    "detail/invalid/block-duplicate-id-with-stat.json",
    "detail/invalid/block-duplicate-id.json",
    "detail/invalid/block-span-exceeds-grid.json",
    "detail/invalid/fields-block-duplicate-item-name.json",
    "detail/invalid/fields-block-item-span.json",
    "detail/invalid/media-block-duplicate-id.json",
    "detail/invalid/meta-duplicate-item-name.json",
    "page/invalid/detail-blocks-duplicate-item-name.json",
    // Spec 0.6.0-alpha.10 / alpha.11 (D79, D85, D86): unique ids and one `active` are
    // `check:schema` rules (`paletteProblems`, `chromeProblems`); `PaletteResponse`,
    // `PageChrome` and `UserMenu` reject them.
    "layout/defs/page/invalid/tabs-duplicate-id.json",
    "layout/defs/page/invalid/tabs-two-active.json",
    "menu/defs/userMenu/invalid/duplicate-id.json",
    "shared-props/defs/paletteResponse/invalid/duplicate-module-id.json",
    "shared-props/defs/paletteResponse/invalid/duplicate-result-id.json",
    "shared-props/invalid/user-menu-duplicate-id.json",
    // D95: `keyless` placement is a `check:schema` rule.
    "column/invalid/modal-keyless.json",
    "command/invalid/row-modal-keyless.json",
    "form/invalid/child-create-ref-keyless.json",
    "form/invalid/child-edit-ref-keyless.json",
    // D253: the `auth.confirm` rules (`authIdentifierProblems`) and the D20 password value are
    // `check:schema` rules; `Form` rejects them.
    "auth/invalid/confirm-current-password-name.json",
    "auth/invalid/confirm-hidden.json",
    "auth/invalid/confirm-new-password.json",
    "auth/invalid/confirm-not-required.json",
    "auth/invalid/confirm-other-endpoint.json",
    "auth/invalid/confirm-password-value.json",
    "auth/invalid/confirm-two-passwords.json",
    "auth/invalid/confirm-with-code.json",
    "auth/invalid/confirm-with-confirmation.json",
    "auth/invalid/confirm-with-email-other-name.json",
    "auth/invalid/confirm-with-email.json",
    // D256: the `auth.browser` rules are `check:schema` rules; `Form` rejects them.
    "auth/invalid/browser-code-value.json",
    "auth/invalid/browser-other-endpoint.json",
    "auth/invalid/browser-password-code.json",
    "auth/invalid/browser-short-code.json",
    "auth/invalid/browser-trust-text.json",
    "auth/invalid/browser-with-email.json",
    "auth/invalid/browser-without-autocomplete.json",
    "auth/invalid/browser-without-code.json",
    // D254: the rules between the items of a state and its re-authentication field are
    // `check:schema` rules; `Form` rejects them.
    "auth/invalid/profile-sessions-code-value.json",
    "auth/invalid/profile-sessions-current-not-first.json",
    "auth/invalid/profile-sessions-current-with-end.json",
    "auth/invalid/profile-sessions-duplicate-id.json",
    "auth/invalid/profile-sessions-more-below-limit.json",
    "auth/invalid/profile-sessions-no-current.json",
    "auth/invalid/profile-sessions-other-without-end.json",
    "auth/invalid/profile-sessions-password-value.json",
    "auth/invalid/profile-sessions-reauth-without-field.json",
    "auth/invalid/profile-sessions-signin-with-field.json",
    "auth/invalid/profile-sessions-two-current.json",
    // D109: the identifier rules (`authIdentifierProblems`) and never-echoed one-time-code
    // inputs are `check:schema` rules; `Form` rejects them.
    "auth/invalid/login-email-and-phone.json",
    "auth/invalid/login-phone-as-text.json",
    "auth/invalid/login-phone-with-code.json",
    "auth/invalid/otp-code-value.json",
    "auth/invalid/otp-code-without-autocomplete.json",
    "auth/invalid/otp-with-phone.json",
    "auth/invalid/otp-without-code.json",
    "auth/invalid/profile-edit-phone-code-value.json",
    "auth/invalid/register-email-and-phone.json",
    "auth/invalid/register-phone-with-password.json",
    "auth/invalid/reset-code-value.json",
    "auth/invalid/reset-code-with-phone.json",
    "page/invalid/auth-login-email-and-phone.json",
    "page/invalid/auth-otp-code-value.json",
    // D114: `phoneValueProblems` and `authIdentifierProblems` (check:schema).
    "auth/invalid/login-phone-non-geographic.json",
    "auth/invalid/profile-edit-phone-non-geographic.json",
    "form/defs/resolveResponse/invalid/phone-non-geographic-value-without-option.json",
    "form/invalid/phone-non-geographic-value-without-option.json",
    // XIT-516: `phoneValueProblems` inside groups and repeaters, nested `authIdentifierProblems`,
    // and `uploadValueProblems` (check:schema).
    "auth/invalid/profile-edit-phone-non-geographic-nested.json",
    "form/invalid/nested-phone-non-geographic-value.json",
    "form/invalid/repeater-phone-non-geographic-value.json",
    "form/invalid/upload-value-bare-id.json",
    "form/invalid/upload-value-duplicate-id.json",
    "form/invalid/upload-value-extra-member.json",
    "form/invalid/upload-value-list-on-single.json",
    "form/invalid/upload-value-nested-list.json",
    "form/invalid/upload-value-outside-existing.json",
    "form/invalid/upload-value-malformed-token.json",
    "form/invalid/upload-value-over-max-files.json",
    "form/invalid/upload-value-single-on-list.json",
    "form/defs/resolveResponse/invalid/upload-value-outside-existing.json",
    "form/defs/resolveResponse/invalid/group-phone-non-geographic-value.json",
    "form/defs/resolveResponse/invalid/repeater-phone-non-geographic-value.json",
    // D125: `chromeProblems` (robots index only on guest pages).
    "page/invalid/head-robots-index-on-app.json",
    "page/invalid/head-robots-index-on-auth-login.json",
    "shared-props/invalid/head-robots-index-on-app.json",
    "shared-props/invalid/head-robots-index-on-auth.json",
    "shared-props/invalid/head-robots-index-without-layout.json",
    // D248: tool names unique within a dev MCP server.
    "dev-mcp/invalid/duplicate-tool.json",
    // D249: changes item names unique within the block (`detailProblems`).
    "detail/invalid/changes-duplicate-field.json",
    // D250: an own event's `description` is its `event` (`payloadProblems`).
    "change-log/invalid/own-event-description.json",
    "change-log/invalid/own-event-other-description.json",
];

#[test]
fn unit_fixtures_match_the_vendored_schemas() {
    let fixtures = unit_fixtures();
    assert!(
        fixtures.len() > 300,
        "found only {} unit fixtures",
        fixtures.len()
    );
    let mut problems = Vec::new();
    for fixture in &fixtures {
        let found = errors(
            &fixture.schema,
            fixture.def.as_deref(),
            &read_json(&fixture.path),
        );
        let exempt = SCHEMA_CANNOT_REJECT.contains(&fixture.rel.as_str());
        match (fixture.valid, found.is_empty()) {
            (true, false) => {
                problems.push(format!("{} should pass: {}", fixture.rel, found.join("; ")))
            }
            (false, true) if !exempt => {
                problems.push(format!("{} should fail but passes", fixture.rel))
            }
            (false, false) if exempt => problems.push(format!(
                "{} now fails; drop it from SCHEMA_CANNOT_REJECT",
                fixture.rel
            )),
            _ => {}
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

type Roundtrip = fn(&Value) -> Result<Value, String>;

fn roundtrip<T: DeserializeOwned + Serialize>(value: &Value) -> Result<Value, String> {
    let typed: T =
        serde_json::from_value(value.clone()).map_err(|e| format!("deserialize: {e}"))?;
    serde_json::to_value(&typed).map_err(|e| format!("serialize: {e}"))
}

/// A whole Xitekit page (`page.schema.json`): the envelope with component `Xitekit` and its
/// props as an [`xk::Page`] (`schema`, `data`, `xk`, `errors`), or, for a partial reload
/// (props without `schema`), as [`xk::PartialProps`] (`data` and/or `errors`).
fn page_roundtrip(value: &Value) -> Result<Value, String> {
    let envelope: xk::Envelope =
        serde_json::from_value(value.clone()).map_err(|e| format!("deserialize: {e}"))?;
    if envelope.component != xk::XITEKIT_COMPONENT {
        return Err(format!("component `{}` is not Xitekit", envelope.component));
    }
    // The page `url` is same-origin (`localHref`).
    xk::check_local_href(&envelope.url).map_err(|e| format!("url: {e}"))?;
    let props = Value::Object(envelope.props.clone());
    let props = if envelope.props.contains_key("schema") {
        let page: xk::Page =
            serde_json::from_value(props).map_err(|e| format!("deserialize props: {e}"))?;
        if page.xk.is_none() {
            return Err("a Xitekit page needs `xk`".into());
        }
        page.to_props()
            .map_err(|e| format!("serialize props: {e}"))?
    } else {
        let partial: xk::PartialProps =
            serde_json::from_value(props).map_err(|e| format!("deserialize partial props: {e}"))?;
        match serde_json::to_value(partial).map_err(|e| format!("serialize props: {e}"))? {
            Value::Object(props) => props,
            _ => return Err("partial props are not an object".into()),
        }
    };
    let mut envelope = envelope;
    envelope.props = props;
    serde_json::to_value(envelope).map_err(|e| format!("serialize: {e}"))
}

fn error_page_roundtrip(value: &Value) -> Result<Value, String> {
    let mut envelope: xk::Envelope =
        serde_json::from_value(value.clone()).map_err(|e| format!("deserialize: {e}"))?;
    if envelope.component != xk::XITEKIT_ERROR_COMPONENT {
        return Err(format!(
            "component `{}` is not XitekitError",
            envelope.component
        ));
    }
    let props: xk::ErrorProps = serde_json::from_value(Value::Object(envelope.props.clone()))
        .map_err(|e| format!("deserialize props: {e}"))?;
    envelope.props = match serde_json::to_value(props).map_err(|e| format!("serialize: {e}"))? {
        Value::Object(props) => props,
        _ => return Err("props are not an object".into()),
    };
    serde_json::to_value(envelope).map_err(|e| format!("serialize: {e}"))
}

/// Which Rust type covers the fixtures of a schema (or of one `$defs` entry).
/// An endpoint is a plain string checked with `is_endpoint`; nothing else carries it alone.
fn endpoint_roundtrip(value: &Value) -> Result<Value, String> {
    let path: String = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
    if xk::is_endpoint(&path) {
        Ok(Value::String(path))
    } else {
        Err(format!("`{}` is not an endpoint", path.escape_debug()))
    }
}

/// `attrs` travel on a field: checked by `Field` ([`xk::Field::problem`]).
fn attrs_roundtrip(value: &Value) -> Result<Value, String> {
    let field = serde_json::json!({"type": "text", "name": "x", "attrs": value});
    let field: xk::Field = serde_json::from_value(field).map_err(|e| e.to_string())?;
    let json = serde_json::to_value(field).map_err(|e| e.to_string())?;
    Ok(json["attrs"].clone())
}

/// An `i18n` dictionary travels as `xk.i18n`: checked by [`xk::SharedProps`] both ways.
fn i18n_roundtrip(value: &Value) -> Result<Value, String> {
    let shared = serde_json::json!({"locale": "en", "i18n": value});
    let shared: xk::SharedProps = serde_json::from_value(shared).map_err(|e| e.to_string())?;
    let json = serde_json::to_value(shared).map_err(|e| e.to_string())?;
    Ok(json["i18n"].clone())
}

/// A CSS class list is a plain string checked with `is_css_class`.
fn css_class_roundtrip(value: &Value) -> Result<Value, String> {
    let class: String = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
    if xk::is_css_class(&class) {
        Ok(Value::String(class))
    } else {
        Err(format!(
            "`{}` is not a CSS class list",
            class.escape_debug()
        ))
    }
}

fn covering_type(fixture: &UnitFixture) -> Option<Roundtrip> {
    Some(match (fixture.schema.as_str(), fixture.def.as_deref()) {
        ("auth" | "form", None) => roundtrip::<xk::Form>,
        ("auth", Some("response")) => roundtrip::<xk::auth::AuthResponse>,
        ("auth", Some("twoFactorResponse")) => roundtrip::<xk::auth::TwoFactorResponse>,
        ("auth", Some("consentResponse")) => roundtrip::<xk::auth::ConsentResponse>,
        ("auth", Some("mcpResponse")) => roundtrip::<xk::auth::McpResponse>,
        ("auth", Some("browserResponse")) => roundtrip::<xk::auth::BrowserResponse>,
        ("auth", Some("sessionsResponse")) => roundtrip::<xk::auth::SessionsResponse>,
        ("form", Some("saveResponse")) => roundtrip::<xk::SaveResponse>,
        ("form", Some("loadRequest")) => roundtrip::<xk::LoadRequest>,
        ("form", Some("saveRequest")) => roundtrip::<xk::SaveRequest>,
        ("form", Some("conflictResponse")) => roundtrip::<xk::ConflictResponse>,
        ("form", Some("validateRequest")) => roundtrip::<xk::ValidateRequest>,
        ("form", Some("resolveRequest")) => roundtrip::<xk::ResolveRequest>,
        ("form", Some("resolveResponse")) => roundtrip::<xk::ResolveResponse>,
        ("form", Some("validateResponse")) => roundtrip::<xk::ValidateResponse>,
        ("common", Some("formRef")) => roundtrip::<xk::FormRef>,
        ("common", Some("parentHandle")) => roundtrip::<xk::ParentHandle>,
        ("common", Some("breadcrumb")) => roundtrip::<xk::Breadcrumb>,
        ("command", Some("buttonResponse")) => roundtrip::<xk::CommandResponse>,
        ("command", Some("buttonRequest")) => roundtrip::<xk::CommandRequest>,
        ("command", Some("globalButtonRequest")) => roundtrip::<xk::GlobalCommandRequest>,
        ("common", Some("localHref")) => roundtrip::<xk::LocalHref>,
        ("common", Some("navHref")) => roundtrip::<xk::NavHref>,
        ("common", Some("key")) => roundtrip::<xk::Key>,
        ("common", Some("endpoint")) => endpoint_roundtrip,
        ("common", Some("attrs")) => attrs_roundtrip,
        ("common", Some("cssClass")) => css_class_roundtrip,
        ("envelope", None) => roundtrip::<xk::Envelope>,
        ("page", None) => page_roundtrip,
        ("page", Some("errorPage")) => error_page_roundtrip,
        ("page", Some("errorProps")) => roundtrip::<xk::ErrorProps>,
        ("dashboard", None) => roundtrip::<xk::Dashboard>,
        ("detail", None) => roundtrip::<xk::Detail>,
        ("detail", Some("activityPage")) => roundtrip::<xk::ActivityPage>,
        ("dashboard", Some("stat")) => roundtrip::<xk::Widget>,
        ("dashboard", Some("chart")) => roundtrip::<xk::Widget>,
        ("dashboard", Some("list")) => roundtrip::<xk::Widget>,
        ("dashboard", Some("progress")) => roundtrip::<xk::Widget>,
        ("dashboard", Some("listWidgetResponse")) => roundtrip::<xk::ListWidgetResponse>,
        ("dashboard", Some("progressWidgetResponse")) => roundtrip::<xk::ProgressWidgetResponse>,
        ("dashboard", Some("chartWidgetResponse")) => roundtrip::<xk::ChartWidgetResponse>,
        ("dashboard", Some("tableWidgetResponse")) => roundtrip::<xk::TableWidgetResponse>,
        ("dashboard", Some("statWidgetResponse")) => roundtrip::<xk::StatWidgetResponse>,
        ("field", None) => roundtrip::<xk::Field>,
        ("column", None) => roundtrip::<xk::Column>,
        ("command", None) => roundtrip::<xk::Command>,
        ("table", None) => roundtrip::<xk::Table>,
        ("filter", None) => roundtrip::<xk::Filter>,
        ("filter", Some("value")) => roundtrip::<xk::FilterValue>,
        ("options", None) => roundtrip::<xk::OptionsResponse>,
        ("options", Some("request")) => roundtrip::<xk::OptionsRequest>,
        ("table-data", None) => roundtrip::<xk::TableData>,
        ("validation-error", None) => roundtrip::<xk::ValidationError>,
        ("common", Some("errorBody")) => roundtrip::<xk::ErrorBody>,
        ("common", Some("href")) => roundtrip::<xk::Href>,
        ("common", Some("option")) => roundtrip::<xk::SelectOption>,
        ("common", Some("mask")) => roundtrip::<xk::Mask>,
        ("common", Some("clientAction")) => roundtrip::<xk::ClientAction>,
        ("common", Some("lockedState")) => roundtrip::<xk::LockedState>,
        ("common", Some("modalOptions")) => roundtrip::<xk::ModalOptions>,
        ("layout", None) => roundtrip::<xk::Layout>,
        ("layout", Some("page")) => roundtrip::<xk::PageChrome>,
        ("menu", None) => roundtrip::<xk::Menu>,
        ("notifications", None) => roundtrip::<xk::NotificationsPage>,
        ("shared-props", None) => roundtrip::<xk::SharedProps>,
        ("i18n", None) => i18n_roundtrip,
        ("money", None) => roundtrip::<xk::Money>,
        ("phone", None) => roundtrip::<xk::Phone>,
        ("search", None) => roundtrip::<xk::SearchSpec>,
        ("search", Some("state")) => roundtrip::<xk::SearchState>,
        ("selection", None) => roundtrip::<xk::Selection>,
        ("selection", Some("request")) => roundtrip::<xk::SelectionRequest>,
        ("command", Some("runRequest")) => roundtrip::<xk::RunRequest>,
        ("command", Some("runStarted")) => roundtrip::<xk::RunStarted>,
        ("command", Some("runProgress")) => roundtrip::<xk::RunProgress>,
        ("reveal", None) => roundtrip::<xk::RevealResponse>,
        ("reveal", Some("request")) => roundtrip::<xk::RevealRequest>,
        ("common", Some("auditEntry")) => roundtrip::<xk::AuditEntry>,
        ("table", Some("reorderRequest")) => roundtrip::<xk::ReorderRequest>,
        ("table", Some("export")) => roundtrip::<xk::TableExport>,
        ("table", Some("view")) => roundtrip::<xk::TableView>,
        ("table", Some("viewList")) => roundtrip::<xk::TableViewList>,
        ("table", Some("viewSaveResponse")) => roundtrip::<xk::ViewSaveResponse>,
        ("upload", None) => roundtrip::<xk::UploadResponse>,
        ("upload", Some("token")) => roundtrip::<xk::UploadToken>,
        ("upload", Some("item")) => roundtrip::<xk::FileItem>,
        ("upload", Some("value")) => roundtrip::<xk::FileValue>,
        ("form", Some("generateRequest")) => roundtrip::<xk::GenerateRequest>,
        ("form", Some("generateResponse")) => roundtrip::<xk::GenerateResponse>,
        ("menu", Some("userMenu")) => roundtrip::<xk::UserMenu>,
        ("notifications", Some("changedEvent")) => roundtrip::<xk::NotificationsChanged>,
        ("notifications", Some("settings")) => roundtrip::<xk::NotificationSettings>,
        ("shared-props", Some("paletteSettings")) => roundtrip::<xk::PaletteSettings>,
        ("shared-props", Some("paletteRequest")) => roundtrip::<xk::PaletteRequest>,
        ("shared-props", Some("paletteResponse")) => roundtrip::<xk::PaletteResponse>,
        ("shared-props", Some("paletteResult")) => roundtrip::<xk::PaletteResult>,
        ("shared-props", Some("datetimeSettings")) => roundtrip::<xk::DatetimeSettings>,
        _ => return None,
    })
}

/// Valid fixtures of covered schemas that the types do not cover yet, with the reason.
const DEFERRED: &[(&str, &str)] = &[(
    "shared-props/valid/guest-with-tabs-ignored.json",
    "a renderer ignores `palette` and `userMenu` on a guest layout (D79, D86); SharedProps leaves \
     them out when it serializes, so the fixture reads but does not round-trip",
)];

/// Fixtures that must round-trip here: the spec's `REQUIRED_FIXTURES`
/// (`scripts/validate.mjs`), plus fixtures of our own choosing (the stat def, auth variants,
/// shared props, filters).
const REQUIRED_ROUNDTRIP: &[&str] = &[
    "auth/valid/twofactor.json",
    "auth/valid/twofactor-recovery-remember.json",
    "auth/valid/profile-twofactor-disabled.json",
    "auth/valid/profile-twofactor-enabled.json",
    "auth/valid/profile-twofactor-required.json",
    "auth/valid/profile-twofactor-code-reauth.json",
    "auth/defs/twoFactorResponse/valid/setup.json",
    "auth/defs/twoFactorResponse/valid/setup-sha256.json",
    "auth/defs/twoFactorResponse/valid/setup-sha512.json",
    "auth/defs/twoFactorResponse/valid/recovery-codes.json",
    "auth/defs/twoFactorResponse/valid/disabled.json",
    "auth/valid/login.json",
    "auth/valid/forgot.json",
    "auth/valid/reset.json",
    "auth/valid/register.json",
    "auth/valid/verify.json",
    "auth/valid/profile-edit.json",
    "auth/valid/profile-password.json",
    "dashboard/valid/empty.json",
    "dashboard/valid/lazy-table.json",
    "dashboard/valid/overview.json",
    "dashboard/defs/stat/valid/money.json",
    "dashboard/defs/tableWidgetResponse/valid/recent-orders.json",
    "layout/valid/auth.json",
    "shared-props/valid/auth-page.json",
    "auth/valid/login-without-links.json",
    "auth/valid/login-registration-disabled.json",
    "page/valid/auth-login.json",
    "page/valid/auth-login-errors.json",
    "page/valid/dashboard.json",
    "page/valid/form.json",
    "page/valid/partial-errors.json",
    "page/valid/table.json",
    "filter/valid/async-select.json",
    "filter/valid/date-range.json",
    "filter/valid/multi-select.json",
    "filter/defs/value/valid/list.json",
    "filter/defs/value/valid/open-range.json",
    "filter/defs/value/valid/range.json",
    "filter/defs/value/valid/scalar.json",
    "table/valid/minimal.json",
    "options/valid/last.json",
    "options/valid/page.json",
    "options/defs/request/valid/cursor.json",
    "options/defs/request/valid/search.json",
    "auth/valid/login-external-register.json",
    "dashboard/valid/stat-money-jpy.json",
    // Spec 0.3.0-alpha.1 (D26–D34).
    "auth/valid/login-without-remember.json",
    "auth/valid/profile-edit-application-field.json",
    "page/valid/auth-login-throttled.json",
    "page/valid/partial-data-with-errors.json",
    "filter/valid/boolean.json",
    "filter/valid/boolean-options.json",
    "common/defs/errorBody/valid/too-many-attempts.json",
    "table/defs/reorderRequest/valid/order.json",
    "table/defs/reorderRequest/valid/up.json",
    // Spec 0.3.0-alpha.2 (D35–D53).
    "filter/valid/boolean-nullable.json",
    // Spec 0.5.0-alpha.4 (D61) and 0.5.0-alpha.5 (D62).
    "filter/valid/select-nullable-not-set.json",
    "filter/valid/multi-select-nullable.json",
    "filter/valid/date-range-nullable.json",
    "dashboard/valid/default-span.json",
    // Spec 0.6.0-alpha.0 (D68).
    "common/defs/breadcrumb/valid/local.json",
    "field/valid/text-decimal-limits.json",
    "filter/valid/list-default.json",
    "filter/valid/number-default-decimal.json",
    "filter/valid/number-range-state-default.json",
    "menu/valid/external-href-with-flag.json",
    "menu/valid/external-local-href.json",
    "reveal/valid/decimal-string.json",
    "table/defs/reorderRequest/valid/order-500-keys.json",
    // Spec 0.6.0-alpha.2 (D70, D71).
    "form/defs/validateRequest/valid/edit-key.json",
    "form/defs/validateRequest/valid/edit-string-key.json",
    // Spec 0.6.0-alpha.16 (D94).
    "form/defs/resolveRequest/valid/change.json",
    "form/defs/resolveRequest/valid/edit-key.json",
    "form/defs/resolveRequest/valid/edit-string-key.json",
    "form/defs/resolveResponse/valid/patch.json",
    "options/defs/request/valid/record-key.json",
    // Spec 0.6.0-alpha.17 (D95).
    "common/defs/formRef/valid/keyless.json",
    "command/valid/global-modal-keyless.json",
    "command/valid/row-modal-keyless-false.json",
    "detail/valid/modal-create-keyless.json",
    // Spec 0.6.0-alpha.18 (D96).
    "table-data/valid/row-confirms.json",
    "table-data/valid/row-confirms-string.json",
    "field/valid/tags-translatable.json",
    "form/valid/translatable-tags.json",
    "validation-error/valid/translatable-item.json",
    // Spec 0.6.0-alpha.21 (D100).
    "dashboard/valid/page-buttons.json",
    "dashboard/valid/page-buttons-50.json",
    // Spec 0.6.0-alpha.20 (D99).
    "detail/valid/blocks-activity-more.json",
    "detail/defs/activityPage/valid/more.json",
    "detail/defs/activityPage/valid/end.json",
    // Spec 0.6.0-alpha.1 (D69).
    "field/valid/file-multiple.json",
    "upload/valid/token.json",
    "upload/valid/image.json",
    "upload/defs/item/valid/kept.json",
    "upload/defs/item/valid/kept-string-id.json",
    "upload/defs/item/valid/new.json",
    "upload/defs/value/valid/null.json",
    "upload/defs/value/valid/single.json",
    "upload/defs/value/valid/empty-list.json",
    "upload/defs/value/valid/ordered.json",
    // Spec 0.5.0-alpha.8 (D65) and 0.5.0-alpha.10 (D67).
    "shared-props/valid/user-without-layout.json",
    "form/valid/model-version.json",
    "form/valid/model-version-only.json",
    "form/defs/saveRequest/valid/with-version.json",
    "form/defs/conflictResponse/valid/with-version.json",
    "form/defs/saveResponse/valid/updated-with-version.json",
    // Spec 0.5.0-alpha.7 (D64).
    "dashboard/defs/stat/valid/delta-label.json",
    "dashboard/defs/stat/valid/delta-label-max.json",
    "dashboard/defs/statWidgetResponse/valid/delta-label.json",
    "filter/valid/boolean-default.json",
    "table-data/valid/typed-filters.json",
    "command/valid/global-action.json",
    "command/defs/globalButtonRequest/valid/empty.json",
    "command/defs/globalButtonRequest/valid/with-return.json",
    "command/defs/buttonRequest/valid/row-with-return.json",
    "page/valid/table-command-error.json",
    "page/valid/partial-data-with-filter-errors.json",
    "validation-error/valid/command-key.json",
    "validation-error/valid/row-key.json",
    // Spec 0.4.0-alpha.0 (D54–D56) and 0.5.0-alpha.0 (D57).
    "detail/valid/item.json",
    "detail/valid/minimal.json",
    "detail/valid/string-key.json",
    "page/valid/detail.json",
    "page/valid/detail-command-error.json",
    "dashboard/valid/stat-values.json",
    "dashboard/valid/lazy-stat.json",
    "dashboard/defs/stat/valid/lazy.json",
    "dashboard/defs/stat/valid/date-null.json",
    "dashboard/defs/stat/valid/link.json",
    "dashboard/defs/statWidgetResponse/valid/badge.json",
    "dashboard/defs/statWidgetResponse/valid/money.json",
    "common/defs/key/valid/integer-max-safe.json",
    "common/defs/key/valid/string-large-id.json",
    "table-data/valid/row-string-large-id.json",
    "reveal/defs/request/valid/string-large-id.json",
    // Spec 0.6.0-alpha.3 to alpha.6 (D72 to D75).
    "dashboard/valid/two-tables-history.json",
    "common/defs/formRef/valid/child-ref.json",
    "form/valid/child-create-ref.json",
    "form/valid/child-fill-from-number.json",
    "form/valid/page-confirm-dirty-leave.json",
    "form/defs/saveResponse/valid/created-secret.json",
    "notifications/valid/page-menu-badges.json",
    "notifications/valid/page-menu-badges-empty.json",
    "page/valid/encrypted-history.json",
    // Spec 0.6.0-alpha.9 (D78): every chart kind, lazy live, empty, exact decimals.
    "dashboard/valid/charts.json",
    "dashboard/defs/chart/valid/area-stacked.json",
    "dashboard/defs/chart/valid/bar-horizontal.json",
    "dashboard/defs/chart/valid/bar-money.json",
    "dashboard/defs/chart/valid/donut.json",
    "dashboard/defs/chart/valid/empty.json",
    "dashboard/defs/chart/valid/funnel.json",
    "dashboard/defs/chart/valid/gauge.json",
    "dashboard/defs/chart/valid/lazy-live.json",
    "dashboard/defs/chart/valid/line.json",
    "dashboard/defs/chart/valid/pie.json",
    "dashboard/defs/chart/valid/precise-gauge.json",
    "dashboard/defs/chart/valid/radar.json",
    "dashboard/defs/chart/valid/scatter.json",
    "dashboard/defs/chartWidgetResponse/valid/empty.json",
    "dashboard/defs/chartWidgetResponse/valid/gauge.json",
    "dashboard/defs/chartWidgetResponse/valid/series.json",
    // Spec 0.6.0-alpha.10 (D79–D84) and 0.6.0-alpha.11 (D85–D89).
    "shared-props/valid/app-palette.json",
    "shared-props/valid/app-tabs-user-menu-datetime.json",
    "shared-props/defs/paletteResponse/valid/modules.json",
    "shared-props/defs/paletteRequest/valid/next-page.json",
    "shared-props/defs/datetimeSettings/valid/kyiv-24h.json",
    "form/defs/generateRequest/valid/edit.json",
    "form/defs/generateResponse/valid/slug.json",
    "form/valid/generator-rules-client.json",
    "menu/defs/userMenu/valid/entries.json",
    "layout/defs/page/valid/tabs.json",
    "layout/valid/app-brand-version.json",
    "table/valid/fill-on-create-modal.json",
    "table/valid/column-variants.json",
    "table-data/valid/column-variants.json",
    "table/valid/row-actions-confirm-default.json",
    "command/valid/row-action-no-confirm.json",
    "notifications/defs/changedEvent/valid/empty.json",
    // Spec D252.
    "shared-props/defs/datetimeSettings/valid/uk-numeric.json",
    "shared-props/defs/datetimeSettings/valid/en-gb-numeric.json",
    "shared-props/valid/app-datetime-locale.json",
];

#[test]
fn covered_fixtures_roundtrip() {
    let mut problems = Vec::new();
    let mut deferred_seen = BTreeSet::new();
    let mut covered = 0;
    let mut roundtripped = BTreeSet::new();
    for fixture in unit_fixtures().into_iter().filter(|f| f.valid) {
        let Some(roundtrip) = covering_type(&fixture) else {
            continue;
        };
        let deferred = DEFERRED.iter().find(|(rel, _)| *rel == fixture.rel);
        let original = read_json(&fixture.path);
        let result = roundtrip(&original);
        match (result, deferred) {
            (Ok(output), None) if output == original => {
                covered += 1;
                roundtripped.insert(fixture.rel.clone());
            }
            (Ok(output), None) => problems.push(format!(
                "{} changed in the roundtrip:\n{}",
                fixture.rel,
                serde_json::to_string_pretty(&output).unwrap()
            )),
            (Err(error), None) => problems.push(format!("{}: {error}", fixture.rel)),
            (Ok(output), Some(_)) if output == original => {
                problems.push(format!(
                    "{} roundtrips now; drop it from DEFERRED",
                    fixture.rel
                ));
            }
            (_, Some((rel, _))) => {
                deferred_seen.insert(*rel);
            }
        }
    }
    for (rel, _) in DEFERRED {
        if !deferred_seen.contains(rel) && !problems.iter().any(|p| p.starts_with(rel)) {
            problems.push(format!(
                "{rel} is listed in DEFERRED but is not a covered valid fixture"
            ));
        }
    }
    for rel in REQUIRED_ROUNDTRIP {
        if !roundtripped.contains(*rel) {
            problems.push(format!("required fixture {rel} did not round-trip"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert!(covered >= 60, "only {covered} fixtures round-tripped");
}

/// The fixtures added in spec 0.3.0-alpha.1 are vendored with the verdict their path gives:
/// the valid ones pass the schemas (and round-trip, `REQUIRED_ROUNDTRIP`), and the one invalid
/// case-protocol fixture (a 429 is not a redirect, D26) fails `case-protocol.schema.json`. No
/// Rust type covers case files, so the schema check is the one that refuses it.
#[test]
fn fixtures_of_spec_0_3_0_alpha_1_have_their_verdicts() {
    let fixtures = unit_fixtures();
    let find = |rel: &str| {
        fixtures
            .iter()
            .find(|f| f.rel == rel)
            .unwrap_or_else(|| panic!("no fixture {rel}"))
    };
    for rel in [
        "auth/valid/login-without-remember.json",
        "auth/valid/profile-edit-application-field.json",
        "page/valid/auth-login-throttled.json",
        "page/valid/partial-data-with-errors.json",
        "filter/valid/boolean.json",
        "filter/valid/boolean-options.json",
        "common/defs/errorBody/valid/too-many-attempts.json",
    ] {
        let fixture = find(rel);
        assert!(fixture.valid, "{rel}");
        let found = errors(
            &fixture.schema,
            fixture.def.as_deref(),
            &read_json(&fixture.path),
        );
        assert!(found.is_empty(), "{rel}: {found:?}");
        assert!(REQUIRED_ROUNDTRIP.contains(&rel), "{rel}");
    }
    let rel = "case-protocol/invalid/too-many-requests-with-location.json";
    let fixture = find(rel);
    assert!(!fixture.valid && covering_type(fixture).is_none());
    let found = errors("case-protocol", None, &read_json(&fixture.path));
    assert!(!found.is_empty(), "{rel} passes the schema");
    // Without `location`, the same 429 step is valid.
    let mut allowed = read_json(&fixture.path);
    allowed["steps"][0]
        .as_object_mut()
        .unwrap()
        .remove("location");
    assert!(errors("case-protocol", None, &allowed).is_empty());
}

/// Invalid fixtures that the Rust types reject on their own: unknown keys, wrong enums and
/// kinds, number amounts, fractional numbers, dashboard rules (unique ids, one table source,
/// lazy URLs under `/_xk/`, spans). Rules that tie one key to another (`rows` only on
/// `textarea`) are left to the schema: `Field`, `Column` and `Cell` are flat. Whole areas are
/// covered too (`whole_areas`): every invalid fixture there must be rejected.
#[test]
fn types_reject_invalid_fixtures_they_can_see() {
    let must_reject = [
        "form/invalid/unknown-key.json",
        "form/invalid/auth-kind.json",
        "form/invalid/table-kind.json",
        "form/invalid/missing-version.json",
        "auth/invalid/legacy-auth-kind.json",
        "auth/invalid/unknown-preset.json",
        "field/invalid/html-type.json",
        "column/invalid/html-type.json",
        "column/invalid/unknown-decoration.json",
        "money/invalid/number-amount.json",
        "money/invalid/exponent.json",
        "money/invalid/leading-zero.json",
        "money/invalid/leading-plus.json",
        "money/invalid/negative-zero.json",
        "money/invalid/comma-decimal.json",
        "money/invalid/lowercase-currency.json",
        "money/invalid/missing-currency.json",
        "table-data/invalid/snake-per-page.json",
        "table-data/invalid/missing-total.json",
        "validation-error/invalid/string-message.json",
        "common/defs/errorBody/invalid/extra-value.json",
        "common/defs/errorBody/invalid/missing-message.json",
        "menu/invalid/hidden-flag.json",
        "shared-props/invalid/missing-locale.json",
        "envelope/invalid.json",
        "envelope/invalid-type.json",
        "table-data/invalid/money-number.json",
        "dashboard/defs/stat/invalid/mask-string.json",
        "dashboard/defs/tableWidgetResponse/invalid/missing-data.json",
        "dashboard/invalid/comma-decimal-value.json",
        "dashboard/invalid/delta-bad-direction.json",
        "dashboard/invalid/delta-negative-value.json",
        "dashboard/invalid/delta-number-value.json",
        "dashboard/invalid/delta-unknown-tone.json",
        "dashboard/invalid/duplicate-table-id.json",
        "dashboard/invalid/duplicate-widget-id.json",
        "dashboard/invalid/formatted-stat.json",
        "dashboard/invalid/grid-cols-too-large.json",
        "dashboard/invalid/lowercase-currency.json",
        "dashboard/invalid/missing-widgets.json",
        "dashboard/invalid/number-money-amount.json",
        "dashboard/invalid/snake-case-embedded-table.json",
        "dashboard/invalid/snake-case-key.json",
        "dashboard/invalid/span-too-large.json",
        "dashboard/invalid/span-zero.json",
        "dashboard/invalid/stat-without-label.json",
        "dashboard/invalid/table-and-url.json",
        "dashboard/invalid/table-without-data.json",
        "dashboard/invalid/table-without-source.json",
        "dashboard/invalid/unknown-key.json",
        "dashboard/invalid/unknown-widget-type.json",
        "dashboard/invalid/url-absolute.json",
        "dashboard/invalid/url-outside-xk.json",
        "dashboard/invalid/wrong-kind.json",
        "menu/invalid/js-href.json",
        "table-data/invalid/js-href.json",
        "common/defs/clientAction/invalid/js-url.json",
        "field/invalid/event-attr.json",
    ];
    // Every invalid fixture of these areas: dashboards (D14, D17, D19, features, lazy URLs),
    // the Xitekit page (D16, D18), links (S2), auth links, the auth layout and money (S4).
    let whole_areas = [
        "dashboard/",
        "page/",
        "common/defs/href/",
        "auth/invalid/links-",
        "form/invalid/links-",
        "layout/invalid/auth-",
        "money/invalid/",
        "validation-error/invalid/",
        // Same-origin action URLs and D20 (spec f954398), D21 and D25 (spec 372ed21).
        "common/defs/localHref/",
        "common/defs/endpoint/",
        "common/defs/key/",
        "common/defs/navHref/",
        "form/invalid/model-",
        "common/defs/clientAction/invalid/url-",
        "command/invalid/href-",
        "command/defs/buttonResponse/",
        "form/defs/saveResponse/",
        "form/invalid/endpoint-",
        "form/invalid/redirect-after-save-",
        "form/invalid/submit-action-key",
        "table/invalid/endpoint-",
        "table-data/invalid/row-link-",
        "auth/invalid/endpoint-",
        "auth/defs/response/",
        "auth/invalid/login-password-value",
        "auth/invalid/profile-password-",
        "field/invalid/password-",
        // Filters (§8.1): every invalid filter and filter value.
        "filter/",
        "options/",
        "table/invalid/legacy-sort",
        "table/invalid/missing-columns",
        "table/invalid/scope-leak",
        "table/invalid/form-kind",
        // The reorder request (D34) and the live validation request (D70).
        "table/defs/reorderRequest/",
        "form/defs/validateRequest/",
        "form/defs/resolveRequest/",
        "form/defs/resolveResponse/",
        // D95: `keyless` only on the modal refs of global commands.
        "command/invalid/row-modal-keyless",
        "command/invalid/bulk-modal-keyless",
        "column/invalid/modal-keyless",
        "form/invalid/child-create-ref-keyless",
        "form/invalid/child-edit-ref-keyless",
        // D112: the breaking batch.
        "table/invalid/create-form-removed",
        "table/invalid/edit-form-removed",
        "command/invalid/bulk-fields-depends-on-",
        "table/invalid/command-fields-depends-on-",
        "dashboard/invalid/history-id-",
        "form/invalid/current-password-",
        "form/invalid/depends-on-",
        "field/invalid/tags-suggestions-",
        "table/invalid/duplicate-column-name",
        "table/invalid/stack-child-name-duplicate",
        "page/invalid/auth-login-",
        "page/invalid/form-depends-on-sensitive",
        // D96: row confirms.
        "table-data/invalid/row-confirm",
        // D100: dashboard page commands.
        "dashboard/invalid/buttons-",
        // Masked cells and columns (§6a.3, review round 2 B1).
        "table-data/invalid/masked-",
        "column/invalid/masked-",
        "column/invalid/revealable-unmasked",
        // Detail pages (D54) and keys within the safe range (D57).
        "detail/",
        "table-data/invalid/row-key-above-safe",
        "reveal/defs/request/invalid/key-above-safe",
        "command/defs/buttonRequest/invalid/row-key-above-safe",
        // Event-handler and style attributes, markup in class lists (round 2 S3).
        "common/defs/attrs/",
        "common/defs/cssClass/",
        // Uploads (D69): the answer, the token, the item and the value.
        "upload/",
        "field/invalid/file-max-files-zero.json",
        // Child forms (D73), the created secret (D74) and menu badges (D75).
        "common/defs/formRef/",
        "common/defs/parentHandle/",
        "command/invalid/row-modal-parent.json",
        "form/invalid/child-",
        "form/invalid/page-confirm-dirty-leave-",
        "notifications/invalid/",
        // Two-factor (D76): the settings preset, the challenge and the action answers.
        "auth/defs/twoFactorResponse/",
        "auth/invalid/profile-twofactor-",
        "auth/invalid/twofactor-",
        // Confirmation of a new browser (D256).
        "auth/defs/browserResponse/",
        "auth/invalid/browser-",
        // Active sign-ins (D254).
        "auth/defs/sessionsResponse/",
        "auth/invalid/profile-sessions-",
    ];
    let fixtures = unit_fixtures();
    let areas: Vec<&str> = fixtures
        .iter()
        .filter(|f| !f.valid && whole_areas.iter().any(|area| f.rel.starts_with(area)))
        .map(|f| f.rel.as_str())
        .collect();
    assert!(
        areas.len() >= 250,
        "only {} fixtures in the areas",
        areas.len()
    );
    let mut problems = Vec::new();
    for rel in must_reject.iter().copied().chain(areas) {
        let fixture = fixtures
            .iter()
            .find(|f| f.rel == rel)
            .unwrap_or_else(|| panic!("no fixture {rel}"));
        assert!(!fixture.valid);
        let roundtrip =
            covering_type(fixture).unwrap_or_else(|| panic!("{rel} has no covering type"));
        let value = read_json(&fixture.path);
        // Rejected means an error (deserializing or serializing), not a changed roundtrip: a
        // type that accepted the input and normalized it away would still be wrong.
        if let Ok(out) = roundtrip(&value) {
            let how = if out == value { "as is" } else { "normalized" };
            problems.push(format!("{rel} is accepted by the Rust type ({how})"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Invalid fixtures of covered schemas that the Rust types still accept, with the rule they
/// leave to the schema (open question H). Everything else invalid must be rejected; the test
/// fails when this list and reality drift apart, so a rule the types start to enforce must be
/// removed here.
const SCHEMA_ONLY: &[(&str, &str)] = &[
    (
        "auth/invalid/foreign-endpoint.json",
        "preset endpoint per preset",
    ),
    (
        "auth/invalid/missing-preset.json",
        "auth page needs a preset",
    ),
    ("auth/invalid/modal-mode.json", "preset forms are pages"),
    (
        "auth/invalid/profile-edit-with-model.json",
        "no model on presets",
    ),
    ("auth/invalid/with-model.json", "no model on presets"),
    (
        "column/invalid/format-on-badge.json",
        "keys per column type (flat Column)",
    ),
    ("command/invalid/bulk-link.json", "kind per scope"),
    (
        "command/invalid/global-link-without-href.json",
        "href on global links",
    ),
    (
        "command/invalid/modal-without-form.json",
        "modal needs a form",
    ),
    (
        "command/invalid/row-with-fields.json",
        "fields only on bulk",
    ),
    (
        "common/defs/option/invalid/object-value.json",
        "option value type",
    ),
    (
        "field/invalid/radio-without-options.json",
        "keys per field type (flat Field)",
    ),
    (
        "field/invalid/unknown-key.json",
        "keys per field type (flat Field)",
    ),
    ("form/invalid/preset-with-model.json", "no model on presets"),
    (
        "layout/defs/page/invalid/missing-back.json",
        "page chrome back link",
    ),
    (
        "search/invalid/allowlist-relation-undeclared.json",
        "standalone SearchSpec (a Table checks it)",
    ),
    (
        "search/invalid/allowlist-undeclared.json",
        "standalone SearchSpec (a Table checks it)",
    ),
    (
        "search/invalid/normalize-undeclared.json",
        "standalone SearchSpec (a Table checks it)",
    ),
    ("shared-props/invalid/full-locale-name.json", "locale code"),
];

#[test]
fn every_other_invalid_fixture_is_rejected() {
    let mut problems = Vec::new();
    let mut accepted = BTreeSet::new();
    for fixture in unit_fixtures().into_iter().filter(|f| !f.valid) {
        let Some(roundtrip) = covering_type(&fixture) else {
            continue;
        };
        let listed = SCHEMA_ONLY.iter().any(|(rel, _)| *rel == fixture.rel);
        let rejected = roundtrip(&read_json(&fixture.path)).is_err();
        match (rejected, listed) {
            (false, false) => problems.push(format!("{} is accepted", fixture.rel)),
            (true, true) => problems.push(format!(
                "{} is rejected now; drop it from SCHEMA_ONLY",
                fixture.rel
            )),
            (false, true) => {
                accepted.insert(fixture.rel.clone());
            }
            (true, false) => {}
        }
    }
    for (rel, _) in SCHEMA_ONLY {
        if !accepted.contains(*rel) && !problems.iter().any(|p| p.starts_with(rel)) {
            problems.push(format!("{rel} is not a covered invalid fixture"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// D25 fixtures fail for the D25 reason, not for a field type the types do not cover yet:
/// with the uncovered fields dropped, the update target (or the endpoint) is still rejected,
/// and the valid counterpart is read. Likewise the SearchSpec page fixture fails for its
/// undeclared key.
#[test]
fn d25_and_page_fixtures_fail_for_their_rule() {
    let covered_fields_only = |rel: &str| {
        let value = read_json(&support::spec_dir().join("fixtures").join(rel));
        let mut form = value.pointer("/props/schema").unwrap_or(&value).clone();
        let fields = form["fields"].as_array_mut().unwrap();
        fields.retain(|field| {
            ["text", "textarea", "checkbox", "radio"].contains(&field["type"].as_str().unwrap())
        });
        form
    };
    let valid = covered_fields_only("form/valid/with-model.json");
    serde_json::from_value::<xk::Form>(valid).expect("the valid counterpart is read");
    for (rel, reason) in [
        ("form/invalid/model-target-too-long.json", "D25"),
        ("page/invalid/form-model-target-too-long.json", "D25"),
        ("form/invalid/model-endpoint-root.json", "endpoint"),
        (
            "form/invalid/model-endpoint-trailing-slash.json",
            "endpoint",
        ),
    ] {
        let error = serde_json::from_value::<xk::Form>(covered_fields_only(rel))
            .expect_err(rel)
            .to_string();
        assert!(error.contains(reason), "{rel}: {error}");
    }
    // The table page fails for its undeclared allowlist key.
    let table = read_json(
        &support::spec_dir()
            .join("fixtures")
            .join("page/invalid/table-search-allowlist-undeclared.json"),
    )["props"]["schema"]
        .clone();
    let error = serde_json::from_value::<xk::Table>(table)
        .expect_err("undeclared allowlist key")
        .to_string();
    assert!(
        error.contains("is not in fields, exact or relations"),
        "{error}"
    );
}

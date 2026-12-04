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
/// them in code, `scripts/validate.mjs` `semanticProblems`): SearchSpec keys that must be
/// declared in `fields`, `exact` or a relation.
const SCHEMA_CANNOT_REJECT: &[&str] = &[
    "case/invalid/search-allowlist-undeclared.json",
    "search/invalid/allowlist-relation-undeclared.json",
    "search/invalid/allowlist-undeclared.json",
    "search/invalid/normalize-undeclared.json",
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

/// Which Rust type covers the fixtures of a schema (or of one `$defs` entry).
fn covering_type(fixture: &UnitFixture) -> Option<Roundtrip> {
    Some(match (fixture.schema.as_str(), fixture.def.as_deref()) {
        ("auth", None) | ("form", None) => roundtrip::<xk::Form>,
        ("auth", Some("response")) => roundtrip::<xk::auth::AuthResponse>,
        ("envelope", None) => roundtrip::<xk::Envelope>,
        ("field", None) => roundtrip::<xk::Field>,
        ("column", None) => roundtrip::<xk::Column>,
        ("command", None) => roundtrip::<xk::Command>,
        ("table", None) => roundtrip::<xk::Table>,
        ("table-data", None) => roundtrip::<xk::TableData>,
        ("validation-error", None) => roundtrip::<xk::ValidationError>,
        ("common", Some("errorBody")) => roundtrip::<xk::ErrorBody>,
        ("common", Some("option")) => roundtrip::<xk::SelectOption>,
        ("common", Some("mask")) => roundtrip::<xk::Mask>,
        ("common", Some("clientAction")) => roundtrip::<xk::ClientAction>,
        ("common", Some("lockedState")) => roundtrip::<xk::LockedState>,
        ("common", Some("modalOptions")) => roundtrip::<xk::ModalOptions>,
        ("layout", None) => roundtrip::<xk::Layout>,
        ("layout", Some("page")) => roundtrip::<xk::PageChrome>,
        ("menu", None) => roundtrip::<xk::Menu>,
        ("shared-props", None) => roundtrip::<xk::SharedProps>,
        ("money", None) => roundtrip::<xk::Money>,
        ("phone", None) => roundtrip::<xk::Phone>,
        ("search", None) => roundtrip::<xk::SearchSpec>,
        ("search", Some("state")) => roundtrip::<xk::SearchState>,
        ("selection", None) => roundtrip::<xk::Selection>,
        _ => return None,
    })
}

/// Valid fixtures of covered schemas that the types do not cover yet, with the reason.
const DEFERRED: &[(&str, &str)] = &[
    ("column/valid/component.json", "column type `component`"),
    ("column/valid/media.json", "column type `media`"),
    ("column/valid/relation-many.json", "column type `relation`"),
    ("column/valid/relation-one.json", "column type `relation`"),
    ("column/valid/stack.json", "column type `stack`"),
    (
        "command/valid/bulk.json",
        "field type `datetime` in bulk fields",
    ),
    ("field/valid/async-select.json", "field type `async_select`"),
    ("field/valid/component.json", "field type `component`"),
    ("field/valid/datetime.json", "field type `datetime`"),
    ("field/valid/dependent.json", "field type `async_select`"),
    ("field/valid/file.json", "field type `file`"),
    ("field/valid/key-value.json", "field type `key_value`"),
    ("field/valid/markdown.json", "field type `markdown`"),
    (
        "field/valid/media-gallery.json",
        "field type `media_gallery`",
    ),
    ("field/valid/money.json", "field type `money`"),
    ("field/valid/phone-masked.json", "field type `phone`"),
    ("field/valid/phone.json", "field type `phone`"),
    ("field/valid/rich-text.json", "field type `rich_text`"),
    ("field/valid/tags.json", "field type `tags`"),
    ("field/valid/text-list.json", "field type `text_list`"),
    ("field/valid/time.json", "field type `time`"),
    ("form/valid/drawer.json", "field type `async_select`"),
    ("form/valid/with-model.json", "field type `async_select`"),
    (
        "form/valid/create.json",
        "field types `async_select`, `money`, `phone`",
    ),
    (
        "table/valid/full.json",
        "filters; column types `media`, `relation`; field type `datetime`",
    ),
];

#[test]
fn covered_fixtures_roundtrip() {
    let mut problems = Vec::new();
    let mut deferred_seen = BTreeSet::new();
    let mut covered = 0;
    for fixture in unit_fixtures().into_iter().filter(|f| f.valid) {
        let Some(roundtrip) = covering_type(&fixture) else {
            continue;
        };
        let deferred = DEFERRED.iter().find(|(rel, _)| *rel == fixture.rel);
        let original = read_json(&fixture.path);
        let result = roundtrip(&original);
        match (result, deferred) {
            (Ok(output), None) if output == original => covered += 1,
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
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert!(covered >= 60, "only {covered} fixtures round-tripped");
}

/// Invalid fixtures that the Rust types reject on their own: unknown keys, wrong enums and
/// kinds, number amounts. Rules that tie one key to another (`rows` only on `textarea`, money
/// cells need a money `v`) are left to the schema: `Field`, `Column` and `Cell` are flat.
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
    ];
    let fixtures = unit_fixtures();
    let mut problems = Vec::new();
    for rel in must_reject {
        let fixture = fixtures
            .iter()
            .find(|f| f.rel == rel)
            .unwrap_or_else(|| panic!("no fixture {rel}"));
        assert!(!fixture.valid);
        let roundtrip =
            covering_type(fixture).unwrap_or_else(|| panic!("{rel} has no covering type"));
        let value = read_json(&fixture.path);
        if roundtrip(&value).is_ok_and(|out| out == value) {
            problems.push(format!("{rel} is accepted by the Rust type"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

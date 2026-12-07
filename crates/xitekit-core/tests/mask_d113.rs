//! The spec's mask vectors (`fixtures/mask/apply/case.json`, D113) against `Mask`.

mod support;

use serde_json::{Value, json};
use support::{assert_valid, read_json, spec_dir};
use xitekit_core::{Cell, Field, Form, Mask};

#[test]
fn apply_vectors() {
    let case = read_json(&spec_dir().join("fixtures/mask/apply/case.json"));
    assert_eq!(case["kind"], "mask");
    let vectors = case["vectors"].as_array().unwrap();
    assert!(vectors.len() >= 30);
    for vector in vectors {
        assert_eq!(vector["op"], "apply");
        let input = &vector["input"];
        let mask: Mask = serde_json::from_value(input["mask"].clone())
            .unwrap_or_else(|e| panic!("{vector}: {e}"));
        let masked = mask.apply(&input["value"]);
        assert_eq!(
            masked.as_deref(),
            vector["expected"].as_str(),
            "{}",
            vector["note"].as_str().unwrap_or_default()
        );
        if let Some(masked) = masked {
            assert!(mask.fits(&masked), "{vector}");
        }
    }
}

#[test]
fn masks_serialize_only_with_a_keep_their_kind_allows() {
    for mask in [
        Mask::phone(0),
        Mask::phone(8),
        Mask::full(),
        Mask::partial(1),
        Mask::partial(4),
    ] {
        assert_valid(
            "common",
            Some("mask"),
            &serde_json::to_value(&mask).unwrap(),
        );
    }
    assert_eq!(
        serde_json::to_value(Mask::full()).unwrap(),
        json!({"kind": "full"})
    );
    for bad in [Mask::phone(9), Mask::partial(0), Mask::partial(5)] {
        assert!(serde_json::to_value(&bad).is_err(), "{bad:?}");
    }
    let mut keyed_full = Mask::full();
    keyed_full.keep = Some(2);
    let mut bare_partial = Mask::partial(2);
    bare_partial.keep = None;
    for bad in [keyed_full, bare_partial] {
        assert!(serde_json::to_value(&bad).is_err(), "{bad:?}");
    }
    for bad in [
        json!({"kind": "full", "keep": 0}),
        json!({"kind": "partial"}),
        json!({"kind": "partial", "keep": 0}),
        json!({"kind": "partial", "keep": 5}),
        json!({"kind": "phone", "keep": 9}),
        json!({"kind": "phone", "keep": null}),
        json!({"kind": "full", "keep": null}),
        json!({"kind": "email"}),
        json!({"kind": "full", "extra": true}),
    ] {
        assert!(
            serde_json::from_value::<Mask>(bad.clone()).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn a_keep_out_of_range_keeps_nothing() {
    let long = json!("UA213223130000026007233566001");
    let mut wide = Mask::partial(4);
    wide.keep = Some(9);
    assert_eq!(wide.apply(&long).as_deref(), Some("••••••••"));
    assert!(!wide.fits("••••••••"));
    assert!(!wide.fits("•••• 233566001"));
    assert_eq!(
        Mask::phone(9).apply(&json!("+380501234567")).as_deref(),
        Some("•••• ••")
    );
    let mut keyed_full = Mask::full();
    keyed_full.keep = Some(4);
    assert_eq!(keyed_full.apply(&long).as_deref(), Some("••••••••"));
}

#[test]
fn shapes_follow_the_mask() {
    assert!(Mask::phone(0).fits("•••• ••"));
    assert!(!Mask::phone(0).fits("•••• •• "));
    assert!(!Mask::phone(0).fits("•••• •• 1"));
    assert!(Mask::phone(4).fits("•••• •• 4567"));
    assert!(!Mask::phone(4).fits("•••• •• 567"));
    assert!(!Mask::phone(4).fits("•••• 4567"));
    assert!(Mask::full().fits("••••••••"));
    assert!(!Mask::full().fits("•••• •• 4567"));
    assert!(Mask::partial(2).fits("•••• Z9"));
    assert!(Mask::partial(2).fits("••••••••"));
    assert!(!Mask::partial(2).fits("•••• Z-"));
    assert!(!Mask::partial(2).fits("•••• Z99"));
}

#[test]
fn cells_and_form_values_carry_the_mask() {
    let raw = json!("UA213223130000026007233566001");
    assert_eq!(Mask::partial(4).cell(&raw), Cell::masked("•••• 6001"));
    assert_eq!(Mask::partial(4).cell(&Value::Null), Cell::null());

    let form = |value: Value| {
        let form = Form::new("accounts.edit", "/_xk/form/accounts")
            .field(Field::text("iban").masked(Mask::partial(4)))
            .value("iban", value);
        serde_json::to_value(&form)
    };
    for good in [json!("•••• 6001"), json!("••••••••"), Value::Null] {
        assert!(form(good.clone()).is_ok(), "{good}");
    }
    for bad in [raw, json!("•••• 60-1"), json!("•••• •• 6001"), json!("")] {
        assert!(form(bad.clone()).is_err(), "{bad}");
    }
    let empty = Form::new("accounts.edit", "/_xk/form/accounts")
        .field(Field::text("iban").masked(Mask::partial(4)));
    assert_eq!(empty.values["iban"], Value::Null);
}

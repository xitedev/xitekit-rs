//! The spec's money vectors (`fixtures/money/canonicalize/case.json`) against `Money`.

mod support;

use serde_json::{Value, json};
use support::{read_json, spec_dir};
use xitekit_core::{ISO_4217_EDITION, Money};

#[test]
fn canonicalize_vectors() {
    let case = read_json(&spec_dir().join("fixtures/money/canonicalize/case.json"));
    assert_eq!(
        case["data"]["iso4217"], ISO_4217_EDITION,
        "the minor-unit table and the vectors use the same ISO 4217 edition"
    );
    let vectors = case["vectors"].as_array().unwrap();
    assert!(vectors.len() >= 20);
    for vector in vectors {
        let input = &vector["input"];
        let precision = input["precision"]
            .as_u64()
            .map(|p| u32::try_from(p).unwrap());
        let result = Money::canonicalize(
            input["amount"].as_str().unwrap(),
            input["currency"].as_str().unwrap(),
            precision,
        );
        match (&vector["expected"], vector["error"].as_str()) {
            (Value::Object(_), None) => {
                let money = result.unwrap_or_else(|e| panic!("{vector}: {e}"));
                let wire = json!({"amount": money.amount_string(), "currency": money.currency()});
                assert_eq!(wire, vector["expected"], "{vector}");
            }
            (_, Some(code)) => {
                let error = result.expect_err(&vector.to_string());
                assert_eq!(error.kind().code(), code, "{vector}");
            }
            _ => panic!("unexpected vector {vector}"),
        }
    }
}

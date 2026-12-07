//! D114: non-geographic phone numbers (`country: null`) on fields that opt in.

mod support;

use serde_json::{Map, Value, json};
use support::{assert_valid, read_json, spec_dir};
use xitekit_core::{
    Field, Form, NON_GEOGRAPHIC_CALLING_CODES, Phone, ResolveResponse, auth, is_non_geographic,
};

#[test]
fn values_pair_the_country_with_the_calling_code() {
    let toll_free = Phone::non_geographic("+80012345678");
    let value = serde_json::to_value(&toll_free).unwrap();
    assert_eq!(value, json!({"number": "+80012345678", "country": null}));
    assert_valid("phone", None, &value);
    assert_eq!(serde_json::from_value::<Phone>(value).unwrap(), toll_free);
    assert!(toll_free.is_non_geographic());

    let local = Phone::new("+380501234567", "UA");
    assert_valid("phone", None, &serde_json::to_value(&local).unwrap());
    assert!(!local.is_non_geographic());

    // A region with a non-geographic code, or none with a geographic one, never goes out.
    assert!(serde_json::to_value(Phone::new("+80012345678", "UA")).is_err());
    assert!(serde_json::to_value(Phone::non_geographic("+380501234567")).is_err());

    for bad in [
        json!({"number": "+80012345678", "country": "UA"}),
        json!({"number": "+380501234567", "country": null}),
        json!({"number": "+80012345678"}),
        json!({"number": "+800123456", "country": null}),
        json!({"number": "+8001234567890123", "country": null}),
        json!({"number": "+380501234567", "country": "ua"}),
        json!({"number": "0501234567", "country": "UA"}),
        json!({"number": "+380501234567", "country": "UA", "extra": 1}),
    ] {
        assert!(
            serde_json::from_value::<Phone>(bad.clone()).is_err(),
            "{bad}"
        );
    }
    // The same shape holds when written.
    for bad in [
        Phone::new("+380 50 123", "UA"),
        Phone::new("+380501234567", "ua"),
        Phone::non_geographic("+800123"),
    ] {
        assert!(serde_json::to_value(&bad).is_err(), "{bad:?}");
    }
    for code in NON_GEOGRAPHIC_CALLING_CODES {
        assert!(is_non_geographic(&format!("+{code}12345678")));
    }
    assert!(!is_non_geographic("+380501234567"));
    assert!(!is_non_geographic("80012345678"));
}

fn form(field: Field, value: Value) -> Form {
    Form::new("contacts.edit", "/_xk/form/contacts")
        .field(field)
        .value("hotline", value)
}

#[test]
fn only_an_opted_in_field_carries_a_regionless_number() {
    let regionless = json!({"number": "+80012345678", "country": null});
    let opted = Field::phone("hotline").non_geographic();
    assert_eq!(serde_json::to_value(&opted).unwrap()["nonGeographic"], true);
    assert!(serde_json::to_value(form(opted, regionless.clone())).is_ok());

    let plain = Field::phone("hotline");
    let error = serde_json::to_value(form(plain.clone(), regionless.clone()))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("non-geographic value without `nonGeographic`"),
        "{error}"
    );
    // A region pasted onto a non-geographic number is refused the same way.
    let pasted = json!({"number": "+80012345678", "country": "UA"});
    assert!(serde_json::to_value(form(plain.clone(), pasted)).is_err());
    let geographic = json!({"number": "+380501234567", "country": "UA"});
    assert!(serde_json::to_value(form(plain, geographic)).is_ok());

    assert!(serde_json::to_value(Field::text("hotline").non_geographic()).is_err());
}

#[test]
fn lists_and_stored_values() {
    let regionless = json!({"number": "+80012345678", "country": null});
    let geographic = json!({"number": "+380501234567", "country": "UA"});
    let list = json!([geographic.clone(), regionless.clone()]);
    let plain = Field::phone("hotline");
    assert!(serde_json::to_value(form(plain.clone(), list.clone())).is_err());
    assert_eq!(plain.phone_value_problem(&list), Some("non_geographic"));
    assert_eq!(plain.phone_value_problem(&geographic), None);
    assert_eq!(plain.sendable_phone_value(regionless.clone()), Value::Null);
    assert_eq!(plain.sendable_phone_value(geographic.clone()), geographic);
    let opted = Field::phone("hotline").non_geographic();
    assert_eq!(opted.phone_value_problem(&regionless), None);
    assert_eq!(opted.sendable_phone_value(regionless.clone()), regionless);

    // The read side refuses a stray value too.
    let mut sent = serde_json::to_value(form(opted, regionless)).unwrap();
    sent["fields"][0]
        .as_object_mut()
        .unwrap()
        .remove("nonGeographic");
    assert!(serde_json::from_value::<Form>(sent).is_err());
}

#[test]
fn account_forms_never_take_a_regionless_number() {
    let login = auth::login_phone(auth::phone_input(["UA".to_owned()]).non_geographic());
    let error = serde_json::to_value(&login).unwrap_err().to_string();
    assert!(error.contains("never do (D114)"), "{error}");
    let mut off = auth::phone_input(["UA".to_owned()]);
    off.non_geographic = Some(false);
    assert!(serde_json::to_value(auth::login_phone(off)).is_ok());

    let profile =
        read_json(&spec_dir().join("fixtures/auth/invalid/profile-edit-phone-non-geographic.json"));
    assert!(serde_json::from_value::<Form>(profile).is_err());
}

#[test]
fn resolve_patches_send_a_stray_regionless_number_as_null() {
    let form = Form::new("contacts.edit", "/_xk/form/contacts")
        .field(Field::phone("hotline"))
        .field(Field::phone("toll_free").non_geographic());
    let regionless = json!({"number": "+80012345678", "country": null});
    let mut values = Map::new();
    values.insert("hotline".into(), regionless.clone());
    values.insert("toll_free".into(), regionless.clone());
    let answer = ResolveResponse::for_form(&form, ["hotline", "toll_free"], values);
    assert_eq!(answer.values["hotline"], Value::Null);
    assert_eq!(answer.values["toll_free"], regionless);
    assert!(serde_json::to_value(&answer).is_ok());

    let forged = json!({"fields": [{"name": "hotline", "type": "phone"}], "values": {"hotline": regionless}});
    assert!(serde_json::from_value::<ResolveResponse>(forged).is_err());
}

//! D112: the breaking batch of 0.7.0-alpha.0, as the builders meet it.

use serde_json::json;
use xitekit_core::{Field, Page, SharedProps, Table, auth};

#[test]
fn current_password_sends_its_autocomplete_token() {
    let field = Field::password("current_password");
    assert_eq!(field.autocomplete.as_deref(), Some("current-password"));
    assert!(serde_json::to_value(&field).is_ok());
    for token in [None, Some("off")] {
        let mut field = Field::password("current_password");
        field.autocomplete = token.map(str::to_owned);
        assert!(serde_json::to_value(&field).is_err(), "{token:?}");
    }
    // Not a password input: no token needed.
    assert!(serde_json::to_value(Field::text("current_password")).is_ok());
}

#[test]
fn two_factor_inputs_send_their_autocomplete_tokens() {
    assert!(serde_json::to_value(auth::two_factor()).is_ok());
    let mut form = auth::two_factor();
    form.fields
        .iter_mut()
        .find(|field| field.name == "recovery_code")
        .expect("a recovery code")
        .autocomplete = Some("one-time-code".into());
    assert!(serde_json::to_value(&form).is_err());
    let mut form = auth::two_factor();
    form.fields
        .iter_mut()
        .find(|field| field.name == "code")
        .expect("a code")
        .autocomplete = None;
    assert!(serde_json::to_value(&form).is_err());
}

#[test]
fn a_one_time_input_is_no_dependency_source() {
    let mut extra = Field::text("device").label("Device");
    extra.depends_on = Some(vec!["code".into()]);
    let form = auth::two_factor().field(extra);
    let error = serde_json::to_value(&form).unwrap_err().to_string();
    assert!(error.contains("one-time"), "{error}");
}

#[test]
fn tag_suggestions_are_unique_non_empty_and_short() {
    let ok = Field::tags("labels").suggestions(["red", "blue"]);
    assert!(serde_json::to_value(&ok).is_ok());
    for bad in [
        vec!["red".to_owned(), "red".to_owned()],
        vec![String::new()],
        vec!["x".repeat(256)],
    ] {
        let field = Field::tags("labels").suggestions(bad);
        assert!(serde_json::to_value(&field).is_err());
    }
}

#[test]
fn a_page_row_labels_a_preset_field_only_on_its_page() {
    let form = auth::login().field(Field::text("company_code").required());
    assert!(
        serde_json::to_value(&form).is_err(),
        "a bare form has no rows"
    );
    let mut shared = SharedProps::guest("en");
    shared
        .i18n
        .insert("auth.field.company_code".into(), "Company code".into());
    let page = Page::form(form.clone()).shared(shared);
    let props = serde_json::to_value(&page).expect("labelled by the page's row");
    let read: Page = serde_json::from_value(props.clone()).expect("read back");
    assert_eq!(serde_json::to_value(&read).unwrap(), props);
    assert!(serde_json::to_value(Page::form(form).shared(SharedProps::guest("en"))).is_err());
}

#[test]
fn tables_no_longer_carry_create_or_edit_forms() {
    let table =
        serde_json::to_value(Table::new("items").column(xitekit_core::Column::text("name")))
            .unwrap();
    for key in ["createForm", "editForm"] {
        let mut sent = table.clone();
        sent[key] = json!({"form": "items"});
        assert!(serde_json::from_value::<Table>(sent).is_err(), "{key}");
    }
}

//! D112: the breaking batch of 0.7.0-alpha.0, as the builders meet it.

use serde_json::json;
use xitekit_core::{Field, Page, SharedProps, Table, auth};

#[test]
fn current_password_sends_its_autocomplete_token() {
    let field = Field::password("current_password");
    assert_eq!(field.autocomplete.as_deref(), Some("current-password"));
    assert!(serde_json::to_value(&field).is_ok());
    assert!(serde_json::to_value(auth::profile_password()).is_ok());
    for token in [None, Some("off")] {
        let mut form = auth::profile_password();
        form.fields
            .iter_mut()
            .find(|field| field.name == "current_password")
            .expect("a current password")
            .autocomplete = token.map(str::to_owned);
        assert!(serde_json::to_value(&form).is_err(), "{token:?}");
        // A bare field (as in a `/resolve` answer) is not checked.
        let mut field = Field::password("current_password");
        field.autocomplete = token.map(str::to_owned);
        assert!(serde_json::to_value(&field).is_ok(), "{token:?}");
    }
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

#[test]
fn a_blank_page_row_labels_nothing() {
    let form = auth::login().field(Field::text("company_code").required());
    let mut shared = SharedProps::guest("en");
    shared
        .i18n
        .insert("auth.field.company_code".into(), " ".into());
    assert!(serde_json::to_value(Page::form(form).shared(shared)).is_err());
}

#[test]
fn a_page_without_shared_props_needs_labels_and_leaves_no_state() {
    let form = auth::login().field(Field::text("company_code").required());
    // The adapter's path: `xk` comes from the middleware, so the page has no rows.
    assert!(serde_json::to_value(Page::form(form.clone())).is_err());
    // A failed page leaves nothing behind: the bare form is still checked.
    assert!(serde_json::to_value(&form).is_err());
}

#[test]
fn command_fields_are_checked_when_read() {
    let with = |fields: serde_json::Value| {
        json!({
            "key": "publish", "scope": "bulk", "kind": "action", "title": "Publish",
            "fields": fields,
        })
    };
    let ok = with(json!([
        {"type": "text", "inputType": "password", "name": "current_password",
         "autocomplete": "current-password", "label": "Password", "trim": false},
    ]));
    assert!(serde_json::from_value::<xitekit_core::Command>(ok).is_ok());
    let no_token = with(json!([
        {"type": "text", "inputType": "password", "name": "current_password",
         "label": "Password", "trim": false},
    ]));
    assert!(serde_json::from_value::<xitekit_core::Command>(no_token).is_err());
    let depends = with(json!([
        {"type": "text", "inputType": "password", "name": "current_password",
         "autocomplete": "current-password", "label": "Password", "trim": false},
        {"type": "datetime", "name": "publish_at", "dependsOn": ["current_password"]},
    ]));
    assert!(serde_json::from_value::<xitekit_core::Command>(depends).is_err());
}

#[test]
fn a_stack_has_no_cell_name_of_its_own() {
    let table = Table::new("orders").column(xitekit_core::Column::stack(
        "customer",
        [xitekit_core::Column::text("customer")],
    ));
    assert!(serde_json::to_value(&table).is_ok());
}

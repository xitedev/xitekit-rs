//! XIT-154: secrets never reach the client. Names that look like secrets are refused unmasked
//! in columns, detail items, filters, search keys and form values; secret fields are never a
//! `dependsOn` target; `Secret` never serializes.

use serde_json::{Value, json};
use xitekit_core::{
    Cell, Column, Detail, DetailItem, DetailSection, Field, Filter, Form, Mask, Page, SearchSpec,
    Secret, Table, auth,
};

fn sent<T: serde::Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| error.to_string())
}

fn table() -> Table {
    Table::new("keys")
        .endpoint("/_xk/table/keys")
        .column(Column::text("name"))
}

fn form() -> Form {
    Form::new("admin.keys.edit", "/_xk/form/keys")
}

#[test]
fn an_unmasked_secret_column_is_refused() {
    let error = sent(&table().column(Column::text("api_key"))).unwrap_err();
    assert!(
        error.contains("column `api_key` looks like a secret"),
        "{error}"
    );

    sent(&table().column(Column::text("api_key").masked(Mask::phone(4)))).unwrap();
    sent(&table().column(Column::text("token_count").not_secret())).unwrap();
    // A hidden column is absent, so nothing is refused.
    sent(&table().column(Column::text("api_key").visible_if(false))).unwrap();
}

#[test]
fn a_secret_filter_or_search_key_is_refused() {
    let error = sent(&table().filter(Filter::text("accessToken"))).unwrap_err();
    assert!(error.contains("filter `accessToken`"), "{error}");
    sent(&table().filter(Filter::text("token_count").not_secret())).unwrap();

    let error = sent(&table().search(SearchSpec::fields(["name", "client_secret"]))).unwrap_err();
    assert!(error.contains("search key `client_secret`"), "{error}");
    sent(
        &table()
            .column(Column::text("token_count").not_secret())
            .search(SearchSpec::fields(["name", "token_count"])),
    )
    .unwrap();
}

#[test]
fn a_detail_item_shows_a_secret_only_masked() {
    let detail = |item: DetailItem| {
        Detail::new("admin.keys.show", "Key", "/_xk/keys/1", 1)
            .section(DetailSection::new("main").item(item))
    };
    let error = sent(&detail(DetailItem::new(
        "webhook_secret",
        "Secret",
        Cell::new("whsec_example"),
    )))
    .unwrap_err();
    assert!(error.contains("detail item `webhook_secret`"), "{error}");

    sent(&detail(DetailItem::new(
        "webhook_secret",
        "Secret",
        Cell::masked("••••"),
    )))
    .unwrap();
    sent(&detail(DetailItem::new(
        "webhook_secret",
        "Secret",
        Cell::null(),
    )))
    .unwrap();
    sent(&detail(
        DetailItem::new("token_count", "Tokens", Cell::new(3)).not_secret(),
    ))
    .unwrap();
}

#[test]
fn a_form_never_sends_a_secret_value() {
    let error = sent(
        &form()
            .field(Field::text("api_key"))
            .value("api_key", "sk_example"),
    )
    .unwrap_err();
    assert!(
        error.contains("value `api_key` looks like a secret"),
        "{error}"
    );
    // A value without a field is checked by its name.
    let error = sent(
        &form()
            .field(Field::text("name"))
            .value("refresh_token", "x"),
    )
    .unwrap_err();
    assert!(error.contains("`refresh_token`"), "{error}");

    // Empty, masked or cleared values pass.
    sent(&form().field(Field::text("api_key"))).unwrap();
    sent(&form().field(Field::text("api_key")).value("api_key", "")).unwrap();
    sent(
        &form()
            .field(Field::text("api_key").masked(Mask::phone(4)))
            .value("api_key", "•••• 1234"),
    )
    .unwrap();
    sent(
        &form()
            .field(Field::text("token_count").not_secret())
            .value("token_count", "3"),
    )
    .unwrap();
}

#[test]
fn the_reset_token_of_the_auth_preset_passes() {
    let page = Page::form(auth::reset("from-the-link", "user@example.test"));
    sent(&page).unwrap();
}

#[test]
fn a_secret_field_is_never_a_dependency() {
    let dependent = |target: &str| {
        let mut field = Field::async_select("region", "regions");
        field.depends_on = Some(vec![target.to_owned()]);
        field
    };
    let cases = [
        ("password", Field::password("password")),
        ("pin", Field::text("pin").masked(Mask::phone(2))),
        ("iban", {
            let mut field = Field::text("iban");
            field.sensitive = Some(true);
            field
        }),
        ("api_key", Field::text("api_key")),
    ];
    for (name, target) in cases {
        let error = sent(&form().field(target).field(dependent(name))).unwrap_err();
        assert!(error.contains(&format!("depends on `{name}`")), "{error}");
    }
    sent(
        &form()
            .field(Field::text("country"))
            .field(dependent("country")),
    )
    .unwrap();
    // A hidden target is stripped from `dependsOn`, so it is never sent.
    sent(
        &form()
            .field(Field::password("password").visible_if(false))
            .field(dependent("password")),
    )
    .unwrap();
}

#[test]
fn a_secret_inside_a_page_fails_the_render() {
    #[derive(serde::Serialize)]
    struct Row {
        name: &'static str,
        key: Secret<String>,
    }
    let row = Row {
        name: "gateway",
        key: Secret::new("sk_example".into()),
    };
    let error = sent(&row).unwrap_err();
    assert!(error.contains("`Secret` is never serialized"), "{error}");
    assert_eq!(sent(&json!({"name": row.name})).unwrap()["name"], "gateway");
}

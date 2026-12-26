//! XIT-154: secrets never reach the client. Names that look like secrets are refused unmasked
//! in columns, detail items, filters, search keys and form values; secret fields are never a
//! `dependsOn` target; `Secret` never serializes.

use serde_json::{Value, json};
use xitekit_core::{
    Cell, Column, Command, CommandKind, CommandScope, Detail, DetailItem, DetailSection, Field,
    Filter, Form, FormRef, Mask, Page, SearchSpec, Secret, Table, auth,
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
            .field(Field::text("api_key").masked(Mask::full()))
            .value("api_key", "••••••••"),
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
        ("pin", Field::text("pin").masked(Mask::full())),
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
fn a_secret_inside_any_serialized_value_fails() {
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

#[test]
fn a_secret_stack_child_or_sort_key_is_refused() {
    let stack = Column::stack("owner", [Column::text("name"), Column::text("api_token")]);
    let error = sent(&Table::new("keys").endpoint("/_xk/table/keys").column(stack)).unwrap_err();
    assert!(error.contains("column `api_token`"), "{error}");

    let error = sent(&table().column(Column::text("owner").sortable_by("api_key"))).unwrap_err();
    assert!(error.contains("sort key `api_key`"), "{error}");
    let error = sent(&table().sort("-stripe_key", ["name"])).unwrap_err();
    assert!(error.contains("sort key `stripe_key`"), "{error}");
    sent(
        &table()
            .column(Column::text("token_count").not_secret().sortable())
            .sort("-token_count", ["token_count"]),
    )
    .unwrap();
}

#[test]
fn a_detail_item_with_a_secret_name_carries_nothing_but_a_mask() {
    let detail = |cell: Cell| {
        Detail::new("admin.keys.show", "Key", "/_xk/keys/1", 1)
            .section(DetailSection::new("main").item(DetailItem::new("api_key", "Key", cell)))
    };
    let error = sent(&detail(Cell::null().href("/keys/sk_example"))).unwrap_err();
    assert!(error.contains("detail item `api_key`"), "{error}");
}

#[test]
fn nested_form_values_are_checked_too() {
    let settings = json!({"region": "eu", "gateway": {"api_key": "sk_example"}});
    let error = sent(
        &form()
            .field(Field::key_value("settings"))
            .value("settings", settings),
    )
    .unwrap_err();
    assert!(
        error.contains("value `settings.gateway.api_key`"),
        "{error}"
    );
    sent(
        &form()
            .field(Field::key_value("settings"))
            .value("settings", json!({"region": "eu", "api_key": ""})),
    )
    .unwrap();
}

#[test]
fn command_fields_never_depend_on_a_secret() {
    let mut region = Field::async_select("region", "regions");
    region.depends_on = Some(vec!["password".into()]);
    let command = Command::new("rotate", CommandScope::Global, CommandKind::Action)
        .icon("i-lucide-circle")
        .title("Rotate")
        .fields([Field::password("password"), region]);
    let error = sent(&command).unwrap_err();
    assert!(error.contains("depends on `password`"), "{error}");
}

#[test]
fn a_secret_fill_key_is_refused() {
    let mut reference = FormRef::new("keys.create");
    reference.fill = Some([("api_key".to_owned(), json!("sk_example"))].into());
    let error = sent(&reference).unwrap_err();
    assert!(error.contains("form fill key `api_key`"), "{error}");
    reference.fill = Some([("name".to_owned(), json!("$q"))].into());
    sent(&reference).unwrap();
}

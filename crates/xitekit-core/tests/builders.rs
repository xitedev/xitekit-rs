//! Builder output -> JSON -> validated against the vendored schemas.

mod support;

use rust_decimal::Decimal;
use serde_json::{Value, json};
use support::{assert_valid, read_json, spec_dir};
use xitekit_core::{
    Badge, Breadcrumb, Cell, Column, Command, Currency, Field, Form, FormRef, Layout, Menu,
    MenuDivider, MenuGroup, MenuItem, MenuMethod, Money, Page, PageSchema, Row, SearchSpec,
    SelectOption, SharedProps, SharedUser, Table, TableData, TableMeta, TextFormat, Toast,
    ToastType, auth, forbidden, not_found, validation_error,
};

fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("serializes")
}

fn fixture(rel: &str) -> Value {
    read_json(&spec_dir().join("fixtures").join(rel))
}

#[test]
fn login_preset_is_the_spec_fixture() {
    let login = to_json(&auth::login());
    assert_eq!(login, fixture("auth/valid/login.json"));
    assert_valid("auth", None, &login);
    assert_valid("form", None, &login);
}

#[test]
fn profile_password_preset_is_the_spec_fixture() {
    let form = to_json(&auth::profile_password());
    assert_eq!(form, fixture("auth/valid/profile-password.json"));
    assert_valid("auth", None, &form);
}

#[test]
fn other_presets_follow_the_preset_rules() {
    for form in [
        auth::forgot(),
        auth::reset("t0ken-0123456789", "demo@example.com"),
        auth::profile_edit("Demo Admin", "admin@example.test"),
    ] {
        let json = to_json(&form);
        assert_valid("auth", None, &json);
        assert_valid("form", None, &json);
        assert_eq!(json["mode"], "page");
        assert!(json["endpoint"].as_str().unwrap().starts_with("/_xk/"));
    }
}

#[test]
fn auth_response_and_error_bodies_validate() {
    assert_valid(
        "auth",
        Some("response"),
        &to_json(&auth::AuthResponse::redirect("/dashboard").message("Welcome back.")),
    );
    assert_valid("common", Some("errorBody"), &to_json(&forbidden()));
    assert_valid("common", Some("errorBody"), &to_json(&not_found()));
    let invalid = validation_error("email", "These credentials do not match our records.");
    let json = to_json(&invalid);
    assert_valid("validation-error", None, &json);
    assert_eq!(
        json["errors"]["email"][0],
        "These credentials do not match our records."
    );
}

#[test]
fn general_form_builder_validates() {
    let form = Form::new("public.contact", "/_xk/form/public.contact")
        .title("Contact")
        .field(
            Field::email("email")
                .label("Email")
                .autocomplete("email")
                .required(),
        )
        .field(Field::textarea("message").rows(6))
        .field(
            Field::checkbox_group(
                "channels",
                [
                    SelectOption::new("email", "Email"),
                    SelectOption::new("sms", "SMS"),
                ],
            )
            .multiple(),
        )
        .field(
            Field::radio(
                "plan",
                [
                    SelectOption::new("basic", "Basic"),
                    SelectOption::new("pro", "Pro").disabled(),
                ],
            )
            .inline(),
        )
        .field(Field::select(
            "country",
            [SelectOption::new("UA", "Ukraine")],
        ))
        .field(
            Field::password("secret")
                .autocomplete("new-password")
                .confirmation(),
        )
        .can("save", true);
    let json = to_json(&form);
    assert_valid("form", None, &json);
    assert_eq!(
        json["values"],
        json!({"channels": [], "country": null, "email": "", "message": "", "plan": null, "secret": ""})
    );
}

#[test]
fn hidden_fields_and_their_values_are_absent() {
    let form = Form::new("admin.items.edit", "/_xk/form/admin.items.edit")
        .field(Field::text("name").required())
        .field(Field::text("cost").can("admin.items.cost"))
        .field(Field::text("note").visible_if(false))
        .field(
            Field::text("code")
                .readonly_unless(false)
                .disabled_unless(false),
        )
        .value("cost", "12.00")
        .authorize(&|permission: &str| permission == "admin.items.view");
    let json = to_json(&form);
    assert_valid("form", None, &json);
    let names: Vec<&str> = json["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["name", "code"]);
    assert_eq!(json["values"], json!({"code": "", "name": ""}));
    assert_eq!(json["fields"][1]["readonly"], true);
    assert_eq!(json["fields"][1]["disabled"], true);
}

#[test]
fn unresolved_permissions_fail_closed() {
    let menu =
        Menu::new().item(MenuItem::new("items", "Items", "/admin/items").can("admin.items.manage"));
    let error = serde_json::to_value(&menu).unwrap_err().to_string();
    assert!(error.contains("admin.items.manage"), "{error}");

    let page = Page::form(Form::new("x", "/_xk/form/x").field(Field::text("a").can("p")));
    assert!(page.to_props().is_err());
}

fn demo_menu() -> Menu {
    Menu::new()
        .item(MenuItem::new("dashboard", "Dashboard", "/dashboard").icon("i-heroicons-home"))
        .group(
            MenuGroup::new("catalog", "Catalog")
                .icon("i-heroicons-tag")
                .entry(
                    MenuItem::new("catalog.items", "Items", "/admin/items")
                        .badge(Badge::new("3").color("primary")),
                )
                .entry(MenuDivider::new("catalog.divider"))
                .entry(
                    MenuItem::new("catalog.tenants", "Tenants", "/admin/tenants")
                        .can("admin.tenants.manage"),
                ),
        )
        .group(
            MenuGroup::new("admin", "Admin").entry(
                MenuItem::new("admin.settings", "Settings", "/admin/settings")
                    .can("admin.settings.manage"),
            ),
        )
        .item(MenuItem::new("logout", "Sign out", auth::LOGOUT).method(MenuMethod::Post))
}

#[test]
fn menu_filters_by_permission() {
    let menu = demo_menu()
        .activate("/admin/items")
        .authorize(&["admin.items.manage"][..]);
    let json = to_json(&menu);
    assert_valid("menu", None, &json);
    let ids: Vec<&str> = json
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .collect();
    // The `admin` group lost its only item, so it is gone; `catalog` keeps the visible ones.
    assert_eq!(ids, ["dashboard", "catalog", "logout"]);
    let children: Vec<&str> = json[1]["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .collect();
    assert_eq!(children, ["catalog.items", "catalog.divider"]);
    assert_eq!(json[1]["active"], true);
    assert_eq!(json[0]["active"], false);
}

#[test]
fn shared_props_validate() {
    let guest = to_json(&SharedProps::guest("en"));
    assert_valid("shared-props", None, &guest);
    assert_eq!(guest["user"], Value::Null);

    let app = SharedProps::app(
        "en",
        SharedUser::new(1, "Demo Admin").email("admin@example.test"),
        demo_menu().authorize(&["admin.tenants.manage"][..]),
    )
    .layout(Layout::app().brand("Demo Admin", "/dashboard"))
    .toast(Toast::new("t-1", ToastType::Success, "Welcome back.").timeout(Some(4000)))
    .toast(
        Toast::new("t-2", ToastType::Warning, "Read only.")
            .description("Ask an admin for access.")
            .timeout(None),
    );
    let json = to_json(&app);
    assert_valid("shared-props", None, &json);
    assert_eq!(json["notify"][1]["timeout"], serde_json::Value::Null);
}

fn demo_table() -> Table {
    Table::new("admin.items")
        .title("Items")
        .column(
            Column::formatted("id", TextFormat::Id)
                .title("ID")
                .sortable()
                .width(1),
        )
        .column(
            Column::text("name")
                .title("Name")
                .sortable()
                .class("font-bold"),
        )
        .column(Column::badge("status").title("Status"))
        .column(
            Column::formatted("price", TextFormat::Money)
                .title("Price")
                .sortable_by("price_amount"),
        )
        .column(
            Column::formatted("cost", TextFormat::Money)
                .title("Cost")
                .can("admin.items.cost"),
        )
        .column(Column::actions("actions"))
        .search(SearchSpec::fields(["name"]).placeholder("Search"))
        .sort("-id", ["id", "name", "price_amount"])
        .per_page(25)
        .command(Command::link("create", "Create", "/admin/items/create").can("admin.items.manage"))
        .command(
            Command::row_modal("edit", "Edit", FormRef::new("admin.items.edit-form"))
                .icon("heroicon-o-pencil")
                .can("admin.items.manage"),
        )
        .command(
            Command::row_action("archive", "Archive")
                .confirm("Archive this item?")
                .can("admin.items.manage"),
        )
        .breadcrumbs([
            Breadcrumb::link("Home", "/dashboard"),
            Breadcrumb::new("Items"),
        ])
}

fn demo_data(table: &Table) -> TableData {
    let price = Money::new(Decimal::new(1250, 2), Currency::UAH);
    let rows = vec![
        Row::new(1)
            .cell("id", Cell::new(1))
            .cell("name", Cell::new("Alpha Widget"))
            .cell(
                "status",
                Cell::new("active").text("Active").color("success"),
            )
            .cell("price", Cell::money(price, "12,50 ₴"))
            .buttons(table.row_button_keys()),
        Row::new(2)
            .cell("id", Cell::new(2))
            .cell("name", Cell::null())
            .cell("status", Cell::new("draft").text("Draft").color("gray"))
            .cell(
                "price",
                Cell::money(Money::parse("0.00", "UAH").unwrap(), "0,00 ₴"),
            )
            .buttons(table.row_button_keys()),
    ];
    TableData::new(rows, TableMeta::paginate(1, 25, 2).sort("-id"))
}

#[test]
fn table_and_data_validate_with_and_without_permission() {
    for (permissions, columns, globals, rows) in [
        (&["admin.items.manage", "admin.items.cost"][..], 6, 1, 2),
        (&[][..], 5, 0, 0),
    ] {
        let table = demo_table().authorize(permissions);
        let json = to_json(&table);
        assert_valid("table", None, &json);
        assert_eq!(json["columns"].as_array().unwrap().len(), columns);
        assert_eq!(json["buttons"]["global"].as_array().unwrap().len(), globals);
        assert_eq!(json["buttons"]["row"].as_array().unwrap().len(), rows);
        let data = to_json(&demo_data(&table));
        assert_valid("table-data", None, &data);
        assert_eq!(data["rows"][0]["buttons"].as_array().unwrap().len(), rows);
    }
}

#[test]
fn table_page_props() {
    let table = demo_table().authorize(&["admin.items.manage"][..]);
    let data = demo_data(&table);
    let page = Page::table(table, data);
    let props = page.to_props().unwrap();
    assert_eq!(page.component(), "Xitekit");
    assert_valid("table", None, &props["schema"]);
    assert_valid("table-data", None, &props["table"]);
    let back: Page = serde_json::from_value(Value::Object(props.clone())).unwrap();
    assert!(matches!(back.schema, PageSchema::Table(_)));
    assert_eq!(to_json(&back), Value::Object(props));

    let login = Page::form(auth::login()).to_props().unwrap();
    assert_valid("auth", None, &login["schema"]);
    assert!(!login.contains_key("table"));
}

#[test]
fn page_inside_the_envelope_validates() {
    let props = Page::form(auth::login()).to_props().unwrap();
    let envelope = json!({"component": "Xitekit", "props": props, "url": "/login", "version": ""});
    assert_valid("envelope", None, &envelope);
}

#[cfg(feature = "provisional-dashboard")]
#[test]
fn provisional_dashboard_shape() {
    use xitekit_core::provisional::dashboard::{Dashboard, Widget};

    let dashboard = Dashboard::new("dashboard")
        .title("Dashboard")
        .widget(
            Widget::stat("Items", 2_i64)
                .icon("i-heroicons-cube")
                .href("/admin/items"),
        )
        .widget(
            Widget::stat(
                "Revenue",
                Money::new(Decimal::new(125_000, 2), Currency::UAH),
            )
            .delta(Decimal::new(125, 1), "up", "positive"),
        )
        .widget(Widget::stat("Tenants", 7_i64).can("admin.tenants.manage"))
        .widget(Widget::table(demo_table()))
        .authorize(&["admin.items.manage"][..]);
    let json = to_json(&dashboard);
    assert_eq!(json["kind"], "dashboard");
    let widgets = json["widgets"].as_array().unwrap();
    assert_eq!(widgets.len(), 3);
    assert_eq!(
        widgets[0],
        json!({"type": "stat", "label": "Items", "value": 2, "icon": "i-heroicons-cube", "href": "/admin/items"})
    );
    assert_eq!(
        widgets[1]["value"],
        json!({"amount": "1250.00", "currency": "UAH"})
    );
    assert_eq!(
        widgets[1]["delta"],
        json!({"value": "12.5", "direction": "up", "tone": "positive"})
    );
    assert_eq!(widgets[2]["type"], "table");
    // The embedded table is a spec table schema.
    assert_valid("table", None, &widgets[2]["table"]);
    let page = Page::dashboard(dashboard).to_props().unwrap();
    assert_eq!(page["schema"]["kind"], "dashboard");
}

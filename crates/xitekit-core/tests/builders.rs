//! Builder output -> JSON -> validated against the vendored schemas.

mod support;

use rust_decimal::Decimal;
use serde_json::{Value, json};
use support::{assert_valid, read_json, spec_dir};
use xitekit_core::number::MAX_SAFE_INTEGER;
use xitekit_core::{
    Badge, Breadcrumb, Cell, Column, Command, Currency, Field, Form, FormRef, Layout, Menu,
    MenuDivider, MenuGroup, MenuItem, MenuMethod, Money, Page, PageSchema, Row, SearchSpec,
    SelectOption, SharedProps, SharedUser, Table, TableData, TableMeta, TextFormat, Toast,
    ToastType, auth, forbidden, not_found, validation_error,
};
use xitekit_core::{Dashboard, Direction, StatDelta, TableWidgetResponse, Tone, Widget};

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
fn other_presets_are_the_spec_fixtures() {
    for (form, rel) in [
        (auth::forgot(), "auth/valid/forgot.json"),
        (
            auth::reset("example-reset-token", "user@example.com"),
            "auth/valid/reset.json",
        ),
        (
            auth::profile_edit("Example User", "user@example.com"),
            "auth/valid/profile-edit.json",
        ),
    ] {
        let json = to_json(&form);
        assert_eq!(json, fixture(rel), "{rel}");
        assert_valid("auth", None, &json);
        assert_valid("form", None, &json);
    }
}

#[test]
fn auth_presets_force_the_auth_layout() {
    let app = SharedProps::app(
        "en",
        SharedUser::new(1, "Demo Admin"),
        Menu::new().item(MenuItem::new("dashboard", "Dashboard", "/dashboard")),
    )
    .layout(Layout::app());
    for page in [
        Page::form(auth::login()),
        Page::form(auth::forgot()),
        Page::form(auth::reset("t", "")),
    ] {
        assert_eq!(page.layout(), Some(Layout::auth()));
        let shared = to_json(&SharedProps::guest("en").for_page(&page));
        assert_eq!(shared["layout"], json!({"kind": "auth"}));
        assert_valid("shared-props", None, &shared);
        // A layout set by the app is overridden too.
        assert_eq!(
            to_json(&app.clone().for_page(&page))["layout"]["kind"],
            "auth"
        );
    }
    let profile = Page::form(auth::profile_password());
    assert_eq!(profile.layout(), None);
    assert_eq!(to_json(&app.for_page(&profile))["layout"]["kind"], "app");
    assert_valid(
        "layout",
        None,
        &to_json(&Layout::auth().brand("Admin", "/")),
    );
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
    let price = Money::new(Decimal::new(1250, 2), Currency::UAH).unwrap();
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

fn recent_orders() -> (Table, TableData) {
    let table = Table::new("admin.dashboard.recent-orders")
        .title("Recent orders")
        .column(Column::formatted("id", TextFormat::Id).title("ID"))
        .column(Column::text("number").title("Number"))
        .column(Column::badge("status").title("Status"))
        .column(Column::formatted("total", TextFormat::Money).title("Total"))
        .per_page(5);
    let order = |id: i64, status: &str, text: &str, color: &str, total: &str, shown: &str| {
        Row::new(id)
            .cell("id", Cell::new(id))
            .cell("number", Cell::new(format!("ORD-{id:04}")))
            .cell("status", Cell::new(status).text(text).color(color))
            .cell(
                "total",
                Cell::money(Money::parse(total, "USD").unwrap(), shown),
            )
    };
    let data = TableData::new(
        vec![
            order(42, "paid", "Paid", "success", "120.00", "$120.00"),
            order(41, "pending", "Pending", "warning", "75.50", "$75.50"),
        ],
        TableMeta::paginate(1, 5, 2).sort("-id"),
    );
    (table, data)
}

#[test]
fn dashboard_builder_is_the_spec_overview_fixture() {
    let (table, data) = recent_orders();
    let revenue = Money::new(Decimal::new(1_025_000, 2), Currency::USD).unwrap();
    let dashboard = Dashboard::new("admin.dashboard")
        .title("Dashboard")
        .description("Key figures for the last 30 days.")
        .grid(12)
        .widget(Widget::stat("orders-today", "Orders today", 128).span(3))
        .widget(
            Widget::stat("conversion", "Conversion rate", Decimal::new(375, 2))
                .delta(
                    StatDelta::up(Decimal::new(125, 1))
                        .tone(Tone::Success)
                        .percent(),
                )
                .span(3),
        )
        .widget(
            Widget::stat("revenue", "Revenue", revenue)
                .delta(StatDelta::down(Decimal::new(43_000, 2)).tone(Tone::Danger))
                .span(3),
        )
        .widget(
            Widget::stat("active-customers", "Active customers", 2048)
                .delta(StatDelta::flat(Decimal::ZERO).percent())
                .span(3),
        )
        .widget(
            Widget::stat("open-tickets", "Open tickets", 7)
                .delta(StatDelta::up(Decimal::TWO).tone(Tone::Warning))
                .href("/admin/tickets?filter[status]=open")
                .icon("i-heroicons-lifebuoy")
                .span(4),
        )
        .widget(
            Widget::table("recent-orders", table, data)
                .title("Recent orders")
                .span(8),
        );
    let json = to_json(&dashboard);
    assert_eq!(json, fixture("dashboard/valid/overview.json"));
    assert_valid("dashboard", None, &json);

    let page = Page::dashboard(dashboard).to_props().unwrap();
    assert_eq!(page["schema"]["kind"], "dashboard");
    assert!(
        page.get("table").is_none(),
        "widget data stays in the schema"
    );
}

#[test]
fn lazy_table_widget_and_its_response() {
    let dashboard = Dashboard::new("admin.dashboard").widget(
        Widget::lazy_table(
            "top-products",
            "/_xk/dashboard/admin.dashboard/widgets/top-products",
        )
        .title("Top products")
        .span(6),
    );
    let json = to_json(&dashboard);
    assert_valid("dashboard", None, &json);
    assert_eq!(
        json["widgets"][0],
        json!({"type": "table", "id": "top-products", "title": "Top products", "span": 6,
               "url": "/_xk/dashboard/admin.dashboard/widgets/top-products"})
    );

    let (table, data) = recent_orders();
    let response = to_json(&TableWidgetResponse { table, data });
    assert_eq!(
        response,
        fixture("dashboard/defs/tableWidgetResponse/valid/recent-orders.json")
    );
    assert_valid("dashboard", Some("tableWidgetResponse"), &response);
}

#[test]
fn dashboard_widgets_are_gated_like_other_entries() {
    let (table, data) = recent_orders();
    let build = || {
        Dashboard::new("admin.dashboard")
            .widget(Widget::stat("orders", "Orders", 3))
            .widget(Widget::stat("margin", "Margin", Decimal::new(1, 1)).can("admin.finance.view"))
            .widget(Widget::stat("hidden", "Hidden", 0).visible_if(false))
            .widget(
                Widget::table("recent-orders", table.clone(), data.clone())
                    .can("admin.orders.view"),
            )
    };
    // Unresolved permissions fail instead of leaking.
    assert!(serde_json::to_value(build()).is_err());

    let viewer = to_json(&build().authorize(&["admin.orders.view"][..]));
    let ids: Vec<_> = viewer["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["orders", "recent-orders"]);
    assert_valid("dashboard", None, &viewer);

    // Nothing visible is an empty dashboard, not an error.
    let none: &[&str] = &[];
    let empty = Dashboard::new("admin.dashboard")
        .widget(Widget::stat("margin", "Margin", 1).can("admin.finance.view"))
        .authorize(none);
    let json = to_json(&empty);
    assert_eq!(json["widgets"], json!([]));
    assert_valid("dashboard", None, &json);
}

#[test]
fn dashboard_rules_fail_serialization() {
    let dup = Dashboard::new("d")
        .widget(Widget::stat("a", "A", 1))
        .widget(Widget::stat("a", "B", 2));
    assert!(serde_json::to_value(&dup).is_err());

    // A hidden duplicate is not sent, so it does not count.
    let hidden_dup = Dashboard::new("d")
        .widget(Widget::stat("a", "A", 1))
        .widget(Widget::stat("a", "B", 2).visible_if(false));
    assert_valid("dashboard", None, &to_json(&hidden_dup));

    let (table, data) = recent_orders();
    let dup_table = Dashboard::new("d")
        .widget(Widget::table("one", table.clone(), data.clone()))
        .widget(Widget::table("two", table, data));
    assert!(serde_json::to_value(&dup_table).is_err());

    for bad in [
        Dashboard::new("d").widget(Widget::lazy_table("w", "/api/widgets/w")),
        Dashboard::new("d").widget(Widget::lazy_table("w", "/_xk/w?x=1")),
        Dashboard::new("d").widget(Widget::lazy_table("w", "https://example.com/_xk/w")),
        Dashboard::new("d").widget(Widget::stat("w", "W", 1).span(0)),
        Dashboard::new("d").widget(Widget::stat("w", "W", 1).span(13)),
        Dashboard::new("d").grid(13),
        Dashboard::new("d").widget(
            Widget::stat("w", "W", 1).delta(StatDelta::new(Decimal::NEGATIVE_ONE, Direction::Up)),
        ),
    ] {
        assert!(serde_json::to_value(&bad).is_err(), "{bad:?}");
    }
}

#[test]
fn stat_deltas_and_values() {
    let delta = StatDelta::change(Decimal::new(-430, 0)).tone(Tone::Danger);
    assert_eq!(
        to_json(&delta),
        json!({"value": "430", "direction": "down", "tone": "danger"})
    );
    assert_eq!(StatDelta::change(Decimal::ZERO).direction, Direction::Flat);
    assert_eq!(StatDelta::change(Decimal::ONE).direction, Direction::Up);

    let big = Dashboard::new("d")
        .widget(Widget::stat("max", "Max", MAX_SAFE_INTEGER))
        .widget(Widget::stat("over", "Over", MAX_SAFE_INTEGER + 1))
        .widget(Widget::stat("u", "U", u64::MAX));
    let json = to_json(&big);
    assert_eq!(json["widgets"][0]["value"], json!(MAX_SAFE_INTEGER));
    assert_eq!(json["widgets"][1]["value"], "9007199254740992");
    assert_eq!(json["widgets"][2]["value"], u64::MAX.to_string());
    assert_valid("dashboard", None, &json);
}

#[test]
fn only_safe_integers_reach_the_wire() {
    // Typed values: large integers and decimals become strings.
    let row = Row::new(u64::MAX)
        .cell("big", Cell::new(i64::MIN))
        .cell("ratio", Cell::new(Decimal::new(15, 1)))
        .cell("count", Cell::new(42_u32));
    let json = to_json(&row);
    assert_eq!(json["key"], u64::MAX.to_string());
    assert_eq!(json["cells"]["big"]["v"], i64::MIN.to_string());
    assert_eq!(json["cells"]["ratio"]["v"], "1.5");
    assert_eq!(json["cells"]["count"]["v"], 42);

    // Free-form JSON: a float or an unsafe integer fails serialization.
    let float = Form::new("f", "/_xk/form/f")
        .field(Field::text("x"))
        .value("x", 1.5);
    assert!(serde_json::to_value(&float).is_err());
    let unsafe_int = Form::new("f", "/_xk/form/f")
        .field(Field::text("x"))
        .value("x", MAX_SAFE_INTEGER + 1);
    assert!(serde_json::to_value(&unsafe_int).is_err());
    let fine = Form::new("f", "/_xk/form/f")
        .field(Field::number("x").min(0).max(100).step(5))
        .value("x", MAX_SAFE_INTEGER);
    assert_valid("form", None, &to_json(&fine));

    // Counters too.
    let mut meta = TableMeta::paginate(1, 25, 3);
    meta.total = u64::MAX;
    assert!(serde_json::to_value(&meta).is_err());

    // And deserializing rejects what serializing would not send.
    assert!(serde_json::from_value::<Cell>(json!({"v": 1.5})).is_err());
    assert!(
        serde_json::from_value::<Field>(
            json!({"type": "text", "name": "x", "inputType": "number", "step": 0.5})
        )
        .is_err()
    );
}

#[cfg(feature = "provisional-auth-links")]
#[test]
fn provisional_auth_links() {
    use xitekit_core::auth::AuthLinks;

    let login = auth::login().links(AuthLinks::new().forgot("/forgot-password"));
    let json = to_json(&login);
    assert_eq!(json["links"], json!({"forgot": "/forgot-password"}));
    // Not in spec 0.3.0-alpha.0: the closed form schema rejects the key.
    assert!(!support::errors("auth", None, &json).is_empty());

    // No links: nothing is sent and the form stays the spec fixture.
    let plain = to_json(&auth::login().links(AuthLinks::new()));
    assert_eq!(plain, fixture("auth/valid/login.json"));
}

/// B1: a hidden column is absent from `columns`, `sort`, `search` and every row's cells, in
/// table pages, embedded table widgets and lazy widget responses (§6a.2).
#[test]
fn hidden_columns_never_reach_the_wire() {
    let table = || {
        Table::new("admin.items")
            .column(Column::text("name").title("Name").sortable())
            .column(
                Column::formatted("cost", TextFormat::Money)
                    .title("Cost")
                    .sortable()
                    .can("admin.items.cost"),
            )
            .column(
                Column::text("secret")
                    .sortable_by("secret_key")
                    .visible_if(false),
            )
            .search(SearchSpec::fields(["name", "cost", "secret_key"]))
            .sort("-cost", ["name", "cost", "secret_key"])
            .command(Command::row_action("archive", "Archive").can("admin.items.manage"))
    };
    let data = || {
        let mut meta = TableMeta::paginate(1, 25, 1).sort("-cost");
        meta.search.fields.insert("cost".into(), "1".into());
        TableData::new(
            vec![
                Row::new(1)
                    .cell("name", Cell::new("Alpha"))
                    .cell("cost", Cell::new("SECRET"))
                    .cell("secret", Cell::new("SECRET"))
                    .buttons(["archive"]),
            ],
            meta,
        )
    };
    let leaks =
        |json: &Value| json.to_string().contains("SECRET") || json.to_string().contains("cost");

    // Unresolved permissions fail instead of leaking, also through the data.
    assert!(Page::table(table(), data()).to_props().is_err());

    let none: &[&str] = &[];
    let denied = table().authorize(none);
    let props = Value::Object(Page::table(denied.clone(), data()).to_props().unwrap());
    assert!(!leaks(&props), "{props}");
    assert!(!props.to_string().contains("secret_key"), "{props}");
    assert_eq!(props["schema"]["sort"], json!({"allowed": ["name"]}));
    assert_eq!(props["schema"]["search"]["fields"], json!(["name"]));
    assert_eq!(
        props["table"]["rows"][0]["cells"],
        json!({"name": {"v": "Alpha"}})
    );
    assert_eq!(props["table"]["rows"][0]["buttons"], json!([]));
    assert_eq!(props["table"]["meta"]["sort"], "");
    assert_valid("table", None, &props["schema"]);
    assert_valid("table-data", None, &props["table"]);

    let widget = to_json(&Dashboard::new("d").widget(Widget::table("w", denied.clone(), data())));
    assert!(!leaks(&widget), "{widget}");
    assert_valid("dashboard", None, &widget);
    let response = to_json(&TableWidgetResponse {
        table: denied,
        data: data(),
    });
    assert!(!leaks(&response), "{response}");
    assert_valid("dashboard", Some("tableWidgetResponse"), &response);

    // With the permission the column, its sort key, search field and cells stay.
    let allowed = table().authorize(&["admin.items.cost"][..]);
    let props = Value::Object(Page::table(allowed, data()).to_props().unwrap());
    assert_eq!(
        props["schema"]["sort"],
        json!({"default": "-cost", "allowed": ["name", "cost"]})
    );
    assert_eq!(props["schema"]["search"]["fields"], json!(["name", "cost"]));
    assert_eq!(
        props["table"]["rows"][0]["cells"]["cost"],
        json!({"v": "SECRET"})
    );
    assert!(props["table"]["rows"][0]["cells"].get("secret").is_none());

    // A table left without a visible column does not serialize (`minItems: 1`).
    let none = Table::new("t").column(Column::text("a").visible_if(false));
    assert!(serde_json::to_value(&none).is_err());
}

/// B2: `.can(..)` / `.visible_if(..)` on the fields of a command are enforced like on a form.
#[test]
fn command_fields_are_gated() {
    let bulk = || {
        Command::new(
            "reprice",
            xitekit_core::CommandScope::Bulk,
            xitekit_core::CommandKind::Action,
        )
        .title("Reprice")
        .fields([
            Field::text("note").label("Note"),
            Field::text("secret")
                .label("Secret")
                .can("admin.items.cost"),
            Field::text("never").visible_if(false),
        ])
    };
    // Unresolved: serializing fails, alone and inside a table.
    let error = serde_json::to_value(bulk()).unwrap_err().to_string();
    assert!(error.contains("admin.items.cost"), "{error}");
    let table = Table::new("admin.items")
        .column(Column::text("name"))
        .command(bulk());
    assert!(serde_json::to_value(&table).is_err());

    // Denied: the field is absent.
    let none: &[&str] = &[];
    let denied = to_json(&bulk().authorize(none));
    assert_eq!(
        denied["fields"],
        json!([{"type": "text", "name": "note", "label": "Note"}])
    );
    assert_valid("command", None, &denied);
    let table = to_json(&table.authorize(none));
    assert_eq!(table["actions"][0]["fields"].as_array().unwrap().len(), 1);
    assert_valid("table", None, &table);

    // Allowed: it stays.
    let allowed = to_json(&bulk().authorize(&["admin.items.cost"][..]));
    let names: Vec<_> = allowed["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["note", "secret"]);
}

/// S2: every link is checked against `common.schema.json#/$defs/href` when it is serialized.
#[test]
fn unsafe_links_fail_closed() {
    use xitekit_core::{Href, check_href};

    let bad = [
        "javascript:alert(1)",
        "JAVASCRIPT:alert(1)",
        "data:text/html,x",
        "//evil.example",
        "/\\evil.example",
        "/\t/evil.example",
        "/a\nb",
        "/a b",
        "/a\u{a0}b",
        "/a\u{2028}b",
        "/a\u{feff}b",
        "/a\u{85}b",
        "/a\u{7f}b",
        "",
        "evil.example",
        "vbscript:x",
    ];
    for href in bad {
        assert!(check_href(href).is_err(), "{href:?}");
        assert!(Href::parse(href).is_err(), "{href:?}");
        let checks: [(&str, serde_json::Result<Value>); 7] = [
            (
                "menu",
                serde_json::to_value(Menu::new().item(MenuItem::new("x", "X", href))),
            ),
            ("cell", serde_json::to_value(Cell::new("x").href(href))),
            (
                "stat",
                serde_json::to_value(
                    Dashboard::new("d").widget(Widget::stat("s", "S", 1).href(href)),
                ),
            ),
            (
                "breadcrumb",
                serde_json::to_value(Breadcrumb::link("X", href)),
            ),
            (
                "command",
                serde_json::to_value(Command::link("c", "C", href)),
            ),
            (
                "redirect",
                serde_json::to_value(auth::AuthResponse::redirect(href)),
            ),
            (
                "brand",
                serde_json::to_value(Layout::app().brand("Demo", href)),
            ),
        ];
        for (what, result) in checks {
            assert!(result.is_err(), "{what} accepted {href:?}");
        }
        assert!(serde_json::from_value::<Href>(json!(href)).is_err());
    }
    for good in [
        "/",
        "/admin/items?filter[status]=open",
        "?page=2",
        "#top",
        "https://example.com/a%20b",
        "http://example.com",
        "mailto:team@example.test",
        "tel:+380501234567",
    ] {
        assert!(check_href(good).is_ok(), "{good:?}");
        assert_valid("common", Some("href"), &to_json(&Href::new(good)));
    }
    assert!(check_href(&format!("/{}", "a".repeat(2047))).is_ok());
    assert!(check_href(&format!("/{}", "a".repeat(2048))).is_err());
}

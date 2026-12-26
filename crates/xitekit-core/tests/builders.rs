//! Builder output -> JSON -> validated against the vendored schemas.

mod support;

use rust_decimal::Decimal;
use serde_json::{Value, json};
use support::{assert_valid, read_json, spec_dir};
use xitekit_core::number::MAX_SAFE_INTEGER;
use xitekit_core::{
    Badge, Breadcrumb, Cell, Column, Command, Currency, Field, Form, FormRef, IgnoreReason,
    IgnoredParam, Layout, Menu, MenuDivider, MenuGroup, MenuItem, MenuMethod, Money, Page,
    PageSchema, Row, SearchSpec, SelectOption, SharedProps, SharedUser, Table, TableData,
    TableMeta, TextFormat, Toast, ToastType, auth, forbidden, not_found, validation_error,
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
    use xitekit_core::auth::AuthLinks;

    let login = to_json(&auth::login());
    assert_eq!(login, fixture("auth/valid/login-without-links.json"));
    assert_valid("auth", None, &login);
    assert_valid("form", None, &login);

    let with_links = to_json(
        &auth::login().links(
            AuthLinks::new()
                .forgot("/forgot-password")
                .register("/register"),
        ),
    );
    assert_eq!(with_links, fixture("auth/valid/login.json"));
    assert_valid("auth", None, &with_links);

    // Registration switched off: the link is absent, not empty.
    let no_register = to_json(&auth::login().links(AuthLinks::new().forgot("/forgot-password")));
    assert_eq!(
        no_register,
        fixture("auth/valid/login-registration-disabled.json")
    );
}

/// Owner decision: auth links per `form.schema.json#/$defs/authLinks`.
#[test]
fn auth_links_follow_the_spec_rules() {
    use xitekit_core::auth::AuthLinks;

    // An empty `links` is never sent.
    assert_eq!(
        to_json(&auth::login().links(AuthLinks::new())),
        fixture("auth/valid/login-without-links.json")
    );
    // Only on `auth.*` presets.
    let profile = auth::profile_edit("A", "a@example.test").links(AuthLinks::new().forgot("/f"));
    assert!(serde_json::to_value(&profile).is_err());
    let plain = Form::new("f", "/_xk/form/f").links(AuthLinks::new().register("/register"));
    assert!(serde_json::to_value(&plain).is_err());
    // Links are hrefs.
    let unsafe_link = auth::login().links(AuthLinks::new().forgot("javascript:alert(1)"));
    assert!(serde_json::to_value(&unsafe_link).is_err());
    assert!(serde_json::from_value::<AuthLinks>(json!({})).is_err());
    assert!(serde_json::from_value::<AuthLinks>(json!({"help": "/help"})).is_err());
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
        (auth::register(), "auth/valid/register.json"),
    ] {
        let json = to_json(&form);
        assert_eq!(json, fixture(rel), "{rel}");
        assert_valid("auth", None, &json);
        assert_valid("form", None, &json);
    }
}

/// R2b (a): `profile.edit` and `auth.register` take the application's own fields in place of
/// `name`, and keep the preset's required parts: the email input (`autocomplete: email` on the
/// profile, `username` on sign-up), the password inputs of sign-up, the endpoint, page mode,
/// `POST`, no model and the dictionary title and submit label.
#[test]
fn preset_fields_are_the_applications_to_choose() {
    let names = || {
        [
            (
                Field::text("first_name")
                    .label("First name")
                    .autocomplete("given-name")
                    .required(),
                json!("Ada"),
            ),
            (
                Field::text("last_name")
                    .label("Last name")
                    .autocomplete("family-name")
                    .required(),
                json!("Example"),
            ),
            (Field::textarea("bio").label("About you"), json!("")),
        ]
    };
    let field_names = |form: &Value| -> Vec<String> {
        form["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|field| field["name"].as_str().unwrap().to_owned())
            .collect()
    };

    let profile = to_json(&auth::profile_edit_with(names(), "ada@example.test"));
    assert_valid("auth", None, &profile);
    assert_valid("form", None, &profile);
    assert_eq!(
        field_names(&profile),
        ["first_name", "last_name", "bio", "email"]
    );
    assert_eq!(
        profile["values"],
        json!({"first_name": "Ada", "last_name": "Example", "bio": "", "email": "ada@example.test"})
    );
    let preset = fixture("auth/valid/profile-edit.json");
    assert_eq!(
        profile["fields"][3], preset["fields"][1],
        "the preset's email input"
    );
    for key in ["$v", "endpoint", "id", "kind", "mode", "preset", "submit"] {
        assert_eq!(profile[key], preset[key], "{key}");
    }
    for absent in ["title", "model", "links"] {
        assert!(profile.get(absent).is_none(), "{absent}");
    }

    let register = to_json(&auth::register_with(names()));
    assert_valid("auth", None, &register);
    assert_eq!(
        field_names(&register),
        ["first_name", "last_name", "bio", "email", "password"]
    );
    assert_eq!(register["values"]["password"], "");
    assert_eq!(register["values"]["password_confirmation"], "");
    let preset = fixture("auth/valid/register.json");
    assert_eq!(register["fields"][3], preset["fields"][1]);
    assert_eq!(register["fields"][4], preset["fields"][2]);
    for key in ["$v", "endpoint", "id", "kind", "mode", "preset", "submit"] {
        assert_eq!(register[key], preset[key], "{key}");
    }

    // Any preset takes more fields, and loses the ones the application does not want.
    let password = to_json(
        &auth::profile_password().field(
            Field::text("otp")
                .label("Code")
                .autocomplete("one-time-code"),
        ),
    );
    assert_valid("auth", None, &password);
    assert_eq!(password["values"]["otp"], "");

    // Negatives: the D20 and unique-name rules hold for the application's fields too.
    let echoed = auth::profile_edit_with(
        [(
            Field::password("pin").autocomplete("new-password"),
            json!("Synthetic-Pass-9035"),
        )],
        "a@example.test",
    );
    let error = serde_json::to_value(&echoed).unwrap_err().to_string();
    assert!(error.contains("D20"), "{error}");
    assert!(!error.contains("Synthetic-Pass-9035"), "{error}");
    assert!(!format!("{echoed:?}").contains("Synthetic-Pass-9035"));
    let twice = auth::profile_edit_with(
        [(Field::email("email"), json!("b@example.test"))],
        "a@example.test",
    );
    let error = serde_json::to_value(&twice).unwrap_err().to_string();
    assert!(error.contains("`email`"), "{error}");
    let confirmation_clash =
        auth::register_with([(Field::text("password_confirmation"), json!(""))]);
    assert!(serde_json::to_value(&confirmation_clash).is_err());
}

/// R2b (b): the login form without remember-me has neither the field nor its value; the
/// default still is the spec fixture, links included.
#[test]
fn login_remember_me_can_be_left_out() {
    use xitekit_core::auth::AuthLinks;

    let login = to_json(&auth::login().without_remember());
    assert_valid("auth", None, &login);
    let mut expected = fixture("auth/valid/login-without-links.json");
    expected["fields"].as_array_mut().unwrap().pop();
    expected["values"]
        .as_object_mut()
        .unwrap()
        .remove("remember");
    assert_eq!(login, expected);

    let with_links = to_json(
        &auth::login().without_remember().links(
            AuthLinks::new()
                .forgot("/forgot-password")
                .register("/register"),
        ),
    );
    assert_valid("auth", None, &with_links);
    assert!(!with_links.to_string().contains("remember"));
    // Defaults are untouched.
    assert_eq!(
        to_json(&auth::login()),
        fixture("auth/valid/login-without-links.json")
    );

    // `without_field` drops a confirmation input's value with it, and nothing else.
    let reset = to_json(&auth::reset("t", "a@example.test").without_field("password"));
    assert_eq!(
        reset["values"],
        json!({"token": "t", "email": "a@example.test"})
    );
    assert_eq!(
        to_json(&auth::login().without_field("nope")),
        to_json(&auth::login())
    );
}

/// R2b sibling of (a): two inputs of one name are refused both ways, also when a field shares
/// its name with another's `_confirmation` input.
#[test]
fn form_input_names_are_unique() {
    let twice = Form::new("f", "/_xk/form/f")
        .field(Field::text("name"))
        .field(Field::text("name"));
    assert!(serde_json::to_value(&twice).is_err());
    let mut wire = to_json(&Form::new("f", "/_xk/form/f").field(Field::text("name")));
    let field = wire["fields"][0].clone();
    wire["fields"].as_array_mut().unwrap().push(field);
    assert!(serde_json::from_value::<Form>(wire).is_err());

    let clash = Form::new("f", "/_xk/form/f")
        .field(Field::email("email").confirmation())
        .field(Field::text("email_confirmation"));
    assert!(serde_json::to_value(&clash).is_err());
    // A hidden field still counts: the names are the form's, not only the sent ones.
    let hidden_twin = Form::new("f", "/_xk/form/f")
        .field(Field::text("name"))
        .field(Field::text("name").visible_if(false));
    assert!(serde_json::to_value(&hidden_twin).is_err());
}

/// R2b review N1: on a preset form, the application's email and password inputs need
/// `autocomplete` too (`presetRules`), when serialized and when read; forms without a preset and
/// inputs that are not sent are not affected.
#[test]
fn preset_email_and_password_inputs_need_autocomplete() {
    let without = [
        auth::profile_edit_with(
            [(
                Field::email("backup_email").label("Backup"),
                json!("b@example.test"),
            )],
            "a@example.test",
        ),
        auth::register_with([(Field::password("pin").label("PIN"), json!(""))]),
        auth::login().field(Field::email("recovery")),
    ];
    for form in &without {
        let error = serde_json::to_value(form).unwrap_err().to_string();
        assert!(error.contains("autocomplete"), "{error}");
    }
    // The same forms with the token serialize and are valid for the schemas.
    let with = [
        auth::profile_edit_with(
            [(
                Field::email("backup_email")
                    .label("Backup")
                    .autocomplete("email"),
                json!("b@example.test"),
            )],
            "a@example.test",
        ),
        auth::register_with([(
            Field::password("pin")
                .label("PIN")
                .autocomplete("new-password"),
            json!(""),
        )]),
        auth::login().field(
            Field::email("recovery")
                .label("Recovery email")
                .autocomplete("email"),
        ),
    ];
    for form in &with {
        let json = to_json(form);
        assert_valid("auth", None, &json);
        // Read back: removing the token makes the wire form invalid both ways.
        let mut broken = json.clone();
        let fields = broken["fields"].as_array_mut().unwrap();
        let added = fields
            .iter_mut()
            .find(|field| {
                ["backup_email", "pin", "recovery"].contains(&field["name"].as_str().unwrap())
            })
            .unwrap();
        added.as_object_mut().unwrap().remove("autocomplete");
        assert!(support::errors("auth", None, &broken).len() == 1);
        let error = serde_json::from_value::<Form>(broken)
            .unwrap_err()
            .to_string();
        assert!(error.contains("autocomplete"), "{error}");
        assert!(serde_json::from_value::<Form>(json).is_ok());
    }
    // Not a preset form, or a hidden input: no token needed.
    let plain = Form::new("contact", "/_xk/form/contact").field(Field::email("email"));
    assert_valid("form", None, &to_json(&plain));
    let hidden = auth::login().field(Field::email("recovery").visible_if(false));
    assert_valid("auth", None, &to_json(&hidden));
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
    // `profile.*` pages use the `app` layout (owner decision).
    let profile = Page::form(auth::profile_password());
    assert_eq!(profile.layout(), Some(Layout::app()));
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

    // A hidden field's name leaves `rulesClient` and other fields' `dependsOn` too.
    let mut name = Field::text("name");
    name.depends_on = Some(vec!["cost".into(), "code".into(), "secret".into()]);
    let mut form = Form::new("admin.items.edit", "/_xk/form/admin.items.edit")
        .field(name)
        .field(Field::text("code"))
        .field(Field::password("secret").confirmation().visible_if(false))
        .field(Field::text("cost").can("admin.items.cost"))
        .authorize(&|_: &str| false);
    form.rules_client = Some(
        [
            ("name", vec!["required".to_owned()]),
            ("cost", vec!["numeric".to_owned()]),
            ("secret", vec!["min:8".to_owned()]),
            ("secret_confirmation", vec!["same:secret".to_owned()]),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect(),
    );
    let json = to_json(&form);
    assert_valid("form", None, &json);
    assert_eq!(json["rulesClient"], json!({"name": ["required"]}));
    assert_eq!(json["fields"][0]["dependsOn"], json!(["code"]));
    let text = json.to_string();
    assert!(!text.contains("cost") && !text.contains("secret"), "{text}");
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

    // N2: a group built without entries, or with only a divider left, is hidden too.
    let none: &[&str] = &[];
    let empty = Menu::new()
        .item(MenuItem::new("home", "Home", "/"))
        .group(MenuGroup::new("empty", "Empty"))
        .group(MenuGroup::new("dividers", "Dividers").entry(MenuDivider::new("d")))
        .authorize(none);
    assert_eq!(
        to_json(&empty),
        json!([{"type": "item", "id": "home", "title": "Home", "href": "/"}])
    );

    // Round 5 N3: the same without `authorize`: a group whose entries are all `visible_if(false)`
    // (nested groups included), or that only has dividers or nothing, is absent, title included.
    let unauthorized = Menu::new()
        .item(MenuItem::new("home", "Home", "/"))
        .group(
            MenuGroup::new("admin", "Admin tools")
                .entry(MenuItem::new("admin.users", "Users", "/admin/users").visible_if(false)),
        )
        .group(
            MenuGroup::new("outer", "Outer tools")
                .entry(MenuDivider::new("outer.d"))
                .entry(
                    MenuGroup::new("inner", "Inner tools")
                        .entry(MenuItem::new("inner.x", "X", "/x").visible_if(false)),
                ),
        )
        .group(MenuGroup::new("empty", "Empty tools"))
        .group(MenuGroup::new("dividers", "Divider tools").entry(MenuDivider::new("d")));
    let json = to_json(&unauthorized);
    assert_eq!(
        json,
        json!([{"type": "item", "id": "home", "title": "Home", "href": "/"}])
    );
    assert!(!json.to_string().contains("tools"));
    // A group with one visible entry stays, without the hidden ones.
    let kept = Menu::new().group(
        MenuGroup::new("g", "G")
            .entry(MenuItem::new("g.a", "A", "/a"))
            .entry(MenuItem::new("g.b", "B", "/b").visible_if(false)),
    );
    let json = to_json(&kept);
    assert_valid("menu", None, &json);
    assert_eq!(json[0]["children"].as_array().unwrap().len(), 1);
    // An unresolved permission under a group still fails closed.
    let unresolved =
        Menu::new().group(MenuGroup::new("g", "G").entry(MenuItem::new("g.a", "A", "/a").can("x")));
    assert!(serde_json::to_value(&unresolved).is_err());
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
        .command(
            Command::link("create", "Create", "/admin/items/create")
                .icon("i-lucide-circle")
                .can("admin.items.manage"),
        )
        .command(
            Command::row_modal("edit", "Edit", FormRef::new("admin.items.edit-form"))
                .icon("heroicon-o-pencil")
                .can("admin.items.manage"),
        )
        .command(
            Command::row_action("archive", "Archive")
                .icon("i-lucide-circle")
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
    assert_valid("table-data", None, &props["data"]);
    assert!(!props.contains_key("table"), "D16: the rows prop is `data`");
    let back: Page = serde_json::from_value(Value::Object(props.clone())).unwrap();
    assert!(matches!(back.schema, PageSchema::Table(_)));
    assert_eq!(to_json(&back), Value::Object(props));

    let login = Page::form(auth::login()).to_props().unwrap();
    assert_valid("auth", None, &login["schema"]);
    assert!(!login.contains_key("data"));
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
                .delta(StatDelta::down(Decimal::new(430, 0)).tone(Tone::Danger))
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
        page.get("data").is_none(),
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
    let response = to_json(&TableWidgetResponse::new(table, data));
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
    // D19: one encoding per figure.
    let delta = StatDelta::change(Decimal::new(-43000, 2)).tone(Tone::Danger);
    assert_eq!(
        to_json(&delta),
        json!({"value": 430, "direction": "down", "tone": "danger"})
    );
    assert_eq!(
        to_json(&StatDelta::up(Decimal::new(1250, 3)).percent())["value"],
        "1.25"
    );
    assert_eq!(StatDelta::change(Decimal::ZERO).direction, Direction::Flat);
    assert_eq!(StatDelta::change(Decimal::ONE).direction, Direction::Up);
    // `up` and `down` need a non-zero magnitude.
    assert!(serde_json::to_value(StatDelta::up(Decimal::ZERO)).is_err());
    assert!(serde_json::to_value(StatDelta::down(Decimal::new(0, 2))).is_err());

    let usd = |cents: i64| Money::new(Decimal::new(cents, 2), Currency::USD).unwrap();
    let jpy = Money::new(Decimal::new(1200, 0), Currency::JPY).unwrap();
    let stats = Dashboard::new("d")
        .widget(Widget::stat("max", "Max", MAX_SAFE_INTEGER))
        .widget(Widget::stat("neg", "Neg", -12).delta(StatDelta::down(Decimal::from(15))))
        .widget(Widget::stat("integral", "Integral", Decimal::new(12800, 2)))
        .widget(Widget::stat("rate", "Rate", Decimal::new(3750, 3)))
        .widget(
            Widget::stat("usd", "USD", usd(1_025_000)).delta(StatDelta::down(Decimal::new(430, 0))),
        )
        .widget(
            Widget::stat("pct", "Pct", usd(100))
                .delta(StatDelta::up(Decimal::new(300, 2)).percent()),
        )
        .widget(Widget::stat("jpy", "JPY", jpy).delta(StatDelta::up(Decimal::new(3000, 1))));
    let json = to_json(&stats);
    assert_valid("dashboard", None, &json);
    let values: Vec<&Value> = json["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| &w["value"])
        .collect();
    assert_eq!(values[0], &json!(MAX_SAFE_INTEGER));
    assert_eq!(values[1], &json!(-12));
    assert_eq!(values[2], &json!(128), "an integral decimal is a number");
    assert_eq!(values[3], &json!("3.75"), "no trailing zero");
    assert_eq!(json["widgets"][1]["delta"]["value"], 15);
    assert_eq!(
        json["widgets"][4]["delta"]["value"], "430.00",
        "a money delta is an amount"
    );
    assert_eq!(
        json["widgets"][5]["delta"]["value"], 3,
        "a percent delta follows the number rule"
    );
    assert_eq!(json["widgets"][6]["delta"]["value"], "300");

    // Integers beyond 2^53 - 1 have no wire encoding: serialization fails.
    let over = Dashboard::new("d").widget(Widget::stat("x", "X", MAX_SAFE_INTEGER + 1));
    assert!(serde_json::to_value(&over).is_err());
    let max = Dashboard::new("d").widget(Widget::stat("x", "X", u64::MAX));
    assert!(serde_json::to_value(&max).is_err());
    // A money delta that needs rounding, money above the canonical scale.
    let sub_cent = Dashboard::new("d")
        .widget(Widget::stat("x", "X", usd(100)).delta(StatDelta::up(Decimal::new(1, 3))));
    assert!(serde_json::to_value(&sub_cent).is_err());
    let precise = Money::with_precision(Decimal::ONE, Currency::USD, 4).unwrap();
    assert!(
        serde_json::to_value(Dashboard::new("d").widget(Widget::stat("x", "X", precise))).is_err()
    );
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
    // A decimal has one encoding (D19): integral values are numbers, no trailing zeros.
    assert_eq!(to_json(&Cell::new(Decimal::new(1200, 2)))["v"], 12);
    assert_eq!(to_json(&Cell::new(Decimal::new(1250, 2)))["v"], "12.5");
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
    meta.total = 3;
    meta.page = MAX_SAFE_INTEGER.unsigned_abs() + 1;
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
            .command(
                Command::row_action("archive", "Archive")
                    .icon("i-lucide-circle")
                    .can("admin.items.manage"),
            )
    };
    let data = || {
        let mut meta = TableMeta::paginate(1, 25, 1).sort("-cost");
        meta.search.fields.insert("cost".into(), "1".into());
        // Round 2 S2: parameters dropped for naming the column the actor may not see.
        meta.ignored = vec![
            IgnoredParam::new("sort", IgnoreReason::NotAllowed).value("name,-cost"),
            IgnoredParam::new("filter[cost]", IgnoreReason::NotAllowed),
            IgnoredParam::new("search[secret_key]", IgnoreReason::Masked),
            IgnoredParam::new("filter[nope]", IgnoreReason::Unknown),
            IgnoredParam::new("per_page", IgnoreReason::Disabled).value("1000"),
        ];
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
    // `meta.ignored` echoes the client's own query (`filter[cost]`), so it is left out here
    // and checked on its own below.
    let leaks = |json: &Value| {
        let mut json = json.clone();
        for path in ["/data/meta", "/meta"] {
            if let Some(meta) = json.pointer_mut(path).and_then(Value::as_object_mut) {
                meta.remove("ignored");
            }
        }
        if let Some(widgets) = json["widgets"].as_array_mut() {
            for widget in widgets {
                if let Some(meta) = widget["data"]["meta"].as_object_mut() {
                    meta.remove("ignored");
                }
            }
        }
        json.to_string().contains("SECRET") || json.to_string().contains("cost")
    };

    // Unresolved permissions fail instead of leaking, also through the data.
    assert!(Page::table(table(), data()).to_props().is_err());

    let none: &[&str] = &[];
    let denied = table().authorize(none);
    let props = Value::Object(Page::table(denied.clone(), data()).to_props().unwrap());
    assert!(!leaks(&props), "{props}");
    let mut without_echo = props.clone();
    without_echo["data"]["meta"]["ignored"] = json!([]);
    assert!(!without_echo.to_string().contains("secret_key"), "{props}");
    assert_eq!(props["schema"]["sort"], json!({"allowed": ["name"]}));
    assert_eq!(props["schema"]["search"]["fields"], json!(["name"]));
    assert_eq!(
        props["data"]["rows"][0]["cells"],
        json!({"name": {"v": "Alpha"}})
    );
    assert_eq!(props["data"]["rows"][0]["buttons"], json!([]));
    assert_eq!(props["data"]["meta"]["sort"], "");
    // Hidden columns are reported like columns that do not exist (spec Q13); others keep their
    // reason.
    let reasons: Vec<&str> = props["data"]["meta"]["ignored"]
        .as_array()
        .unwrap()
        .iter()
        .map(|ignored| ignored["reason"].as_str().unwrap())
        .collect();
    assert_eq!(
        reasons,
        ["unknown", "unknown", "unknown", "unknown", "disabled"]
    );
    assert_valid("table", None, &props["schema"]);
    assert_valid("table-data", None, &props["data"]);

    let widget = to_json(&Dashboard::new("d").widget(Widget::table("w", denied.clone(), data())));
    assert!(!leaks(&widget), "{widget}");
    assert_valid("dashboard", None, &widget);
    let response = to_json(&TableWidgetResponse::new(denied, data()));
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
        props["data"]["rows"][0]["cells"]["cost"],
        json!({"v": "SECRET"})
    );
    assert!(props["data"]["rows"][0]["cells"].get("secret").is_none());
    let reasons: Vec<&str> = props["data"]["meta"]["ignored"]
        .as_array()
        .unwrap()
        .iter()
        .map(|ignored| ignored["reason"].as_str().unwrap())
        .collect();
    assert_eq!(
        reasons,
        [
            "not_allowed",
            "not_allowed",
            "unknown",
            "unknown",
            "disabled"
        ]
    );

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
        .icon("i-lucide-circle")
        .title("Reprice")
        .fields([
            Field::text("note").label("Note"),
            Field::text("internal")
                .label("Secret")
                .can("admin.items.cost"),
            Field::text("never").visible_if(false),
        ])
    };
    // Round 2 S2: a visible field that names the hidden one (`dependsOn`, rule parameters).
    let naming = || {
        bulk().fields([
            Field::text("note").label("Note").rules([
                "required",
                "max:120",
                "same:internal",
                "required_with:note,never",
            ]),
            {
                let mut field = Field::text("other");
                field.depends_on = Some(vec!["note".into(), "internal".into(), "never".into()]);
                field
            },
            Field::text("internal").can("admin.items.cost"),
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
    assert_eq!(names, ["note", "internal"]);

    let denied = to_json(&naming().authorize(none));
    assert!(!denied.to_string().contains("internal"), "{denied}");
    assert!(!denied.to_string().contains("never"), "{denied}");
    assert_eq!(denied["fields"][0]["rules"], json!(["required", "max:120"]));
    assert_eq!(denied["fields"][1]["dependsOn"], json!(["note"]));
    assert_valid("command", None, &denied);
    let allowed = to_json(&naming().authorize(&["admin.items.cost"][..]));
    // `same:` is outside the D84 vocabulary: never sent, allowed or not.
    assert_eq!(
        allowed["fields"][0]["rules"],
        json!(["required", "max:120"])
    );
    assert_eq!(
        allowed["fields"][1]["dependsOn"],
        json!(["note", "internal"])
    );

    // The same for a form: rule parameters and `rulesClient` rules (round 2 S2).
    let mut form = Form::new("f", "/_xk/form/f")
        .field(Field::text("note").rules(["same:secret", "min:2"]))
        .field(Field::text("secret").can("admin.items.cost"));
    form.rules_client = Some(
        [
            (
                "note".to_owned(),
                vec!["required_with:secret".to_owned(), "required".to_owned()],
            ),
            ("secret".to_owned(), vec!["required".to_owned()]),
        ]
        .into(),
    );
    let denied = to_json(&form.clone().authorize(none));
    assert!(!denied.to_string().contains("secret"), "{denied}");
    assert_eq!(denied["fields"][0]["rules"], json!(["min:2"]));
    assert_eq!(denied["rulesClient"], json!({"note": ["required"]}));
    assert_valid("form", None, &denied);
    let allowed = to_json(&form.authorize(&["admin.items.cost"][..]));
    assert_eq!(allowed["fields"][0]["rules"], json!(["min:2"]));
    assert_eq!(allowed["rulesClient"]["secret"], json!(["required"]));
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
                serde_json::to_value(Command::link("c", "C", href).icon("i-lucide-circle")),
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

/// The whole Inertia page object around `props`.
fn inertia_page(props: serde_json::Map<String, Value>, url: &str) -> Value {
    json!({"component": "Xitekit", "props": props, "url": url, "version": "1"})
}

fn app_shared() -> SharedProps {
    SharedProps::app(
        "en",
        SharedUser::new(1, "Demo Admin"),
        Menu::new().item(MenuItem::new("dashboard", "Dashboard", "/dashboard")),
    )
    .layout(
        Layout::app()
            .brand("Demo", "/dashboard")
            .show_theme_toggle(true)
            .show_locale_switcher(true)
            .show_notifications(true),
    )
}

/// D16 / D18: whole pages built here validate against `page.schema.json`.
#[test]
fn whole_pages_validate_against_the_page_schema() {
    let none: &[&str] = &[];
    let table = demo_table().authorize(none);
    let data = demo_data(&table);
    let (widget_table, widget_data) = recent_orders();
    let pages = [
        (
            Page::form(auth::login().links(auth::AuthLinks::new().forgot("/forgot-password")))
                .shared(SharedProps::guest("en").layout(Layout::guest().brand("Demo", "/"))),
            "/login",
        ),
        (
            Page::form(auth::reset("t", "a@example.test")).shared(app_shared()),
            "/reset-password/t",
        ),
        (
            Page::form(auth::profile_password()).shared(app_shared()),
            "/profile/password",
        ),
        (
            Page::table(table, data).shared(app_shared()),
            "/admin/items",
        ),
        (
            Page::dashboard(
                Dashboard::new("admin.dashboard")
                    .title("Dashboard")
                    .widget(Widget::stat("orders", "Orders", 3).span(4))
                    .widget(Widget::table("recent", widget_table, widget_data).span(8)),
            )
            .shared(app_shared()),
            "/dashboard",
        ),
    ];
    for (page, url) in pages {
        let props = page.to_props().unwrap_or_else(|e| panic!("{url}: {e}"));
        assert_valid("page", None, &inertia_page(props, url));
    }

    // An auth page keeps the app's brand and switches, and loses what `auth` forbids.
    let login = Page::form(auth::login())
        .shared(app_shared())
        .to_props()
        .unwrap();
    assert_eq!(
        login["xk"]["layout"],
        json!({"kind": "auth", "brand": {"title": "Demo", "href": "/dashboard"},
               "showLocaleSwitcher": true, "showThemeToggle": true})
    );
    assert_eq!(login["xk"]["locale"], "en");
    assert_eq!(login["xk"]["user"]["name"], "Demo Admin");

    // With errors from the Inertia adapter.
    let errors = [(
        "email".to_owned(),
        "These credentials do not match our records.".to_owned(),
    )]
    .into_iter()
    .collect();
    let failed = Page::form(auth::login())
        .shared(SharedProps::guest("en"))
        .errors(errors)
        .to_props()
        .unwrap();
    assert_valid("page", None, &inertia_page(failed, "/login"));

    // D18: an auth page with an explicit non-auth layout fails instead of rendering wrongly.
    let mut wrong = Page::form(auth::login());
    wrong.xk = Some(app_shared());
    assert!(wrong.to_props().is_err());
    // D16: `data` exactly on table pages.
    let (t, d) = recent_orders();
    assert!(
        Page::form(auth::login())
            .data(d.clone())
            .to_props()
            .is_err()
    );
    let mut bare = Page::table(t, d);
    bare.data = None;
    assert!(bare.to_props().is_err());
}

#[test]
fn layout_auth_has_no_app_navigation() {
    let app = app_shared().layout.unwrap();
    let auth = app.clone().for_auth();
    assert_valid("layout", None, &to_json(&auth));
    // Forbidden keys fail closed, even when off.
    let mut bad = Layout::auth();
    bad.show_notifications = Some(false);
    assert!(serde_json::to_value(&bad).is_err());
    assert!(serde_json::from_value::<Layout>(json!({"kind": "auth", "topbar": []})).is_err());
    assert_eq!(
        app.with_kind(xitekit_core::LayoutKind::App)
            .show_notifications,
        Some(true)
    );
}

/// Dashboard rules of spec 1327f63: spans within `grid.cols`, non-empty texts, features,
/// segment-checked lazy URLs (N3).
#[test]
fn dashboard_rules_of_the_current_spec() {
    use xitekit_core::TableFeatures;

    let ok = Dashboard::new("d")
        .grid(2)
        .widget(Widget::stat("a", "A", 1).span(2))
        .widget(
            Widget::lazy_table("w", "/_xk/dashboard/d/widgets/w.v2")
                .title("W")
                .features(TableFeatures::new().pagination().sort().selection()),
        );
    let json = to_json(&ok);
    assert_valid("dashboard", None, &json);
    assert_eq!(
        json["widgets"][1]["features"],
        json!({"pagination": true, "sort": true, "selection": true})
    );

    let (table, data) = recent_orders();
    let embedded_selection = Dashboard::new("d").widget(
        Widget::table("t", table.clone(), data.clone()).features(TableFeatures::new().selection()),
    );
    assert_valid("dashboard", None, &to_json(&embedded_selection));

    let bad = [
        Dashboard::new("d")
            .grid(2)
            .widget(Widget::stat("a", "A", 1).span(3)),
        Dashboard::new("d").title(""),
        Dashboard::new("d").widget(Widget::stat("a", "", 1)),
        Dashboard::new("d").widget(Widget::lazy_table("w", "/_xk/w").title("")),
        Dashboard::new("d")
            .widget(Widget::table("t", table, data).features(TableFeatures::new().pagination())),
        Dashboard::new("d").widget(Widget::lazy_table("w", "/_xk/a/../../logout")),
        Dashboard::new("d").widget(Widget::lazy_table("w", "/_xk/a/./b")),
        Dashboard::new("d").widget(Widget::lazy_table("w", "/_xk/a//b")),
        Dashboard::new("d").widget(Widget::lazy_table("w", "/_xk/a/%2e%2e/b")),
        Dashboard::new("d").widget(Widget::lazy_table("w", "/_xk/a\\..\\b")),
        Dashboard::new("d").widget(Widget::lazy_table("w", "/_xk/a/b/")),
        Dashboard::new("d").widget(Widget::lazy_table("w", "/_xk/a\tb")),
    ];
    for dashboard in bad {
        assert!(serde_json::to_value(&dashboard).is_err(), "{dashboard:?}");
    }
}

/// Integer `min`/`max`/`step` are JSON numbers; fractions are canonical decimal strings (D68).
#[test]
fn number_bounds_follow_d68() {
    use rust_decimal::Decimal;
    use xitekit_core::number::Figure;

    let whole = Field::number("qty").min(0).max(100).step(1);
    let json = to_json(&whole);
    assert_eq!(
        (
            json["min"].clone(),
            json["max"].clone(),
            json["step"].clone()
        ),
        (json!(0), json!(100), json!(1))
    );
    assert_valid("field", None, &json);
    let negative = to_json(&Field::number("t").min(-40).max(1_000_000));
    assert_valid("field", None, &negative);
    // `128.00` is the integer `128`, never `"128.00"`, and validates.
    let integral =
        to_json(&Field::number("n").max(Figure::try_from(Decimal::new(12_800, 2)).unwrap()));
    assert_eq!(integral["max"], json!(128));
    assert_valid("field", None, &integral);

    // Fractions are decimal strings, in both directions.
    let price = Field::number("price")
        .min(0)
        .max(Decimal::new(999_999, 2))
        .step(Decimal::new(1, 2));
    let json = to_json(&price);
    assert_eq!(
        (
            json["min"].clone(),
            json["max"].clone(),
            json["step"].clone()
        ),
        (json!(0), json!("9999.99"), json!("0.01"))
    );
    assert_valid("field", None, &json);
    let read: Field = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(to_json(&read), json);
    let negative = to_json(&Field::number("t").min(Decimal::new(-25, 1)));
    assert_eq!(negative["min"], json!("-2.5"));
    assert_valid("field", None, &negative);
    for field in [
        Field::number("price").step(Decimal::new(-1, 2)),
        Field::number("price").step(Decimal::ZERO),
        Field::number("price").max(Decimal::from(9_007_199_254_740_992_i64)),
    ] {
        assert!(serde_json::to_value(&field).is_err(), "{field:?}");
        let form = Form::new("f", "/_xk/form/f").field(field);
        assert!(serde_json::to_value(&form).is_err());
    }
    // Non-canonical or fractional numbers are refused when read.
    for bad in [
        json!(0.5),
        json!("1.50"),
        json!("2"),
        json!("1e3"),
        json!(true),
    ] {
        for key in ["min", "max", "step"] {
            let mut field = json!({"name": "p", "type": "text", "inputType": "number"});
            field[key] = bad.clone();
            assert!(
                serde_json::from_value::<Field>(field.clone()).is_err(),
                "{field}"
            );
        }
    }
    let read: Field = serde_json::from_value(
        json!({"name": "p", "type": "text", "inputType": "number", "step": 5, "min": -1, "max": 10}),
    )
    .unwrap();
    assert_eq!(
        read.step,
        Some(xitekit_core::Bound::Number(Figure::Int(5.into())))
    );

    // Steps are positive.
    assert!(serde_json::to_value(Field::number("n").step(0)).is_err());
    assert!(serde_json::to_value(Field::number("n").step(-1)).is_err());
}

/// N1: a 422 body that the schema rejects is never sent.
#[test]
fn invalid_validation_errors_fail_closed() {
    use xitekit_core::ValidationError;

    assert!(serde_json::to_value(ValidationError::new()).is_err());
    assert!(serde_json::to_value(ValidationError::new().error("items[0]", "Bad.")).is_err());
    assert!(serde_json::to_value(ValidationError::new().error("email", "")).is_err());
    assert!(
        serde_json::to_value(ValidationError::new().message("").error("email", "Bad.")).is_err()
    );
    let fine = ValidationError::new()
        .error("name.uk", "Required.")
        .error("items.0.qty", "Too small.")
        .error("filter.createdAt.from", "Not a date.");
    assert_valid("validation-error", None, &to_json(&fine));
    assert!(serde_json::from_value::<ValidationError>(json!({"errors": {"email": []}})).is_err());
}

/// Hostile and benign URLs for the differential tests below.
const URL_CANDIDATES: &[&str] = &[
    // benign
    "/",
    "/login",
    "/admin/items/7",
    "/admin/items/",
    "/a.b/c",
    "/a...b",
    "/...",
    "/a%20b",
    "/a?b=c&d[]=1",
    "/a?",
    "/a#",
    "/a#frag/../x",
    "/a?x=/../y",
    "/a?x=%2F%2F",
    "/a/%7E",
    "/_xk/table/admin.items",
    "/a:b@c!$&'()*+,;=",
    "?page=2",
    "#top",
    "https://example.com/a",
    "http://example.com",
    "mailto:team@example.test",
    "tel:+380501234567",
    // dot segments, empty segments
    "/.",
    "/..",
    "/a/.",
    "/a/..",
    "/a/../b",
    "/a/./b",
    "/./a",
    "/../a",
    "/a/..?x",
    "/a/..#x",
    "/a//b",
    "//",
    // encoded variants
    "/%2e%2e/admin",
    "/%2E%2E/admin",
    "/a/%2e/b",
    "/%2F%2Fevil.example",
    "/%2f%2fevil.example",
    "/%5Cevil.example",
    "/%5cevil.example",
    "/%09/evil.example",
    "/%0A/evil.example",
    "/%0d/evil.example",
    "/%00",
    "/%",
    "/%2",
    "/%zz",
    "/%E2%80%A8",
    // scheme and host forms
    "//evil.example/x",
    "/\\evil.example",
    "\\\\evil.example",
    "\\evil.example",
    "https://evil.example/x",
    "HTTPS://evil.example/x",
    "javascript:alert(1)",
    "JavaScript:alert(1)",
    "JAVASCRIPT:alert(1)",
    "data:text/html,x",
    "DATA:text/html,x",
    "vbscript:x",
    "VBScript:x",
    "mailto:a@example.test",
    "evil.example",
    "a/b",
    "",
    // whitespace and control characters anywhere
    " /login",
    "\t/login",
    "\n/login",
    "/\t/evil.example",
    "/\n/evil.example",
    "/\r/evil.example",
    "/a b",
    "/a\u{a0}b",
    "/a\u{2028}b",
    "/a\u{feff}b",
    "/a\u{85}b",
    "/a\u{7f}b",
    "/a\u{0}b",
    "/login ",
    "/a?x=\u{a0}",
    "/a#\t",
    "/a?x=\\",
    // non-ASCII path
    "/\u{0430}",
    "/a?q=\u{0430}",
];

/// Spec "Same-origin action URLs": `check_local_href`, `check_href` and `is_endpoint` agree with
/// `common.schema.json` (`localHref`, `href`, `endpoint`) on every candidate.
#[test]
fn url_rules_agree_with_the_schema() {
    use support::errors;
    use xitekit_core::{check_href, check_local_href, is_endpoint};

    let mut problems = Vec::new();
    for &url in URL_CANDIDATES {
        let value = json!(url);
        for (def, ours) in [
            ("localHref", check_local_href(url).is_ok()),
            ("href", check_href(url).is_ok()),
            ("endpoint", is_endpoint(url)),
        ] {
            let schema = errors("common", Some(def), &value).is_empty();
            if ours != schema {
                problems.push(format!("{def} {url:?}: ours {ours}, schema {schema}"));
            }
        }
    }
    let long = format!("/{}", "a".repeat(2047));
    assert!(check_local_href(&long).is_ok());
    assert!(check_local_href(&format!("{long}a")).is_err());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Round 5 N4: ranges, lengths and `uniqueItems` the schema sets on developer-set values fail
/// closed both ways, and the schema refuses each case too: `pollMs` below 1000, a toast id or
/// badge text outside its length, a `size` outside 1-12, duplicate row buttons, sort keys,
/// search keys and `dependsOn` entries, a `dependsOn` entry or `fill` key that is not a name.
#[test]
fn ranges_lengths_and_unique_items_fail_closed() {
    use support::errors;
    use xitekit_core::{FormRef, NotificationSettings, SearchRelation};

    // Each case: what it is, the value built in code, and the schema it is checked against.
    let refused =
        |what: &str, sent: serde_json::Result<Value>, wire: Value, schema: (&str, Option<&str>)| {
            assert!(sent.is_err(), "{what}: serialized");
            assert!(
                !errors(schema.0, schema.1, &wire).is_empty(),
                "{what}: the schema accepts {wire}"
            );
        };

    // pollMs.
    for ms in [0, 999] {
        let mut settings = NotificationSettings::default();
        settings.poll_ms = Some(ms);
        let wire = json!({"pollMs": ms});
        refused(
            "pollMs",
            serde_json::to_value(&settings),
            wire.clone(),
            ("notifications", Some("settings")),
        );
        assert!(serde_json::from_value::<NotificationSettings>(wire).is_err());
    }
    let mut settings = NotificationSettings::default();
    settings.poll_ms = Some(1000);
    assert_eq!(to_json(&settings), json!({"pollMs": 1000}));
    settings.poll_ms = Some(u64::MAX);
    assert!(
        serde_json::to_value(&settings).is_err(),
        "still a safe integer"
    );

    // Toast id.
    let toast = |id: &str| json!({"id": id, "type": "info", "message": "Hi"});
    for id in [String::new(), "a".repeat(65)] {
        refused(
            "toast id",
            serde_json::to_value(Toast::new(id.clone(), ToastType::Info, "Hi")),
            toast(&id),
            ("notifications", Some("toast")),
        );
        assert!(serde_json::from_value::<Toast>(toast(&id)).is_err());
    }
    for id in ["a".to_owned(), "\u{e9}".repeat(64)] {
        let json = to_json(&Toast::new(id.clone(), ToastType::Info, "Hi"));
        assert_valid("notifications", Some("toast"), &json);
        assert!(serde_json::from_value::<Toast>(toast(&id)).is_ok());
    }

    // Badge text.
    for text in [String::new(), "a".repeat(33)] {
        refused(
            "badge",
            serde_json::to_value(Badge::new(text.clone())),
            json!({"text": text}),
            ("common", Some("badge")),
        );
        assert!(serde_json::from_value::<Badge>(json!({"text": text})).is_err());
    }
    assert_valid(
        "common",
        Some("badge"),
        &to_json(&Badge::new("a".repeat(32))),
    );

    // Field and command size.
    for size in [0_u8, 13] {
        let mut field = Field::text("a");
        field.size = Some(size);
        let wire = json!({"type": "text", "name": "a", "size": size});
        refused(
            "field size",
            serde_json::to_value(&field),
            wire.clone(),
            ("field", None),
        );
        assert!(serde_json::from_value::<Field>(wire).is_err());

        let mut command = Command::link("go", "Go", "/go").icon("i-lucide-circle");
        command.size = Some(size);
        let mut wire = to_json(&Command::link("go", "Go", "/go").icon("i-lucide-circle"));
        wire["size"] = json!(size);
        refused(
            "command size",
            serde_json::to_value(&command),
            wire.clone(),
            ("command", None),
        );
        assert!(serde_json::from_value::<Command>(wire).is_err());
    }
    for size in [1_u8, 12] {
        let mut field = Field::text("a");
        field.size = Some(size);
        assert_valid("field", None, &to_json(&field));
        let mut command = Command::link("go", "Go", "/go").icon("i-lucide-circle");
        command.size = Some(size);
        assert!(serde_json::to_value(&command).is_ok());
    }

    // dependsOn: names, each once.
    for depends_on in [vec!["b", "b"], vec!["../x"], vec!["b", ""]] {
        let mut field = Field::text("a");
        field.depends_on = Some(depends_on.iter().map(|name| (*name).to_owned()).collect());
        let wire = json!({"type": "text", "name": "a", "dependsOn": depends_on});
        refused(
            "dependsOn",
            serde_json::to_value(&field),
            wire.clone(),
            ("field", None),
        );
        assert!(serde_json::from_value::<Field>(wire).is_err());
    }

    // Row buttons, each once.
    let data = TableData::new(
        vec![Row::new(1).buttons(["go", "go"])],
        TableMeta::paginate(1, 25, 1),
    );
    let mut wire = to_json(&TableData::new(
        vec![Row::new(1).buttons(["go"])],
        TableMeta::paginate(1, 25, 1),
    ));
    wire["rows"][0]["buttons"] = json!(["go", "go"]);
    refused(
        "row buttons",
        serde_json::to_value(&data),
        wire.clone(),
        ("table-data", None),
    );
    assert!(serde_json::from_value::<TableData>(wire).is_err());

    // An ignored parameter names its query key.
    let mut meta = TableMeta::paginate(1, 25, 0);
    meta.ignored = vec![IgnoredParam::new("", IgnoreReason::Unknown)];
    let data = TableData::new(Vec::new(), meta);
    let mut wire = to_json(&TableData::new(Vec::new(), TableMeta::paginate(1, 25, 0)));
    wire["meta"]["ignored"] = json!([{"param": "", "reason": "unknown"}]);
    refused(
        "ignored param",
        serde_json::to_value(&data),
        wire.clone(),
        ("table-data", None),
    );
    assert!(serde_json::from_value::<TableData>(wire).is_err());

    // Sort and search keys, each once; a relation names at least one field.
    let table = || {
        Table::new("items")
            .column(Column::text("name"))
            .column(Column::text("sku"))
    };
    let valid = to_json(
        &table()
            .sort("name", ["name"])
            .search(SearchSpec::fields(["name"]).relation(SearchRelation::new("brand", ["name"]))),
    );
    assert_valid("table", None, &valid);
    let cases: [(&str, Table, &str, Value); 3] = [
        (
            "sort.allowed",
            table().sort("name", ["name", "name"]),
            "/sort/allowed",
            json!(["name", "name"]),
        ),
        (
            "search.fields",
            table().search(SearchSpec::fields(["name", "name"])),
            "/search/fields",
            json!(["name", "name"]),
        ),
        (
            "relation fields",
            table().search(
                SearchSpec::fields(["name"])
                    .relation(SearchRelation::new("brand", ["name", "name"])),
            ),
            "/search/relations/0/fields",
            json!(["name", "name"]),
        ),
    ];
    for (what, built, pointer, list) in cases {
        let mut wire = valid.clone();
        *wire.pointer_mut(pointer).unwrap() = list;
        refused(
            what,
            serde_json::to_value(&built),
            wire.clone(),
            ("table", None),
        );
        assert!(
            serde_json::from_value::<Table>(wire).is_err(),
            "{what}: read"
        );
    }

    // A relation without fields: dropped when sent (as one whose fields are all hidden),
    // refused when read.
    let built = table().search(
        SearchSpec::fields(["name"]).relation(SearchRelation::new("brand", Vec::<String>::new())),
    );
    assert!(
        to_json(&built)["search"]
            .get("relations")
            .is_none_or(|r| r == &json!([]))
    );
    assert_valid("table", None, &to_json(&built));
    let mut wire = valid;
    *wire.pointer_mut("/search/relations/0/fields").unwrap() = json!([]);
    assert!(!errors("table", None, &wire).is_empty());
    assert!(serde_json::from_value::<Table>(wire).is_err());

    // R2b (round 6 nit): pagination sizes, `perPageOptions`, `dependsOnSensitive` and
    // `translatable` lists, both ways.
    let paged = |per_page: u32, options: Option<Vec<u32>>| {
        let mut table = table().per_page(per_page);
        table.pagination.as_mut().unwrap().per_page_options = options;
        table
    };
    let valid = to_json(&paged(25, Some(vec![10, 25, 500])));
    assert_valid("table", None, &valid);
    assert_eq!(
        serde_json::from_value::<Table>(valid.clone()).unwrap(),
        paged(25, Some(vec![10, 25, 500]))
    );
    for (what, built, pointer, value) in [
        ("perPage 0", paged(0, None), "/pagination/perPage", json!(0)),
        (
            "perPage 501",
            paged(501, None),
            "/pagination/perPage",
            json!(501),
        ),
        (
            "perPageOptions twice",
            paged(10, Some(vec![10, 10])),
            "/pagination/perPageOptions",
            json!([10, 10]),
        ),
        (
            "perPageOptions empty",
            paged(10, Some(vec![])),
            "/pagination/perPageOptions",
            json!([]),
        ),
        (
            "perPageOptions 0",
            paged(10, Some(vec![0, 10])),
            "/pagination/perPageOptions",
            json!([0, 10]),
        ),
        (
            "perPageOptions 501",
            paged(10, Some(vec![10, 501])),
            "/pagination/perPageOptions",
            json!([10, 501]),
        ),
    ] {
        let mut wire = valid.clone();
        match wire.pointer_mut(pointer) {
            Some(slot) => *slot = value,
            None => {
                wire["pagination"]["perPageOptions"] = value;
            }
        }
        refused(
            what,
            serde_json::to_value(&built),
            wire.clone(),
            ("table", None),
        );
        assert!(
            serde_json::from_value::<Table>(wire).is_err(),
            "{what}: read"
        );
    }

    let mut sensitive = Column::text("phone_digits");
    sensitive.depends_on_sensitive = Some(vec!["phone".to_owned(), "phone".to_owned()]);
    let built = table().column(Column::text("phone")).column(sensitive);
    let mut column = Column::text("phone_digits");
    column.depends_on_sensitive = Some(vec!["phone".to_owned()]);
    let valid = to_json(&table().column(Column::text("phone")).column(column));
    assert_valid("table", None, &valid);
    let mut wire = valid;
    wire["columns"][3]["dependsOnSensitive"] = json!(["phone", "phone"]);
    refused(
        "dependsOnSensitive twice",
        serde_json::to_value(&built),
        wire.clone(),
        ("table", None),
    );
    assert!(serde_json::from_value::<Table>(wire).is_err());

    for (what, locales) in [
        ("translatable twice", vec!["en", "en"]),
        ("translatable empty", vec![]),
    ] {
        let mut field = Field::text("title");
        field.translatable = Some(Some(locales.iter().map(|l| (*l).to_owned()).collect()));
        let mut wire = to_json(&Field::text("title"));
        wire["translatable"] = json!(locales);
        refused(
            what,
            serde_json::to_value(&field),
            wire.clone(),
            ("field", None),
        );
        assert!(
            serde_json::from_value::<Field>(wire).is_err(),
            "{what}: read"
        );
    }
    let mut field = Field::text("title");
    field.translatable = Some(Some(vec!["en".to_owned(), "uk".to_owned()]));
    assert_valid("field", None, &to_json(&field));
    field.translatable = Some(None);
    assert_valid("field", None, &to_json(&field));

    // FormRef fill keys are names.
    let mut form_ref = FormRef::new("items.create");
    form_ref.fill = Some([("../x".to_owned(), json!("$q"))].into());
    let wire = json!({"form": "items.create", "fill": {"../x": "$q"}});
    refused(
        "fill",
        serde_json::to_value(&form_ref),
        wire.clone(),
        ("common", Some("formRef")),
    );
    assert!(serde_json::from_value::<FormRef>(wire).is_err());
    form_ref.fill = Some([("name".to_owned(), json!("$q"))].into());
    assert_valid("common", Some("formRef"), &to_json(&form_ref));
}

/// Round 5 S2: `xk.i18n` follows `i18n.schema.json` both ways: keys in the `ui`, `table`,
/// `form` and `auth` namespaces, values of 1 to 500 characters without `<` or `>`. Markup,
/// empty or overlong values and other keys fail to serialize and to read; our checks agree
/// with the schema on every case.
#[test]
fn i18n_dictionaries_carry_no_markup_and_stay_in_their_namespaces() {
    use support::errors;
    use xitekit_core::{is_i18n_key, is_i18n_value};

    let with = |key: &str, text: &str| {
        let mut shared = SharedProps::guest("en");
        shared.i18n.insert(key.to_owned(), text.to_owned());
        shared
    };
    let wire = |key: &str, text: &str| json!({"locale": "en", "i18n": {key: text}});

    let good = [
        ("ui.save", "Save"),
        ("auth.sign_in", "Sign in"),
        ("table.empty", "Nothing found"),
        ("form.required", "{field} is required"),
        ("ui.pagination.page_of", "Page {page} of {last}"),
        ("ui.a1_b", "x"),
        ("ui.save", "a & b \u{e9} \"quoted\" 'x'"),
    ];
    let long = "a".repeat(500);
    let longer = "a".repeat(501);
    let multibyte = "\u{e9}".repeat(500);
    let mut cases: Vec<(&str, &str, bool)> =
        good.iter().map(|&(key, text)| (key, text, true)).collect();
    cases.extend([
        ("ui.save", long.as_str(), true),
        ("ui.save", multibyte.as_str(), true),
        ("ui.save", "<img src=x onerror=alert(1)>", false),
        ("ui.save", "<b>x</b>", false),
        ("ui.save", "a > b", false),
        ("ui.save", "a < b", false),
        ("ui.save", "", false),
        ("ui.save", longer.as_str(), false),
        ("save", "Save", false),
        ("app.save", "Save", false),
        ("ui", "Save", false),
        ("ui.", "Save", false),
        ("ui..save", "Save", false),
        ("ui.Save", "Save", false),
        ("ui.1save", "Save", false),
        ("ui.save-now", "Save", false),
        ("UI.save", "Save", false),
        ("ui.save.", "Save", false),
        (".ui.save", "Save", false),
        ("", "Save", false),
    ]);
    for (key, text, ok) in cases {
        let schema = errors("i18n", None, &json!({key: text})).is_empty();
        assert_eq!(schema, ok, "schema: {key:?} = {text:?}");
        assert_eq!(
            is_i18n_key(key) && is_i18n_value(text),
            ok,
            "{key:?} = {text:?}"
        );
        let sent = serde_json::to_value(with(key, text));
        let read = serde_json::from_value::<SharedProps>(wire(key, text));
        assert_eq!(sent.is_ok(), ok, "serialize {key:?} = {text:?}");
        assert_eq!(read.is_ok(), ok, "deserialize {key:?} = {text:?}");
        if let Ok(sent) = sent {
            assert_eq!(sent["i18n"][key], text);
            support::assert_valid("shared-props", None, &sent);
        }
    }
    // The review's probes: the markup never reaches the wire.
    let text = serde_json::to_string(&with("ui.save", "<img src=x onerror=alert(1)>"));
    assert!(text.is_err());
    assert!(
        serde_json::from_value::<SharedProps>(
            json!({"locale": "en", "i18n": {"ui.save": "<b>x</b>"}})
        )
        .is_err()
    );
    // Through a whole page too.
    let page = Page::form(auth::login()).shared(with("ui.save", "<b>x</b>"));
    assert!(page.to_props().is_err());
}

/// Round 5 S1: `encode_local_href` (the Inertia page `url`) encodes what the `localHref` rule
/// refuses but encoding can fix, leaves a valid target unchanged and never makes an invalid
/// path valid by hiding a dot-segment, an encoded `.`/`/`/`\` or a raw backslash; whatever it
/// returns, our check and the schema agree on it.
#[test]
fn page_urls_are_encoded_into_local_hrefs_where_they_can_be() {
    use support::errors;
    use xitekit_core::{check_local_href, encode_local_href};

    let schema_ok = |url: &str| errors("common", Some("localHref"), &json!(url)).is_empty();
    for &url in URL_CANDIDATES {
        let encoded = encode_local_href(url);
        assert_eq!(
            check_local_href(&encoded).is_ok(),
            schema_ok(&encoded),
            "{url:?} -> {encoded:?}"
        );
        if check_local_href(url).is_ok() {
            assert_eq!(encoded, url, "a valid target stays as it is");
        }
        assert_eq!(encode_local_href(&encoded), encoded, "idempotent: {url:?}");
    }
    // Encodable: the review's probes and their siblings.
    for (raw, encoded) in [
        ("/login?x=a\\b", "/login?x=a%5Cb"),
        ("/admin/items?search=a\\b", "/admin/items?search=a%5Cb"),
        (
            "/admin/items?search=C:\\x y\tz",
            "/admin/items?search=C:%5Cx%20y%09z",
        ),
        (
            "/x?a=\u{a0}\u{3000}\u{feff}\u{85}\u{2028}",
            "/x?a=%C2%A0%E3%80%80%EF%BB%BF%C2%85%E2%80%A8",
        ),
        ("/x?a=\u{7f}\u{0}", "/x?a=%7F%00"),
        ("/x?q#frag\\x", "/x?q#frag%5Cx"),
        ("/reset-password/a[b]", "/reset-password/a%5Bb%5D"),
        ("/reset-password/a\"b", "/reset-password/a%22b"),
        ("/r/{x}|^`<>", "/r/%7Bx%7D%7C%5E%60%3C%3E"),
        ("/r/caf\u{e9}", "/r/caf%C3%A9"),
        ("/r/100%", "/r/100%25"),
        ("/r/%zz", "/r/%25zz"),
        ("/r/%41?q={x}[y]", "/r/%41?q={x}[y]"),
        ("/dashboard?{x}", "/dashboard?{x}"),
        ("/login?x=%5C", "/login?x=%5C"),
    ] {
        assert_eq!(encode_local_href(raw), encoded, "{raw:?}");
        assert!(check_local_href(encoded).is_ok(), "{encoded:?}");
        assert!(schema_ok(encoded), "{encoded:?}");
    }
    // Not encodable: still refused after encoding, by both.
    for raw in [
        "/reset-password/a%2Fb",
        "/reset-password/%2e%2e",
        "/reset-password/%2E",
        "/reset-password/..",
        "/reset-password/.",
        "/reset-password/a\\b",
        "/reset-password/a%5Cb",
        "/reset-password/a%5cb",
        "/a//b",
        "//evil.example/x",
        "/\\evil.example",
        "\\\\evil.example",
        "https://evil.example/",
        "relative/x",
        "",
    ] {
        let encoded = encode_local_href(raw);
        assert!(
            check_local_href(&encoded).is_err(),
            "{raw:?} -> {encoded:?}"
        );
        assert!(!schema_ok(&encoded), "{raw:?} -> {encoded:?}");
    }
    // Too long once encoded.
    let long = format!("/x?q={}", "\\".repeat(700));
    assert!(check_local_href(&encode_local_href(&long)).is_err());
}

/// Every same-origin target fails closed with an off-site, dot-segment or encoded value, on
/// each site that carries one: auth, save and command redirects, `redirectAfterSave`, command
/// `href`, client action `url` and row links. Display links (`href`) keep http(s).
#[test]
fn action_targets_are_same_origin() {
    use xitekit_core::{
        ClientAction, CommandResponse, FormPage, LocalHref, SaveResponse, SaveStatus,
        check_local_href,
    };

    let sites = |href: &str| -> Vec<(&'static str, serde_json::Result<Value>)> {
        let mut page = FormPage::default();
        page.redirect_after_save = Some(href.into());
        vec![
            (
                "auth redirect",
                serde_json::to_value(auth::AuthResponse::redirect(href)),
            ),
            (
                "save redirect",
                serde_json::to_value(SaveResponse::new(SaveStatus::Created).redirect(href)),
            ),
            (
                "command redirect",
                serde_json::to_value(CommandResponse::new().redirect(href)),
            ),
            ("redirectAfterSave", serde_json::to_value(&page)),
            (
                "command href",
                serde_json::to_value(Command::link("c", "C", href).icon("i-lucide-circle")),
            ),
            (
                "client action",
                serde_json::to_value(ClientAction::Url(href.into())),
            ),
            (
                "row link",
                serde_json::to_value(Row::new(1).link("open", href)),
            ),
            ("local href", serde_json::to_value(LocalHref::new(href))),
        ]
    };
    for &url in URL_CANDIDATES {
        let allowed = check_local_href(url).is_ok();
        for (site, result) in sites(url) {
            assert_eq!(result.is_ok(), allowed, "{site} with {url:?}");
        }
        assert_eq!(
            serde_json::from_value::<LocalHref>(json!(url)).is_ok(),
            allowed,
            "{url:?}"
        );
    }
    for off_site in [
        "https://evil.example/x",
        "//evil.example/x",
        "/\\evil.example",
        "\\\\evil.example",
        "javascript:alert(1)",
        "JavaScript:alert(1)",
        "data:text/html,x",
        "vbscript:x",
        "/%2e%2e/logout",
        "/%2F%2Fevil.example",
        "/%5Cevil.example",
        "/a/../b",
        " /login",
        "/\t/evil.example",
        "/\n/evil.example",
        "/\r/evil.example",
    ] {
        assert!(check_local_href(off_site).is_err(), "{off_site:?}");
    }

    // Valid targets validate where they are used.
    assert_valid(
        "auth",
        Some("response"),
        &to_json(&auth::AuthResponse::redirect("/dashboard?tab=1#top")),
    );
    assert_valid(
        "form",
        Some("saveResponse"),
        &to_json(&SaveResponse::new(SaveStatus::Updated).redirect("/admin/items/7")),
    );
    assert_valid(
        "command",
        Some("buttonResponse"),
        &to_json(
            &CommandResponse::new()
                .redirect("/admin/items")
                .toast(Toast::new("t", ToastType::Success, "Archived.")),
        ),
    );
    // A display link may leave the app; an action target may not.
    assert!(serde_json::to_value(Cell::new("x").href("https://example.com/docs")).is_ok());
    assert!(
        serde_json::to_value(
            Command::link("docs", "Docs", "https://example.com/docs").icon("i-lucide-circle")
        )
        .is_err()
    );
}

/// `common.schema.json#/$defs/key`: a string key is never empty, longer than 191 characters,
/// `.` or `..`.
#[test]
fn keys_are_one_path_segment() {
    use xitekit_core::Key;

    // Spec 372ed21: `/` and `\\` never appear in a string key either (a same-origin path
    // cannot carry `%2F` or `%5C`).
    for bad in [".", "..", "", "a/b", "/", "a\\b", "\\", "../x"] {
        assert!(serde_json::to_value(Key::from(bad)).is_err(), "{bad:?}");
        assert!(serde_json::to_value(Row::new(bad)).is_err(), "{bad:?}");
        assert!(
            serde_json::from_value::<Key>(json!(bad)).is_err(),
            "{bad:?}"
        );
    }
    assert!(serde_json::to_value(Key::from("a".repeat(192))).is_err());
    for good in ["...", ".a", "a.b", "a%2Fb", "a b", "ключ"] {
        assert_valid("common", Some("key"), &to_json(&Key::from(good)));
    }
    assert_valid("common", Some("key"), &to_json(&Key::from(u64::MAX)));
}

/// A made-up value for the D20 tests; never a real credential.
const SYNTHETIC_SECRET: &str = "Synthetic-Pass-1";

/// D20: a password input is never pre-filled, whatever the form was built from.
#[test]
fn password_inputs_are_never_prefilled() {
    let profile = auth::profile_password();
    let names: Vec<String> = profile.password_inputs().collect();
    assert_eq!(
        names,
        ["current_password", "password", "password_confirmation"]
    );
    for name in &names {
        let echoed = auth::profile_password().value(name.as_str(), SYNTHETIC_SECRET);
        let error = serde_json::to_value(&echoed).unwrap_err().to_string();
        assert!(error.contains(name.as_str()), "{error}");
        // The value itself is never quoted in the error.
        assert!(!error.contains(SYNTHETIC_SECRET), "{error}");
        // Cleared again, the form is valid.
        assert_valid("auth", None, &to_json(&echoed.without_password_values()));
    }
    // Absent, "" and null are allowed; other values are not.
    for allowed in [json!(""), Value::Null] {
        assert!(serde_json::to_value(auth::login().value("password", allowed)).is_ok());
    }
    for other in [json!(" "), json!(0), json!(false), json!(["x"])] {
        assert!(serde_json::to_value(auth::login().value("password", other)).is_err());
    }
    // Non-password input may come back in `values` (D20).
    let again = auth::login().value("email", "user@example.test");
    assert_valid("auth", None, &to_json(&again));
    // A general form's password field follows the same rule, including its confirmation.
    let form = Form::new("f", "/_xk/form/f")
        .field(Field::password("pin").confirmation())
        .value("pin_confirmation", SYNTHETIC_SECRET);
    assert!(serde_json::to_value(&form).is_err());
    // And a Xitekit page that would echo one fails as a whole.
    let page = Page::form(auth::login().value("password", SYNTHETIC_SECRET))
        .shared(SharedProps::guest("en"));
    assert!(page.to_props().is_err());
}

/// Checklist 2: a password value never shows in `Debug` output.
#[test]
fn debug_output_redacts_password_values() {
    let form = auth::profile_password()
        .value("current_password", SYNTHETIC_SECRET)
        .value("password_confirmation", SYNTHETIC_SECRET);
    let debug = format!("{form:?}");
    assert!(!debug.contains(SYNTHETIC_SECRET), "{debug}");
    assert!(debug.contains("[redacted]"));
    let page = format!("{:?}", Page::form(form));
    assert!(!page.contains(SYNTHETIC_SECRET), "{page}");
    // Other values stay readable.
    assert!(
        format!("{:?}", auth::login().value("email", "user@example.test"))
            .contains("user@example.test")
    );
}

/// The Inertia `url` of a Xitekit page is same-origin (`page.schema.json`).
#[test]
fn xitekit_page_urls_are_same_origin() {
    use xitekit_core::Envelope;

    let envelope = |component: &str, url: &str| -> Envelope {
        serde_json::from_value(
            json!({"component": component, "props": {}, "url": url, "version": ""}),
        )
        .unwrap()
    };
    for url in ["/login", "/admin/items?page=2", "/"] {
        assert!(
            serde_json::to_value(envelope("Xitekit", url)).is_ok(),
            "{url}"
        );
    }
    for url in [
        "//evil.example/x",
        "https://evil.example/x",
        "/\\evil.example",
        "javascript:alert(1)",
        "/a/../b",
        "/%2e%2e/x",
        "/\t/x",
        "/login?q=\\x",
    ] {
        // Built in code, it does not serialize; read, it is refused (round 2 N4).
        let mut built = envelope("Welcome", url);
        built.component = "Xitekit".into();
        assert!(serde_json::to_value(&built).is_err(), "{url:?}");
        let read = serde_json::from_value::<Envelope>(
            json!({"component": "Xitekit", "props": {}, "url": url, "version": ""}),
        );
        assert!(read.is_err(), "{url:?}");
    }
    // Other components keep the generic envelope rule.
    assert!(serde_json::to_value(envelope("Welcome", "/a/../b")).is_ok());

    // Round 5 N1: `extra` cannot write an envelope key a second time (a parser keeps the last
    // one, so `extra.url` would replace the checked `url`), whatever the component.
    for component in ["Xitekit", "Welcome"] {
        for (key, value) in [
            ("url", json!("//evil.example/x")),
            ("component", json!("Other")),
            ("props", json!({"schema": 1})),
            ("version", json!("x")),
        ] {
            let mut env = envelope(component, "/x");
            env.extra.insert(key.into(), value);
            assert!(serde_json::to_string(&env).is_err(), "{component} {key}");
        }
        let mut env = envelope(component, "/x");
        env.extra.insert("flash".into(), json!({"a": 1}));
        let text = serde_json::to_string(&env).unwrap();
        assert_eq!(text.matches("\"url\"").count(), 1);
        assert!(text.contains("\"flash\""));
    }
}

/// Checklist 3: a hidden column's name is not in another column's `dependsOnSensitive`.
#[test]
fn hidden_columns_are_not_named_by_visible_ones() {
    let mut total = Column::text("total").title("Total");
    total.depends_on_sensitive = Some(vec!["cost".into(), "price".into()]);
    let mut margin = Column::text("margin").title("Margin");
    margin.depends_on_sensitive = Some(vec!["cost".into()]);
    let table = Table::new("admin.items")
        .column(Column::text("price").title("Price"))
        .column(Column::text("cost").title("Cost").can("admin.items.cost"))
        .column(total)
        .column(margin)
        .authorize(&|_: &str| false);
    let json = to_json(&table);
    assert_valid("table", None, &json);
    assert_eq!(json["columns"][1]["dependsOnSensitive"], json!(["price"]));
    assert!(json["columns"][2].get("dependsOnSensitive").is_none());
    assert!(!json.to_string().contains("cost"));
}

/// Command keys and field names end up in endpoint paths the client builds
/// (`{endpoint}/buttons/{key}`, `{endpoint}/upload/{name}`): they are one plain segment, and a
/// key or name that is not fails to serialize and to deserialize.
#[test]
fn keys_and_names_are_plain_segments() {
    use xitekit_core::{is_command_key, is_name};

    for bad in [
        "..",
        "../logout",
        "a/b",
        "a%2fb",
        "A",
        "a b",
        "",
        "1a",
        "a\\b",
        "a?x",
    ] {
        assert!(!is_command_key(bad), "{bad:?}");
        assert!(
            serde_json::to_value(Command::row_action(bad, "X").icon("i-lucide-circle")).is_err(),
            "{bad:?}"
        );
        assert!(
            serde_json::from_value::<Command>(
                json!({"key": bad, "scope": "row", "kind": "action"})
            )
            .is_err()
        );
    }
    for bad in [
        "..",
        "a.b",
        "a/b",
        "a-b",
        "",
        "1a",
        "a b",
        "values.password",
    ] {
        assert!(!is_name(bad), "{bad:?}");
        assert!(serde_json::to_value(Field::text(bad)).is_err(), "{bad:?}");
    }
    assert!(serde_json::to_value(Field::text("a".repeat(129))).is_err());
    assert!(
        serde_json::to_value(Command::row_action("a".repeat(65), "X").icon("i-lucide-circle"))
            .is_err()
    );
    for good in ["archive", "bulk-delete", "set_status2"] {
        assert_valid(
            "command",
            None,
            &to_json(&Command::row_action(good, "X").icon("i-lucide-circle")),
        );
    }
    for good in ["name", "_x", "password_confirmation", "A1"] {
        assert!(is_name(good), "{good}");
        assert_valid("field", None, &to_json(&Field::text(good)));
    }
}

/// Passwords are never trimmed: a password input with `trim: true` fails to serialize, inside
/// a form too, and fails to read (`field/invalid/password-trimmed.json`).
#[test]
fn password_inputs_are_never_trimmed() {
    let trimmed = Field::password("password").trim(true);
    let error = serde_json::to_value(&trimmed).unwrap_err().to_string();
    assert!(error.contains("password"), "{error}");
    let form = Form::new("f", "/_xk/form/f").field(Field::password("pin").trim(true));
    assert!(serde_json::to_value(&form).is_err());
    // Built without `trim`, a password input is also fine: absent means not trimmed.
    let untouched = Field::input(xitekit_core::InputType::Password, "pin");
    assert_valid("field", None, &to_json(&untouched));
    assert_valid("field", None, &to_json(&Field::password("pin").trim(false)));
    // Other text inputs may trim.
    assert_valid("field", None, &to_json(&Field::text("name").trim(true)));
    let mut trimmed = fixture("field/invalid/password-trimmed.json");
    assert!(serde_json::from_value::<Field>(trimmed.clone()).is_err());
    // The same field with `trim: false` reads.
    trimmed["trim"] = json!(false);
    assert!(serde_json::from_value::<Field>(trimmed).is_ok());
}

/// Round 2 B1: a masked cell is `{v: mask}` plus at most `class`, `color` and `icon`, and a
/// masked column is never an oracle for the raw value (§6a.3, columns.md).
#[test]
fn masked_cells_and_columns_never_reveal_the_raw_value() {
    use xitekit_core::{Decoration, Href, Mask};

    const RAW: &str = "+380501234567";
    let mask = "•••• •• 4567";

    // The review's probe: builders chained onto a masked cell fail instead of serializing.
    let probe = Cell::masked(mask)
        .text("050 123 4567")
        .href(Href::parse(format!("tel:{RAW}")).unwrap());
    assert!(serde_json::to_value(&probe).is_err());
    let phone = || Column::text("phone").masked(Mask::phone(4));
    let table = || Table::new("t").column(Column::text("name")).column(phone());
    let data = |cell: Cell| {
        TableData::new(
            vec![Row::new(1).cell("name", Cell::new("A")).cell("phone", cell)],
            TableMeta::paginate(1, 25, 1),
        )
    };
    let page = |cell: Cell| Page::table(table(), data(cell)).to_props();
    let error = page(probe).unwrap_err().to_string();
    assert!(error.contains("`text`"), "{error}");
    assert!(
        !error.contains(RAW) && !error.contains("050 123"),
        "{error}"
    );

    // Every key that could rebuild the raw value, one at a time, both directions.
    let base = json!({"v": mask, "masked": true});
    for (key, value) in [
        ("text", json!("050 123 4567")),
        ("format", json!("phone")),
        ("formatted", json!("+380 50 123 4567")),
        ("id", json!(7)),
        ("href", json!(format!("tel:{RAW}"))),
        ("href", Value::Null),
        ("tooltip", json!(RAW)),
        ("popover", json!(RAW)),
        ("copy", json!(RAW)),
        ("filter", json!({"name": "phone", "value": RAW})),
        ("highlight", json!(["4567"])),
        ("items", json!([{"label": RAW}])),
        ("more", json!(1)),
        ("media", json!([])),
        ("props", json!({"raw": RAW})),
    ] {
        let mut cell = base.clone();
        cell[key] = value;
        assert!(
            serde_json::from_value::<Cell>(cell.clone()).is_err(),
            "{cell}"
        );
        // Built in code (the keys are public) it does not serialize either.
        let mut built: Cell = serde_json::from_value(base.clone()).unwrap();
        let unmasked: Cell = serde_json::from_value({
            let mut c = cell.clone();
            c["masked"] = json!(false);
            c
        })
        .unwrap();
        built.text.clone_from(&unmasked.text);
        built.format = unmasked.format;
        built.formatted.clone_from(&unmasked.formatted);
        built.id.clone_from(&unmasked.id);
        built.href.clone_from(&unmasked.href);
        built.tooltip.clone_from(&unmasked.tooltip);
        built.popover.clone_from(&unmasked.popover);
        built.copy.clone_from(&unmasked.copy);
        built.filter.clone_from(&unmasked.filter);
        built.highlight.clone_from(&unmasked.highlight);
        built.items.clone_from(&unmasked.items);
        built.more = unmasked.more;
        built.media.clone_from(&unmasked.media);
        built.props.clone_from(&unmasked.props);
        assert!(serde_json::to_value(&built).is_err(), "{cell}");
    }
    // `v` is the mask string: not structured, not null, not absent.
    for v in [
        json!({"country": "UA", "number": RAW}),
        Value::Null,
        json!(4567),
        json!(["4567"]),
    ] {
        assert!(serde_json::from_value::<Cell>(json!({"v": v, "masked": true})).is_err());
    }
    assert!(serde_json::from_value::<Cell>(json!({"masked": true})).is_err());

    // What a masked cell may carry passes and validates.
    let allowed = Cell::masked(mask)
        .class("font-mono")
        .color("gray")
        .icon("i-lock");
    let props = Value::Object(page(allowed).unwrap());
    assert_eq!(
        props["data"]["rows"][0]["cells"]["phone"],
        json!({"v": mask, "masked": true, "class": "font-mono", "color": "gray", "icon": "i-lock"})
    );
    assert_valid("table", None, &props["schema"]);
    assert_valid("table-data", None, &props["data"]);
    assert!(!props.to_string().contains(RAW));

    // A masked column: a raw (or unmasked) cell, or a mask string its mask cannot produce, is
    // refused, not sent. A null value stays null (D113).
    for raw in [
        Cell::new(RAW),
        Cell::new(RAW).text(mask),
        Cell::masked(RAW),
        Cell::masked("•••• 4567"),
        Cell::masked("•••• •• 45a7"),
        Cell::masked("••••••••"),
        {
            let mut cell = Cell::null();
            cell.masked = Some(true);
            cell
        },
    ] {
        assert!(page(raw).is_err());
    }
    assert!(page(Cell::null()).is_ok());
    assert!(page(Mask::phone(4).cell(&json!(RAW))).is_ok());
    assert!(page(Mask::phone(4).cell(&Value::Null)).is_ok());
    let widget = Dashboard::new("d").widget(Widget::table("w", table(), data(Cell::new(RAW))));
    assert!(serde_json::to_value(&widget).is_err());
    assert!(serde_json::to_value(TableWidgetResponse::new(table(), data(Cell::new(RAW)))).is_err());
    // ... unless the column is hidden: then its cells are dropped.
    let hidden = Table::new("t")
        .column(Column::text("name"))
        .column(phone().visible_if(false));
    let props = Value::Object(
        Page::table(hidden, data(Cell::new(RAW)))
            .to_props()
            .unwrap(),
    );
    assert!(!props.to_string().contains(RAW), "{props}");

    // The column rules, both directions (the review's probe 2 is the sortable case).
    assert_valid("column", None, &to_json(&phone().revealable()));
    let oracles = [
        phone().sortable(),
        phone().sortable_by("phone_raw"),
        {
            let mut column = phone();
            column.filterable = Some(json!("phone"));
            column
        },
        {
            let mut column = phone();
            column.searchable = Some(true);
            column
        },
        phone().decoration(Decoration::Copy),
        phone().decoration(Decoration::Link),
        phone().decoration(Decoration::QuickFilter {
            filter: "phone".into(),
        }),
        {
            let mut column = Column::text("phone");
            column.masked = Some(true);
            column
        },
        Column::text("phone").revealable(),
    ];
    for column in oracles {
        let json = serde_json::to_value(&column);
        assert!(json.is_err(), "{json:?}");
        let table = Table::new("t").column(column);
        assert!(
            Page::table(table, data(Cell::masked(mask)))
                .to_props()
                .is_err()
        );
    }
    // `false` and the decorations without the raw value stay allowed.
    let mut quiet = phone().decoration(Decoration::Tooltip);
    quiet.sortable = Some(json!(false));
    quiet.filterable = Some(json!(false));
    quiet.searchable = Some(false);
    assert_valid("column", None, &to_json(&quiet));
    for bad in [
        json!({"type": "text", "name": "p", "masked": true}),
        json!({"type": "text", "name": "p", "masked": true, "mask": {"kind": "phone"}, "sortable": "p"}),
        json!({"type": "text", "name": "p", "masked": true, "mask": {"kind": "phone"}, "searchable": true}),
        json!({"type": "text", "name": "p", "revealable": true}),
        json!({"type": "text", "name": "p", "masked": true, "mask": {"kind": "phone", "keep": 9}}),
    ] {
        assert!(
            serde_json::from_value::<Column>(bad.clone()).is_err(),
            "{bad}"
        );
    }
    assert!(serde_json::to_value(Mask::phone(9)).is_err());
    assert_valid("common", Some("mask"), &to_json(&Mask::phone(8)));

    // The table never sorts or searches by a masked column, in its schema or its meta.
    let sorted = table().sort("name", ["name", "phone"]);
    assert!(serde_json::to_value(&sorted).is_err());
    let sorted = table().sort("-phone", ["name"]);
    assert!(serde_json::to_value(&sorted).is_err());
    let searched = table().search(SearchSpec::fields(["name", "phone"]));
    assert!(serde_json::to_value(&searched).is_err());
    let meta = |edit: fn(&mut TableMeta)| {
        let mut data = data(Cell::masked(mask));
        edit(&mut data.meta);
        Page::table(table(), data).to_props()
    };
    assert!(meta(|_| {}).is_ok());
    assert!(meta(|m| m.sort = "name,-phone".into()).is_err());
    assert!(
        meta(|m| {
            m.filters.insert(
                "phone".into(),
                xitekit_core::FilterValue::Scalar(RAW.into()),
            );
        })
        .is_err()
    );
    assert!(
        meta(|m| {
            m.search.fields.insert("phone".into(), "4567".into());
        })
        .is_err()
    );
}

/// Round 2 S3: `attrs` never carry an event handler or `style`, class lists never carry markup
/// or quotes, on every type that has them, both directions; a password input gets no `value`
/// through `attrs` either.
#[test]
fn attributes_and_classes_cannot_inject_markup() {
    use support::errors;
    use xitekit_core::{is_attr_name, is_css_class};

    // The checks agree with the schema patterns.
    let mut problems = Vec::new();
    for name in [
        "inputmode",
        "data-x",
        "aria-label",
        "xlink:href",
        "a_b",
        "A",
        "maxlength",
        "value",
        "onfocus",
        "onFocus",
        "ONCLICK",
        "oN",
        "on",
        "on-x",
        "o",
        "online",
        "style",
        "Style",
        "STYLE",
        "styles",
        "style-x",
        "xstyle",
        "1a",
        "-a",
        "_a",
        "a b",
        "a\"",
        "a=b",
        "a.b",
        "",
        "é",
        "a\u{0}",
        "a/b",
    ] {
        let schema = errors("common", Some("attrs"), &json!({ name: "x" })).is_empty();
        if is_attr_name(name) != schema {
            problems.push(format!("attr {name:?}: ours {}, schema {schema}", !schema));
        }
    }
    let long = "a".repeat(512);
    let too_long = "é".repeat(513);
    for class in [
        "",
        "font-mono text-sm",
        "md:w-1/2 [&>*]:p-2",
        "x\" onmouseover=\"a",
        "x'",
        "a<b",
        "a>b",
        "a`b",
        "é",
        long.as_str(),
        too_long.as_str(),
        "a\nb",
    ] {
        let schema = errors("common", Some("cssClass"), &json!(class)).is_empty();
        if is_css_class(class) != schema {
            problems.push(format!(
                "class {class:?}: ours {}, schema {schema}",
                !schema
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));

    // The review's probes.
    let field = Field::text("n")
        .attr("onfocus", "alert(1)")
        .attr("style", "x");
    assert!(serde_json::to_value(&field).is_err());
    let form = Form::new("f", "/_xk/form/f").field(field);
    assert!(serde_json::to_value(&form).is_err());
    assert!(
        serde_json::from_value::<Field>(
            json!({"type": "text", "name": "n", "attrs": {"onfocus": "x()"}})
        )
        .is_err()
    );
    for value in [Value::Null, json!([1]), json!({"a": 1})] {
        assert!(
            serde_json::from_value::<Field>(
                json!({"type": "text", "name": "n", "attrs": {"inputmode": value}})
            )
            .is_err()
        );
    }
    let ok = Field::text("n")
        .attr("inputmode", "numeric")
        .attr("maxlength", 9);
    assert_valid("field", None, &to_json(&ok));

    // No pre-filled password through `attrs` (D20), in any case.
    for key in ["value", "VALUE", "Value"] {
        let password = Field::password("password").attr(key, "Synthetic-1");
        assert!(serde_json::to_value(&password).is_err(), "{key}");
        let form = auth::login();
        let mut fields = form.fields.clone();
        fields[1] = Field::password("password")
            .autocomplete("current-password")
            .attr(key, "x");
        let mut form = form;
        form.fields = fields;
        assert!(serde_json::to_value(&form).is_err());
        // The same form without the attribute serializes (a preset's password input declares
        // `autocomplete`, `presetRules`).
        form.fields[1] = Field::password("password").autocomplete("current-password");
        assert!(serde_json::to_value(&form).is_ok());
    }
    assert!(serde_json::to_value(Field::text("t").attr("value", "x")).is_ok());

    // Every class: column, field, command, cell and row, both directions.
    let bad = "x\" onmouseover=\"a";
    assert!(serde_json::to_value(Column::text("name").class(bad)).is_err());
    assert!(serde_json::to_value(Field::text("n").class(bad)).is_err());
    let mut command = Command::row_action("archive", "Archive").icon("i-lucide-circle");
    command.class = Some(bad.into());
    assert!(serde_json::to_value(&command).is_err());
    assert!(serde_json::to_value(Cell::new("a").class(bad)).is_err());
    assert!(serde_json::to_value(Cell::masked("••").class(bad)).is_err());
    let mut row = Row::new(1);
    row.class = Some(bad.into());
    assert!(serde_json::to_value(&row).is_err());
    let table = Table::new("t").column(Column::text("name"));
    let data = TableData::new(vec![row], TableMeta::paginate(1, 25, 1));
    assert!(Page::table(table, data).to_props().is_err());
    for json in [
        json!({"type": "text", "name": "n", "class": bad}),
        json!({"type": "text", "name": "n", "class": "a<b"}),
    ] {
        assert!(serde_json::from_value::<Field>(json.clone()).is_err());
        assert!(serde_json::from_value::<Column>(json).is_err());
    }
    assert!(serde_json::from_value::<Cell>(json!({"v": 1, "class": "a'b"})).is_err());
    assert!(serde_json::from_value::<Row>(json!({"key": 1, "cells": {}, "class": "a`b"})).is_err());
    assert!(
        serde_json::from_value::<Command>(
            json!({"key": "a", "scope": "row", "kind": "action", "class": "a>b"})
        )
        .is_err()
    );
    assert_valid(
        "column",
        None,
        &to_json(&Column::text("name").class("font-mono md:w-1/2")),
    );
}

/// Round 2 N5 and siblings: every name the client puts in a query or reads a cell by is a plain
/// name (or a dotted path for sort and search keys), both directions.
#[test]
fn column_sort_filter_and_search_names_are_plain() {
    use xitekit_core::{Decoration, FilterValue, is_path, is_sort_expression};

    let bad = ["a b/../c", "a]&x=1", "", "1a", "a-b", "é"];
    for name in bad {
        assert!(
            serde_json::to_value(Column::text(name)).is_err(),
            "{name:?}"
        );
        assert!(
            serde_json::from_value::<Column>(json!({"type": "text", "name": name})).is_err(),
            "{name:?}"
        );
        let mut filterable = Column::text("ok");
        filterable.filterable = Some(json!(name));
        assert!(serde_json::to_value(&filterable).is_err(), "{name:?}");
        let mut sources = Column::text("ok");
        sources.depends_on_sensitive = Some(vec![name.into()]);
        assert!(serde_json::to_value(&sources).is_err(), "{name:?}");
        let quick = Column::text("ok").decoration(Decoration::QuickFilter {
            filter: name.into(),
        });
        assert!(serde_json::to_value(&quick).is_err(), "{name:?}");
        assert!(
            serde_json::to_value(Column::text("ok").sortable_by(name)).is_err(),
            "{name:?}"
        );

        // In the data: cell keys, filters, search keys, a cell's quick filter.
        let row = Row::new(1).cell(name, Cell::new("x"));
        assert!(
            serde_json::to_value(TableData::new(vec![row], TableMeta::paginate(1, 25, 1))).is_err()
        );
        let mut meta = TableMeta::paginate(1, 25, 1);
        meta.filters
            .insert(name.into(), FilterValue::Scalar("x".into()));
        assert!(serde_json::to_value(TableData::new(vec![], meta)).is_err());
        let mut meta = TableMeta::paginate(1, 25, 1);
        meta.search.fields.insert(name.into(), "x".into());
        assert!(serde_json::to_value(TableData::new(vec![], meta)).is_err());
        assert!(
            serde_json::from_value::<Cell>(json!({"v": 1, "filter": {"name": name, "value": 1}}))
                .is_err()
        );

        // In the table: sort and search keys.
        let table = || Table::new("t").column(Column::text("ok"));
        assert!(serde_json::to_value(table().sort("ok", [name])).is_err());
        assert!(serde_json::to_value(table().search(SearchSpec::fields([name]))).is_err());
    }
    for sort in ["-id,", ",", "a b", "id;drop", "--id", "-"] {
        assert!(!is_sort_expression(sort), "{sort:?}");
        let meta = TableMeta::paginate(1, 25, 1).sort(sort);
        assert!(serde_json::to_value(TableData::new(vec![], meta)).is_err());
        assert!(
            serde_json::to_value(
                Table::new("t")
                    .column(Column::text("ok"))
                    .sort(sort, ["ok"])
            )
            .is_err()
        );
    }
    assert!(is_sort_expression("-createdAt,brand.name"));
    assert!(is_path("brand.name") && !is_path("brand..name") && !is_path(".a"));
    let mut row = Row::new(1);
    row.buttons = Some(vec!["Archive".into()]);
    assert!(
        serde_json::to_value(TableData::new(vec![row], TableMeta::paginate(1, 25, 1))).is_err()
    );

    // Plain names and paths pass and validate.
    let table = Table::new("t")
        .column(Column::text("brand_name").sortable_by("brand.name"))
        .search(SearchSpec::fields(["brand_name"]))
        .sort("-brand.name", ["brand.name"]);
    assert_valid("table", None, &to_json(&table));
}

/// Round 2 N4: the checks that run when serializing also run when reading a form, a table or
/// an envelope (the envelope is in `xitekit_page_urls_are_same_origin`).
#[test]
fn reading_runs_the_same_checks() {
    let form = to_json(&Form::new("f", "/_xk/form/f").field(Field::text("a")));
    assert!(serde_json::from_value::<Form>(form.clone()).is_ok());
    for (key, value) in [
        ("endpoint", json!("//evil.example")),
        ("endpoint", json!("https://evil.example/x")),
        ("endpoint", json!("/_xk/a/../logout")),
    ] {
        let mut bad = form.clone();
        bad[key] = value;
        assert!(serde_json::from_value::<Form>(bad).is_err());
    }
    // D20: a password value is refused when read, too.
    let mut login = to_json(&auth::login());
    login["values"]["password"] = json!("Synthetic-1");
    assert!(serde_json::from_value::<Form>(login).is_err());
    // Links outside `auth.*` presets.
    let mut linked = form;
    linked["links"] = json!({"forgot": "/forgot-password"});
    assert!(serde_json::from_value::<Form>(linked).is_err());

    let table = to_json(&Table::new("t").column(Column::text("a")));
    assert!(serde_json::from_value::<Table>(table.clone()).is_ok());
    for (key, value) in [
        ("endpoint", json!("https://evil.example")),
        ("endpoint", json!("/_xk/table/../x")),
        ("columns", json!([])),
        ("sort", json!({"allowed": ["a b"]})),
        (
            "search",
            json!({"enabled": true, "fields": ["a"], "allowlist": ["b"]}),
        ),
    ] {
        let mut bad = table.clone();
        bad[key] = value;
        assert!(
            serde_json::from_value::<Table>(bad.clone()).is_err(),
            "{bad}"
        );
    }
}

/// Siblings of round 2 B1: a masked field shows its mask read-only, and a money cell carries
/// its display string.
#[test]
fn masked_fields_and_money_cells() {
    use xitekit_core::Mask;

    let phone = Field::text("phone").masked(Mask::phone(4));
    assert_valid("field", None, &to_json(&phone));
    let form = Form::new("f", "/_xk/form/f")
        .field(phone.clone())
        .value("phone", "•••• •• 4567");
    assert_valid("form", None, &to_json(&form));
    // A structured value is not a mask.
    let raw = Form::new("f", "/_xk/form/f")
        .field(phone.clone())
        .value("phone", json!({"country": "UA", "number": "+380501234567"}));
    assert!(serde_json::to_value(&raw).is_err());
    // Without the mask or the read-only flag, both directions.
    let mut editable = phone.clone();
    editable.readonly = None;
    assert!(serde_json::to_value(&editable).is_err());
    let mut maskless = phone;
    maskless.mask = None;
    assert!(serde_json::to_value(&maskless).is_err());
    for bad in [
        json!({"type": "text", "name": "p", "masked": true, "mask": {"kind": "phone"}}),
        json!({"type": "text", "name": "p", "masked": true, "readonly": true}),
    ] {
        assert!(serde_json::from_value::<Field>(bad).is_err());
    }

    // A money column's `formatOptions.precision` is 0..=8 (round 2 N7, sibling).
    let mut options = xitekit_core::TextFormatOptions::default();
    options.precision = Some(8);
    let column = Column::formatted("price", TextFormat::Money).format_options(options.clone());
    assert_valid("column", None, &to_json(&column));
    options.precision = Some(9);
    assert!(serde_json::to_value(column.format_options(options)).is_err());

    let amount = Money::new(Decimal::new(1250, 2), Currency::new("UAH").unwrap()).unwrap();
    let mut cell = Cell::money(amount, "12,50 ₴");
    assert_valid("table-data", Some("cell"), &to_json(&cell));
    cell.formatted = None;
    assert!(serde_json::to_value(&cell).is_err());
    assert!(
        serde_json::from_value::<Cell>(
            json!({"v": {"amount": "12.50", "currency": "UAH"}, "format": "money"})
        )
        .is_err()
    );
}

/// Round 2 N6: row `links` are kept only for visible row commands of kind `link`.
#[test]
fn row_links_belong_to_visible_row_link_commands() {
    let table = || {
        Table::new("t")
            .column(Column::text("name"))
            .command(
                Command::new(
                    "export",
                    xitekit_core::CommandScope::Global,
                    xitekit_core::CommandKind::Action,
                )
                .icon("i-lucide-circle"),
            )
            .command(Command::row_modal("edit", "Edit", FormRef::new("f")).icon("i-lucide-circle"))
            .command(Command::row_link("open", "Open").icon("i-lucide-circle"))
            .command(
                Command::row_link("audit", "Audit")
                    .icon("i-lucide-circle")
                    .can("admin.audit"),
            )
    };
    let data = TableData::new(
        vec![
            Row::new(1)
                .cell("name", Cell::new("A"))
                .link("export", "/x")
                .link("edit", "/e")
                .link("open", "/items/1")
                .link("audit", "/audit/1")
                .link("nope", "/n"),
        ],
        TableMeta::paginate(1, 25, 1),
    );
    assert!(Page::table(table(), data.clone()).to_props().is_err());
    let none: &[&str] = &[];
    let props = Value::Object(
        Page::table(table().authorize(none), data.clone())
            .to_props()
            .unwrap(),
    );
    assert_eq!(
        props["data"]["rows"][0]["links"],
        json!({"open": "/items/1"})
    );
    assert_valid("table-data", None, &props["data"]);
    let props = Value::Object(
        Page::table(table().authorize(&["admin.audit"][..]), data)
            .to_props()
            .unwrap(),
    );
    assert_eq!(
        props["data"]["rows"][0]["links"],
        json!({"audit": "/audit/1", "open": "/items/1"})
    );
}

/// Self-review sibling: ids of forms, tables, dashboards, widgets and menu entries, and the form
/// a `FormRef` opens (the client loads it by id), are identifiers, never paths.
#[test]
fn identifiers_are_never_paths() {
    use xitekit_core::is_identifier;

    let bad = ["../logout", "a/b", ".hidden", "A", "a b", "", "a%2f", "-a"];
    for id in bad {
        assert!(!is_identifier(id), "{id:?}");
        assert!(serde_json::to_value(FormRef::new(id)).is_err(), "{id:?}");
        assert!(serde_json::from_value::<FormRef>(json!({ "form": id })).is_err());
        let modal = Table::new("t")
            .column(Column::text("a"))
            .command(Command::row_modal("edit", "Edit", FormRef::new(id)).icon("i-lucide-circle"));
        assert!(serde_json::to_value(&modal).is_err(), "{id:?}");
        let form = Form::new(id, "/_xk/form/x").field(Field::text("a"));
        assert!(serde_json::to_value(&form).is_err(), "{id:?}");
        let table = Table::new(id)
            .endpoint("/_xk/table/x")
            .column(Column::text("a"));
        assert!(serde_json::to_value(&table).is_err(), "{id:?}");
        assert!(serde_json::to_value(Dashboard::new(id)).is_err(), "{id:?}");
        let widget = Dashboard::new("d").widget(Widget::stat(id, "Label", 1));
        assert!(serde_json::to_value(&widget).is_err(), "{id:?}");
        let menu = Menu::new().item(MenuItem::new(id, "Items", "/items"));
        assert!(serde_json::to_value(&menu).is_err(), "{id:?}");
    }
    // Read back too.
    let mut form = to_json(&Form::new("f", "/_xk/form/f").field(Field::text("a")));
    form["id"] = json!("../x");
    assert!(serde_json::from_value::<Form>(form).is_err());
    let mut table = to_json(&Table::new("t").column(Column::text("a")));
    table["id"] = json!("a/b");
    assert!(serde_json::from_value::<Table>(table).is_err());

    // The same builders with a good id serialize.
    assert!(serde_json::to_value(Dashboard::new("d")).is_ok());
    assert!(
        serde_json::to_value(Dashboard::new("d").widget(Widget::stat("w", "Label", 1))).is_ok()
    );
    assert!(serde_json::to_value(Menu::new().item(MenuItem::new("i", "Items", "/items"))).is_ok());
    assert!(serde_json::to_value(Form::new("f", "/_xk/form/x").field(Field::text("a"))).is_ok());
    assert!(is_identifier("admin.items.edit-form") && is_identifier("0"));
    assert_valid(
        "common",
        Some("formRef"),
        &to_json(&FormRef::new("admin.items.edit-form")),
    );
}

/// Self-review sibling: a hidden column whose sort key is a relation path (`brand.name`) is not
/// named by the SearchSpec's relations either; a relation left without fields goes.
#[test]
fn hidden_relation_columns_leave_the_search_relations() {
    use xitekit_core::SearchRelation;

    let table = || {
        Table::new("t")
            .column(Column::text("name"))
            .column(
                Column::text("brand_name")
                    .sortable_by("brand.name")
                    .can("brands.see"),
            )
            .column(
                Column::text("owner_email")
                    .sortable_by("owner.email")
                    .can("owners.see"),
            )
            .search(
                SearchSpec::fields(["name"])
                    .relation(SearchRelation::new("brand", ["name", "country"]))
                    .relation(SearchRelation::new("owner", ["email"]))
                    .allowlist(["name", "brand.name", "brand.country", "owner.email"]),
            )
    };
    let none: &[&str] = &[];
    let json = to_json(&table().authorize(none));
    assert_eq!(
        json["search"]["relations"],
        json!([{"path": "brand", "fields": ["country"]}])
    );
    assert_eq!(
        json["search"]["allowlist"],
        json!(["name", "brand.country"])
    );
    let text = json.to_string();
    assert!(
        !text.contains("brand.name") && !text.contains("owner"),
        "{text}"
    );
    assert_valid("table", None, &json);

    let json = to_json(&table().authorize(&["brands.see", "owners.see"][..]));
    assert_eq!(json["search"]["relations"].as_array().unwrap().len(), 2);
    assert_valid("table", None, &json);
}

/// D21: auth links are `navHref`, a same-origin path or an absolute `https://` URL without
/// userinfo. `check_nav_href` agrees with the schema on every case.
#[test]
fn auth_links_are_nav_hrefs() {
    use xitekit_core::auth::AuthLinks;
    use xitekit_core::{NavHref, check_nav_href};

    let good = [
        "/register",
        "/forgot-password?from=login#top",
        "https://id.example.test/sign-up",
        "https://id.example.test",
        "https://id.example.test:8443/sign-up?x=1#y",
        "https://localhost",
        "https://id.example.test?q",
        "https://id.example.test#f",
        "https://a-b.example.test/%2F",
    ];
    let bad = [
        "",
        "http://id.example.test/sign-up",
        "HTTPS://id.example.test/",
        "https:/id.example.test",
        "https://",
        "https:///path",
        "https://user@id.example.test/",
        "https://app.example.test@evil.example/",
        "https://id.example.test:443@evil.example/",
        "https://id.example.test:/x",
        "https://id.example.test:123456/",
        "https://id..example.test/",
        "https://id.example.test./",
        "https://.example.test/",
        "https://[::1]/",
        "https://id.example.test\\@evil.example/",
        "https://id.example.test/a\\b",
        "https://id.example.test/a b",
        "https://id.example.test/\u{a0}",
        "https://id.example.test/\u{2028}",
        "https://id.example.test/\u{feff}",
        "https://id.example.test/\t",
        "https://id.example.test/\u{85}",
        "//evil.example/x",
        "/\\evil.example",
        "javascript:alert(1)",
        "data:text/html,x",
        "mailto:team@example.test",
        "register",
        "/a/../b",
    ];
    let too_long = format!("https://id.example.test/{}", "a".repeat(2048));
    for href in good {
        assert!(check_nav_href(href).is_ok(), "{href:?}");
        assert_valid("common", Some("navHref"), &json!(href));
    }
    for href in bad.iter().copied().chain([too_long.as_str()]) {
        assert!(check_nav_href(href).is_err(), "{href:?}");
        assert!(
            !support::errors("common", Some("navHref"), &json!(href)).is_empty(),
            "the schema accepts {href:?}"
        );
        assert!(
            serde_json::from_value::<NavHref>(json!(href)).is_err(),
            "{href:?}"
        );
        let login = auth::login().links(AuthLinks::new().register(href));
        assert!(serde_json::to_value(&login).is_err(), "{href:?}");
    }

    // An external identity provider's sign-up page is the spec fixture.
    let external = to_json(
        &auth::login().links(
            AuthLinks::new()
                .forgot("/forgot-password")
                .register("https://id.example.com/register"),
        ),
    );
    assert_valid("auth", None, &external);
    let fixture = fixture("auth/valid/login-external-register.json");
    assert_eq!(external["links"], fixture["links"]);
    // Reading checks the links too.
    let mut http = fixture;
    http["links"]["register"] = json!("http://id.example.com/sign-up");
    assert!(serde_json::from_value::<Form>(http).is_err());
}

/// D23: `props.errors` has one message string per key; the 422 body keeps the lists.
#[test]
fn page_errors_are_one_string_per_key() {
    use xitekit_core::{PageErrors, ValidationError, join_messages};

    let error = ValidationError::new()
        .error("password", "The password is too short.")
        .error("password", "The password needs a digit.")
        .error("email", "The email is required.");
    let bag = error.page_errors();
    assert_eq!(
        bag["password"],
        "The password is too short. The password needs a digit."
    );
    assert_eq!(bag["email"], "The email is required.");
    assert_eq!(join_messages(&["a", "", "b"]), "a b");
    // The 422 body keeps lists.
    assert_eq!(
        to_json(&error)["errors"]["password"],
        json!(["The password is too short.", "The password needs a digit."])
    );
    assert_valid("validation-error", None, &to_json(&error));

    let page = Page::form(auth::login())
        .shared(SharedProps::guest("en"))
        .errors(bag);
    let props = page.to_props().unwrap();
    assert_valid("page", None, &inertia_page(props.clone(), "/login"));
    assert!(props["errors"]["password"].is_string());

    // An empty message or a bracket key fails both ways; a list is not read.
    for (key, message) in [("password", ""), ("items[0]", "Bad.")] {
        let errors: PageErrors = [(key.to_owned(), message.to_owned())].into();
        let bad = Page::form(auth::login())
            .shared(SharedProps::guest("en"))
            .errors(errors);
        assert!(bad.to_props().is_err(), "{key}: {message:?}");
        let mut json = Value::Object(props.clone());
        json["errors"] = json!({ key: message });
        assert!(serde_json::from_value::<Page>(json).is_err(), "{key}");
    }
    let mut list = Value::Object(props);
    list["errors"] = json!({"password": ["The password is too short."]});
    assert!(serde_json::from_value::<Page>(list).is_err());
}

/// Round 5 N2: the error bag of a form page never names a field that is not sent (hidden or
/// not granted), nor its `_confirmation` input or a nested key under it, on a full visit and
/// in a partial reload; visible fields keep their errors.
#[test]
fn page_errors_leave_out_hidden_fields() {
    use xitekit_core::PageErrors;

    let form = Form::new("vault", "/_xk/form/vault")
        .field(Field::text("a").label("A"))
        .field(
            Field::password("secret")
                .label("Secret")
                .confirmation()
                .can("x"),
        )
        .field(Field::text("off").label("Off").visible_if(false))
        .authorize(&|_: &str| false);
    let bag: PageErrors = [
        ("a", "A is wrong."),
        ("a.0", "A item is wrong."),
        ("secret", "The secret is wrong."),
        ("secret_confirmation", "The confirmation is wrong."),
        ("secret.0", "Nested."),
        ("off", "Off is wrong."),
        ("other", "Not a field."),
    ]
    .into_iter()
    .map(|(key, message)| (key.to_owned(), message.to_owned()))
    .collect();
    let page = Page::form(form)
        .shared(SharedProps::guest("en"))
        .errors(bag);
    let props = page.to_props().unwrap();
    assert_eq!(
        props["errors"],
        json!({"a": "A is wrong.", "a.0": "A item is wrong.", "other": "Not a field."})
    );
    assert_eq!(
        props["schema"]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|field| field["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["a"]
    );
    let text = Value::Object(props).to_string();
    for hidden in ["secret", "Off is wrong", "\"off\""] {
        assert!(!text.contains(hidden), "{hidden}");
    }
    let partial = serde_json::to_value(page.partial(&["errors"]).unwrap()).unwrap();
    assert_eq!(
        partial["errors"],
        json!({"a": "A is wrong.", "a.0": "A item is wrong.", "other": "Not a field."})
    );

    // Granted, the field and its errors are sent.
    let granted = Form::new("vault", "/_xk/form/vault")
        .field(
            Field::password("secret")
                .label("Secret")
                .confirmation()
                .can("x"),
        )
        .authorize(&|_: &str| true);
    let bag: PageErrors = [("secret_confirmation".to_owned(), "Wrong.".to_owned())].into();
    let props = Page::form(granted).errors(bag).to_props().unwrap();
    assert_eq!(props["errors"], json!({"secret_confirmation": "Wrong."}));
}

/// D18 in the schema: an `auth.*` page with shared props names the `auth` layout.
#[test]
fn auth_pages_need_the_auth_layout() {
    let mut shared = SharedProps::guest("en");
    shared.layout = None;
    let mut page = Page::form(auth::login());
    page.xk = Some(shared.clone());
    let error = page.to_props().unwrap_err().to_string();
    assert!(error.contains("xk.layout"), "{error}");
    // `Page::shared` sets it.
    let props = Page::form(auth::login()).shared(shared).to_props().unwrap();
    assert_eq!(props["xk"]["layout"]["kind"], "auth");
    // Reading a page without it fails, as the spec fixture does.
    let fixture = fixture("page/invalid/auth-login-without-layout.json");
    assert!(serde_json::from_value::<Page>(fixture["props"].clone()).is_err());
    // A page without `xk` gets it from the adapter's middleware.
    assert!(Page::form(auth::login()).to_props().is_ok());
    // Other pages need no layout.
    let mut profile = Page::form(auth::profile_password());
    profile.xk = Some(SharedProps::guest("en"));
    profile.xk.as_mut().unwrap().layout = None;
    assert!(profile.to_props().is_ok());
}

/// Partial reloads carry `data` and/or `errors`, nothing else, `errors` always (D33), and the
/// rows still leave out hidden columns.
#[test]
fn partial_reloads_carry_data_and_errors_only() {
    use xitekit_core::PartialProps;

    let table = Table::new("admin.items")
        .column(Column::text("name"))
        .column(Column::text("cost").can("admin.items.cost"));
    let none: &[&str] = &[];
    let data = TableData::new(
        vec![
            Row::new(1)
                .cell("name", Cell::new("Alpha"))
                .cell("cost", Cell::new("SECRET")),
        ],
        TableMeta::paginate(1, 25, 1),
    );
    // Unresolved gates fail here too.
    assert!(
        Page::table(table.clone(), data.clone())
            .partial(&["data"])
            .is_err()
    );
    let page = Page::table(table.authorize(none), data)
        .errors([("name".to_owned(), "Bad.".to_owned())].into());
    let partial = to_json(&page.partial(&["data"]).unwrap());
    assert!(!partial.to_string().contains("SECRET"), "{partial}");
    // D33: the error bag goes with every partial reload, whatever `only` names.
    assert_eq!(partial.as_object().unwrap().len(), 2);
    assert_eq!(partial["errors"], json!({"name": "Bad."}));
    let envelope = json!({"component": "Xitekit", "props": partial, "url": "/admin/items",
                          "version": "1"});
    assert_valid("page", None, &envelope);
    let both = to_json(&page.partial(&["data", "errors"]).unwrap());
    assert_eq!(both["errors"], json!({"name": "Bad."}));
    // Only `data` and `errors`; at least one of them.
    for only in [&["schema"][..], &["xk"], &["data", "xk"], &[]] {
        assert!(page.partial(only).is_err(), "{only:?}");
    }
    assert!(Page::form(auth::login()).partial(&["data"]).is_err());
    // A requested error bag is `{}` when there are no errors, as Inertia sends it.
    let no_errors = to_json(&Page::form(auth::login()).partial(&["errors"]).unwrap());
    assert_eq!(no_errors, json!({"errors": {}}));
    let envelope = json!({"component": "Xitekit", "props": no_errors, "url": "/login",
                          "version": "1"});
    assert_valid("page", None, &envelope);
    // Reading: an empty or foreign partial fails.
    for bad in [
        json!({}),
        json!({"data": partial["data"], "xk": {}}),
        json!({"errors": {"name": ""}}),
        json!({"errors": {"name": ["Bad."]}}),
    ] {
        assert!(
            serde_json::from_value::<PartialProps>(bad.clone()).is_err(),
            "{bad}"
        );
    }
    let read: PartialProps = serde_json::from_value(both.clone()).unwrap();
    assert_eq!(to_json(&read), both);
}

/// D25: the targets the client computes from an endpoint are same-origin targets, length
/// included; only targets the sent schema uses are checked.
#[test]
fn computed_targets_are_local_hrefs() {
    use xitekit_core::{FormModel, encode_uri_component, target_problem};

    // `encodeURIComponent` keeps exactly `A-Z a-z 0-9 - _ . ! ~ * ' ( )`.
    let ascii: String = (0x20u8..0x7f).map(char::from).collect();
    let kept: String = encode_uri_component(&ascii)
        .split('%')
        .enumerate()
        .flat_map(|(i, part)| part.chars().skip(if i == 0 { 0 } else { 2 }))
        .collect();
    assert_eq!(
        kept,
        "!'()*-.0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ_abcdefghijklmnopqrstuvwxyz~"
    );
    assert_eq!(encode_uri_component("ї/\\"), "%D1%97%2F%5C");
    assert!(target_problem("/_xk/form/items", "12").is_none());
    assert!(target_problem("/", "12").is_some());
    assert!(target_problem("/_xk/form/items/", "12").is_some());

    // An endpoint that is valid on its own (2039 characters), whose update target is too long.
    let long = format!("/{}", "a".repeat(2038));
    let form = |endpoint: &str, key: xitekit_core::Key| {
        Form::new("item", endpoint)
            .field(Field::text("name"))
            .model(FormModel::new(key))
    };
    assert!(serde_json::to_value(form(&long, "12345678".into())).is_ok());
    assert!(serde_json::to_value(form(&long, 12_345_678.into())).is_ok());
    assert!(serde_json::to_value(form(&long, "123456789".into())).is_err());
    assert!(serde_json::to_value(form(&long, 123_456_789.into())).is_err());
    // The key is measured encoded: one Cyrillic letter is six characters.
    let shorter = format!("/{}", "a".repeat(2029));
    assert!(serde_json::to_value(form(&shorter, "abcd".into())).is_ok());
    assert!(serde_json::to_value(form(&shorter, "ключ".into())).is_err());
    // `validate` is always a target; `resolve` only with dependent fields.
    let near = format!("/{}", "a".repeat(2038));
    assert!(serde_json::to_value(Form::new("item", near.as_str()).field(Field::text("a"))).is_ok());
    let longer = format!("/{}", "a".repeat(2039));
    assert!(
        serde_json::to_value(Form::new("item", longer.as_str()).field(Field::text("a"))).is_err()
    );
    // Reading checks the target too.
    let mut read = to_json(&form(&long, "12345678".into()));
    assert!(serde_json::from_value::<Form>(read.clone()).is_ok());
    read["model"]["key"] = json!("123456789");
    let error = serde_json::from_value::<Form>(read)
        .unwrap_err()
        .to_string();
    assert!(error.contains("D25"), "{error}");

    // Tables: row action, bulk action, selection, reorder and reveal targets, when used.
    let none: &[&str] = &[];
    let at = |len: usize| format!("/{}", "a".repeat(len));
    let table = |endpoint: String| {
        Table::new("items")
            .endpoint(endpoint)
            .column(Column::text("name"))
    };
    assert!(serde_json::to_value(table(at(2047)).authorize(none)).is_ok());
    let action = Command::row_action("archive-all", "Archive").icon("i-lucide-circle");
    assert!(serde_json::to_value(table(at(2047)).command(action.clone()).authorize(none)).is_err());
    // A hidden command computes no target.
    assert!(serde_json::to_value(table(at(2047)).command(action.can("x")).authorize(none)).is_ok());
    let link = Command::row_link("open", "Open").icon("i-lucide-circle");
    assert!(serde_json::to_value(table(at(2047)).command(link).authorize(none)).is_ok());
    // `reorder` fits up to an endpoint of 2040 characters, `selection` up to 2038.
    for (len, fits) in [(2039, true), (2040, false)] {
        let mut reorder = table(at(len)).sort("position", ["position"]);
        reorder.sortable_rows = Some(true);
        assert_eq!(
            serde_json::to_value(reorder.authorize(none)).is_ok(),
            fits,
            "{len}"
        );
    }
    for (len, fits) in [(2037, true), (2038, false)] {
        let mut select = table(at(len));
        select.selectable = Some(true);
        assert_eq!(
            serde_json::to_value(select.authorize(none)).is_ok(),
            fits,
            "{len}"
        );
    }
}

/// Round 4 S1: `TableMeta::paginate` caps page, perPage and total at the safe-integer range, so
/// a page number taken from a query always serializes; `lastPage` follows from the capped values.
#[test]
fn paginate_keeps_every_counter_in_the_safe_range() {
    let max = MAX_SAFE_INTEGER.unsigned_abs();
    let data = |meta: TableMeta| to_json(&TableData::new(Vec::new(), meta));

    for page in [max, max + 1, 1 << 60, u64::MAX] {
        let sent = data(TableMeta::paginate(page, 25, 4));
        assert_valid("table-data", None, &sent);
        assert_eq!(sent["meta"]["page"], json!(MAX_SAFE_INTEGER), "{page}");
        assert_eq!(sent["meta"]["lastPage"], 1, "{page}");
        assert_eq!(sent["meta"]["total"], 4, "{page}");
    }
    let sent = data(TableMeta::paginate(u64::MAX, u64::MAX, u64::MAX));
    assert_valid("table-data", None, &sent);
    assert_eq!(
        (
            &sent["meta"]["page"],
            &sent["meta"]["perPage"],
            &sent["meta"]["total"]
        ),
        (
            &json!(MAX_SAFE_INTEGER),
            &json!(MAX_SAFE_INTEGER),
            &json!(MAX_SAFE_INTEGER)
        )
    );
    assert_eq!(sent["meta"]["lastPage"], 1);
    let sent = data(TableMeta::paginate(2, 1, u64::MAX));
    assert_eq!(sent["meta"]["lastPage"], json!(MAX_SAFE_INTEGER));
    assert_eq!(sent["meta"]["total"], json!(MAX_SAFE_INTEGER));

    // In range, nothing changes; 0 still becomes 1.
    let sent = data(TableMeta::paginate(max - 1, 0, 0));
    assert_eq!(sent["meta"]["page"], json!(MAX_SAFE_INTEGER - 1));
    assert_eq!(sent["meta"]["perPage"], 1);
    assert_eq!(sent["meta"]["lastPage"], 1);
    assert_eq!(data(TableMeta::paginate(0, 25, 51))["meta"]["page"], 1);
    assert_eq!(data(TableMeta::paginate(0, 25, 51))["meta"]["lastPage"], 3);
}

/// The label of brand 3, through an options scope that lists it (XIT-158).
fn acme_label() -> xitekit_core::Selected {
    use xitekit_core::{OptionsRequest, OptionsResponse, OptionsScope, SelectOption};
    struct Acme;
    impl OptionsScope for Acme {
        type Error = ();
        async fn options(&self, _query: &OptionsRequest) -> Result<OptionsResponse, ()> {
            Ok(OptionsResponse::last([SelectOption::new(3, "Acme")]))
        }
        async fn labels(&self, _values: &[Value]) -> Result<Vec<SelectOption>, ()> {
            Ok(vec![SelectOption::new(3, "Acme")])
        }
    }
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    let value = Value::from(3);
    let mut future = std::pin::pin!(xitekit_core::selected(&Acme, &value));
    match future.as_mut().poll(&mut context) {
        std::task::Poll::Ready(labels) => labels.unwrap(),
        std::task::Poll::Pending => unreachable!(),
    }
}

/// RS-8: the `async_select`, `datetime`, `time`, `money` and `phone` builders match the spec's
/// field fixtures, and a bound in the wrong encoding for its type fails closed.
#[test]
fn rs8_field_types_follow_the_field_schema() {
    use xitekit_core::{Currency, Date, Field, FormRef, Money, SearchSpec};

    let brand = Field::async_select("brand_id", "brand_id")
        .label("Brand")
        .required()
        .selected(acme_label())
        .search(SearchSpec::fields(["name"]))
        .create(FormRef::new("admin.brands.modal-form"))
        .limit(20);
    assert_valid("field", None, &to_json(&brand));
    let money = Field::money("price", Currency::UAH)
        .min(Money::new(Decimal::new(0, 2), Currency::UAH).unwrap())
        .step(Money::new(Decimal::new(1, 2), Currency::UAH).unwrap())
        .precision(2)
        .lazy(true);
    let json = to_json(&money);
    assert_valid("field", None, &json);
    assert_eq!(
        json,
        fixture("field/valid/money.json"),
        "the builders give the spec's money field"
    );
    let date = Field::date("published_at")
        .with_time()
        .format("dd.MM.yyyy HH:mm")
        .allow_clear(true)
        .min(Date::parse("2026-01-01").unwrap());
    assert_valid("field", None, &to_json(&date));
    assert_valid(
        "field",
        None,
        &to_json(&Field::time("opens_at").seconds(true)),
    );
    let phone = Field::phone("phone").country("UA").countries(["UA", "US"]);
    assert_valid("field", None, &to_json(&phone));

    let refused = [
        Field::money("price", Currency::UAH).min(0),
        Field::money("price", Currency::UAH)
            .step(Money::new(Decimal::ZERO, Currency::UAH).unwrap()),
        Field::money("price", Currency::UAH).precision(9),
        Field::money("price", Currency::UAH).currencies([]),
        Field::date("on").min(5),
        Field::number("qty").min(Date::parse("2026-01-01").unwrap()),
        Field::number("qty").step(0),
        Field::async_select("brand_id", "a-b"),
        Field::async_select("brand_id", "brand").limit(101),
        Field::phone("phone").country("ua"),
        Field::phone("phone").countries(["UA", "UA"]),
        Field::date("on").format("x".repeat(65)),
    ];
    for field in refused {
        assert!(serde_json::to_value(&field).is_err(), "{field:?}");
    }
    // A string bound read for a money field must be an amount, a date for a datetime field.
    let read = |value: Value| serde_json::from_value::<Field>(value).is_ok();
    assert!(!read(json!({"type": "money", "name": "p", "min": "0.5.0"})));
    assert!(!read(
        json!({"type": "datetime", "name": "d", "max": "2026-02-30"})
    ));
    assert!(read(
        json!({"type": "datetime", "name": "d", "max": "2026-02-28"})
    ));
}

#[test]
fn rs8_column_and_editor_types_follow_the_schema() {
    use xitekit_core::{FieldType, Media, MediaDisplay};

    let props = |value: Value| value.as_object().unwrap().clone();
    let columns = [
        Column::relation("brand"),
        Column::relation_many("tags", 3),
        Column::media("photos", MediaDisplay::Gallery).thumbnail("thumb"),
        Column::stack("who", [Column::text("name"), Column::relation("brand")]),
        Column::component("color", "ColorSwatch").props(props(json!({"size": "sm"}))),
    ];
    for column in &columns {
        assert_valid("column", None, &to_json(column));
    }
    let fields = [
        Field::rich_text("body"),
        Field::markdown("readme"),
        Field::key_value("meta"),
        Field::file("attachment", ["application/pdf", ".csv"])
            .existing([Media::new(7, "/media/7/report.pdf")]),
        Field::media_gallery("photos", "photos"),
        Field::component("color", "ColorPicker").props(props(json!({"swatches": ["red"]}))),
    ];
    for field in &fields {
        assert_valid("field", None, &to_json(field));
    }
    assert_eq!(fields[2].empty_value(), json!({}));
    assert_eq!(fields[4].empty_value(), json!([]));
    assert_eq!(
        Field::new(FieldType::Markdown, "m").empty_value(),
        json!("")
    );

    let refused_columns = [
        Column::component("c", "colorSwatch"),
        Column::relation_many("tags", 0),
        Column::media("m", MediaDisplay::Image).thumbnail("a b"),
        Column::stack("s", []),
    ];
    for column in refused_columns {
        assert!(serde_json::to_value(&column).is_err(), "{column:?}");
    }
    let refused_fields = [
        Field::component("c", "Color-Picker"),
        Field::file("f", ["PDF"]),
        Field::media_gallery("g", "a/b"),
    ];
    for field in refused_fields {
        assert!(serde_json::to_value(&field).is_err(), "{field:?}");
    }
    let read = |value: Value| serde_json::from_value::<Column>(value).is_ok();
    assert!(!read(json!({"type": "relation", "name": "r", "count": 2})));
    assert!(!read(json!({"type": "media", "name": "m", "count": true})));
    assert!(read(json!({"type": "media", "name": "m", "count": 2})));
}

/// A stack's child cells are keyed by child name: a hidden child's cell is dropped, and a
/// stack the actor sees no child of is hidden whole (§6a.2).
#[test]
fn stack_children_follow_their_own_gates() {
    let table = || {
        Table::new("admin.items")
            .column(Column::text("sku"))
            .column(Column::stack(
                "who",
                [
                    Column::text("name"),
                    Column::text("cost").can("admin.items.cost"),
                ],
            ))
    };
    let data = || {
        TableData::new(
            vec![
                Row::new(1)
                    .cell("sku", Cell::new("A-1"))
                    .cell("name", Cell::new("Alpha"))
                    .cell("cost", Cell::new("SECRET")),
            ],
            TableMeta::paginate(1, 25, 1),
        )
    };
    assert!(Page::table(table(), data()).to_props().is_err());

    let none: &[&str] = &[];
    let props = Value::Object(
        Page::table(table().authorize(none), data())
            .to_props()
            .unwrap(),
    );
    assert!(!props.to_string().contains("SECRET"), "{props}");
    assert_eq!(
        props["schema"]["columns"][1]["columns"],
        json!([{"type": "text", "name": "name"}])
    );
    assert_eq!(
        props["data"]["rows"][0]["cells"],
        json!({"sku": {"v": "A-1"}, "name": {"v": "Alpha"}})
    );
    assert_valid("table", None, &props["schema"]);

    let allowed = table().authorize(&["admin.items.cost"][..]);
    let props = Value::Object(Page::table(allowed, data()).to_props().unwrap());
    assert_eq!(
        props["data"]["rows"][0]["cells"]["cost"],
        json!({"v": "SECRET"})
    );

    let only_gated = Table::new("t")
        .column(Column::text("sku"))
        .column(Column::stack("s", [Column::text("cost").can("x")]))
        .authorize(none);
    let props = Value::Object(Page::table(only_gated, data()).to_props().unwrap());
    assert_eq!(props["schema"]["columns"].as_array().unwrap().len(), 1);
    assert!(props["data"]["rows"][0]["cells"].get("cost").is_none());
}

/// D60: `tags` and `text_list` fields and the cleaning of their values.
#[test]
fn string_list_fields_follow_d60() {
    use xitekit_core::MAX_STRING_LIST_ITEMS;

    let closed = Field::tags("status_labels")
        .suggestions(["urgent", "vip"])
        .only_suggestions()
        .max_items(3);
    assert_eq!(to_json(&closed), fixture("field/valid/tags-closed.json"));
    assert_valid("field", None, &to_json(&Field::text_list("aliases")));
    assert_eq!(Field::tags("t").empty_value(), json!([]));
    for refused in [
        Field::text_list("aliases").suggestions(["a"]),
        Field::text("t").max_items(2),
        Field::tags("t").max_items(0),
    ] {
        assert!(serde_json::to_value(&refused).is_err(), "{refused:?}");
    }

    let tags = Field::tags("labels");
    let clean = |field: &Field, value: Value| field.string_list(Some(&value));
    let cleaned = clean(&tags, json!([" new ", "", "  ", "sale", "new", "New"])).unwrap();
    assert_eq!(cleaned, ["new", "sale", "New"]);
    assert_valid("field", Some("stringListValue"), &json!(cleaned));
    assert_eq!(
        clean(&Field::text_list("aliases"), json!(["a", "a", " b"])).unwrap(),
        ["a", "a", "b"]
    );
    assert!(tags.string_list(None).unwrap().is_empty());
    assert!(clean(&tags, Value::Null).unwrap().is_empty());

    let keys = |result: Result<Vec<String>, xitekit_core::ValidationError>| -> Vec<String> {
        result.unwrap_err().errors.into_keys().collect()
    };
    assert_eq!(keys(clean(&tags, json!("a,b"))), ["labels"]);
    let long = "x".repeat(256);
    assert_eq!(
        keys(clean(&tags, json!(["ok", 5, "a\u{0}b", long, {"v": 1}]))),
        ["labels.1", "labels.2", "labels.3", "labels.4"]
    );
    assert!(clean(&tags, json!([format!("  {}  ", "x".repeat(255))])).is_ok());
    let too_many: Vec<&str> = vec!["a"; MAX_STRING_LIST_ITEMS + 1];
    assert_eq!(keys(clean(&tags, json!(too_many))), ["labels"]);
    // `maxItems` counts after cleaning.
    let capped = Field::tags("labels").max_items(2);
    assert!(clean(&capped, json!(["a", "a", "b", ""])).is_ok());
    assert_eq!(keys(clean(&capped, json!(["a", "b", "c"]))), ["labels"]);
    // `allowCreate: false` takes suggestions only, compared after the trim; none offered
    // rejects every item.
    assert_eq!(
        clean(&closed, json!([" vip ", "urgent"])).unwrap(),
        ["vip", "urgent"]
    );
    assert_eq!(
        keys(clean(&closed, json!(["vip", "VIP"]))),
        ["status_labels.1"]
    );
    let none = Field::tags("t").only_suggestions();
    assert_eq!(keys(clean(&none, json!(["a"]))), ["t.0"]);

    // Review (cross-model): a suggestion is compared as written, only the item is trimmed.
    let spaced = Field::tags("t").suggestions([" vip "]).only_suggestions();
    assert_eq!(keys(clean(&spaced, json!(["vip"]))), ["t.0"]);
    // White_Space (D37) is trimmed, U+FEFF is not; a whitespace-only item (a lone tab) is
    // dropped, a control character inside an item is a 422 (D41).
    let list = Field::text_list("l");
    assert_eq!(
        clean(&list, json!(["\u{a0}a\u{3000}", "\t", "\u{feff}b"])).unwrap(),
        ["a", "\u{feff}b"]
    );
    assert_eq!(
        keys(clean(&list, json!(["a\tb", "d\u{85}e"]))),
        ["l.0", "l.1"]
    );
    // `text_list` keeps duplicates, so they count towards `maxItems`.
    let one = Field::text_list("l").max_items(1);
    let errors = clean(&one, json!(["a", "a"])).unwrap_err();
    assert_eq!(errors.errors["l"], ["At most 1 item."]);
    let mut labelled = Field::tags("t");
    labelled.add_label = Some("Add".into());
    assert!(serde_json::to_value(&labelled).is_err());
}

/// D64: a stat delta may carry the comparison period as one line of 1 to 60 code points.
#[test]
fn delta_labels_follow_d64() {
    use xitekit_core::{StatContent, StatWidgetResponse};

    let delta = StatDelta::up(Decimal::new(5, 1))
        .percent()
        .label("vs last month");
    let stat = Widget::stat("conversion", "Conversion rate", Decimal::new(375, 2)).delta(delta);
    let json = to_json(&stat);
    assert_eq!(json, fixture("dashboard/defs/stat/valid/delta-label.json"));
    assert_valid("dashboard", Some("stat"), &json);
    let lazy: StatWidgetResponse = StatContent::number(Decimal::new(375, 2)).delta(
        StatDelta::down(Decimal::new(5, 1))
            .percent()
            .tone(Tone::Danger)
            .label("vs same day last week"),
    );
    assert_eq!(
        to_json(&lazy),
        fixture("dashboard/defs/statWidgetResponse/valid/delta-label.json")
    );
    assert!(serde_json::to_value(StatDelta::flat(Decimal::ZERO).label("x".repeat(60))).is_ok());
    for label in [
        String::new(),
        "   ".into(),
        "\u{feff}".into(),
        "x".repeat(61),
        "vs last\nmonth".into(),
        "vs last\u{2028}month".into(),
        "vs\u{85}month".into(),
        "\u{a0}\u{3000}".into(),
    ] {
        let delta = StatDelta::flat(Decimal::ZERO).label(label.clone());
        assert!(serde_json::to_value(&delta).is_err(), "{label:?}");
    }
    let read = |label: &str| {
        serde_json::from_value::<StatDelta>(json!({"value": 1, "direction": "up", "label": label}))
            .is_ok()
    };
    assert!(read("vs last week"));
    assert!(!read(""));
    assert!(!read("a\tb"));
    let lazy = |label: &str| {
        serde_json::from_value::<StatWidgetResponse>(json!({
            "value": 1,
            "delta": {"value": 1, "direction": "up", "label": label}
        }))
        .is_ok()
    };
    assert!(lazy("vs last week"));
    assert!(!lazy(" "));
}

/// D67: an opaque `version` is the lock when the model has one; checked on every object.
#[test]
fn lock_versions_follow_d67() {
    use xitekit_core::{
        ConflictResponse, FormModel, SaveRequest, SaveResponse, SaveStatus, SavedModel,
        is_lock_version,
    };

    let saved = SaveResponse::new(SaveStatus::Updated).model(
        SavedModel::new(12, "Alpha Widget")
            .updated_at("2026-12-04T10:00:00Z")
            .version("r43.0b1d2e"),
    );
    let json = to_json(&saved);
    assert_eq!(
        json,
        fixture("form/defs/saveResponse/valid/updated-with-version.json")
    );
    assert_valid("form", Some("saveResponse"), &json);
    let conflict = ConflictResponse::new()
        .updated_at("2026-12-04T10:00:00Z")
        .version("r43.0b1d2e");
    let json = to_json(&conflict);
    assert_eq!(
        json,
        fixture("form/defs/conflictResponse/valid/with-version.json")
    );
    assert_valid("form", Some("conflictResponse"), &json);
    assert!(serde_json::from_value::<ConflictResponse>(json!({"conflict": false})).is_err());

    let form = Form::new("items", "/admin/items")
        .field(Field::text("name"))
        .model(
            FormModel::new(12)
                .label("Alpha Widget")
                .updated_at("2026-11-02T08:11:00Z")
                .version("r42.7f3a9c"),
        );
    assert_valid("form", None, &to_json(&form));

    for bad in [String::new(), "a b".into(), "é".into(), "x".repeat(129)] {
        assert!(!is_lock_version(&bad), "{bad:?}");
        assert!(serde_json::to_value(SavedModel::new(1, "x").version(bad.clone())).is_ok());
        let saved = SaveResponse::new(SaveStatus::Updated)
            .model(SavedModel::new(1, "x").version(bad.clone()));
        assert!(serde_json::to_value(&saved).is_err(), "{bad:?}");
        assert!(serde_json::to_value(ConflictResponse::new().version(bad.clone())).is_err());
        let form = Form::new("items", "/admin/items").model(FormModel::new(1).version(bad.clone()));
        assert!(serde_json::to_value(&form).is_err(), "{bad:?}");
    }
    assert!(is_lock_version(&"A-z0.9_~".repeat(16)));

    let save: SaveRequest =
        serde_json::from_value(fixture("form/defs/saveRequest/valid/with-version.json")).unwrap();
    let stored = FormModel::new(12).updated_at("2026-12-04T10:00:00Z");
    // With a stored version, only the version counts.
    assert!(!save.conflicts(&stored.clone().version("r42.7f3a9c")));
    assert!(save.conflicts(&stored.clone().version("r43.0b1d2e")));
    let unlocked = SaveRequest::new(serde_json::Map::new());
    assert!(unlocked.conflicts(&FormModel::new(12).version("r42.7f3a9c")));
    // Without one, `updatedAt` is the lock, and a missing one conflicts too.
    assert!(!save.conflicts(&stored));
    assert!(save.conflicts(&FormModel::new(12).updated_at("2026-12-04T10:00:01Z")));
    assert!(unlocked.conflicts(&stored));
    assert!(!unlocked.conflicts(&FormModel::new(12)));
    assert!(serde_json::from_value::<SaveRequest>(json!({"values": {}, "version": 7})).is_err());
    // A malformed handle does not fail the body (D66 item 8): it never resolves instead.
    let save: SaveRequest =
        serde_json::from_value(json!({"values": {}, "locked": {"token": "short"}})).unwrap();
    assert!(save.locked.unwrap().problem().is_some());
}

/// D69 item 7: a `file` or `media_gallery` field starts without a value, so the client keeps
/// its `existing` media; a value set explicitly still wins.
#[test]
fn upload_fields_start_without_a_value() {
    let form = Form::new("items.edit", "/_xk/form/items.edit")
        .field(Field::media_gallery("gallery", "photos"))
        .field(Field::file("doc", ["application/pdf"]))
        .field(Field::text("name"));
    assert!(!form.values.contains_key("gallery"));
    assert!(!form.values.contains_key("doc"));
    assert_eq!(form.values["name"], json!(""));
    let kept = Form::new("items.edit", "/_xk/form/items.edit")
        .value("gallery", json!([{"id": 1}]))
        .field(Field::media_gallery("gallery", "photos"));
    assert_eq!(kept.values["gallery"], json!([{"id": 1}]));
}

#[test]
fn every_built_command_needs_an_icon_d251() {
    let bare = Command::row_action("archive", "Archive");
    let error = serde_json::to_value(&bare).expect_err("a built command without an icon");
    assert!(
        error.to_string().contains("needs an icon") && error.to_string().contains("D251"),
        "{error}"
    );
    assert!(serde_json::to_value(bare.icon("i-lucide-archive")).is_ok());

    // Read from a payload, or rebuilt from one by a conformance adapter: exempt.
    let read: Command = serde_json::from_value(
        serde_json::json!({"key": "archive", "scope": "row", "kind": "action", "title": "Archive"}),
    )
    .expect("reads");
    assert_eq!(
        serde_json::to_value(&read).expect("serializes")["key"],
        "archive"
    );
    let rebuilt = Command::row_action("archive", "Archive").icon_from_payload(None);
    assert!(serde_json::to_value(&rebuilt).is_ok());
    let with_icon =
        Command::row_action("archive", "Archive").icon_from_payload(Some("i-lucide-archive"));
    assert_eq!(
        serde_json::to_value(&with_icon).expect("serializes")["icon"],
        "i-lucide-archive"
    );

    // A hidden command is checked too, so the actor who passes the gate gets no error the tests missed.
    let table = xitekit_core::Table::new("items")
        .column(Column::text("name"))
        .command(Command::row_action("archive", "Archive").visible_if(false));
    let error = serde_json::to_value(&table).expect_err("hidden, still checked");
    assert!(error.to_string().contains("D251"), "{error}");
    // An empty icon is no icon.
    assert!(serde_json::to_value(Command::row_action("archive", "Archive").icon("")).is_err());
    // A read table with an iconless command writes back as it was read.
    let read = serde_json::to_value(
        xitekit_core::Table::new("items")
            .column(Column::text("name"))
            .command(Command::row_action("archive", "Archive").icon_from_payload(None)),
    )
    .expect("rebuilt");
    let table: xitekit_core::Table = serde_json::from_value(read.clone()).expect("reads");
    assert_eq!(serde_json::to_value(&table).expect("writes back"), read);
}

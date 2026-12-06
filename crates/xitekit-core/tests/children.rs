//! D72 to D75 on the builders: history widgets, child form refs, the created secret and menu
//! badges.

use serde_json::json;
use xitekit_core::{
    Badge, Column, Command, CreatedSecret, Dashboard, Field, Form, FormPage, FormRef, Menu,
    MenuGroup, MenuItem, NotificationsPage, ParentHandle, SaveResponse, SaveStatus, SavedModel,
    SelectOption, Table, TableFeatures, Widget,
};

const HANDLE: &str = "h.0123456789abcdefABCDEF_~-";

fn handle() -> ParentHandle {
    ParentHandle::parse(HANDLE).unwrap()
}

fn customer_form(customer: Field) -> Form {
    Form::new("orders", "/_xk/form/orders")
        .field(Field::select(
            "region",
            [SelectOption::new("eu", "EU"), SelectOption::new("us", "US")],
        ))
        .field(Field::number("quantity"))
        .field(Field::text("note"))
        .field(customer)
}

fn customer(child: FormRef) -> Field {
    Field::async_select("customer_id", "customers").create(child)
}

#[test]
fn a_child_ref_fills_from_key_like_fields_of_the_same_form() {
    let form = customer_form(customer(
        FormRef::new("customers")
            .fill_from("region", "region")
            .fill_from("quantity", "quantity")
            .parent(handle()),
    ));
    let json = serde_json::to_value(&form).unwrap();
    let create = &json["fields"][3]["create"];
    assert_eq!(
        create["fillFrom"],
        json!({"quantity": "quantity", "region": "region"})
    );
    assert_eq!(create["parent"], HANDLE);
}

#[test]
fn free_text_unknown_hidden_and_secret_sources_are_refused() {
    for source in ["note", "missing"] {
        let form = customer_form(customer(FormRef::new("customers").fill_from("x", source)));
        assert!(serde_json::to_value(&form).is_err(), "{source}");
    }
    let mut region = Field::select("region", [SelectOption::new("eu", "EU")]);
    region.sensitive = Some(true);
    let form = Form::new("orders", "/_xk/form/orders")
        .field(region)
        .field(customer(
            FormRef::new("customers").fill_from("region", "region"),
        ));
    assert!(serde_json::to_value(&form).is_err());

    // D74: a secret-named source, even key-like, is refused; so is a secret child name.
    let form = Form::new("orders", "/_xk/form/orders")
        .field(Field::select("api_key_id", [SelectOption::new(1, "Main")]))
        .field(customer(
            FormRef::new("customers").fill_from("key_ref", "api_key_id"),
        ));
    let error = serde_json::to_value(&form).unwrap_err().to_string();
    assert!(error.contains("fillFrom"), "{error}");
    let form = customer_form(customer(
        FormRef::new("customers").fill_from("access_token", "region"),
    ));
    assert!(serde_json::to_value(&form).is_err());
}

#[test]
fn a_hidden_source_is_dropped_from_fill_from() {
    let form = Form::new("orders", "/_xk/form/orders")
        .field(Field::select("region", [SelectOption::new("eu", "EU")]).visible_if(false))
        .field(Field::number("quantity"))
        .field(customer(
            FormRef::new("customers")
                .fill_from("region", "region")
                .fill_from("quantity", "quantity"),
        ));
    let json = serde_json::to_value(&form).unwrap();
    assert_eq!(
        json["fields"][1]["create"]["fillFrom"],
        json!({"quantity": "quantity"})
    );

    let only_hidden = Form::new("orders", "/_xk/form/orders")
        .field(Field::select("region", [SelectOption::new("eu", "EU")]).visible_if(false))
        .field(customer(
            FormRef::new("customers").fill_from("region", "region"),
        ));
    let json = serde_json::to_value(&only_hidden).unwrap();
    assert!(
        json["fields"][0]["create"].get("fillFrom").is_none(),
        "{json}"
    );
}

#[test]
#[allow(deprecated)]
fn child_refs_are_only_on_async_select_fields() {
    let child = FormRef::new("customers").parent(handle());
    assert!(serde_json::to_value(Command::row_modal("edit", "Edit", child.clone())).is_err());
    let mut link = Column::link("name");
    link.modal = Some(child.clone());
    assert!(serde_json::to_value(&link).is_err());
    let mut table = Table::new("orders").column(Column::text("name"));
    table.create_form = Some(child.clone());
    assert!(serde_json::to_value(&table).is_err());
    let mut select = Field::select("region", [SelectOption::new("eu", "EU")]);
    select.create = Some(Some(child.clone()));
    assert!(serde_json::to_value(&select).is_err());

    let row = json!({
        "key": "edit", "scope": "row", "kind": "modal", "title": "Edit",
        "modal": {"form": "customers", "parent": HANDLE},
    });
    assert!(serde_json::from_value::<Command>(row).is_err());
    assert!(
        serde_json::to_value(Command::row_modal(
            "edit",
            "Edit",
            FormRef::new("customers")
        ))
        .is_ok()
    );
}

#[test]
fn a_parent_handle_has_the_spec_shape_and_never_prints() {
    assert!(ParentHandle::parse(&"a".repeat(21)).is_none());
    assert!(ParentHandle::parse(&"a".repeat(22)).is_some());
    assert!(ParentHandle::parse(&"a".repeat(256)).is_some());
    assert!(ParentHandle::parse(&"a".repeat(257)).is_none());
    assert!(ParentHandle::parse("aaaaaaaaaaaaaaaaaaaaa/a").is_none());
    assert!(!format!("{:?}", handle()).contains(HANDLE));
    assert!(!format!("{:?}", FormRef::new("customers").parent(handle())).contains(HANDLE));
}

#[test]
fn confirm_dirty_leave_is_a_page_option() {
    let form = Form::new("orders", "/_xk/form/orders")
        .page(FormPage::new().confirm_dirty_leave(false))
        .field(Field::text("name"));
    assert_eq!(
        serde_json::to_value(&form).unwrap()["page"]["confirmDirtyLeave"],
        false
    );
}

#[test]
fn a_created_secret_is_checked_and_redacted() {
    let saved = SaveResponse::new(SaveStatus::Created)
        .model(SavedModel::new(7, "CI"))
        .secret(CreatedSecret::new("API key", "xk_live_abc"));
    assert_eq!(
        serde_json::to_value(&saved).unwrap()["secret"],
        json!({"label": "API key", "value": "xk_live_abc"})
    );
    assert!(!format!("{saved:?}").contains("xk_live_abc"));
    for bad in ["", "with space", "line\nbreak", "ключ"] {
        let saved = SaveResponse::new(SaveStatus::Created).secret(CreatedSecret::new("Key", bad));
        let error = serde_json::to_value(&saved).unwrap_err().to_string();
        assert!(bad.is_empty() || !error.contains(bad), "{error}");
    }
    assert!(
        serde_json::to_value(
            SaveResponse::new(SaveStatus::Created)
                .secret(CreatedSecret::new("Key", "x".repeat(4097)))
        )
        .is_err()
    );
}

#[test]
fn history_is_for_lazy_widgets_with_a_free_id() {
    let history = TableFeatures::new().filters().history();
    let ok = Dashboard::new("home")
        .widget(Widget::lazy_table("orders", "/_xk/widgets/orders").features(history));
    assert_eq!(
        serde_json::to_value(&ok).unwrap()["widgets"][0]["features"],
        json!({"filters": true, "history": true})
    );
    for id in ["filter", "search", "sort", "page", "strict"] {
        let widget = Widget::lazy_table(id, "/_xk/widgets/orders").features(history);
        assert!(serde_json::to_value(&widget).is_err(), "{id}");
    }
    let embedded = Widget::table(
        "orders",
        Table::new("orders").column(Column::text("name")),
        xitekit_core::TableData::new(Vec::new(), xitekit_core::TableMeta::paginate(1, 25, 0)),
    )
    .features(TableFeatures::new().history());
    assert!(serde_json::to_value(&embedded).is_err());
}

#[test]
fn menu_badges_name_only_entries_the_actor_sees() {
    let menu = Menu::new()
        .entry(
            MenuGroup::new("sales", "Sales")
                .entry(MenuItem::new("orders", "Orders", "/admin/orders"))
                .entry(MenuItem::new("refunds", "Refunds", "/admin/refunds").can("refunds.view")),
        )
        .item(MenuItem::new("hidden", "Hidden", "/admin/hidden").visible_if(false));
    let page = NotificationsPage::new(Vec::new(), 0)
        .menu_badge("sales", Some(Badge::new("3")))
        .menu_badge("orders", None)
        .menu_badge("refunds", Some(Badge::new("1")))
        .menu_badge("hidden", Some(Badge::new("9")))
        .menu_badge("elsewhere", Some(Badge::new("2")))
        .for_menu(&menu);
    assert_eq!(
        serde_json::to_value(&page).unwrap()["menuBadges"],
        json!({"orders": null, "sales": {"text": "3"}})
    );
    let css = NotificationsPage::new(Vec::new(), 0)
        .menu_badge("orders", Some(Badge::new("1").color("#f00")));
    assert!(serde_json::to_value(&css).is_err());
    let mut many = NotificationsPage::new(Vec::new(), 0);
    for i in 0..201 {
        many = many.menu_badge(format!("m{i}"), None);
    }
    assert!(serde_json::to_value(&many).is_err());
}

/// D74 item 4: the options and load queries read literal and percent-encoded brackets as the
/// same key, and an injected `&` inside a name never splits into another parameter.
#[test]
fn encoded_brackets_are_the_same_key() {
    use xitekit_core::{FillValue, LoadRequest, OptionsRequest};

    let literal = LoadRequest::parse("key=5&fill[region]=eu&fill[tags][]=a");
    let encoded = LoadRequest::parse("key=5&fill%5Bregion%5D=eu&fill%5Btags%5D%5B%5D=a");
    assert_eq!(literal, encoded);
    assert_eq!(encoded.fill["region"], FillValue::One("eu".into()));

    let injected = LoadRequest::parse("fill%5Bregion%26key%3D9%5D=eu");
    assert!(injected.fill.is_empty());
    assert!(injected.key.is_none());

    let literal = OptionsRequest::parse("values[region]=eu");
    let encoded = OptionsRequest::parse("values%5Bregion%5D=eu");
    assert_eq!(literal.value("region"), encoded.value("region"));
    assert_eq!(encoded.value("region"), Some("eu"));
}

/// D72 item 7: the page `url` and a detail page's `return` keep a history widget's keys as
/// sent.
#[test]
fn namespaced_page_queries_pass_through() {
    let sent = "/admin/home?orders[filter][status]=paid&orders[search]=a%26b&recent.orders[page]=2";
    let url = xitekit_core::encode_local_href(sent);
    assert!(url.contains("a%26b"), "{url}");
    let decoded = |text: &str| text.replace("%5B", "[").replace("%5D", "]");
    assert_eq!(decoded(&url), sent);

    let page = xitekit_core::LocalHref::parse("/admin/home").unwrap();
    let landing = xitekit_core::landing(&page, Some(&url));
    assert_eq!(landing.as_str(), url);
}

/// Review B1, S1: badges follow the menu as it is sent (a group with nothing to show is absent,
/// an item's children count), and badges never serialize without `for_menu`.
#[test]
fn menu_badges_follow_the_sent_menu() {
    let mut orders = MenuItem::new("orders", "Orders", "/admin/orders");
    orders.children = Some(vec![
        MenuItem::new("orders-open", "Open", "/admin/orders?open=1").into(),
    ]);
    let menu = Menu::new().entry(orders).entry(
        MenuGroup::new("billing", "Billing")
            .entry(MenuItem::new("invoices", "Invoices", "/admin/invoices").visible_if(false)),
    );
    let page = NotificationsPage::new(Vec::new(), 0)
        .menu_badge("orders-open", Some(Badge::new("4")))
        .menu_badge("billing", Some(Badge::new("3")))
        .for_menu(&menu);
    assert_eq!(
        serde_json::to_value(&page).unwrap()["menuBadges"],
        json!({"orders-open": {"text": "4"}})
    );

    let unlimited = NotificationsPage::new(Vec::new(), 0).menu_badge("orders", None);
    assert!(serde_json::to_value(&unlimited).is_err());
    let relimited = page.menu_badge("orders", None);
    assert!(serde_json::to_value(&relimited).is_err());
    assert!(serde_json::to_value(NotificationsPage::new(Vec::new(), 2)).is_ok());
}

/// Review S5: a source hidden by displayIf right now drops out of `fillFrom` when sent; read
/// back, `visible: false` as a source is invalid (D73).
#[test]
fn an_invisible_source_is_dropped_when_sent() {
    let mut region = Field::select("region", [SelectOption::new("eu", "EU")]);
    region.visible = Some(false);
    let form = Form::new("orders", "/_xk/form/orders")
        .field(region)
        .field(Field::number("quantity"))
        .field(customer(
            FormRef::new("customers")
                .fill_from("region", "region")
                .fill_from("quantity", "quantity"),
        ));
    let json = serde_json::to_value(&form).unwrap();
    assert_eq!(
        json["fields"][2]["create"]["fillFrom"],
        json!({"quantity": "quantity"})
    );

    let mut read = json.clone();
    read["fields"][2]["create"]["fillFrom"]["region"] = json!("region");
    assert!(serde_json::from_value::<Form>(read).is_err());
}

#[test]
fn widget_query_ignores_unusable_ids() {
    let features = TableFeatures::new().sort().history();
    let page = [("a[b[sort]", "x"), ("sort[sort]", "y")];
    assert!(xitekit_core::widget_query::read("a[b", &features, &page).is_empty());
    assert!(xitekit_core::widget_query::read("sort", &features, &page).is_empty());
}

/// Owner, 2026-12-06: only data the actor may see reaches the JSON. A form sends the values of
/// its own sent fields only, never the rest of a model put into `values`.
#[test]
fn a_form_sends_only_the_values_of_its_fields() {
    let mut password = Field::password("password");
    password.confirmation = Some(true);
    let form = Form::new("users", "/_xk/form/users")
        .field(Field::text("name"))
        .field(Field::text("email").visible_if(false))
        .field(password)
        .value("name", "Ann")
        .value("email", "ann@example.test")
        .value("internal_note", "VIP, owes 300")
        .value("password_confirmation", "");
    let json = serde_json::to_value(&form).unwrap();
    assert_eq!(
        json["values"],
        json!({"name": "Ann", "password": "", "password_confirmation": ""})
    );
}

//! Detail pages (D54), typed and lazy stats (D55, D56) and keys within the safe integer range
//! (D57), as the builders send them.

mod support;

use serde_json::{Value, json};
use xitekit_core::{
    Badge, Cell, Command, CommandKind, CommandScope, Date, Detail, DetailItem, DetailSection, Key,
    Page, StatContent, StatLink, StatValueType, StatWidgetResponse, Widget,
};

fn detail() -> Detail {
    Detail::new("admin.items.show", "Alpha Widget", "/_xk/items/12", 12)
}

fn action(key: &str) -> Command {
    Command::new(key, CommandScope::Global, CommandKind::Action)
        .icon("i-lucide-circle")
        .title("Run")
}

fn sent(detail: Detail) -> Result<Value, String> {
    serde_json::to_value(detail).map_err(|error| error.to_string())
}

#[test]
fn hidden_values_and_their_sections_are_absent() {
    let page = detail()
        .section(
            DetailSection::new("main")
                .item(DetailItem::new("name", "Name", Cell::new("Alpha")))
                .item(DetailItem::new("cost", "Cost", Cell::new("1.00")).can("items.cost")),
        )
        .section(
            DetailSection::new("secret")
                .item(DetailItem::new("margin", "Margin", Cell::new("0.40")).can("items.cost")),
        )
        .button(action("archive").can("items.archive"))
        .widget(Widget::stat("orders", "Orders", 3).can("items.cost"));
    assert!(
        sent(page.clone()).is_err(),
        "an unresolved `.can` is refused"
    );

    let json = sent(page.authorize(&[] as &[&str])).unwrap();
    support::assert_valid("detail", None, &json);
    assert_eq!(json["sections"].as_array().unwrap().len(), 1);
    assert_eq!(json["sections"][0]["items"].as_array().unwrap().len(), 1);
    assert_eq!(json["buttons"], json!([]));
    assert_eq!(json["widgets"], json!([]));
    let props = serde_json::to_value(Page::detail(detail().section(
        DetailSection::new("main").item(DetailItem::new("name", "Name", Cell::new("Alpha"))),
    )))
    .unwrap();
    assert_eq!(props["schema"]["kind"], "detail");
    assert!(props.get("data").is_none());
}

#[test]
fn the_page_rules_are_checked_when_sent() {
    let item = |name: &str| DetailItem::new(name, "Label", Cell::new("x"));
    let refused = [
        detail().section(DetailSection::new("a").item(item("x")).item(item("x"))),
        detail()
            .section(DetailSection::new("a").item(item("x")))
            .section(DetailSection::new("b").item(item("x"))),
        detail()
            .section(DetailSection::new("a").item(item("x")))
            .section(DetailSection::new("a").item(item("y"))),
        detail().section(DetailSection::new("a").columns(2).item(item("x").span(3))),
        detail().section(DetailSection::new("a").columns(5).item(item("x"))),
        detail().button(Command::row_action("archive", "Archive").icon("i-lucide-circle")),
        detail().button(action("archive")).button(action("archive")),
        detail()
            .widget(Widget::stat("a", "A", 1))
            .widget(Widget::stat("a", "B", 2)),
        detail().grid(6).widget(Widget::stat("a", "A", 1).span(8)),
        detail().updated_at("2026-12-01T09:00:00+02:00"),
        detail().section(DetailSection::new("a").item(DetailItem::new(
            "phone",
            "Phone",
            Cell::masked("•••• 4567").text("+380501234567"),
        ))),
        Detail::new("admin.items.show", "", "/_xk/items/12", 12),
        Detail::new("admin.items.show", "Alpha", "/_xk/items/", 12),
    ];
    for page in refused {
        assert!(sent(page.clone()).is_err(), "{page:?}");
    }
    let ok = detail()
        .updated_at("2026-12-01T09:00:00Z")
        .section(DetailSection::new("a").columns(2).item(item("x").span(2)))
        .button(action("archive"))
        .button(Command::link("edit", "Edit", "/items/12/edit").icon("i-lucide-circle"));
    support::assert_valid("detail", None, &sent(ok).unwrap());
}

#[test]
fn detail_actions_resolve_to_visible_action_commands() {
    let page = detail()
        .button(action("archive"))
        .button(action("purge").can("items.purge"))
        .button(Command::link("edit", "Edit", "/items/12/edit").icon("i-lucide-circle"))
        .authorize(&[] as &[&str]);
    assert_eq!(
        page.button_call("archive").map(|c| c.key.as_str()),
        Some("archive")
    );
    assert!(page.button_call("purge").is_none(), "hidden");
    assert!(page.button_call("edit").is_none(), "a link is not posted");
    assert!(page.button_call("missing").is_none());
}

#[test]
fn typed_stats_carry_their_value_type() {
    let stat = |content: StatContent| {
        let widget = Widget::stat_content("s", "Label", content);
        let json = serde_json::to_value(&widget).map_err(|error| error.to_string());
        if let Ok(json) = &json {
            support::assert_valid("dashboard", Some("stat"), json);
        }
        json
    };
    let date = stat(StatContent::date(Date::parse("2026-12-01"))).unwrap();
    assert_eq!(date["valueType"], "date");
    assert_eq!(date["value"], "2026-12-01");
    let badge = stat(StatContent::badge(Badge::new("Healthy").color("success"))).unwrap();
    assert_eq!(badge["value"]["color"], "success");
    let link = stat(StatContent::link(StatLink::new(
        "INV-42",
        "/admin/invoices/42",
    )))
    .unwrap();
    assert_eq!(link["value"]["href"], "/admin/invoices/42");
    let none = stat(StatContent::none(StatValueType::Datetime)).unwrap();
    assert_eq!(none["value"], Value::Null);
    assert_eq!(none["valueType"], "datetime");

    for refused in [
        StatContent::text("x".repeat(121)),
        StatContent::text(String::new()),
        StatContent::datetime("2026-12-01T09:00:00.5Z".to_owned()),
        StatContent::badge(Badge::new("Healthy").color("#00ff00")),
        StatContent::link(StatLink::new("", "/admin")),
    ] {
        assert!(stat(refused.clone()).is_err(), "{refused:?}");
    }
    // A link stat has no card link of its own.
    let linked = Widget::stat_content(
        "s",
        "Label",
        StatContent::link(StatLink::new("INV-42", "/admin/invoices/42")),
    )
    .href("/admin/invoices");
    assert!(serde_json::to_value(linked).is_err());
}

#[test]
fn lazy_stats_send_a_url_and_answer_the_value_part() {
    let widget = Widget::lazy_stat("views", "Views", "/_xk/items/12/widgets/views")
        .value_type(StatValueType::Datetime)
        .span(6);
    let json = serde_json::to_value(&widget).unwrap();
    support::assert_valid("dashboard", Some("stat"), &json);
    assert_eq!(
        json,
        json!({
            "type": "stat",
            "id": "views",
            "label": "Views",
            "span": 6,
            "url": "/_xk/items/12/widgets/views",
            "valueType": "datetime",
        })
    );
    assert!(
        serde_json::to_value(Widget::lazy_stat("v", "Views", "/api/views")).is_err(),
        "a lazy URL is under /_xk/"
    );

    let answer: StatWidgetResponse = StatContent::datetime("2026-12-04T08:30:00Z".to_owned());
    let json = serde_json::to_value(&answer).unwrap();
    support::assert_valid("dashboard", Some("statWidgetResponse"), &json);
    assert_eq!(
        serde_json::from_value::<StatWidgetResponse>(json).unwrap(),
        answer
    );
    let with_label = json!({"value": 1, "label": "Views"});
    assert!(serde_json::from_value::<StatWidgetResponse>(with_label).is_err());
}

#[test]
fn integer_keys_beyond_the_safe_range_travel_as_strings() {
    let large = 9_007_199_254_740_993_u64;
    assert_eq!(Key::from(large), Key::Str(large.to_string()));
    let json = serde_json::to_value(Detail::new("a.show", "A", "/_xk/a/x", large)).unwrap();
    assert_eq!(json["model"]["key"], "9007199254740993");
    assert!(serde_json::from_value::<Key>(json!(9_007_199_254_740_992_u64)).is_err());
    assert_eq!(
        serde_json::from_value::<Key>(json!(9_007_199_254_740_991_u64)).unwrap(),
        Key::from(9_007_199_254_740_991_u64)
    );
}

//! D119: list and progress widgets.

use std::time::Duration;

use serde_json::{Value, json};
use xitekit_core::{
    Badge, Dashboard, Decimal, Detail, ListItem, ListWidgetResponse, Page, Permissions,
    ProgressReading, ProgressWidgetResponse, StatContent, StatDelta, StatLink, Tone, Widget,
};

struct Actor(&'static [&'static str]);

impl Permissions for Actor {
    fn allows(&self, permission: &str) -> bool {
        self.0.contains(&permission)
    }
}

fn json(widget: Widget) -> Result<Value, String> {
    serde_json::to_value(widget).map_err(|error| error.to_string())
}

#[test]
fn a_list_sends_its_rows_and_the_stat_value_rules() {
    let list = Widget::list(
        "latest-orders",
        "Latest orders",
        [
            ListItem::new("Order A-1042")
                .description("Acme Ltd")
                .icon("i-lucide-receipt")
                .href("/orders/1042")
                .value(StatContent::number(Decimal::new(12990, 2))),
            ListItem::new("Sync").value(StatContent::badge(Badge::new("Healthy").color("success"))),
            ListItem::new("Order A-1041"),
        ],
    )
    .icon("i-lucide-list")
    .span(4);
    assert_eq!(
        json(list).unwrap(),
        json!({
            "type": "list", "id": "latest-orders", "title": "Latest orders",
            "icon": "i-lucide-list", "span": 4,
            "items": [
                {"label": "Order A-1042", "description": "Acme Ltd", "value": "129.9",
                 "icon": "i-lucide-receipt", "href": "/orders/1042"},
                {"label": "Sync", "valueType": "badge",
                 "value": {"text": "Healthy", "color": "success"}},
                {"label": "Order A-1041"},
            ],
        })
    );
}

#[test]
fn list_rows_break_the_list_when_they_break_the_rules() {
    let one = |item: ListItem| json(Widget::list("l", "List", [item]));
    assert!(one(ListItem::new("")).is_err(), "empty label");
    assert!(
        one(ListItem::new("x".repeat(201))).is_err(),
        "label over 200"
    );
    assert!(one(ListItem::new("A").description("")).is_err());
    assert!(
        one(ListItem::new("A").value(StatContent::number(3).delta(StatDelta::up(Decimal::ONE))))
            .is_err(),
        "a row has no delta"
    );
    assert!(
        one(ListItem::new("A")
            .href("/a")
            .value(StatContent::link(StatLink::new("B", "/b"))))
        .is_err(),
        "no link inside a link"
    );
    assert!(one(ListItem::new("A").icon("not an icon")).is_err());
    let many = (0..51).map(|n| ListItem::new(format!("Row {n}")));
    assert!(
        json(Widget::list("l", "List", many)).is_err(),
        "over 50 rows"
    );
    assert!(json(Widget::list("l", "", [])).is_err(), "empty title");
    assert_eq!(
        json(Widget::list("l", "List", [])).unwrap()["items"],
        json!([])
    );
}

#[test]
fn rows_and_bars_the_actor_may_not_see_are_absent() {
    let dashboard = || {
        Dashboard::new("d")
            .widget(Widget::list(
                "l",
                "List",
                [
                    ListItem::new("Open"),
                    ListItem::new("Margin").can("finance.view"),
                    ListItem::new("Never").visible_if(false),
                ],
            ))
            .widget(Widget::progress("p", "Quota", 1, 4).can("quota.view"))
    };
    // Unresolved gates never serialize.
    assert!(serde_json::to_value(Page::dashboard(dashboard())).is_err());
    let viewer = serde_json::to_value(dashboard().authorize(&Actor(&[]))).unwrap();
    assert_eq!(viewer["widgets"].as_array().unwrap().len(), 1);
    assert_eq!(viewer["widgets"][0]["items"], json!([{"label": "Open"}]));
    let finance =
        serde_json::to_value(dashboard().authorize(&Actor(&["finance.view", "quota.view"])))
            .unwrap();
    assert_eq!(finance["widgets"][0]["items"].as_array().unwrap().len(), 2);
    assert_eq!(finance["widgets"][1]["type"], "progress");
    // More than 50 rows is fine while the actor is sent at most 50.
    let rows = (0..60).map(|n| ListItem::new(format!("Row {n}")).visible_if(n < 50));
    assert!(json(Widget::list("l", "List", rows)).is_ok());
}

#[test]
fn progress_compares_value_and_max_exactly() {
    let bar = Widget::progress("onboarding", "Onboarding", 3, 5)
        .value_text("3 of 5 steps")
        .tone(Tone::Info)
        .href("/onboarding");
    assert_eq!(
        json(bar).unwrap(),
        json!({"type": "progress", "id": "onboarding", "label": "Onboarding",
               "href": "/onboarding", "value": 3, "max": 5,
               "valueText": "3 of 5 steps", "tone": "info"})
    );
    let decimal = Widget::progress("p", "P", Decimal::new(125, 1), 100);
    assert_eq!(json(decimal).unwrap()["value"], "12.5");
    assert!(json(Widget::progress("p", "P", 0, 4)).is_ok(), "zero");
    assert!(json(Widget::progress("p", "P", 5, 5)).is_ok(), "full");
    assert!(json(Widget::progress("p", "P", Decimal::new(55, 1), 5)).is_err());
    assert!(json(Widget::progress("p", "P", 6, 5)).is_err());
    assert!(
        json(Widget::progress("p", "P", 0, 0)).is_err(),
        "max above 0"
    );
    assert!(json(Widget::progress("p", "P", -1, 5)).is_err(), "negative");
    assert!(
        json(Widget::progress("p", "P", 1, 9_007_199_254_740_992_i64)).is_err(),
        "not a safe integer"
    );
    assert!(json(Widget::progress("p", "P", 1, 2).value_text("x".repeat(65))).is_err());
    // Read back exactly: "5.5" of 5 is refused, "4.5" of 5 passes.
    let read = |value: Value| serde_json::from_value::<Widget>(value).map_err(|e| e.to_string());
    let base = |value: Value| json!({"type": "progress", "id": "p", "label": "P", "max": 5, "value": value});
    assert!(read(base(json!("5.5"))).is_err());
    assert!(read(base(json!("4.5"))).is_ok());
    assert!(read(base(json!("-0.5"))).is_err());
    assert!(
        read(base(json!(4.5))).is_err(),
        "a float is not a decimal string"
    );
}

#[test]
fn lazy_widgets_load_and_refresh_like_lazy_stats() {
    let list = Widget::lazy_list("top", "Top sellers", "/_xk/widgets/top")
        .refresh_every(Duration::from_secs(30));
    assert_eq!(
        json(list).unwrap(),
        json!({"type": "list", "id": "top", "title": "Top sellers",
               "url": "/_xk/widgets/top", "refreshMs": 30000})
    );
    let bar = Widget::lazy_progress("sync", "Sync", "/_xk/widgets/sync");
    assert_eq!(json(bar).unwrap()["url"], "/_xk/widgets/sync");
    // refreshMs only with a url, within 15 s to 1 h.
    assert!(json(Widget::list("l", "L", []).refresh_every(Duration::from_secs(30))).is_err());
    assert!(json(Widget::progress("p", "P", 1, 2).refresh_every(Duration::from_secs(30))).is_err());
    assert!(
        json(Widget::lazy_list("l", "L", "/_xk/l").refresh_every(Duration::from_secs(10))).is_err()
    );
    // The reading of a lazy bar travels in its answer.
    assert!(json(Widget::lazy_progress("p", "P", "/_xk/p").tone(Tone::Info)).is_err());
    assert!(json(Widget::lazy_progress("p", "P", "/_xk/p").value_text("1 of 2")).is_err());
    assert!(json(Widget::lazy_list("l", "L", "https://example.test/x")).is_err());
    assert!(
        json(Widget::list("l", "L", []).href("/l")).is_err(),
        "a list links its rows"
    );
    let answer: ProgressWidgetResponse = ProgressReading::new(1, 2).value_text("1 of 2");
    assert_eq!(
        serde_json::to_value(&answer).unwrap(),
        json!({"value": 1, "max": 2, "valueText": "1 of 2"})
    );
    let rows = ListWidgetResponse::new([ListItem::new("A")]);
    let back: ListWidgetResponse =
        serde_json::from_value(serde_json::to_value(&rows).unwrap()).unwrap();
    assert_eq!(back, rows);
}

#[test]
fn detail_pages_take_them_as_widgets_but_not_as_blocks() {
    let detail = || Detail::new("admin.orders.show", "Order", "/_xk/orders/1", 1);
    let in_widgets = detail().widget(Widget::progress("p", "Paid", 1, 2));
    assert!(serde_json::to_value(Page::detail(in_widgets)).is_ok());
    let in_blocks = detail().block(Widget::progress("p", "Paid", 1, 2));
    let error = serde_json::to_value(Page::detail(in_blocks))
        .unwrap_err()
        .to_string();
    assert!(error.contains("D119"), "{error}");
    // Also a list, and also when hidden: the page is broken for every actor.
    let list = detail().block(Widget::list("l", "Lines", [ListItem::new("A")]).visible_if(false));
    assert!(serde_json::to_value(Page::detail(list)).is_err());
    // Row gates in a detail page's widgets are resolved by its `authorize`.
    let gated = detail()
        .widget(Widget::list(
            "l",
            "Lines",
            [ListItem::new("A"), ListItem::new("Cost").can("cost.view")],
        ))
        .authorize(&Actor(&[]));
    let page = serde_json::to_value(gated).unwrap();
    assert_eq!(page["widgets"][0]["items"], json!([{"label": "A"}]));
}

#[test]
fn reads_refuse_what_the_schema_refuses() {
    let read = |value: Value| serde_json::from_value::<Widget>(value).map_err(|e| e.to_string());
    let list = |row: Value| json!({"type": "list", "id": "l", "title": "L", "items": [row]});
    assert!(read(list(json!({"label": "A"}))).is_ok());
    assert!(read(list(json!({"label": "A", "description": null}))).is_err());
    assert!(
        read(list(
            json!({"label": "A", "value": 1, "delta": {"value": 1, "direction": "up"}})
        ))
        .is_err()
    );
    assert!(
        read(list(json!({"label": "A", "value": null}))).is_err(),
        "null needs a valueType"
    );
    assert!(
        read(list(
            json!({"label": "A", "valueType": "text", "value": null})
        ))
        .is_ok()
    );
    assert!(
        read(list(
            json!({"label": "A", "href": "https://example.test/a"})
        ))
        .is_err()
    );
    assert!(read(list(json!({"label": "A", "extra": 1}))).is_err());
    let lazy_bar = json!({"type": "progress", "id": "p", "label": "P", "url": "/_xk/p", "max": 4});
    assert!(read(lazy_bar).is_err(), "a lazy bar has no max");
    let null_value = json!({"type": "progress", "id": "p", "label": "P", "value": null, "max": 4});
    assert!(read(null_value).is_err());
    let lazy = |ms: u64| json!({"type": "list", "id": "l", "title": "L", "url": "/_xk/l", "refreshMs": ms});
    assert!(read(lazy(3_600_000)).is_ok());
    assert!(read(lazy(3_600_001)).is_err());
    let sub_ms =
        Widget::lazy_progress("p", "P", "/_xk/p").refresh_every(Duration::from_micros(15_000_500));
    assert!(json(sub_ms).is_err(), "whole milliseconds");
    assert!(
        json(Widget::progress("p", "P", 1, 2).title("T")).is_err(),
        "a bar has a label"
    );
    // Negative zero is zero as a value and never a max.
    assert_eq!(
        json(Widget::progress("p", "P", Decimal::new(-0, 1), 2)).unwrap()["value"],
        0
    );
    assert!(json(Widget::progress("p", "P", 0, Decimal::new(-0, 1))).is_err());
}

//! Detail pages built from typed blocks, with a header status and meta (D77), as the builders
//! send them: what the actor may not see is absent, and the page rules fail the render.

mod support;

use serde_json::{Map, Value, json};
use xitekit_core::{
    ActivityBlock, ActivityEntry, Badge, Cell, ChartData, Column, ComponentBlock, Detail,
    DetailItem, DetailSection, FieldsBlock, MAX_ACTIVITY_ENTRIES, Media, MediaBlock, Page, Row,
    Table, TableData, TableMeta, Widget,
};

const NONE: &[&str] = &[];

fn detail() -> Detail {
    Detail::new("admin.items.show", "Alpha Widget", "/_xk/items/12", 12)
}

fn item(name: &str) -> DetailItem {
    DetailItem::new(name, "Label", Cell::new("x"))
}

fn sent(detail: Detail) -> Result<Value, String> {
    serde_json::to_value(detail).map_err(|error| error.to_string())
}

fn valid(detail: Detail) -> Value {
    let json = sent(detail).unwrap();
    support::assert_valid("detail", None, &json);
    json
}

fn ids(json: &Value) -> Vec<&str> {
    json["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|block| block["id"].as_str().unwrap())
        .collect()
}

fn orders_table() -> Table {
    Table::new("orders").column(Column::text("number"))
}

fn orders_data() -> TableData {
    TableData::new(
        vec![Row::new(1).cell("number", Cell::new("A-1"))],
        TableMeta::paginate(1, 25, 1),
    )
}

fn props(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

/// Every block type, each behind a permission.
fn gated_page() -> Detail {
    detail()
        .status(Badge::new("Active").color("success"))
        .meta(DetailItem::new("sku", "SKU", Cell::new("AW-0012")))
        .meta(DetailItem::new("margin", "Margin", Cell::new("0.40")).can("items.cost"))
        .grid(12)
        .block(
            FieldsBlock::new("main")
                .title("Item")
                .columns(2)
                .span(8)
                .item(DetailItem::new("name", "Name", Cell::new("Alpha Widget")))
                .item(DetailItem::new("cost", "Cost", Cell::new("12.50")).can("items.cost")),
        )
        .block(
            FieldsBlock::new("finance")
                .item(DetailItem::new("profit", "Profit", Cell::new("3.10")).can("items.cost")),
        )
        .block(Widget::stat("orders-total", "Orders", 7).span(4))
        .block(Widget::stat("revenue-total", "Revenue", 1430).can("items.finance"))
        .block(
            Widget::bar(
                "revenue",
                "Revenue",
                ChartData::categories(["Q1", "Q2"]).values("revenue", "Revenue", [1250, 1430]),
            )
            .can("items.finance"),
        )
        .block(Widget::lazy_table("orders", "/_xk/items/12/widgets/orders").can("orders.view"))
        .block(
            MediaBlock::new("photos")
                .title("Photos")
                .item(Media::new(5, "/media/5/photo.jpg"))
                .can("items.media"),
        )
        .block(
            ActivityBlock::new("history")
                .title("History")
                .href("/items/12/history")
                .entry(
                    ActivityEntry::new("2026-12-01T09:00:00Z", "Changed the cost")
                        .can("items.cost"),
                )
                .entry(ActivityEntry::new("2026-11-20T10:15:00Z", "Created").actor("Dana")),
        )
        .block(
            ComponentBlock::new("price-history", "PriceSparkline")
                .props(props(json!({"points": ["19.90", "21.00"]})))
                .can("items.finance"),
        )
}

#[test]
fn blocks_the_actor_may_not_see_are_absent() {
    assert!(
        sent(gated_page()).is_err(),
        "an unresolved `.can` is refused"
    );

    let json = valid(gated_page().authorize(NONE));
    assert_eq!(ids(&json), ["main", "orders-total", "history"]);
    assert_eq!(json["blocks"][0]["items"].as_array().unwrap().len(), 1);
    assert_eq!(json["blocks"][0]["span"], 8);
    let history = &json["blocks"][2]["items"];
    assert_eq!(
        history.as_array().unwrap().len(),
        1,
        "the cost entry is absent"
    );
    assert_eq!(history[0]["text"], "Created");
    assert_eq!(
        json["meta"],
        json!([{"name": "sku", "label": "SKU", "value": {"v": "AW-0012"}}])
    );
    assert_eq!(
        json["status"],
        json!({"text": "Active", "color": "success"})
    );
    assert!(
        json.get("sections").is_none(),
        "a blocks page has no sections"
    );
    assert!(json.get("widgets").is_none());
    let text = json.to_string();
    for leaked in [
        "12.50",
        "3.10",
        "0.40",
        "1430",
        "photo.jpg",
        "PriceSparkline",
        "cost",
    ] {
        assert!(!text.contains(leaked), "`{leaked}` leaked: {text}");
    }

    let all = valid(
        gated_page().authorize(&["items.cost", "items.finance", "orders.view", "items.media"][..]),
    );
    assert_eq!(
        ids(&all),
        [
            "main",
            "finance",
            "orders-total",
            "revenue-total",
            "revenue",
            "orders",
            "photos",
            "history",
            "price-history",
        ]
    );
    assert_eq!(all["blocks"][4]["type"], "chart");
    assert_eq!(all["meta"].as_array().unwrap().len(), 2);

    let page = serde_json::to_value(Page::detail(gated_page().authorize(NONE))).unwrap();
    assert_eq!(page["schema"]["kind"], "detail");
}

#[test]
fn a_blocks_page_with_nothing_visible_has_an_empty_body() {
    let json = valid(
        detail()
            .meta(item("sku").can("items.view"))
            .block(FieldsBlock::new("main").item(item("name").can("items.view")))
            .block(MediaBlock::new("files"))
            .block(
                ActivityBlock::new("history")
                    .entry(ActivityEntry::new("2026-12-01T09:00:00Z", "Created").visible_if(false)),
            )
            .block(Widget::bar("empty", "Empty", ChartData::none()))
            .authorize(NONE),
    );
    assert_eq!(json["blocks"], json!([]));
    assert!(json.get("meta").is_none(), "meta is left out, never empty");
    assert!(json.get("sections").is_none());

    // A lazy chart without data yet stays: it shows `ui.chart.empty` itself.
    let lazy = valid(detail().block(Widget::lazy_chart(
        "trend",
        "Trend",
        xitekit_core::ChartKind::Line,
        "/_xk/items/12/widgets/trend",
    )));
    assert_eq!(ids(&lazy), ["trend"]);
}

#[test]
fn nested_tables_send_only_what_the_actor_may_see() {
    let table = Table::new("orders")
        .column(Column::text("number"))
        .column(Column::text("buyer_email").can("orders.contacts"));
    let data = TableData::new(
        vec![
            Row::new(1)
                .cell("number", Cell::new("A-1"))
                .cell("buyer_email", Cell::new("buyer@example.test")),
        ],
        TableMeta::paginate(1, 25, 1),
    );
    let json = valid(
        detail()
            .block(Widget::table("orders", table, data).title("Orders"))
            .authorize(NONE),
    );
    let block = &json["blocks"][0];
    assert_eq!(block["type"], "table");
    assert_eq!(block["table"]["columns"].as_array().unwrap().len(), 1);
    assert!(
        !json.to_string().contains("buyer@example.test"),
        "a hidden column's cells are not sent"
    );
}

#[test]
fn component_props_carry_no_secret_and_only_safe_numbers() {
    let block = |value: Value| {
        detail().block(ComponentBlock::new("widget", "PriceSparkline").props(props(value)))
    };
    assert!(sent(block(json!({"api_key": "k"}))).is_err());
    assert!(sent(block(json!({"series": [{"accessToken": "t"}]}))).is_err());
    assert!(
        sent(block(json!({"points": [0.5]}))).is_err(),
        "a fraction is a string"
    );
    assert!(sent(block(json!({"big": 9_007_199_254_740_993_u64}))).is_err());
    valid(block(json!({"points": ["0.5", 2]})));
    valid(
        detail().block(
            ComponentBlock::new("widget", "TokenUsage")
                .props(props(
                    json!({"token_count": 12, "usage": {"token_count": 3}}),
                ))
                .not_secret("token_count")
                .not_secret("usage.token_count"),
        ),
    );
    // A clearance covers its path only, never the same key elsewhere.
    assert!(
        sent(
            detail().block(
                ComponentBlock::new("widget", "TokenUsage")
                    .props(props(json!({"token": "a", "nested": [{"token": "b"}]})))
                    .not_secret("token"),
            )
        )
        .is_err()
    );
    // No handle, cookie or signature in props (D77 item 6).
    for key in ["uploadHandle", "session_cookie", "signature"] {
        let mut map = Map::new();
        map.insert(key.to_owned(), json!("x"));
        assert!(sent(block(Value::Object(map))).is_err(), "{key}");
    }
    assert!(sent(detail().block(ComponentBlock::new("widget", "priceSparkline"))).is_err());
}

#[test]
fn the_block_rules_are_checked_when_sent() {
    let media = |id: u64| Media::new(id, format!("/media/{id}/file.pdf"));
    let refused = [
        // Layouts never mix.
        detail()
            .section(DetailSection::new("a").item(item("x")))
            .block(FieldsBlock::new("b").item(item("y"))),
        detail()
            .widget(Widget::stat("a", "A", 1))
            .block(FieldsBlock::new("b").item(item("y"))),
        // Ids unique across block types, table ids unique.
        detail()
            .block(FieldsBlock::new("a").item(item("x")))
            .block(Widget::stat("a", "A", 1)),
        detail()
            .block(Widget::table("one", orders_table(), orders_data()))
            .block(Widget::table("two", orders_table(), orders_data())),
        detail()
            .block(MediaBlock::new("a").item(media(1)))
            .block(ActivityBlock::new("a").entry(ActivityEntry::new("2026-12-01T09:00:00Z", "x"))),
        // Spans within the grid and the block's columns.
        detail()
            .grid(6)
            .block(FieldsBlock::new("a").span(8).item(item("x"))),
        detail().block(FieldsBlock::new("a").span(13).item(item("x"))),
        detail().block(FieldsBlock::new("a").columns(2).item(item("x").span(3))),
        // Item names unique across meta and fields blocks (the reveal column).
        detail()
            .meta(item("x"))
            .block(FieldsBlock::new("a").item(item("x"))),
        detail()
            .block(FieldsBlock::new("a").item(item("x")))
            .block(FieldsBlock::new("b").item(item("x"))),
        // Meta: at most six visible, no span.
        (0..7).fold(detail(), |page, n| page.meta(item(&format!("m{n}")))),
        detail().meta(item("x").span(1)),
        // A secret-looking item name with a clear value.
        detail().meta(DetailItem::new("api_key", "Key", Cell::new("sk-1"))),
        detail().block(FieldsBlock::new("a").item(DetailItem::new(
            "password",
            "Password",
            Cell::new("p"),
        ))),
        // Media ids unique within a block, URLs checked.
        detail().block(MediaBlock::new("a").item(media(1)).item(media(1))),
        detail().block(MediaBlock::new("a").item(Media::new(1, "javascript:alert(1)"))),
        detail().block(MediaBlock::new("a").item({
            let mut file = media(1);
            file.mime = Some("IMAGE/PNG <x>".to_owned());
            file
        })),
        detail().block(MediaBlock::new("a").item({
            let mut file = media(1);
            file.name = Some("x".repeat(4001));
            file
        })),
        // Activity entries.
        detail().block(
            ActivityBlock::new("a").entry(ActivityEntry::new("2026-12-01T09:00:00+02:00", "x")),
        ),
        detail()
            .block(ActivityBlock::new("a").entry(ActivityEntry::new("2026-12-01T09:00:00Z", ""))),
        detail().block(
            ActivityBlock::new("a")
                .entry(ActivityEntry::new("2026-12-01T09:00:00Z", "x").color("#ff0000")),
        ),
        detail().block(
            ActivityBlock::new("a")
                .entry(ActivityEntry::new("2026-12-01T09:00:00Z", "x").icon("<svg>")),
        ),
        detail().block(
            ActivityBlock::new("a")
                .href("https://evil.example/history")
                .entry(ActivityEntry::new("2026-12-01T09:00:00Z", "x")),
        ),
        // A status badge is a token, not CSS.
        detail()
            .status(Badge::new("Active").color("#00ff00"))
            .block(FieldsBlock::new("a").item(item("x"))),
    ];
    for page in refused {
        assert!(sent(page.clone()).is_err(), "{page:?}");
    }
    // A hidden duplicate is not sent, so it does not count.
    valid(
        detail()
            .block(FieldsBlock::new("a").item(item("x")))
            .block(Widget::stat("a", "A", 1).visible_if(false)),
    );
}

#[test]
fn an_activity_block_sends_at_most_a_hundred_visible_entries() {
    let entry = |n: usize| ActivityEntry::new("2026-12-01T09:00:00Z", format!("Entry {n}"));
    let block = (0..150).fold(ActivityBlock::new("history"), |block, n| {
        block.entry(entry(n).visible_if(n % 3 != 0))
    });
    let json = valid(detail().block(block));
    let items = json["blocks"][0]["items"].as_array().unwrap();
    assert_eq!(items.len(), MAX_ACTIVITY_ENTRIES);
    assert_eq!(items[0]["text"], "Entry 1", "hidden entries do not count");

    // Entries past the cap are still checked: an unresolved `.can` fails the render.
    let late = (0..120).fold(ActivityBlock::new("history"), |block, n| {
        let entry = entry(n);
        block.entry(if n == 110 { entry.can("x") } else { entry })
    });
    assert!(sent(detail().block(late)).is_err());
}

#[test]
fn a_status_the_actor_may_not_see_is_absent() {
    let page = || {
        detail()
            .status(Badge::new("Blocked").color("danger"))
            .status_can("items.risk")
            .block(FieldsBlock::new("a").item(item("x")))
    };
    assert!(
        sent(page()).is_err(),
        "an unresolved status permission is refused"
    );
    let json = valid(page().authorize(NONE));
    assert!(json.get("status").is_none());
    assert!(!json.to_string().contains("Blocked"));
    let json = valid(page().authorize(&["items.risk"][..]));
    assert_eq!(json["status"]["text"], "Blocked");
    let hidden = valid(
        detail()
            .status(Badge::new("Draft"))
            .status_visible_if(false)
            .block(FieldsBlock::new("a").item(item("x"))),
    );
    assert!(hidden.get("status").is_none());
}

#[test]
fn only_sent_masked_items_are_reveal_targets() {
    let masked = |name: &str| DetailItem::new(name, "Label", Cell::masked("•••• 4567"));
    let page = detail()
        .meta(masked("phone"))
        .meta(item("sku"))
        .block(
            FieldsBlock::new("main")
                .item(masked("iban"))
                .item(masked("salary").can("hr")),
        )
        .block(
            FieldsBlock::new("private")
                .item(masked("passport"))
                .can("hr"),
        )
        .authorize(NONE);
    valid(page.clone());
    assert!(page.revealable_item("phone").is_some(), "masked meta");
    assert!(
        page.revealable_item("iban").is_some(),
        "masked in a visible block"
    );
    assert!(page.revealable_item("sku").is_none(), "not masked");
    assert!(page.revealable_item("salary").is_none(), "hidden item");
    assert!(
        page.revealable_item("passport").is_none(),
        "item of a hidden block"
    );
    assert!(page.revealable_item("missing").is_none());
}

#[test]
fn the_sections_layout_takes_a_status_and_meta_too() {
    let json = valid(
        detail()
            .status(Badge::new("Draft"))
            .meta(item("sku"))
            .section(DetailSection::new("main").item(item("name"))),
    );
    assert_eq!(json["status"], json!({"text": "Draft"}));
    assert_eq!(json["sections"][0]["items"][0]["name"], "name");
    assert!(json.get("blocks").is_none());
}

#[test]
fn a_blocks_page_reads_back_as_sent() {
    let page =
        gated_page().authorize(&["items.cost", "items.finance", "orders.view", "items.media"][..]);
    let json = valid(page);
    let read: Detail = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(serde_json::to_value(read).unwrap(), json);

    let mut unknown = json.clone();
    unknown["blocks"][0]["type"] = json!("list");
    assert!(serde_json::from_value::<Detail>(unknown).is_err());
    let mut both = json.clone();
    both["sections"] = json!([]);
    assert!(serde_json::from_value::<Detail>(both).is_err());

    // No key is nullable, so `null` never stands in for an absent key or picks a layout.
    for (path, value) in [
        ("/sections", json!(null)),
        ("/meta", json!(null)),
        ("/status", json!(null)),
        ("/blocks/0/span", json!(null)),
        ("/blocks/0/title", json!(null)),
    ] {
        let mut read = json.clone();
        let (parent, key) = path.rsplit_once('/').unwrap();
        read.pointer_mut(if parent.is_empty() { "" } else { parent })
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert(key.to_owned(), value);
        assert!(serde_json::from_value::<Detail>(read).is_err(), "{path}");
    }
    let mut actor = json.clone();
    let history = actor["blocks"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|block| block["type"] == "activity")
        .unwrap();
    history["items"][0]["actor"] = json!(null);
    assert!(serde_json::from_value::<Detail>(actor).is_err());

    let mut long = json.clone();
    let history = long["blocks"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|block| block["type"] == "activity")
        .unwrap();
    let entry = history["items"][0].clone();
    history["items"] = Value::Array(vec![entry; 101]);
    assert!(
        serde_json::from_value::<Detail>(long).is_err(),
        "101 entries"
    );

    let mut many = json;
    let block = json!({"type": "stat", "id": "s0", "label": "S", "value": 1});
    many["blocks"] = Value::Array(
        (0..101)
            .map(|n| {
                let mut block = block.clone();
                block["id"] = json!(format!("s{n}"));
                block
            })
            .collect(),
    );
    assert!(
        serde_json::from_value::<Detail>(many).is_err(),
        "101 blocks"
    );
}

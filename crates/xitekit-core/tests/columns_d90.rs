//! D90 (spec 0.6.0-alpha.12): badge variants, stack rows, relation display and counters,
//! related-table links and click to filter.

use serde_json::json;
use xitekit_core::{
    BadgeVariant, Cell, CellItem, Column, Decoration, Filter, FilterValue, LocalHref, Mask,
    MediaDisplay, Row, Table, TableData, TableMeta,
};

fn quick(filter: &str) -> Decoration {
    Decoration::QuickFilter {
        filter: filter.into(),
    }
}

#[test]
fn variants_display_and_as_row_fit_their_column_types() {
    let status = Column::badge("status").variant(BadgeVariant::Dot);
    assert_eq!(serde_json::to_value(&status).unwrap()["variant"], "dot");
    let tags = Column::relation_many("tags", 3)
        .relation_display(MediaDisplay::Text)
        .variant(BadgeVariant::Outline);
    let json = serde_json::to_value(&tags).unwrap();
    assert_eq!(
        (json["display"].clone(), json["variant"].clone()),
        (json!("text"), json!("outline"))
    );
    let stack = Column::stack("who", [Column::text("name"), Column::text("email")]).as_row();
    assert_eq!(serde_json::to_value(&stack).unwrap()["asRow"], true);
    assert_eq!(
        serde_json::to_value(Column::relation_count("orders")).unwrap()["count"],
        true
    );

    assert!(serde_json::to_value(Column::text("x").variant(BadgeVariant::Solid)).is_err());
    assert!(
        serde_json::to_value(Column::relation("x").relation_display(MediaDisplay::Gallery))
            .is_err()
    );
    assert!(serde_json::to_value(Column::media("x", MediaDisplay::Chips)).is_err());
    assert!(serde_json::to_value(Column::text("x").as_row()).is_err());
}

fn orders() -> Table {
    Table::new("orders")
        .endpoint("/_xk/table/orders")
        .column(Column::text("number"))
        .filter(Filter::async_select("customer", "customers"))
        .filter(
            Filter::select("tag")
                .option("a", "A")
                .option("b", "B")
                .multiple(),
        )
        .filter(Filter::select("kind").option("retail", "Retail"))
        .filter(Filter::boolean("paid"))
        .filter(Filter::date_range("placed"))
        .filter(
            Filter::select("status")
                .option("open", "Open")
                .default_value(FilterValue::Scalar("open".into())),
        )
        .filter(Filter::text("internal_note").can("orders.notes"))
}

#[test]
fn related_links_name_a_declared_filter_with_a_valid_key() {
    let page = LocalHref::new("/orders");
    let table = orders().authorize(&|_: &str| false);
    let link = |filter: &str, key: xitekit_core::Key| {
        table
            .related_href(&page, filter, key)
            .unwrap()
            .map(|href| href.as_str().to_owned())
    };
    assert_eq!(
        link("customer", 42.into()).as_deref(),
        Some("/orders?filter%5Bcustomer%5D=42&filter%5Bstatus%5D=")
    );
    assert_eq!(
        link("tag", "a".into()).as_deref(),
        Some("/orders?filter%5Btag%5D%5B%5D=a&filter%5Bstatus%5D=")
    );
    assert_eq!(
        link("customer", "a b&c".into()).as_deref(),
        Some("/orders?filter%5Bcustomer%5D=a%20b%26c&filter%5Bstatus%5D=")
    );
    // Not an option, a range, a boolean, a filter the actor is not sent, an unknown filter.
    assert_eq!(link("kind", "wholesale".into()), None);
    assert_eq!(link("placed", "2026-01-01".into()), None);
    assert_eq!(link("paid", 1.into()), None);
    assert_eq!(link("internal_note", "x".into()), None);
    assert_eq!(link("nope", 1.into()), None);
    // Unresolved permissions fail instead of guessing.
    assert!(orders().related_href(&page, "customer", 1).is_err());
}

fn data(cells: Vec<(&str, Cell)>) -> TableData {
    let row = cells
        .into_iter()
        .fold(Row::new(1), |row, (name, cell)| row.cell(name, cell));
    TableData::new(vec![row], TableMeta::paginate(1, 25, 1))
}

#[test]
fn quick_filters_reach_the_wire_only_for_declared_decorated_filters() {
    let table = Table::new("customers")
        .endpoint("/_xk/table/customers")
        .column(Column::badge("status").decoration(quick("status")))
        .column(Column::text("city").decoration(quick("city")))
        .column(Column::badge("paid").decoration(quick("paid")))
        .column(Column::text("region"))
        .column(Column::stack(
            "who",
            [
                Column::text("name"),
                Column::badge("tier").decoration(quick("tier")),
            ],
        ))
        .filter(Filter::select("status").option("open", "Open"))
        .filter(Filter::text("city").can("customers.city"))
        .filter(Filter::boolean("paid"))
        .filter(Filter::text("region"))
        .filter(Filter::select("tier").option("gold", "Gold"))
        .authorize(&|_: &str| false);
    let sent = table
        .visible_data(&data(vec![
            ("status", Cell::new("Open").quick_filter("status", "open")),
            ("city", Cell::new("Kyiv").quick_filter("city", "Kyiv")),
            ("paid", Cell::new("Yes").quick_filter("paid", 1)),
            ("region", Cell::new("North").quick_filter("region", "north")),
            ("tier", Cell::new("Gold").quick_filter("tier", "gold")),
            ("name", Cell::new("Ada").quick_filter("status", "open")),
        ]))
        .unwrap();
    let cells = &sent.rows[0].cells;
    let has_filter = |name: &str| cells[name].filter.is_some();
    // Declared, decorated and sent: status, and the stack child tier.
    assert!(has_filter("status") && has_filter("tier"));
    // A hidden filter, a boolean filter, no decoration, a decoration naming another filter.
    for dropped in ["city", "paid", "region", "name"] {
        assert!(!has_filter(dropped), "{dropped}");
    }
}

#[test]
fn a_masked_column_never_offers_a_quick_filter() {
    let table = Table::new("people")
        .endpoint("/_xk/table/people")
        .column(Column::text("name"))
        .column(
            Column::text("email")
                .masked(Mask::phone(2))
                .decoration(quick("email")),
        );
    assert!(serde_json::to_value(table).is_err());
}

#[test]
fn relation_cells() {
    let single = Cell::relation("Acme", Some(LocalHref::new("/customers/7")));
    assert_eq!(
        serde_json::to_value(&single).unwrap(),
        json!({"v": "Acme", "href": "/customers/7"})
    );
    assert_eq!(
        serde_json::to_value(Cell::relation_outside_scope("Hidden customer")).unwrap(),
        json!({"v": "Hidden customer"})
    );
    let zero = Cell::count(0, Some(LocalHref::new("/orders?filter%5Bcustomer%5D=7")));
    assert_eq!(
        serde_json::to_value(&zero).unwrap(),
        json!({"v": 0, "href": "/orders?filter%5Bcustomer%5D=7"})
    );
    let many = Cell::items(
        [
            CellItem::new("Red").id(1).color("error"),
            CellItem::new("Blue").href(LocalHref::new("/tags/2")),
        ],
        3,
        None,
    );
    assert_eq!(
        serde_json::to_value(&many).unwrap(),
        json!({"items": [{"label": "Red", "id": 1, "color": "error"},
                         {"label": "Blue", "href": "/tags/2"}], "more": 3})
    );
}

#[test]
fn a_hidden_filter_is_never_named_by_a_decoration() {
    let table = Table::new("customers")
        .endpoint("/_xk/table/customers")
        .column(Column::badge("segment").decoration(quick("secret_segment")))
        .column(Column::badge("status").decoration(quick("status")))
        .filter(Filter::select("secret_segment").option("a", "A").can("x"))
        .filter(Filter::select("status").option("open", "Open"))
        .authorize(&|_: &str| false);
    let json = serde_json::to_value(&table).unwrap().to_string();
    assert!(!json.contains("secret_segment"), "{json}");
    assert!(json.contains(r#""filter":"status""#), "{json}");
}

#[test]
fn cell_names_are_unique_across_stack_children() {
    let table = Table::new("items")
        .endpoint("/_xk/table/items")
        .column(Column::text("cost").can("items.cost"))
        .column(Column::stack(
            "who",
            [Column::text("name"), Column::text("cost")],
        ))
        .authorize(&|_: &str| false);
    assert!(serde_json::to_value(&table).is_err());
    for child in [
        Column::checkbox("pick"),
        Column::stack("inner", [Column::text("x")]),
    ] {
        let stack = Column::stack("who", [Column::text("name"), child]);
        assert!(serde_json::to_value(&stack).is_err());
    }
}

#[test]
fn related_links_need_a_plain_page_path_and_never_name_hidden_filters() {
    let table = orders()
        .filter(
            Filter::select("region")
                .option("eu", "EU")
                .default_value(FilterValue::Scalar("eu".into()))
                .can("orders.region"),
        )
        .authorize(&|_: &str| false);
    let link = |page: &str| {
        table
            .related_href(&LocalHref::new(page), "customer", 7)
            .unwrap()
            .map(|href| href.as_str().to_owned())
    };
    let plain = link("/orders").unwrap();
    assert!(!plain.contains("region"), "{plain}");
    for bad in [
        "/orders?tab=open",
        "/orders#x",
        "https://evil.example/orders",
    ] {
        assert_eq!(link(bad), None, "{bad}");
    }
}

#[test]
fn a_quick_filter_value_the_filter_refuses_is_dropped() {
    let table = Table::new("customers")
        .endpoint("/_xk/table/customers")
        .column(Column::badge("status").decoration(quick("status")))
        .filter(Filter::select("status").option("open", "Open"));
    let sent = |cell: Cell| {
        table
            .visible_data(&data(vec![("status", cell)]))
            .unwrap()
            .rows[0]
            .cells["status"]
            .filter
            .is_some()
    };
    assert!(sent(Cell::new("Open").quick_filter("status", "open")));
    assert!(!sent(Cell::new("Closed").quick_filter("status", "closed")));
}

#[test]
fn a_palette_request_debug_shows_no_term() {
    let request =
        xitekit_core::PaletteRequest::parse("q=ada%40example.com&module=people&cursor=abc", 2)
            .unwrap();
    let text = format!("{request:?}");
    assert!(text.contains("people"), "{text}");
    assert!(
        !text.contains("ada@example.com") && !text.contains("abc"),
        "{text}"
    );
}

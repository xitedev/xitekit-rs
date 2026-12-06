//! D92 (spec 0.6.0-alpha.14): `tableFeatures.reorder` on lazy table widgets, offered only when
//! the widget's table can be reordered by its order column, never on embedded widgets.

mod support;

use serde_json::json;
use support::{assert_valid, read_json, spec_dir};
use xitekit_core::{
    Column, Dashboard, Filter, FilterValue, Table, TableData, TableFeatures, TableMeta, Widget,
};

fn menu() -> Table {
    Table::new("admin.menu")
        .endpoint("/_xk/table/admin.menu")
        .column(Column::drag_handle("handle"))
        .column(Column::text("title").title("Title"))
        .sortable_rows()
}

#[test]
fn a_ready_table_gets_reorder_on_its_lazy_widget() {
    let features = TableFeatures::new()
        .pagination()
        .reorder_for(&menu(), "position");
    assert_eq!(features.reorder, Some(true));
    let sorted = menu().sort("position", ["position", "title"]);
    assert_eq!(
        TableFeatures::new()
            .reorder_for(&sorted, "position")
            .reorder,
        Some(true)
    );
    let dashboard = Dashboard::new("home").widget(
        Widget::lazy_table("menu", "/_xk/dashboard/home/widgets/menu")
            .title("Menu")
            .features(features),
    );
    let json = serde_json::to_value(&dashboard).unwrap();
    assert_valid("dashboard", None, &json);
    assert_eq!(
        json["widgets"][0]["features"],
        json!({"pagination": true, "reorder": true})
    );
}

#[test]
fn reorder_stays_off_unless_the_default_order_is_the_order_column() {
    let off = |table: &Table| TableFeatures::new().reorder_for(table, "position").reorder;
    let no_rows = Table::new("admin.menu")
        .column(Column::drag_handle("handle"))
        .column(Column::text("title"));
    assert_eq!(off(&no_rows), None);
    let no_handle = Table::new("admin.menu")
        .column(Column::text("title"))
        .sortable_rows();
    assert_eq!(off(&no_handle), None);
    assert_eq!(off(&menu().sort("-position", ["position"])), None);
    assert_eq!(off(&menu().sort("title", ["title"])), None);
    let filtered =
        menu().filter(Filter::text("title").default_value(FilterValue::Scalar("Home".into())));
    assert_eq!(off(&filtered), None);
    assert!(menu().reorder_problem("position").is_none());
    assert!(
        menu()
            .sort("-position", ["position"])
            .reorder_problem("position")
            .unwrap()
            .contains("-position")
    );
}

#[test]
fn an_embedded_widget_cannot_reorder() {
    let table = menu();
    let data = TableData::new(Vec::new(), TableMeta::paginate(1, 10, 0));
    let features = TableFeatures::new().reorder_for(&table, "position");
    let dashboard =
        Dashboard::new("home").widget(Widget::table("menu", table, data).features(features));
    let error = serde_json::to_value(&dashboard).unwrap_err().to_string();
    assert!(error.contains("reorder"), "{error}");
}

#[test]
fn the_spec_fixtures_read_and_write_unchanged() {
    for rel in [
        "dashboard/valid/lazy-table-reorder.json",
        "detail/valid/blocks-table-reorder.json",
    ] {
        let fixture = read_json(&spec_dir().join("fixtures").join(rel));
        let back = if rel.starts_with("dashboard") {
            serde_json::to_value(serde_json::from_value::<Dashboard>(fixture.clone()).unwrap())
        } else {
            serde_json::to_value(
                serde_json::from_value::<xitekit_core::Detail>(fixture.clone()).unwrap(),
            )
        }
        .unwrap();
        assert_eq!(back, fixture, "{rel}");
    }
    let invalid =
        read_json(&spec_dir().join("fixtures/dashboard/invalid/embedded-table-reorder.json"));
    let refused = serde_json::from_value::<Dashboard>(invalid)
        .map_err(|error| error.to_string())
        .and_then(|dashboard| serde_json::to_value(dashboard).map_err(|error| error.to_string()));
    assert!(refused.is_err());
}

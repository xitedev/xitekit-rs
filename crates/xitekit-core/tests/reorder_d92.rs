//! D92 (spec 0.6.0-alpha.14): `tableFeatures.reorder` on lazy table widgets, offered only when
//! the widget's table can be reordered by its order column, never on embedded widgets.

mod support;

use serde_json::json;
use support::{assert_valid, read_json, spec_dir};
use xitekit_core::{
    Column, Dashboard, Detail, Filter, FilterValue, Table, TableData, TableFeatures, TableMeta,
    Widget,
};

fn menu() -> Table {
    Table::new("admin.menu")
        .endpoint("/_xk/table/admin.menu")
        .column(Column::drag_handle("handle"))
        .column(Column::text("title").title("Title"))
        .sortable_rows_by("position")
        .sort("position", ["position", "title"])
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
        .sortable_rows_by("position");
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
            .contains("D93")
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
    let error = serde_json::from_value::<Dashboard>(invalid)
        .unwrap_err()
        .to_string();
    assert!(error.contains("reorder"), "{error}");
}

#[test]
fn reorder_fails_closed_on_unusable_defaults_and_keys() {
    let off = |table: &Table, column: &str| TableFeatures::new().reorder_for(table, column).reorder;
    let hidden = menu()
        .column(Column::text("position").visible_if(false))
        .sort("position", ["title"]);
    assert_eq!(off(&hidden, "position"), None);
    let reversed = menu().sort("-position", ["position"]);
    assert_eq!(off(&reversed, "-position"), None);
    assert_eq!(
        off(
            &menu().sort("position,title", ["position", "title"]),
            "position,title"
        ),
        None
    );
    assert_eq!(off(&menu(), ""), None);
    let undeclared = Table::new("admin.menu")
        .column(Column::drag_handle("handle"))
        .sortable_rows_by("position");
    assert_eq!(off(&undeclared, "position"), None);
    assert_eq!(off(&menu().sort("", ["position"]), "position"), None);
    let hidden_handle = Table::new("admin.menu")
        .column(Column::drag_handle("handle").visible_if(false))
        .sortable_rows_by("position")
        .sort("position", ["position"]);
    assert_eq!(off(&hidden_handle, "position"), None);
}

#[test]
fn an_embedded_widget_in_a_detail_block_cannot_reorder_but_may_say_false() {
    let data = || TableData::new(Vec::new(), TableMeta::paginate(1, 10, 0));
    let on = TableFeatures::new().reorder_for(&menu(), "position");
    let detail = Detail::new("menu", "Menu", "/_xk/detail/menu", 1)
        .block(Widget::table("items", menu(), data()).features(on));
    let error = serde_json::to_value(&detail).unwrap_err().to_string();
    assert!(error.contains("reorder"), "{error}");

    let mut off = TableFeatures::new();
    off.reorder = Some(false);
    let dashboard =
        Dashboard::new("home").widget(Widget::table("menu", menu(), data()).features(off));
    let json = serde_json::to_value(&dashboard).unwrap();
    assert_valid("dashboard", None, &json);
}

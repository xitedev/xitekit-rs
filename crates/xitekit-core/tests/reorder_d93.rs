//! D93 (spec 0.6.0-alpha.15): a table reorders only in its default order, so `sortableRows` goes
//! out only when the default sort is the named order column, one plain key ascending, that the
//! actor may sort by (not hidden; a masked one fails to serialize).

use serde_json::Value;
use xitekit_core::{Column, Table};

fn items() -> Table {
    Table::new("items")
        .endpoint("/_xk/table/items")
        .column(Column::drag_handle("handle"))
        .column(Column::text("title"))
        .sortable_rows_by("position")
}

fn sent(table: &Table) -> Value {
    serde_json::to_value(table).unwrap()["sortableRows"].clone()
}

#[test]
fn sortable_rows_go_out_with_the_order_column_as_default_sort() {
    let table = items().sort("position", ["position", "title"]);
    assert_eq!(table.order_column(), Some("position"));
    assert_eq!(sent(&table), Value::Bool(true));
}

#[test]
fn sortable_rows_are_dropped_without_a_single_ascending_default() {
    for table in [
        items(),
        items().sort("-position", ["position"]),
        items().sort("position,id", ["position", "id"]),
        items().sort("title", ["title"]),
    ] {
        assert_eq!(table.order_column(), None);
        assert_eq!(sent(&table), Value::Null);
    }
}

#[test]
fn sortable_rows_are_dropped_when_the_default_is_hidden_from_the_actor() {
    let table = items()
        .column(Column::text("position").visible_if(false))
        .sort("position", ["title"]);
    assert_eq!(table.order_column(), Some("position"));
    assert_eq!(sent(&table), Value::Null);
}

#[test]
fn a_table_that_says_false_keeps_saying_it() {
    let mut table = items();
    table.sortable_rows = Some(false);
    assert_eq!(sent(&table), Value::Bool(false));
}

#[test]
fn a_masked_order_column_fails_to_serialize() {
    let table = items()
        .column(Column::text("position").masked(xitekit_core::Mask::phone(4)))
        .sort("position", ["position"]);
    assert!(serde_json::to_value(&table).is_err());
}

#[test]
fn no_reorder_target_is_checked_without_an_order_column() {
    let endpoint = format!("/{}", "a".repeat(2040));
    let unsorted = items().endpoint(endpoint.clone());
    assert!(serde_json::to_value(&unsorted).is_ok());
    let sorted = items().endpoint(endpoint).sort("position", ["position"]);
    assert!(serde_json::to_value(&sorted).is_err());
}

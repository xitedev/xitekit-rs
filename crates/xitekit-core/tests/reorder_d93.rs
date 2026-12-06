//! D93 (spec 0.6.0-alpha.15): a table reorders only in its default order, so `sortableRows` goes
//! out only with a default sort that is one plain key, ascending, and usable for the actor.

use serde_json::Value;
use xitekit_core::{Column, Table};

fn items() -> Table {
    Table::new("items")
        .endpoint("/_xk/table/items")
        .column(Column::drag_handle("handle"))
        .column(Column::text("title"))
        .sortable_rows()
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

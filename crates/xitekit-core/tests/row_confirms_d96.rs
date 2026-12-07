//! D96 (spec 0.6.0-alpha.18): row-specific confirmation text, named only by the row's key and
//! its sent unmasked cells.

mod support;

use serde_json::json;
use support::assert_valid;
use xitekit_core::{
    Cell, Column, Command, ConfirmDialog, Mask, Page, Row, RowConfirm, Table, TableData, TableMeta,
};

fn table() -> Table {
    Table::new("orders")
        .column(Column::text("number"))
        .column(Column::text("phone").masked(Mask::phone(4)))
        .column(Column::text("margin").visible_if(false))
        .command(Command::row_action("cancel", "Cancel").confirm("Cancel this order?"))
        .command(Command::row_action("purge", "Purge").visible_if(false))
}

fn row() -> Row {
    Row::new(1041)
        .cell("number", Cell::new("A-1041"))
        .cell("phone", Cell::masked("+38050•••2233"))
        .cell("margin", Cell::new("42%"))
}

#[test]
fn a_confirm_names_the_row_by_key_and_unmasked_cells_only() {
    let table = table();
    let mut seen = None;
    let row = table
        .row_confirm(row(), "cancel", |names| {
            seen = Some((
                names.key().clone(),
                names.text("number"),
                names.text("phone"),
                names.text("margin"),
            ));
            Some(format!("Cancel order {}?", names.text("number")?).into())
        })
        .unwrap();
    let (key, number, phone, margin) = seen.unwrap();
    assert_eq!(key, xitekit_core::Key::from(1041));
    assert_eq!(number.as_deref(), Some("A-1041"));
    assert_eq!(phone, None, "masked column");
    assert_eq!(margin, None, "column the actor does not get");

    let data = TableData::new(vec![row], TableMeta::paginate(1, 10, 1));
    let page = Page::table(table, data);
    let json = serde_json::to_value(&page).unwrap();
    assert_eq!(
        json["data"]["rows"][0]["confirms"],
        json!({"cancel": "Cancel order A-1041?"})
    );
    assert_valid("table-data", None, &json["data"]);
}

#[test]
fn hidden_and_unknown_commands_get_no_confirm() {
    let table = table();
    for command in ["purge", "nope"] {
        let row = table
            .row_confirm(row(), command, |_| Some("Really?".into()))
            .unwrap();
        assert_eq!(row.confirms, None, "{command}");
    }
    // Set by hand, a hidden command's wording is dropped before it is sent.
    let mut by_hand = row();
    by_hand.confirms = Some(
        [
            ("purge".to_owned(), RowConfirm::message("Purge A-1041?")),
            ("cancel".to_owned(), RowConfirm::message("Cancel A-1041?")),
        ]
        .into(),
    );
    let sent = table
        .visible_data(&TableData::new(
            vec![by_hand.clone()],
            TableMeta::paginate(1, 10, 1),
        ))
        .unwrap();
    assert_eq!(
        serde_json::to_value(&sent.rows[0].confirms).unwrap(),
        json!({"cancel": "Cancel A-1041?"})
    );
    // Nor for a command this row does not show.
    let only_purge = by_hand.buttons(["purge"]);
    let sent = table
        .visible_data(&TableData::new(
            vec![only_purge],
            TableMeta::paginate(1, 10, 1),
        ))
        .unwrap();
    assert_eq!(sent.rows[0].confirms, None);
}

#[test]
fn blank_and_oversized_confirms_fail_closed() {
    let table = table();
    for blank in [
        RowConfirm::message("  "),
        RowConfirm::from(ConfirmDialog::new("Cancel?").title(" ")),
        RowConfirm::from(ConfirmDialog::new("Cancel?").labels("Yes", "")),
        RowConfirm::message("x".repeat(4001)),
    ] {
        assert!(table.row_confirm(row(), "cancel", |_| Some(blank)).is_err());
    }
    let dialog = ConfirmDialog::new("Cancel order A-1041?")
        .title("Cancel order")
        .labels("Cancel it", "Keep it")
        .danger();
    let row = table
        .row_confirm(row(), "cancel", |_| Some(dialog.into()))
        .unwrap();
    assert_eq!(
        serde_json::to_value(&row.confirms).unwrap()["cancel"],
        json!({
            "title": "Cancel order", "message": "Cancel order A-1041?",
            "confirmLabel": "Cancel it", "cancelLabel": "Keep it", "danger": true
        })
    );
    let too_many: serde_json::Map<String, serde_json::Value> =
        (0..51).map(|i| (format!("c{i}"), json!("Sure?"))).collect();
    let data = json!({
        "rows": [{"key": 1, "cells": {}, "confirms": too_many}],
        "meta": {"page": 1, "perPage": 10, "total": 1, "sort": "", "filters": {}, "search": {"term": "", "fields": {}}}
    });
    assert!(serde_json::from_value::<TableData>(data).is_err());
}

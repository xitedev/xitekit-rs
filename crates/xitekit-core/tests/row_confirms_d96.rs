//! D96 (spec 0.6.0-alpha.18): row-specific confirmation text, named only by the row's key and
//! its sent unmasked cells.

mod support;

use serde_json::json;
use support::assert_valid;
use xitekit_core::{
    Cell, Column, Command, ConfirmDialog, Detail, Mask, Page, Row, RowConfirm, Table, TableData,
    TableMeta, TableWidgetResponse, Widget,
};

fn table() -> Table {
    Table::new("orders")
        .column(Column::text("number"))
        .column(Column::text("phone").masked(Mask::phone(4)))
        .column(Column::text("margin").visible_if(false))
        .command(
            Command::row_action("cancel", "Cancel")
                .icon("i-lucide-circle")
                .confirm("Cancel this order?"),
        )
        .command(
            Command::row_action("purge", "Purge")
                .icon("i-lucide-circle")
                .visible_if(false),
        )
}

fn row() -> Row {
    Row::new(1041)
        .cell("number", Cell::new("A-1041"))
        .cell("phone", Cell::masked("•••• •• 2233"))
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
        assert_eq!(row.confirms(), None, "{command}");
    }
    // Read from JSON, a hidden command's wording is dropped before it is sent.
    let by_hand: Row = serde_json::from_value(json!({
        "key": 1041,
        "cells": {"number": {"v": "A-1041"}},
        "confirms": {"purge": "Purge A-1041?", "cancel": "Cancel A-1041?"}
    }))
    .unwrap();
    let sent = table
        .visible_data(&TableData::new(
            vec![by_hand.clone()],
            TableMeta::paginate(1, 10, 1),
        ))
        .unwrap();
    assert_eq!(
        serde_json::to_value(sent.rows[0].confirms()).unwrap(),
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
    assert_eq!(sent.rows[0].confirms(), None);
}

#[test]
fn blank_and_oversized_confirms_fail_closed() {
    let table = table();
    for blank in [
        RowConfirm::message("  "),
        RowConfirm::from(ConfirmDialog::new("Cancel?").title(" ")),
        RowConfirm::from(ConfirmDialog::new("Cancel?").labels("Yes", "")),
        RowConfirm::message("x".repeat(4001)),
        RowConfirm::message("\u{feff}"),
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
        serde_json::to_value(row.confirms()).unwrap()["cancel"],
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

#[test]
fn a_confirm_is_checked_again_when_its_row_is_sent() {
    let table = table();
    let build = || {
        table
            .row_confirm(row(), "cancel", |names| {
                Some(format!("Cancel order {}?", names.text("number")?).into())
            })
            .unwrap()
    };
    let send = |row: Row| {
        table
            .visible_data(&TableData::new(vec![row], TableMeta::paginate(1, 10, 1)))
            .unwrap()
            .rows
            .remove(0)
    };
    assert!(send(build()).confirms().is_some());
    // The cell was masked, changed or removed after the text was built: the text goes.
    for changed in [
        build().cell("number", Cell::masked("A-••••")),
        build().cell("number", Cell::new("B-2")),
    ] {
        assert_eq!(send(changed).confirms(), None);
    }
    let mut removed = build();
    removed.cells.remove("number");
    assert_eq!(send(removed).confirms(), None);
    // Built for an actor who gets the column, sent to one who does not.
    let narrow = Table::new("orders")
        .column(Column::text("number").visible_if(false))
        .column(Column::text("status"))
        .command(
            Command::row_action("cancel", "Cancel")
                .icon("i-lucide-circle")
                .confirm("Cancel this order?"),
        );
    let sent = narrow
        .visible_data(&TableData::new(
            vec![build()],
            TableMeta::paginate(1, 10, 1),
        ))
        .unwrap();
    assert_eq!(sent.rows[0].confirms(), None);
    // A text that read the key keeps to that key.
    let by_key = table
        .row_confirm(row(), "cancel", |names| {
            Some(format!("Cancel #{:?}?", names.key()).into())
        })
        .unwrap();
    let mut moved = by_key.clone();
    moved.key = xitekit_core::Key::from(1);
    assert!(send(by_key).confirms().is_some());
    assert_eq!(send(moved).confirms(), None);
}

#[test]
fn only_commands_that_confirm_take_a_row_confirm() {
    let table = Table::new("orders")
        .column(Column::text("number"))
        .command(
            Command::row_action("quick", "Quick")
                .icon("i-lucide-circle")
                .no_confirm(),
        )
        .command(Command::row_link("open", "Open").icon("i-lucide-circle"))
        .command(Command::row_action("archive", "Archive").icon("i-lucide-circle"));
    for command in ["quick", "open"] {
        let mut called = false;
        let row = table
            .row_confirm(row(), command, |_| {
                called = true;
                Some("Sure?".into())
            })
            .unwrap();
        assert!(!called && row.confirms().is_none(), "{command}");
    }
    // D87's default confirms an action without `confirm`.
    let row = table
        .row_confirm(row(), "archive", |_| Some("Archive A-1041?".into()))
        .unwrap();
    assert!(row.confirms().is_some());
    // A masked cell in an unmasked column is not offered either.
    let masked_cell = Row::new(1).cell("number", Cell::masked("A-••••"));
    table
        .row_confirm(masked_cell, "archive", |names| {
            assert_eq!(names.text("number"), None);
            None
        })
        .unwrap();
}

#[test]
fn every_send_route_drops_hidden_command_wording() {
    let table = table();
    let row: Row = serde_json::from_value(json!({
        "key": 1041,
        "cells": {"number": {"v": "A-1041"}},
        "confirms": {"purge": "Purge A-1041?"}
    }))
    .unwrap();
    let data = || TableData::new(vec![row.clone()], TableMeta::paginate(1, 10, 1));
    let answers = [
        serde_json::to_value(TableWidgetResponse::new(table.clone(), data())).unwrap(),
        serde_json::to_value(xitekit_core::Dashboard::new("home").widget(Widget::table(
            "orders",
            table.clone(),
            data(),
        )))
        .unwrap(),
        serde_json::to_value(
            Detail::new("order", "Order", "/_xk/detail/orders", 1).block(Widget::table(
                "orders",
                table.clone(),
                data(),
            )),
        )
        .unwrap(),
        serde_json::to_value(Page::table(table, data()).partial(&["data"]).unwrap()).unwrap(),
    ];
    for answer in answers {
        let text = answer.to_string();
        assert!(
            text.contains("A-1041") && !text.contains("Purge A-1041"),
            "{answer}"
        );
    }
}

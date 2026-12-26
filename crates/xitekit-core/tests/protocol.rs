//! Selection, bulk runs and reveal (`selection.schema.json`, `command.schema.json` run defs,
//! `reveal.schema.json`, `common.schema.json#/$defs/auditEntry`; §3, §6a.5, §8.3.1, §8.16).

mod support;

use serde_json::{Value, json};
use support::assert_valid;
use xitekit_core::{
    AuditEntry, Column, Command, CommandKind, CommandScope, Currency, Decimal, Key, Mask, Money,
    Phone, RevealRequest, RevealResponse, RevealValue, RunId, RunProgress, RunRequest, RunStarted,
    SelectedRows, SelectionRequest, Table,
};

fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("serializes")
}

fn keys(keys: &[i64]) -> Vec<Key> {
    keys.iter().map(|key| Key::from(*key)).collect()
}

#[test]
fn selection_requests_are_checked_both_ways() {
    for request in [
        SelectionRequest::Add(keys(&[1, 3])),
        SelectionRequest::Remove(vec![Key::from("a")]),
        SelectionRequest::All,
        SelectionRequest::Clear,
        SelectionRequest::ToggleShowSelected,
    ] {
        let json = to_json(&request);
        assert_valid("selection", Some("request"), &json);
        assert_eq!(
            serde_json::from_value::<SelectionRequest>(json).unwrap(),
            request
        );
    }
    for bad in [
        json!({"op": "add"}),
        json!({"op": "add", "keys": []}),
        json!({"op": "remove", "keys": ["a/b"]}),
        json!({"op": "clear", "keys": [1]}),
        json!({"op": "select", "keys": [1]}),
        json!({"op": "add", "keys": [1], "all": true}),
        json!({"op": "add", "keys": [1.5]}),
        json!({"op": "add", "keys": (0..1001).collect::<Vec<_>>()}),
        json!([]),
    ] {
        assert!(
            serde_json::from_value::<SelectionRequest>(bad.clone()).is_err(),
            "{bad}"
        );
    }
    assert!(serde_json::to_value(SelectionRequest::Add(Vec::new())).is_err());
}

/// The spec's `access/locked-selection` as the admin sees it (six rows in scope): the stored
/// selection follows add, remove, all and clear.
#[test]
fn selected_rows_follow_the_locked_selection_case() {
    let in_scope = [1, 2, 3, 4, 5, 6];
    let mut rows = SelectedRows::default();
    let mut step = |request: Value, total: u64| {
        let mut request: SelectionRequest = serde_json::from_value(request).unwrap();
        request.retain(|key| in_scope.iter().any(|id| Key::from(*id) == *key));
        rows.apply(&request);
        let answer = to_json(&rows.selection(total));
        assert_valid("selection", None, &answer);
        answer
    };
    assert_eq!(
        step(json!({"op": "add", "keys": [1, 3, 99]}), 6),
        json!({"count": 2, "showSelected": false})
    );
    assert_eq!(
        step(json!({"op": "remove", "keys": [3]}), 6),
        json!({"count": 1, "showSelected": false})
    );
    assert_eq!(
        step(json!({"op": "all"}), 6),
        json!({"count": 6, "showSelected": false})
    );
    assert_eq!(
        step(json!({"op": "remove", "keys": [2]}), 6)["count"],
        json!(5)
    );
    assert_eq!(
        step(json!({"op": "toggleShowSelected"}), 6),
        json!({"count": 5, "showSelected": true})
    );
    assert_eq!(
        step(json!({"op": "clear"}), 6),
        json!({"count": 0, "showSelected": true})
    );

    // `1` and `"1"` are one row; adding twice keeps it once; the state round-trips for storage.
    let mut rows = SelectedRows::default();
    rows.apply(&SelectionRequest::Add(vec![Key::from(1), Key::from("1")]));
    rows.apply(&SelectionRequest::Add(keys(&[1])));
    assert_eq!(rows.keys.len(), 1);
    assert!(rows.is_selected(&Key::from("1")));
    let stored: SelectedRows = serde_json::from_value(to_json(&rows)).unwrap();
    assert_eq!(stored, rows);
    // Keys dropped from the scope select nothing.
    let mut request = SelectionRequest::Add(keys(&[7]));
    request.retain(|_| false);
    rows.apply(&request);
    assert_eq!(rows.selection(10).count, 1);
}

#[test]
fn runs_are_checked_both_ways() {
    let run: RunRequest =
        serde_json::from_value(json!({"fields": {"note": "x"}, "background": true})).unwrap();
    assert_eq!(run.background, Some(true));
    assert_valid("command", Some("runRequest"), &to_json(&run));
    // A server drops forged keys and filters instead of applying them.
    let forged =
        json!({"background": false, "fields": {}, "filter": {"team_id": 20}, "keys": [3, 6]});
    let run = RunRequest::from_body(forged).unwrap();
    assert_eq!(to_json(&run), json!({"fields": {}, "background": false}));
    for bad in [
        json!([]),
        json!({}),
        json!({"fields": []}),
        json!({"fields": {}, "background": 1}),
    ] {
        assert!(RunRequest::from_body(bad.clone()).is_err(), "{bad}");
    }
    // Free-form fields still hold only safe numbers when written.
    let mut unsafe_run = RunRequest::default();
    unsafe_run.fields.insert("n".into(), json!(1.5));
    assert!(serde_json::to_value(&unsafe_run).is_err());

    let id = RunId::new("run-1").unwrap();
    let started = RunStarted::finished(id.clone(), RunProgress::new(1, 1, 0, true));
    let json = to_json(&started);
    assert_valid("command", Some("runStarted"), &json);
    assert_eq!(
        json,
        json!({"runId": "run-1", "progress": {"done": 1, "total": 1, "failed": 0, "finished": true}})
    );
    assert_valid(
        "command",
        Some("runStarted"),
        &to_json(&RunStarted::background(id)),
    );
    assert!(serde_json::to_value(RunProgress::new(1 << 60, 1 << 60, 0, false)).is_err());
    for bad in ["", "a/b", "a.b", "..", "é", &"x".repeat(65)] {
        assert!(RunId::new(bad).is_none(), "{bad}");
        assert!(
            serde_json::from_value::<RunId>(json!(bad)).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn reveals_are_checked_both_ways() {
    let request = RevealRequest::new(1, "phone");
    assert_valid("reveal", Some("request"), &to_json(&request));
    for bad in [
        json!({"key": 1, "column": "phone.raw"}),
        json!({"key": 1}),
        json!({"key": "..", "column": "phone"}),
        json!({"key": 1, "column": "phone", "value": "x"}),
    ] {
        assert!(
            serde_json::from_value::<RevealRequest>(bad.clone()).is_err(),
            "{bad}"
        );
    }
    assert!(serde_json::to_value(RevealRequest::new(1, "a b")).is_err());

    let phone = Phone {
        number: "+380501234567".into(),
        country: Some("UA".into()),
    };
    let money = Money::new(Decimal::new(1250, 2), Currency::UAH).unwrap();
    for value in [
        RevealValue::Null,
        RevealValue::from(true),
        RevealValue::from("12.50"),
        RevealValue::Int(xitekit_core::number::SafeInt::new(7).unwrap()),
        RevealValue::from(phone),
        RevealValue::from(money),
    ] {
        let json = to_json(&RevealResponse::new(value.clone()));
        assert_valid("reveal", None, &json);
        assert_eq!(
            serde_json::from_value::<RevealResponse>(json)
                .unwrap()
                .value,
            value
        );
    }
    for bad in [
        json!({"value": 1.5}),
        json!({"value": []}),
        json!({"value": 1, "audit": {}}),
    ] {
        assert!(
            serde_json::from_value::<RevealResponse>(bad.clone()).is_err(),
            "{bad}"
        );
    }

    let entry = AuditEntry::reveal(1, "items", &request, "2026-12-04T12:00:00Z").unwrap();
    let json = to_json(&entry);
    assert_valid("common", Some("auditEntry"), &json);
    assert_eq!(
        json,
        json!({"action": "reveal", "actor": 1, "resource": "items", "key": 1, "column": "phone",
               "at": "2026-12-04T12:00:00Z"})
    );
    assert!(AuditEntry::reveal(1, "items", &request, "yesterday").is_err());
    assert!(AuditEntry::reveal(1, "no such", &request, "2026-12-04T12:00:00Z").is_err());
    assert!(AuditEntry::reveal("a/b", "items", &request, "2026-12-04T12:00:00Z").is_err());
}

fn items() -> Table {
    Table::new("items")
        .endpoint("/_xk/table/items")
        .column(Column::text("name"))
        .column(Column::text("phone").masked(Mask::phone(4)).revealable())
        .column(Column::text("email").masked(Mask::phone(2)))
        .column(
            Column::text("iban")
                .masked(Mask::phone(4))
                .revealable()
                .can("iban"),
        )
}

#[test]
fn tables_name_their_targets() {
    let archive =
        Command::new("archive", CommandScope::Bulk, CommandKind::Action).icon("i-lucide-circle");
    let table = items()
        .command(archive)
        .command(
            Command::new("purge", CommandScope::Bulk, CommandKind::Action)
                .icon("i-lucide-circle")
                .can("purge"),
        )
        .authorize(&["nothing"][..]);
    assert!(table.has_selection());
    assert_eq!(
        table.bulk_action("archive").map(|c| c.key.as_str()),
        Some("archive")
    );
    assert!(table.bulk_action("purge").is_none());
    assert!(table.bulk_action("nope").is_none());
    assert!(table.revealable_column("phone").is_some());
    for column in ["name", "email", "iban", "nope"] {
        assert!(table.revealable_column(column).is_none(), "{column}");
    }
    let admin = items().authorize(&["iban"][..]);
    assert!(admin.revealable_column("iban").is_some());
    assert!(!admin.has_selection());
    assert!(admin.selectable().has_selection());
    // Unresolved permissions are not a target either.
    assert!(items().revealable_column("iban").is_none());
}

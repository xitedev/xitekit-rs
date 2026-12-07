//! D95 (spec 0.6.0-alpha.17): `formRef.keyless`, only on the modal ref of a global command.

mod support;

use serde_json::json;
use support::assert_valid;
use xitekit_core::{Column, Command, CommandKind, CommandScope, Detail, Field, FormRef, Table};

fn invite() -> FormRef {
    FormRef::new("invitations")
        .endpoint("/_xk/form/invitations/7")
        .keyless()
}

#[test]
fn a_detail_page_button_opens_a_keyless_create_form() {
    let detail = Detail::new("organization", "Acme", "/_xk/detail/organizations", 7)
        .button(Command::global_modal("invite", "Invite member", invite()));
    let json = serde_json::to_value(&detail).unwrap();
    assert_valid("detail", None, &json);
    assert_eq!(
        json["buttons"][0]["modal"],
        json!({"form": "invitations", "endpoint": "/_xk/form/invitations/7", "keyless": true})
    );
}

#[test]
fn keyless_is_refused_on_row_and_bulk_commands_both_ways() {
    for scope in [CommandScope::Row, CommandScope::Bulk] {
        let mut command = Command::new("invite", scope, CommandKind::Modal).title("Invite");
        command.modal = Some(invite());
        let error = serde_json::to_value(&command).unwrap_err().to_string();
        assert!(error.contains("keyless"), "{error}");
    }
    let row = json!({
        "key": "invite", "scope": "row", "kind": "modal", "title": "Invite",
        "modal": {"form": "invitations", "keyless": true}
    });
    assert!(serde_json::from_value::<Command>(row).is_err());
    let mut off = FormRef::new("invitations");
    off.keyless = Some(false);
    let row = Command::row_modal("invite", "Invite", off);
    assert!(serde_json::to_value(&row).is_ok());
}

#[test]
#[allow(deprecated)] // `create_form` (D80) still must refuse `keyless`.
fn keyless_is_refused_on_columns_tables_and_field_refs() {
    let mut column = Column::text("name");
    column.modal = Some(invite());
    assert!(serde_json::to_value(&column).is_err());

    let mut table = Table::new("members").column(Column::text("name"));
    table.create_form = Some(invite());
    assert!(serde_json::to_value(&table).is_err());
    let mut table = Table::new("members").column(Column::text("name"));
    table.edit_form = Some(invite());
    assert!(serde_json::to_value(&table).is_err());

    for field in [
        Field::async_select("user_id", "users").create(invite()),
        Field::async_select("user_id", "users").edit(invite()),
    ] {
        let error = serde_json::to_value(&field).unwrap_err().to_string();
        assert!(error.contains("keyless"), "{error}");
    }
}

#[test]
fn a_global_keyless_command_cannot_hide_in_a_row_or_bulk_list() {
    let keyless = Command::global_modal("invite", "Invite", invite());
    let mut in_rows = Table::new("members").column(Column::text("name"));
    in_rows.buttons = Some(xitekit_core::TableButtons::default());
    in_rows.buttons.as_mut().unwrap().row = Some(vec![keyless.clone()]);
    let error = serde_json::to_value(&in_rows).unwrap_err().to_string();
    assert!(error.contains("buttons.row"), "{error}");
    let mut in_actions = Table::new("members").column(Column::text("name"));
    in_actions.actions = Some(vec![keyless.clone()]);
    assert!(serde_json::to_value(&in_actions).is_err());
    let json = json!({
        "$v": 1, "kind": "table", "id": "members", "endpoint": "/_xk/table/members",
        "columns": [{"name": "name", "type": "text"}],
        "buttons": {"row": [{
            "key": "invite", "scope": "global", "kind": "modal", "title": "Invite",
            "modal": {"form": "invitations", "keyless": true}
        }]}
    });
    assert!(serde_json::from_value::<Table>(json).is_err());
    // A toolbar keeps it.
    let toolbar = Table::new("members")
        .column(Column::text("name"))
        .command(keyless);
    assert!(serde_json::to_value(&toolbar).is_ok());
}

#[test]
fn keyless_needs_a_modal_command_and_is_checked_even_when_hidden() {
    let mut link = Command::new("invite", CommandScope::Global, CommandKind::Link).title("Invite");
    link.modal = Some(invite());
    assert!(serde_json::to_value(&link).is_err());

    let mut hidden = Command::new("invite", CommandScope::Row, CommandKind::Modal).title("Invite");
    hidden.modal = Some(invite());
    let hidden = hidden.visible_if(false);
    let table = Table::new("members")
        .column(Column::text("name"))
        .command(hidden.clone());
    assert!(serde_json::to_value(&table).is_err());
    let mut detail = Detail::new("organization", "Acme", "/_xk/detail/organizations", 7);
    detail.buttons = Some(vec![hidden]);
    assert!(serde_json::to_value(&detail).is_err());
}

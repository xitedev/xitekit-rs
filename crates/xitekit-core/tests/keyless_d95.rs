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

    for field in [
        Field::async_select("user_id", "users").create(invite()),
        Field::async_select("user_id", "users").edit(invite()),
    ] {
        let error = serde_json::to_value(&field).unwrap_err().to_string();
        assert!(error.contains("keyless"), "{error}");
    }
}

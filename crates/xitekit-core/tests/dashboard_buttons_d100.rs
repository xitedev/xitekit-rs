//! D100: page commands on dashboards, global links and modals only.

use xitekit_core::{
    Command, CommandKind, CommandScope, Dashboard, FormRef, MAX_DASHBOARD_BUTTONS, Page, Widget,
};

fn render(dashboard: Dashboard) -> Result<serde_json::Value, serde_json::Error> {
    serde_json::to_value(Page::dashboard(dashboard.authorize(&["reports.view"][..])))
}

fn base() -> Dashboard {
    Dashboard::new("home").widget(Widget::stat("orders", "Orders", 7))
}

#[test]
fn links_and_modals_go_out_filtered_for_the_actor() {
    let page = render(
        base()
            .button(Command::link("report", "Report", "/reports/daily").can("reports.view"))
            .button(Command::link("audit", "Audit", "/audit").can("audit.view"))
            .button(Command::global_modal(
                "new-order",
                "New order",
                FormRef::new("orders")
                    .endpoint("/_xk/form/orders/7")
                    .keyless(),
            )),
    )
    .unwrap();
    let keys: Vec<_> = page["schema"]["buttons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|command| command["key"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(keys, ["report", "new-order"]);
    assert_eq!(page["schema"]["buttons"][1]["modal"]["keyless"], true);
}

#[test]
fn no_visible_command_leaves_the_list_out() {
    let page = render(base()).unwrap();
    assert!(page["schema"].get("buttons").is_none());
    let page =
        render(base().button(Command::link("audit", "Audit", "/audit").can("audit.view"))).unwrap();
    assert!(page["schema"].get("buttons").is_none());
}

#[test]
fn actions_and_other_scopes_fail_even_when_hidden() {
    let action = Command::new("run", CommandScope::Global, CommandKind::Action).title("Run");
    let row = Command::row_link("open", "Open");
    for command in [action, row] {
        assert!(render(base().button(command.clone())).is_err());
        assert!(render(base().button(command.visible_if(false))).is_err());
    }
}

#[test]
fn keys_are_unique_among_sent_commands_and_at_most_fifty() {
    let link = |key: &str| Command::link(key, "Go", "/go");
    assert!(render(base().button(link("a")).button(link("a"))).is_err());
    assert!(render(base().button(link("a")).button(link("a").visible_if(false))).is_ok());
    let many =
        (0..=MAX_DASHBOARD_BUTTONS).fold(base(), |page, n| page.button(link(&format!("k{n}"))));
    assert!(render(many).is_err());
    let fifty =
        (0..MAX_DASHBOARD_BUTTONS).fold(base(), |page, n| page.button(link(&format!("k{n}"))));
    assert!(render(fifty).is_ok());
}

#[test]
fn a_read_dashboard_checks_its_commands() {
    let read = |buttons: serde_json::Value| {
        serde_json::from_value::<Dashboard>(serde_json::json!({
            "$v": 1, "kind": "dashboard", "id": "home", "widgets": [], "buttons": buttons
        }))
    };
    assert!(read(serde_json::json!([])).is_ok());
    assert!(
        read(serde_json::json!([
            {"key": "go", "scope": "global", "kind": "link", "title": "Go", "href": "/go"}
        ]))
        .is_ok()
    );
    assert!(
        read(serde_json::json!([
            {"key": "go", "scope": "global", "kind": "action", "title": "Go"}
        ]))
        .is_err()
    );
}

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
            .button(
                Command::link("report", "Report", "/reports/daily")
                    .icon("i-lucide-circle")
                    .can("reports.view"),
            )
            .button(
                Command::link("audit", "Audit", "/audit")
                    .icon("i-lucide-circle")
                    .can("audit.view"),
            )
            .button(
                Command::global_modal(
                    "new-order",
                    "New order",
                    FormRef::new("orders")
                        .endpoint("/_xk/form/orders/7")
                        .keyless(),
                )
                .icon("i-lucide-circle"),
            ),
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
    let page = render(
        base().button(
            Command::link("audit", "Audit", "/audit")
                .icon("i-lucide-circle")
                .can("audit.view"),
        ),
    )
    .unwrap();
    assert!(page["schema"].get("buttons").is_none());
}

#[test]
fn actions_and_other_scopes_fail_even_when_hidden() {
    let action = Command::new("run", CommandScope::Global, CommandKind::Action)
        .icon("i-lucide-circle")
        .title("Run");
    let row = Command::row_link("open", "Open").icon("i-lucide-circle");
    for command in [action, row] {
        assert!(render(base().button(command.clone())).is_err());
        assert!(render(base().button(command.visible_if(false))).is_err());
    }
}

#[test]
fn keys_are_unique_among_sent_commands_and_at_most_fifty() {
    let link = |key: &str| Command::link(key, "Go", "/go").icon("i-lucide-circle");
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

#[test]
fn every_command_is_checked_for_its_shape_hidden_or_not() {
    use xitekit_core::Field;
    let bulk = Command::new("export", CommandScope::Bulk, CommandKind::Action)
        .icon("i-lucide-circle")
        .title("Export");
    let bare_link = Command::new("a", CommandScope::Global, CommandKind::Link)
        .icon("i-lucide-circle")
        .title("A");
    let bare_modal = Command::new("m", CommandScope::Global, CommandKind::Modal)
        .icon("i-lucide-circle")
        .title("M");
    let untitled =
        Command::new("u", CommandScope::Global, CommandKind::Link).icon("i-lucide-circle");
    let with_fields = Command::link("f", "F", "/f")
        .icon("i-lucide-circle")
        .fields([Field::text("note")]);
    let bad_key = Command::link("Bad Key", "Bad", "/bad").icon("i-lucide-circle");
    let keyless_link = Command::global_modal("k", "K", FormRef::new("orders").keyless())
        .icon("i-lucide-circle")
        .visible_if(false);
    for command in [bulk, bare_link, bare_modal, untitled, with_fields, bad_key] {
        assert!(render(base().button(command.clone().visible_if(false))).is_err());
        assert!(render(base().button(command)).is_err());
    }
    assert!(render(base().button(keyless_link)).is_ok());
}

#[test]
fn an_unresolved_permission_fails_the_render() {
    let dashboard = base().button(
        Command::link("audit", "Audit", "/audit")
            .icon("i-lucide-circle")
            .can("audit.view"),
    );
    assert!(serde_json::to_value(Page::dashboard(dashboard)).is_err());
}

#[test]
fn more_than_fifty_built_commands_fail_for_every_actor() {
    let many = (0..=MAX_DASHBOARD_BUTTONS).fold(base(), |page, n| {
        page.button(
            Command::link(format!("k{n}"), "Go", "/go")
                .icon("i-lucide-circle")
                .visible_if(n == 0),
        )
    });
    assert!(render(many).is_err());
}

#[test]
fn a_modal_goes_out_without_a_key() {
    let page = render(
        base().button(
            Command::global_modal(
                "new",
                "New",
                FormRef::new("orders").endpoint("/_xk/form/orders"),
            )
            .icon("i-lucide-circle"),
        ),
    )
    .unwrap();
    let modal = &page["schema"]["buttons"][0]["modal"];
    assert_eq!(modal["endpoint"], "/_xk/form/orders");
    assert!(modal.get("key").is_none());
    assert!(modal.get("keyless").is_none());
}

#[test]
fn a_read_dashboard_refuses_duplicates_and_too_many() {
    let link = |key: String| serde_json::json!({"key": key, "scope": "global", "kind": "link", "title": "Go", "href": "/go"});
    let read = |buttons: Vec<serde_json::Value>| {
        serde_json::from_value::<Dashboard>(serde_json::json!({
            "$v": 1, "kind": "dashboard", "id": "home", "widgets": [], "buttons": buttons
        }))
        .map_err(|error| error.to_string())
    };
    let duplicate = read(vec![link("a".into()), link("a".into())]).unwrap_err();
    assert!(
        duplicate.contains("duplicate dashboard command key"),
        "{duplicate}"
    );
    let many = read(
        (0..=MAX_DASHBOARD_BUTTONS)
            .map(|n| link(format!("k{n}")))
            .collect(),
    )
    .unwrap_err();
    assert!(many.contains("more than 50"), "{many}");
    let untitled = read(vec![serde_json::json!(
        {"key": "go", "scope": "global", "kind": "link", "href": "/go"}
    )]);
    assert!(untitled.is_err());
}

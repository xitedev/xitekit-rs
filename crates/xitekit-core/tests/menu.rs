//! Menu activation (gap 9): exact (`activate`) and by section (`activate_prefix`).

use serde_json::{Value, json};
use xitekit_core::{Menu, MenuGroup, MenuItem};

fn active(menu: &Menu) -> Vec<(String, bool)> {
    fn walk(entries: &Value, out: &mut Vec<(String, bool)>) {
        for entry in entries.as_array().unwrap() {
            out.push((
                entry["id"].as_str().unwrap().to_owned(),
                entry["active"].as_bool().unwrap_or(false),
            ));
            if let Some(children) = entry.get("children") {
                walk(children, out);
            }
        }
    }
    let json = serde_json::to_value(menu).unwrap();
    let mut out = Vec::new();
    walk(&json, &mut out);
    out
}

fn on(menu: &Menu) -> Vec<String> {
    active(menu)
        .into_iter()
        .filter(|(_, on)| *on)
        .map(|(id, _)| id)
        .collect()
}

fn menu() -> Menu {
    Menu::new()
        .item(MenuItem::new("home", "Home", "/"))
        .item(MenuItem::new("admins", "Admins", "/admins/"))
        .item(MenuItem::new("adminsx", "Other", "/adminsx?tab=1"))
        .group(
            MenuGroup::new("settings", "Settings")
                .entry(MenuItem::new("settings.users", "Users", "/settings/users"))
                .entry(MenuItem::new(
                    "settings.user",
                    "One user",
                    "/settings/users/12",
                ))
                .entry(
                    MenuItem::new("settings.secret", "Secret", "/settings/users/12/secret")
                        .visible_if(false),
                ),
        )
        .item(MenuItem::new("ext", "Docs", "https://example.test/admins").external())
}

#[test]
fn prefix_activation_matches_whole_segments_and_the_longest_wins() {
    for (path, expected) in [
        ("/admins", vec!["admins"]),
        ("/admins/", vec!["admins"]),
        ("/admins/12/edit", vec!["admins"]),
        ("/admins/12/edit?x=1#top", vec!["admins"]),
        ("/adminsx", vec!["adminsx"]),
        ("/adminsxy", vec![]),
        ("/", vec!["home"]),
        ("/?tab=2", vec!["home"]),
        ("/elsewhere", vec![]),
        ("/settings/users", vec!["settings", "settings.users"]),
        ("/settings/users/5", vec!["settings", "settings.users"]),
        // The longest match wins; the hidden deeper item is skipped.
        (
            "/settings/users/12/secret",
            vec!["settings", "settings.user"],
        ),
        ("/settings/users/12", vec!["settings", "settings.user"]),
        ("https://example.test/admins", vec![]),
        ("", vec![]),
        ("admins", vec![]),
    ] {
        assert_eq!(on(&menu().activate_prefix(path)), expected, "{path}");
    }
    // Nested children: a parent item is active with its child.
    let mut orders = MenuItem::new("orders", "Orders", "/orders");
    orders.children = Some(vec![
        MenuItem::new("orders.open", "Open", "/orders/open").into(),
    ]);
    let nested = Menu::new().item(orders);
    assert_eq!(
        on(&nested.clone().activate_prefix("/orders/open/3")),
        ["orders", "orders.open"]
    );
    assert_eq!(on(&nested.activate_prefix("/orders/3")), ["orders"]);
}

#[test]
fn protocol_relative_hrefs_never_match() {
    // Such an href fails to serialize anyway; it is not activated either.
    let menu = Menu::new()
        .item(MenuItem::new("proto", "Proto", "//example.test/admins"))
        .item(MenuItem::new("backslash", "Back", "/\\example.test/admins"))
        .activate_prefix("//example.test/admins/1");
    for entry in &menu.0 {
        let xitekit_core::MenuEntry::Item(item) = entry else {
            unreachable!()
        };
        assert_eq!(item.active, Some(false), "{}", item.id);
    }
}

#[test]
fn exact_activation_is_unchanged() {
    assert_eq!(
        on(&menu().activate("/admins/12/edit")),
        Vec::<String>::new()
    );
    assert_eq!(on(&menu().activate("/admins/")), ["admins"]);
    assert_eq!(
        on(&menu().activate("/settings/users")),
        ["settings", "settings.users"]
    );
    let json = serde_json::to_value(menu().activate("/x")).unwrap();
    assert_eq!(json[0]["active"], json!(false));
}

/// An item the actor cannot see never makes a visible group active, even when one of its own
/// children matches; with or without the hidden item, the visible menu is the same.
#[test]
fn hidden_items_never_activate_their_groups() {
    fn build(with_hidden: bool) -> Menu {
        let mut hidden = MenuItem::new("p", "Secret", "/secret").can("secret");
        hidden.children = Some(vec![MenuItem::new("c", "Admins", "/admins").into()]);
        let mut group = MenuGroup::new("g1", "Group");
        if with_hidden {
            group = group.entry(hidden);
        }
        let hidden_group = MenuGroup::new("g2", "Hidden group")
            .entry(MenuItem::new("d", "Admins", "/admins"))
            .visible_if(false);
        Menu::new()
            .group(group.entry(MenuItem::new("other", "Other", "/other")))
            .group(hidden_group)
            .item(MenuItem::new("v", "Admins", "/admins"))
            .authorize(&["nothing"][..])
    }
    for (with, without) in [
        (
            build(true).activate_prefix("/admins/1"),
            build(false).activate_prefix("/admins/1"),
        ),
        (
            build(true).activate("/admins"),
            build(false).activate("/admins"),
        ),
    ] {
        assert_eq!(
            serde_json::to_value(&with).unwrap(),
            serde_json::to_value(&without).unwrap()
        );
        assert_eq!(on(&with), ["v"]);
    }
}

/// D68: an item's `href` stays in the app unless the item is external, and an external item is
/// followed with `get`; the other in-app links refuse external targets.
#[test]
fn in_app_links_follow_d68() {
    use xitekit_core::{Breadcrumb, Layout, MenuMethod, Widget};

    let read = |item: Value| serde_json::from_value::<MenuItem>(item).is_ok();
    assert!(read(json!({"id": "a", "title": "A", "href": "/a"})));
    assert!(!read(
        json!({"id": "a", "title": "A", "href": "https://x.test", "external": false})
    ));
    assert!(!read(json!({"id": "a", "title": "A", "href": "#"})));
    assert!(read(
        json!({"id": "a", "title": "A", "href": "https://x.test", "external": true, "method": "get"})
    ));
    assert!(!read(
        json!({"id": "a", "title": "A", "href": "https://x.test", "external": true, "method": "post"})
    ));
    let post = MenuItem::new("out", "Out", "/logout").method(MenuMethod::Post);
    assert!(serde_json::to_value(&post).is_ok());

    assert!(serde_json::to_value(Breadcrumb::link("Docs", "https://x.test")).is_err());
    assert!(serde_json::to_value(Layout::app().brand("Admin", "https://x.test")).is_err());
    assert!(serde_json::to_value(Layout::app().brand("Admin", "/dashboard")).is_ok());
    let stat = Widget::stat("s", "S", 1).href("https://x.test");
    assert!(serde_json::to_value(&stat).is_err());
}

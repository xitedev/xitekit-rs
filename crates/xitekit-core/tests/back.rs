//! The back link of a page (gap 10, §8.5): `Back`, `PageChrome`, `FormPage` and `Page::chrome`.

mod support;

use serde_json::{Value, json};
use support::assert_valid;
use xitekit_core::{
    Back, Breadcrumb, Column, Field, Form, FormPage, Page, PageChrome, SharedProps, Table,
    TableData, TableMeta,
};

/// Hrefs that must never reach the client as a back link.
const HOSTILE: &[&str] = &[
    "javascript:alert(1)",
    "JaVaScRiPt:alert(1)",
    " javascript:alert(1)",
    "\tjavascript:alert(1)",
    "java\nscript:alert(1)",
    "data:text/html,<script>alert(1)</script>",
    "DATA:text/html;base64,PHNjcmlwdD4=",
    "vbscript:msgbox(1)",
    "//evil.example",
    "/\\evil.example",
    "\\\\evil.example",
    " /admin",
    "/admin\r\nSet-Cookie: x=1",
    "/admin\u{0}",
    "",
];

fn form() -> Form {
    Form::new("item", "/_xk/form/item").field(Field::text("name"))
}

#[test]
fn back_links_follow_the_href_rule() {
    for href in ["/admin/items", "/admin/items?page=2#top"] {
        let back = Back::parse(href).expect(href);
        assert_eq!(serde_json::to_value(&back).unwrap(), json!({"href": href}));
    }
    // D68: a back link stays in the app.
    for href in [
        "https://example.test/x",
        "mailto:a@example.test",
        "?page=2",
        "#top",
        "#",
    ] {
        assert!(Back::parse(href).is_err(), "{href:?}");
        assert!(
            serde_json::from_value::<Back>(json!({"href": href})).is_err(),
            "{href:?}"
        );
    }
    for href in HOSTILE {
        assert!(Back::parse(*href).is_err(), "{href:?}");
        assert!(
            serde_json::to_value(Back::new(*href)).is_err(),
            "{href:?} serialized"
        );
        assert!(
            serde_json::from_value::<Back>(json!({"href": href})).is_err(),
            "{href:?} read"
        );
        let chrome = PageChrome::new().back(Back::new(*href));
        assert!(
            serde_json::to_value(&chrome).is_err(),
            "{href:?} in xk.page"
        );
        let page = Page::form(form().back(Back::new(*href)));
        assert!(page.to_props().is_err(), "{href:?} in form page.back");
    }
}

#[test]
fn form_pages_set_or_null_their_back_link() {
    let page = FormPage::new()
        .redirect_after_save("/admin/items")
        .breadcrumbs([
            Breadcrumb::link("Items", "/admin/items"),
            Breadcrumb::new("New"),
        ])
        .back(Back::new("/admin/items"));
    let schema = serde_json::to_value(form().page(page)).unwrap();
    assert_eq!(schema["page"]["back"], json!({"href": "/admin/items"}));
    assert_eq!(schema["page"]["redirectAfterSave"], "/admin/items");
    assert_valid("form", None, &schema);

    // `no_back` is an explicit `null`; `back` on the form keeps the other page options.
    let schema = serde_json::to_value(
        form()
            .page(FormPage::new().breadcrumbs([Breadcrumb::new("Item")]))
            .no_back(),
    )
    .unwrap();
    assert_eq!(schema["page"]["back"], Value::Null);
    assert_eq!(schema["page"]["breadcrumbs"][0]["title"], "Item");
    assert_valid("form", None, &schema);
    let schema = serde_json::to_value(form().back(Back::new("/admin"))).unwrap();
    assert_eq!(schema["page"], json!({"back": {"href": "/admin"}}));
    assert_valid("form", None, &schema);

    // Without a back link the page options do not name one.
    let schema = serde_json::to_value(form().page(FormPage::new())).unwrap();
    assert_eq!(schema["page"], json!({}));
}

#[test]
fn table_pages_carry_their_back_link_in_xk_page() {
    let table = || Table::new("items").column(Column::text("name").title("Name"));
    let data = || TableData::new(Vec::new(), TableMeta::paginate(1, 25, 0));
    let chrome = PageChrome::new()
        .breadcrumbs([
            Breadcrumb::link("Admin", "/admin"),
            Breadcrumb::new("Items"),
        ])
        .back(Back::new("/admin"));
    assert_valid(
        "layout",
        Some("page"),
        &serde_json::to_value(&chrome).unwrap(),
    );
    assert_valid(
        "layout",
        Some("page"),
        &serde_json::to_value(PageChrome::new().back(Back::new("/x")).no_back()).unwrap(),
    );

    // With shared props the page's chrome replaces the shared one; the rest of `xk` stays.
    let mut shared = SharedProps::guest("en");
    shared.page = Some(PageChrome::new().back(Back::new("/elsewhere")));
    let props = Page::table(table(), data())
        .chrome(chrome.clone())
        .shared(shared.clone())
        .to_props()
        .unwrap();
    assert_eq!(props["xk"]["page"]["back"], json!({"href": "/admin"}));
    assert_eq!(
        props["xk"]["page"]["breadcrumbs"][1],
        json!({"title": "Items"})
    );
    assert_eq!(props["xk"]["locale"], "en");
    assert_valid("page", Some("props"), &Value::Object(props));

    // Without its own chrome, the shared one is sent as is.
    let props = Page::table(table(), data())
        .shared(shared)
        .to_props()
        .unwrap();
    assert_eq!(props["xk"]["page"]["back"], json!({"href": "/elsewhere"}));

    // Without shared props the adapter sends it (`xk.page`); the props carry no `xk`.
    let props = Page::table(table(), data())
        .chrome(chrome)
        .to_props()
        .unwrap();
    assert!(props.get("xk").is_none());
}

#[test]
fn save_responses_check_their_instant_and_lengths() {
    use xitekit_core::{SaveResponse, SaveStatus, SavedModel};
    let saved = |instant: &str| {
        SaveResponse::new(SaveStatus::Updated).model(SavedModel::new(1, "One").updated_at(instant))
    };
    for good in [
        "2026-01-31T23:59:59Z",
        "2024-02-29T00:00:00Z",
        "2000-02-29T12:00:00Z",
        "2026-12-31T23:59:60Z",
        "0001-01-01T00:00:00Z",
        "9999-12-31T23:59:59Z",
    ] {
        let ok = serde_json::to_value(saved(good)).unwrap();
        assert_valid("form", Some("saveResponse"), &ok);
        assert!(serde_json::from_value::<SaveResponse>(ok).is_ok(), "{good}");
    }
    for bad in [
        // Days that do not exist (review N2), year 0, and a leap second not at 23:59.
        "2026-02-31T00:00:00Z",
        "2026-04-31T23:59:59Z",
        "2026-02-29T00:00:00Z",
        "1900-02-29T00:00:00Z",
        "2026-04-31T23:59:60Z",
        "2026-01-00T00:00:00Z",
        "0000-01-01T00:00:00Z",
        "2026-01-31T12:00:60Z",
        "2026-01-31T23:58:60Z",
        "2026-01-31T23:59:61Z",
        "2026-99-99T99:99:99Z",
        "2026-00-10T10:00:00Z",
        "2026-01-31T24:00:00Z",
        "2026-01-31 12:00:00Z",
        "2026-01-31T12:00:00+00:00",
        "2026-01-31T12:00:00.5Z",
        "",
    ] {
        assert!(serde_json::to_value(saved(bad)).is_err(), "{bad}");
        assert!(
            serde_json::from_value::<SaveResponse>(json!({"status": "updated",
                "model": {"key": 1, "label": "One", "updatedAt": bad}}))
            .is_err(),
            "{bad}"
        );
    }
    let long = "x".repeat(4001);
    assert!(serde_json::to_value(SaveResponse::new(SaveStatus::Created).message(&long)).is_err());
    assert!(
        serde_json::to_value(
            SaveResponse::new(SaveStatus::Created).model(SavedModel::new(1, long.as_str()))
        )
        .is_err()
    );
    assert!(
        serde_json::to_value(SaveResponse::new(SaveStatus::Created).message("x".repeat(4000)))
            .is_ok()
    );
}

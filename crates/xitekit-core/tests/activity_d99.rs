//! D99: an activity block's "load more" endpoint and cursor, and the activity page answer.

use serde_json::json;
use xitekit_core::{
    ActivityBlock, ActivityEntry, ActivityPage, Detail, MAX_ACTIVITY_ENTRIES, Page,
    activity_cursor, is_activity_cursor,
};

fn entry(n: usize) -> ActivityEntry {
    ActivityEntry::new("2026-12-01T09:00:00Z", format!("entry {n}"))
}

fn detail(block: ActivityBlock) -> Result<serde_json::Value, serde_json::Error> {
    serde_json::to_value(Page::detail(
        Detail::new("items.show", "Item", "/_xk/items/1", 1)
            .block(block)
            .authorize(&["items.view"][..]),
    ))
}

#[test]
fn url_and_cursor_go_out_together() {
    let page = detail(
        ActivityBlock::new("history")
            .entry(entry(1))
            .older("/_xk/items/1/activity/history", "abc.DEF_~-"),
    )
    .unwrap();
    let block = &page["schema"]["blocks"][0];
    assert_eq!(block["url"], "/_xk/items/1/activity/history");
    assert_eq!(block["cursor"], "abc.DEF_~-");
}

#[test]
fn a_bad_url_or_cursor_fails_the_render() {
    for (url, cursor) in [
        ("https://evil.example/_xk/a", "abc"),
        ("/_xk/a?x=1", "abc"),
        ("/items/1/activity", "abc"),
        ("/_xk/a", ""),
        ("/_xk/a", "a b"),
    ] {
        assert!(
            detail(ActivityBlock::new("h").entry(entry(1)).older(url, cursor)).is_err(),
            "{url} {cursor}"
        );
    }
    assert!(
        detail(
            ActivityBlock::new("h")
                .entry(entry(1))
                .older("/_xk/a", "a".repeat(513))
        )
        .is_err()
    );
}

#[test]
fn a_paged_block_never_drops_entries_its_cursor_skips() {
    let many = (0..=MAX_ACTIVITY_ENTRIES).map(entry);
    assert!(
        detail(ActivityBlock::new("h").entries(many.clone())).is_ok(),
        "without a cursor later entries are dropped"
    );
    assert!(
        detail(ActivityBlock::new("h").entries(many).older("/_xk/a", "abc")).is_err(),
        "with a cursor they would be skipped"
    );
}

#[test]
fn the_page_answer_is_checked() {
    let page = ActivityPage::new(
        vec![entry(1), entry(2).visible_if(false)],
        Some("next".into()),
    );
    assert_eq!(
        serde_json::to_value(&page).unwrap(),
        json!({"items": [{"at": "2026-12-01T09:00:00Z", "text": "entry 1"}], "cursor": "next"})
    );
    assert_eq!(
        serde_json::to_value(ActivityPage::end()).unwrap(),
        json!({"items": [], "cursor": null})
    );
    assert!(serde_json::to_value(ActivityPage::new(vec![], Some("a\n".into()))).is_err());
    assert!(serde_json::to_value(ActivityPage::new(vec![entry(1).can("x")], None)).is_err());
    let too_many = (0..=MAX_ACTIVITY_ENTRIES).map(entry).collect();
    assert!(serde_json::to_value(ActivityPage::new(too_many, None)).is_err());
}

#[test]
fn the_cursor_is_read_from_the_query() {
    assert_eq!(activity_cursor("cursor=abc").as_deref(), Some("abc"));
    assert_eq!(
        activity_cursor("x=1&cursor=a%2Db&cursor=z").as_deref(),
        Some("a-b")
    );
    assert_eq!(activity_cursor("cursor=a%0Ab"), None);
    assert_eq!(activity_cursor(""), None);
    assert!(is_activity_cursor(&"a".repeat(512)));
    assert!(!is_activity_cursor(&"a".repeat(513)));
}

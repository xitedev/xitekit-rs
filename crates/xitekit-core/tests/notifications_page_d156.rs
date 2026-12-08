//! D156: the page number of `GET /_xk/notifications?page=`.

use xitekit_core::notifications_page;

#[test]
fn pages_are_decimals_from_one_without_leading_zeros() {
    for (query, page) in [
        ("", Some(1)),
        ("?page=1", Some(1)),
        ("page=7&other=0", Some(7)),
        ("page=%31%30", Some(10)),
        ("%70age=3", Some(3)),
        ("page=4294967295", Some(u32::MAX)),
        ("page=4294967296", Some(u32::MAX)),
        ("page=99999999999999999999999999", Some(u32::MAX)),
        // Other names are no page.
        ("PAGE=0", Some(1)),
        ("page[]=0", Some(1)),
    ] {
        assert_eq!(notifications_page(query), page, "{query}");
    }
    let many = format!("{}page=0", "a=1&".repeat(1500));
    for query in [
        "page=0",
        "page=00",
        "page=02",
        "page=-1",
        "page=two",
        "page=",
        "page",
        "page=+1",
        "page=1+",
        "page=%2B1",
        "page=%200",
        "page=1.0",
        "page=1e1",
        "page=0x1",
        "page=1%00",
        "page=\u{661}",
        "page=%EF%BC%91",
        "page=1&page=1",
        "page=1&page=2",
        many.as_str(),
    ] {
        assert_eq!(notifications_page(query), None, "{query}");
    }
}

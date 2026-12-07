//! D125 document head: the title vectors (`fixtures/head/title/case.json`), the head checks and
//! the robots layout rule.

mod support;

use serde_json::json;
use support::{read_json, spec_dir};
use xitekit_core::{
    Dashboard, Head, Layout, Page, Robots, SharedProps, TitleSources, auth, document_title,
};

#[test]
fn title_vectors() {
    let case = read_json(&spec_dir().join("fixtures/head/title/case.json"));
    assert_eq!(case["kind"], "documentTitle");
    let vectors = case["vectors"].as_array().unwrap();
    assert!(vectors.len() >= 20);
    for vector in vectors {
        assert_eq!(vector["op"], "title");
        let input = &vector["input"];
        let head: Head = serde_json::from_value(input["head"].clone())
            .unwrap_or_else(|e| panic!("{}: {e}", vector["note"]));
        let text = |key: &str| input[key].as_str();
        let mut sources = TitleSources::new().head(&head);
        sources.breadcrumb = text("breadcrumb");
        sources.payload_title = text("payloadTitle");
        sources.dictionary_title = text("dictionaryTitle");
        sources.brand_title = text("brandTitle");
        sources.default_title = text("defaultTitle").unwrap_or_default();
        assert_eq!(
            document_title(&sources),
            vector["expected"].as_str().unwrap(),
            "{}",
            vector["note"]
        );
    }
}

#[test]
fn head_texts_templates_and_colours_are_checked_both_ways() {
    let bad = [
        Head::new().title(""),
        Head::new().title("x".repeat(201)),
        Head::new().title("a\u{202E}b"),
        Head::new().app_name("a\nb"),
        Head::new().description("d".repeat(301)),
        Head::new().title_template("{app}"),
        Head::new().title_template("{title} {title}"),
        Head::new().title_template("{title} {app} {app}"),
        Head::new().title_template("{title} {page}"),
        Head::new().title_template("{title} }"),
        Head::new().theme_color("#fff"),
        Head::new().theme_color("#7c3aed00"),
        Head::new().theme_colors("#ffffff", "black"),
    ];
    for head in bad {
        assert!(head.problem().is_some(), "{head:?}");
        assert!(serde_json::to_value(&head).is_err(), "{head:?}");
    }
    let good = Head::new()
        .title("Users")
        .app_name("Acme")
        .title_template("{app}: {title}")
        .description("All users.")
        .theme_colors("#ffffff", "#000000")
        .robots(Robots::Noindex);
    let wire = serde_json::to_value(&good).unwrap();
    assert_eq!(
        wire,
        json!({"title": "Users", "appName": "Acme", "titleTemplate": "{app}: {title}",
               "description": "All users.", "themeColor": {"light": "#ffffff", "dark": "#000000"},
               "robots": "noindex"})
    );
    assert_eq!(serde_json::from_value::<Head>(wire).unwrap(), good);
    for wire in [
        json!({"title": "\u{7}"}),
        json!({"themeColor": {"light": "#ffffff"}}),
        json!({"themeColor": {"light": "#ffffff", "dark": "#000000", "x": "#000000"}}),
        json!({"robots": "nofollow"}),
        json!({"lang": "en"}),
    ] {
        assert!(
            serde_json::from_value::<Head>(wire.clone()).is_err(),
            "{wire}"
        );
    }
}

#[test]
fn index_needs_a_guest_layout() {
    let indexed = Head::new().title("Prices").robots(Robots::Index);
    assert!(serde_json::to_value(SharedProps::guest("en").head(indexed.clone())).is_ok());
    for shared in [
        SharedProps::new("en"),
        SharedProps::new("en").layout(Layout::app()),
        SharedProps::new("en").layout(Layout::auth()),
    ] {
        let shared = shared.head(indexed.clone());
        assert!(shared.problem().is_some());
        assert!(serde_json::to_value(&shared).is_err());
    }
    // An `auth.*` page is never indexed, with or without shared props.
    let login = Page::form(auth::login()).head(indexed.clone());
    assert!(serde_json::to_value(&login).is_err());
    let shared = Page::form(auth::login())
        .head(indexed.clone())
        .shared(SharedProps::guest("en"));
    assert!(shared.to_props().is_err());
}

#[test]
fn a_page_head_replaces_the_shared_fields_it_sets() {
    let shared = SharedProps::guest("en").head(
        Head::new()
            .app_name("Acme")
            .title("Home")
            .description("Shared."),
    );
    let props = Page::dashboard(Dashboard::new("home"))
        .head(Head::new().title("Key figures"))
        .shared(shared)
        .to_props()
        .unwrap();
    assert_eq!(
        props["xk"]["head"],
        json!({"title": "Key figures", "appName": "Acme", "description": "Shared."})
    );
}

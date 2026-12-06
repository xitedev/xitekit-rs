//! XIT-155: the breadcrumbs registry (tabuna/breadcrumbs style): parents, typed parameters,
//! checked links and the errors of a broken definition.

use xitekit_core::{
    Breadcrumb, BreadcrumbError, Breadcrumbs, MAX_BREADCRUMB_DEPTH, PageChrome, RouteParams,
};

struct Post {
    id: i64,
    title: &'static str,
}

fn registry() -> Breadcrumbs {
    let mut breadcrumbs = Breadcrumbs::new();
    breadcrumbs
        .define("home", |trail, _: &()| {
            trail.push("Home", "/");
        })
        .define("blog", |trail, _: &()| {
            trail.parent("home", &()).push("Blog", "/blog");
        })
        .define("post", |trail, post: &Post| {
            trail
                .parent("blog", &())
                .push(post.title, format!("/blog/{}", post.id));
        })
        .define("post.edit", |trail, post: &Post| {
            trail.parent("post", post).push_title("Edit");
        })
        .define("tag", |trail, params: &RouteParams| {
            let tag = params.get("tag").unwrap_or("?");
            trail.parent("blog", &());
            match params.segment("tag") {
                Some(segment) => trail.push(format!("#{tag}"), format!("/blog/tags/{segment}")),
                None => trail.push_title(format!("#{tag}")),
            };
        });
    breadcrumbs
}

const POST: Post = Post {
    id: 12,
    title: "Hello",
};

#[test]
fn parents_come_first_with_their_parameters() {
    let breadcrumbs = registry();
    assert!(breadcrumbs.has("post") && !breadcrumbs.has("missing"));
    assert_eq!(
        breadcrumbs.generate("post.edit", &POST).unwrap(),
        [
            Breadcrumb::link("Home", "/"),
            Breadcrumb::link("Blog", "/blog"),
            Breadcrumb::link("Hello", "/blog/12"),
            Breadcrumb::new("Edit"),
        ]
    );
    let params = RouteParams::new().with("tag", "rust");
    assert_eq!(
        breadcrumbs.generate("tag", &params).unwrap().last(),
        Some(&Breadcrumb::link("#rust", "/blog/tags/rust"))
    );
}

#[test]
fn the_page_trail_does_not_link_the_current_page() {
    let breadcrumbs = registry();
    let trail = breadcrumbs.trail("post", &POST).unwrap();
    assert_eq!(trail.last(), Some(&Breadcrumb::new("Hello")));
    assert_eq!(trail[1], Breadcrumb::link("Blog", "/blog"));
    let chrome = breadcrumbs.chrome("post", &POST).unwrap();
    assert_eq!(chrome, PageChrome::new().breadcrumbs(trail));
    // It goes to the page as `xk.page` and validates as spec breadcrumbs.
    let page = serde_json::to_value(&chrome).unwrap();
    assert_eq!(
        page["breadcrumbs"][2],
        serde_json::json!({"title": "Hello"})
    );
}

#[test]
fn errors_name_the_broken_definition() {
    let mut breadcrumbs = registry();
    breadcrumbs
        .define("orphan", |trail, _: &()| {
            trail.parent("nowhere", &()).push("Never", "/never");
        })
        .define("a", |trail, _: &()| {
            trail.parent("b", &());
        })
        .define("b", |trail, _: &()| {
            trail.parent("a", &());
        })
        .define("external", |trail, _: &()| {
            trail.push("Elsewhere", "https://example.test/");
        })
        .define("scheme", |trail, _: &()| {
            trail.push("Script", "javascript:alert(1)");
        })
        .define("blank", |trail, _: &()| {
            trail.push_title("  ");
        })
        .define("deep", |trail, depth: &usize| {
            trail.parent("deep", &(depth + 1));
        });

    assert_eq!(
        breadcrumbs.generate("missing", &()),
        Err(BreadcrumbError::Undefined("missing".into()))
    );
    assert_eq!(
        breadcrumbs.generate("orphan", &()),
        Err(BreadcrumbError::Undefined("nowhere".into()))
    );
    assert_eq!(
        breadcrumbs.generate("post", &()),
        Err(BreadcrumbError::Params {
            name: "post".into(),
            expected: std::any::type_name::<Post>(),
            got: "()",
        })
    );
    assert!(matches!(
        breadcrumbs.generate("a", &()),
        Err(BreadcrumbError::TooDeep(_))
    ));
    for name in ["external", "scheme"] {
        let error = breadcrumbs.generate(name, &()).unwrap_err();
        assert!(matches!(error, BreadcrumbError::Href { .. }), "{error}");
        assert!(
            error.to_string().contains("not a same-origin localHref"),
            "{error}"
        );
    }
    assert_eq!(
        breadcrumbs.generate("blank", &()),
        Err(BreadcrumbError::EmptyTitle {
            name: "blank".into()
        })
    );
    // A definition that never stops recursing ends at the depth limit.
    assert!(matches!(
        breadcrumbs.generate("deep", &0_usize),
        Err(BreadcrumbError::TooDeep(_))
    ));
}

#[test]
fn a_chain_deeper_than_the_limit_is_refused() {
    let mut breadcrumbs = Breadcrumbs::new();
    for level in 0..=MAX_BREADCRUMB_DEPTH {
        breadcrumbs.define(format!("level{level}"), move |trail, _: &()| {
            if level > 0 {
                trail.parent(&format!("level{}", level - 1), &());
            }
            trail.push(format!("Level {level}"), format!("/levels/{level}"));
        });
    }
    let top = format!("level{}", MAX_BREADCRUMB_DEPTH - 1);
    assert_eq!(
        breadcrumbs.generate(&top, &()).unwrap().len(),
        MAX_BREADCRUMB_DEPTH
    );
    let too_deep = format!("level{MAX_BREADCRUMB_DEPTH}");
    assert!(matches!(
        breadcrumbs.generate(&too_deep, &()),
        Err(BreadcrumbError::TooDeep(_))
    ));
}

#[test]
#[should_panic(expected = "breadcrumbs `home` are defined twice")]
fn a_name_is_defined_once() {
    let mut breadcrumbs = registry();
    breadcrumbs.define("home", |trail, _: &()| {
        trail.push("Start", "/");
    });
}

#[test]
fn a_definition_may_be_its_own_parent() {
    struct Category {
        slug: &'static str,
        parent: Option<&'static Category>,
    }
    static ROOT: Category = Category {
        slug: "parts",
        parent: None,
    };
    static CHILD: Category = Category {
        slug: "brakes",
        parent: Some(&ROOT),
    };
    let mut breadcrumbs = registry();
    breadcrumbs.define("category", |trail, category: &&'static Category| {
        match category.parent {
            Some(parent) => trail.parent("category", &parent),
            None => trail.parent("home", &()),
        };
        trail.push(category.slug, format!("/c/{}", category.slug));
    });
    assert_eq!(
        breadcrumbs.generate("category", &&CHILD).unwrap(),
        [
            Breadcrumb::link("Home", "/"),
            Breadcrumb::link("parts", "/c/parts"),
            Breadcrumb::link("brakes", "/c/brakes"),
        ]
    );
}

#[test]
fn route_segments_are_encoded_for_links() {
    let params = RouteParams::new().with("tag", "b c?#ü");
    assert_eq!(params.get("tag"), Some("b c?#ü"));
    assert_eq!(params.segment("tag").as_deref(), Some("b%20c%3F%23%C3%BC"));
    assert_eq!(
        registry().generate("tag", &params).unwrap().last(),
        Some(&Breadcrumb::link("#b c?#ü", "/blog/tags/b%20c%3F%23%C3%BC"))
    );
    // A slash, a backslash or a dot segment never becomes a link segment.
    for value in ["a/b", "a\\b", "..", "."] {
        assert_eq!(
            RouteParams::new().with("tag", value).segment("tag"),
            None,
            "{value}"
        );
    }
}

#[test]
fn work_and_titles_are_bounded() {
    let mut breadcrumbs = Breadcrumbs::new();
    breadcrumbs
        .define("fan", |trail, depth: &u32| {
            if *depth < 20 {
                trail
                    .parent("fan", &(depth + 1))
                    .parent("fan", &(depth + 1));
            }
        })
        .define("wide", |trail, _: &()| {
            for n in 0..=xitekit_core::MAX_BREADCRUMBS {
                trail.push(format!("{n}"), format!("/n/{n}"));
            }
        })
        .define("control", |trail, _: &()| {
            trail.push_title("a\u{1b}[31mb");
        })
        .define("long", |trail, _: &()| {
            trail.push_title("x".repeat(xitekit_core::MAX_BREADCRUMB_TITLE + 1));
        });
    assert!(matches!(
        breadcrumbs.generate("fan", &0_u32),
        Err(BreadcrumbError::TooMany(_))
    ));
    assert!(matches!(
        breadcrumbs.generate("wide", &()),
        Err(BreadcrumbError::TooMany(_))
    ));
    for name in ["control", "long"] {
        assert!(matches!(
            breadcrumbs.generate(name, &()),
            Err(BreadcrumbError::Title { .. })
        ));
    }
}

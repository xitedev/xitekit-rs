//! `SecurityHeaders` static paths and strengthen mode, and `assert_same_answer` with a CSP
//! nonce in the headers and the page.

#![cfg(feature = "testing")]

use laravel::Application;
use laravel::http::header::HeaderValue;
use laravel::routing::Router;
use laravel::testing::{MakesHttpRequests, TestResponse};
use laravel::view::Html;
use xitekit_laravel_rust::SecurityHeaders;
use xitekit_laravel_rust::testing::assert_same_answer;

fn with(
    mut response: laravel::http::Response,
    headers: &[(&'static str, &'static str)],
) -> laravel::http::Response {
    for (name, value) in headers {
        response
            .headers_mut()
            .append(*name, HeaderValue::from_static(value));
    }
    response
}

fn routes(route: &mut Router) {
    route.get("/page", async || {
        let nonce = laravel::view::csp_nonce().unwrap_or_default();
        Html::raw(format!(
            "<meta property=\"csp-nonce\" nonce=\"{nonce}\"><script nonce=\"{nonce}\"></script>"
        ))
    });
    route.get("/weak", async || {
        with(
            laravel::http::IntoResponse::into_response("weak"),
            &[
                ("cache-control", "no-cache, private"),
                ("x-frame-options", "SAMEORIGIN"),
                ("referrer-policy", "strict-origin-when-cross-origin"),
                ("cross-origin-opener-policy", "unsafe-none"),
                ("x-content-type-options", "sniff"),
                ("strict-transport-security", "max-age=60"),
                ("permissions-policy", "camera=*"),
                ("content-security-policy", "sandbox; default-src 'none'"),
            ],
        )
    });
    route.get("/strong", async || {
        with(
            laravel::http::IntoResponse::into_response("strong"),
            &[
                ("cache-control", "private, max-age=60"),
                ("referrer-policy", "no-referrer"),
                (
                    "strict-transport-security",
                    "max-age=126144000; includeSubDomains; preload",
                ),
            ],
        )
    });
    route.get(
        "/build/assets/route.js",
        async || "a route under a static prefix",
    );
    route.get("/stricter", async || {
        with(
            laravel::http::IntoResponse::into_response("stricter"),
            &[
                (
                    "permissions-policy",
                    "camera=(), microphone=(), geolocation=(), payment=(), usb=(), clipboard-read=()",
                ),
                ("referrer-policy", "unsafe-url, no-referrer"),
            ],
        )
    });
    route.get("/framed-page", async || {
        let nonce = laravel::view::csp_nonce().unwrap_or_default();
        with(
            laravel::http::IntoResponse::into_response(format!(
                "<script nonce=\"{nonce}\"></script>"
            )),
            &[("content-security-policy", "frame-ancestors 'self'")],
        )
    });
}

fn app(base: &std::path::Path, headers: SecurityHeaders) -> Application {
    Application::configure()
        .for_testing(base)
        .with_middleware(move |middleware, _| {
            middleware.append(headers.clone());
        })
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create()
}

fn public() -> tempfile::TempDir {
    let base = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(base.path().join("public/build/assets")).unwrap();
    std::fs::write(base.path().join("public/build/assets/app-4f2a.js"), "1").unwrap();
    std::fs::write(base.path().join("public/robots.txt"), "x").unwrap();
    base
}

fn all(response: &TestResponse, name: &str) -> Vec<String> {
    response
        .headers()
        .get_all(name)
        .iter()
        .map(|value| value.to_str().unwrap().to_owned())
        .collect()
}

#[laravel::test]
async fn the_same_page_with_two_nonces_is_the_same_answer() {
    let base = public();
    let app = app(base.path(), SecurityHeaders::new());
    let (first, second) = (app.get("/page").await, app.get("/page").await);
    assert_ne!(
        first.header("content-security-policy"),
        second.header("content-security-policy")
    );
    assert!(first.text().contains("nonce=\""), "{}", first.text());
    assert_same_answer(&first, &second);
}

#[laravel::test]
#[should_panic(expected = "different bodies")]
async fn a_different_page_is_still_a_different_answer() {
    let base = public();
    let app = app(base.path(), SecurityHeaders::new());
    assert_same_answer(&app.get("/page").await, &app.get("/weak").await);
}

#[laravel::test]
async fn static_files_are_cacheable_and_pages_are_not() {
    let base = public();
    let app = app(base.path(), SecurityHeaders::new());
    let file = app.get("/build/assets/app-4f2a.js").await;
    file.assert_ok();
    assert_eq!(
        file.header("cache-control"),
        Some(xitekit_laravel_rust::DEFAULT_STATIC_CACHE_CONTROL)
    );
    assert_eq!(file.header("x-content-type-options"), Some("nosniff"));
    assert!(file.header("content-security-policy").is_some());
    assert_eq!(file.header("vary"), None);

    for path in [
        "/build/assets/missing.js",
        "/build/assets/route.js",
        "/robots.txt",
        "/page",
        "/build/assets/%61pp-4f2a.js",
        "/build//assets/app-4f2a.js",
    ] {
        let answer = app.get(path).await;
        assert_eq!(
            answer.header("cache-control"),
            Some("no-store, private"),
            "{path}: {}",
            answer.status()
        );
    }
    // A route under a static prefix (no `Last-Modified` or `ETag`) is not a file.
    assert_eq!(
        app.post("/build/assets/route.js")
            .await
            .header("cache-control"),
        Some("no-store, private")
    );
    let modified = file.header("last-modified").unwrap().to_owned();
    let not_modified = app
        .get("/build/assets/app-4f2a.js")
        .header("If-Modified-Since", &modified)
        .await;
    not_modified.assert_status(304);
    assert_eq!(
        not_modified.header("cache-control"),
        Some(xitekit_laravel_rust::DEFAULT_STATIC_CACHE_CONTROL)
    );

    let custom = self::app(
        base.path(),
        SecurityHeaders::new()
            .static_paths(["/robots.txt"])
            .static_cache_control("public, max-age=3600"),
    );
    assert_eq!(
        custom.get("/robots.txt").await.header("cache-control"),
        Some("public, max-age=3600")
    );
    assert_eq!(
        custom
            .get("/build/assets/app-4f2a.js")
            .await
            .header("cache-control"),
        Some("no-store, private")
    );
    let none = self::app(
        base.path(),
        SecurityHeaders::new().static_paths(Vec::<String>::new()),
    );
    assert_eq!(
        none.get("/build/assets/app-4f2a.js")
            .await
            .header("cache-control"),
        Some("no-store, private")
    );
}

#[laravel::test]
async fn by_default_headers_the_handler_set_are_kept() {
    let base = public();
    let weak = app(base.path(), SecurityHeaders::new()).get("/weak").await;
    assert_eq!(weak.header("cache-control"), Some("no-cache, private"));
    assert_eq!(weak.header("x-frame-options"), Some("SAMEORIGIN"));
    assert_eq!(all(&weak, "content-security-policy").len(), 1);
}

#[laravel::test]
async fn strengthen_replaces_weaker_headers() {
    let base = public();
    let app = app(base.path(), SecurityHeaders::new().strengthen());
    let weak = app.get("/weak").await;
    assert_eq!(weak.header("cache-control"), Some("no-store, private"));
    assert_eq!(weak.header("x-frame-options"), Some("DENY"));
    assert_eq!(weak.header("referrer-policy"), Some("same-origin"));
    assert_eq!(
        weak.header("cross-origin-opener-policy"),
        Some("same-origin")
    );
    assert_eq!(weak.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(
        weak.header("strict-transport-security"),
        Some(xitekit_laravel_rust::DEFAULT_HSTS)
    );
    assert_eq!(
        weak.header("permissions-policy"),
        Some(xitekit_laravel_rust::DEFAULT_PERMISSIONS_POLICY)
    );
    let policies = all(&weak, "content-security-policy");
    assert_eq!(policies.len(), 2, "{policies:?}");
    assert_eq!(policies[0], "sandbox; default-src 'none'");
    assert!(policies[1].contains("'nonce-"), "{policies:?}");

    let strong = app.get("/strong").await;
    assert_eq!(strong.header("cache-control"), Some("private, max-age=60"));
    assert_eq!(strong.header("vary"), Some("Cookie"));
    assert_eq!(strong.header("referrer-policy"), Some("no-referrer"));
    assert_eq!(
        strong.header("strict-transport-security"),
        Some("max-age=126144000; includeSubDomains; preload")
    );
}

#[laravel::test]
async fn strengthen_keeps_stricter_headers_and_the_nonce_is_still_masked() {
    let base = public();
    let app = app(base.path(), SecurityHeaders::new().strengthen());
    let stricter = app.get("/stricter").await;
    assert!(
        stricter
            .header("permissions-policy")
            .unwrap()
            .contains("clipboard-read=()")
    );
    assert_eq!(
        stricter.header("referrer-policy"),
        Some("unsafe-url, no-referrer")
    );
    let weaker_list = app.get("/weak").await;
    assert_eq!(weaker_list.header("referrer-policy"), Some("same-origin"));

    let (first, second) = (app.get("/framed-page").await, app.get("/framed-page").await);
    assert_eq!(all(&first, "content-security-policy").len(), 2);
    assert_same_answer(&first, &second);
}

#[test]
#[should_panic(expected = "must start with `/`")]
fn the_root_is_never_a_static_path() {
    let _ = SecurityHeaders::new().static_paths(["/"]);
}

#[test]
#[should_panic(expected = "must start with `/`")]
fn an_odd_static_path_is_refused() {
    let _ = SecurityHeaders::new().static_paths(["/build/../admin/"]);
}

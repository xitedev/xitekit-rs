//! Test helpers for xitekit pages on laravel-rust's testing client (feature `testing`).
//!
//! Every xitekit page is the Inertia component `Xitekit`, which lives in the renderer package
//! (`@xitedev/xitekit`), not in the application's `resources/js/pages`. laravel-rust's
//! `TestResponse::assert_inertia().component("Xitekit")` checks for a page file there as soon as
//! the directory exists, so it fails for every xitekit page. [`AssertXitekit::assert_xitekit`]
//! checks the component without that file, plus what tells xitekit pages apart: the `kind`,
//! `preset` and `id` of `props.schema`.
//!
//! ```no_run
//! use laravel::testing::MakesHttpRequests;
//! use xitekit_laravel_rust::testing::{AssertXitekit, inertia_visit};
//!
//! # async fn test(app: laravel::Application) {
//! inertia_visit(app.get("/login"), "")
//!     .await
//!     .assert_xitekit()
//!     .kind("form")
//!     .preset("auth.login")
//!     .id("auth.login");
//! # }
//! ```
//!
//! Enable it for tests only:
//!
//! ```toml
//! [dev-dependencies]
//! xitekit-laravel-rust = { git = "https://github.com/xitedev/xitekit-rs", rev = "<commit>", features = ["testing"] }
//! ```

use laravel::inertia::{AssertablePage, PageObject};
use laravel::testing::{TestRequest, TestResponse};
use serde_json::Value;

/// `assert_xitekit()` on laravel-rust's [`TestResponse`].
pub trait AssertXitekit {
    /// Assert that the response is a xitekit page: an Inertia page (the JSON of an Inertia
    /// visit, or the page data of a first visit's HTML document) whose component is `Xitekit`.
    /// Unlike `assert_inertia().component("Xitekit")`, it needs no `Xitekit` page file in
    /// `resources/js/pages`.
    ///
    /// # Panics
    ///
    /// When the response is not an Inertia page (with its status and body, and a hint for a
    /// `409` asset-version conflict), or the component is not `Xitekit`.
    #[track_caller]
    fn assert_xitekit(&self) -> XitekitPage;
}

impl AssertXitekit for TestResponse {
    #[track_caller]
    fn assert_xitekit(&self) -> XitekitPage {
        let status = self.status();
        if status.as_u16() == 409 {
            panic!(
                "expected a xitekit page, but the response is a 409 asset-version conflict \
                 (`X-Inertia-Location: {}`): an Inertia visit must send the current asset \
                 version as `X-Inertia-Version` (here `{}`); see `inertia_visit`",
                self.header("x-inertia-location").unwrap_or_default(),
                self.header("x-inertia-version").unwrap_or_default(),
            );
        }
        let body = self.text();
        let is_page =
            self.header("x-inertia").is_some() || body.contains(r#"type="application/json">"#);
        assert!(
            is_page,
            "expected a xitekit page, but the response is not an Inertia page: status {status}\n\n{}",
            excerpt(&body)
        );
        XitekitPage::from_body(&body)
    }
}

/// The xitekit page of a response, for assertions on its schema; see [`AssertXitekit`].
#[derive(Clone)]
pub struct XitekitPage {
    page: AssertablePage,
}

impl std::fmt::Debug for XitekitPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("XitekitPage")
            .field("url", &self.page().url)
            .field(
                "schema",
                &self.schema().and_then(|schema| schema.get("kind")),
            )
            .finish_non_exhaustive()
    }
}

impl XitekitPage {
    /// The page in a response body: Inertia JSON, or an HTML document with the page data.
    ///
    /// # Panics
    ///
    /// When the body holds no Inertia page, or its component is not `Xitekit`.
    #[track_caller]
    #[must_use]
    pub fn from_body(body: &str) -> Self {
        let page = AssertablePage::from_body(body);
        let component = page.page().component.as_str();
        assert!(
            component == xitekit_core::XITEKIT_COMPONENT,
            "expected the Inertia component `{}`, but it's `{component}`\n\n{}",
            xitekit_core::XITEKIT_COMPONENT,
            props_of(&page)
        );
        Self { page }
    }

    /// Assert `props.schema.kind`, such as `form`, `table` or `dashboard`.
    ///
    /// # Panics
    ///
    /// When the page has no `schema` (a partial reload carries only `data` and `errors`), or
    /// another kind.
    #[track_caller]
    pub fn kind(&self, expected: &str) -> &Self {
        self.schema_key("kind", Some(expected))
    }

    /// Assert `props.schema.preset`, such as `auth.login`; see [`no_preset`](Self::no_preset)
    /// for a form without one.
    ///
    /// # Panics
    ///
    /// When the schema has no preset or another one.
    #[track_caller]
    pub fn preset(&self, expected: &str) -> &Self {
        self.schema_key("preset", Some(expected))
    }

    /// Assert that `props.schema` has no `preset`.
    ///
    /// # Panics
    ///
    /// When it has one.
    #[track_caller]
    pub fn no_preset(&self) -> &Self {
        self.schema_key("preset", None)
    }

    /// Assert `props.schema.id`, such as `auth.login` or `admin.items`.
    ///
    /// # Panics
    ///
    /// When the schema has another id.
    #[track_caller]
    pub fn id(&self, expected: &str) -> &Self {
        self.schema_key("id", Some(expected))
    }

    /// `props.schema`, when the page has it.
    #[must_use]
    pub fn schema(&self) -> Option<&Value> {
        self.page.page().props.get("schema")
    }

    /// The page object: component, props, `url`, asset `version`.
    #[must_use]
    pub fn page(&self) -> &PageObject {
        self.page.page()
    }

    /// The page as laravel-rust's [`AssertablePage`], for its prop assertions (`has`,
    /// `where_`, `missing`, ...). It does not check page files, and cannot reload the page.
    #[must_use]
    pub fn inertia(&self) -> &AssertablePage {
        &self.page
    }

    #[track_caller]
    fn schema_key(&self, key: &str, expected: Option<&str>) -> &Self {
        let Some(schema) = self.schema() else {
            panic!(
                "expected a xitekit page with `props.schema`, but it has none (a partial reload \
                 carries only `data` and `errors`)\n\n{}",
                props_of(&self.page)
            );
        };
        let actual = schema.get(key).and_then(Value::as_str);
        assert!(
            actual == expected,
            "expected `props.schema.{key}` {}, but it's {}\n\n{}",
            describe(expected),
            describe(actual),
            props_of(&self.page)
        );
        self
    }
}

/// `request` as an Inertia visit: `X-Inertia: true`, `X-Inertia-Version: version`,
/// `X-Requested-With: XMLHttpRequest` and the `Accept` of Inertia's client.
///
/// Pass the asset version the application answers with (`inertia::Middleware::version`, or by
/// default the hash of `public/build/manifest.json`, `""` without a build). A visit with
/// another version, or without the header, is a stale client to Inertia: a `GET` gets `409`
/// with `X-Inertia-Location` (`docs/laravel-rust-gaps.md`, gap 15). The page of a first visit
/// carries the version (`assert_xitekit().page().version`).
pub fn inertia_visit(request: TestRequest, version: &str) -> TestRequest {
    request
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", version)
        .header("X-Requested-With", "XMLHttpRequest")
        .header("Accept", "text/html, application/xhtml+xml")
}

fn describe(value: Option<&str>) -> String {
    value.map_or_else(|| "absent".to_owned(), |value| format!("`{value}`"))
}

/// The props of `page`, pretty-printed and shortened, for a failure message.
fn props_of(page: &AssertablePage) -> String {
    let props = Value::Object(page.page().props.clone());
    excerpt(&serde_json::to_string_pretty(&props).unwrap_or_default())
}

fn excerpt(text: &str) -> String {
    const LIMIT: usize = 4000;
    match text.char_indices().nth(LIMIT) {
        Some((end, _)) => format!("{}\n... ({} more bytes)", &text[..end], text.len() - end),
        None => text.to_owned(),
    }
}

/// Assert that none of `needles` (a unique marker per record the actor must not see: another
/// tenant's name, number or e-mail) appears anywhere in the response: body, header names or
/// header values, compared as plain text and as it appears JSON-escaped. Use it in the denial
/// tests of every resource (XIT-158, `docs/security.md`): actor A asks for B's key, option,
/// tag, upload or notification, and nothing of B comes back.
///
/// ```no_run
/// use laravel::testing::MakesHttpRequests;
/// use xitekit_laravel_rust::testing::assert_no_leak;
///
/// # async fn test(app: laravel::Application) {
/// let response = app.get("/admin/items/99").header("X-Xitekit", "1").await;
/// response.assert_status(404);
/// assert_no_leak(&response, &["Other tenant's item", "B-0099"]);
/// # }
/// ```
///
/// # Panics
///
/// When a needle is found (naming the needle and where, not the whole body), or a needle is
/// empty (it would match everything).
#[track_caller]
pub fn assert_no_leak(response: &TestResponse, needles: &[&str]) {
    let body = response.text();
    for needle in needles {
        assert!(!needle.is_empty(), "an empty needle matches every response");
        let escaped = serde_json::to_string(needle).unwrap_or_default();
        let escaped = escaped.trim_matches('"');
        let found = |text: &str| text.contains(needle) || text.contains(escaped);
        assert!(
            !found(&body),
            "the response body leaks `{needle}` (status {})",
            response.status()
        );
        for (name, value) in response.headers() {
            let value = String::from_utf8_lossy(value.as_bytes());
            assert!(
                !found(name.as_str()) && !found(&value),
                "the response header `{name}` leaks `{needle}`"
            );
        }
    }
}

/// Assert that two responses are the same answer: status, body byte for byte, and the headers
/// that describe the body (`content-type`, `content-length`, `location`, `retry-after`). Use it
/// to show that a key outside the actor's scope is answered exactly as a key that does not
/// exist (XIT-158).
///
/// # Panics
///
/// When the status, the body or one of those headers differ.
#[track_caller]
pub fn assert_same_answer(denied: &TestResponse, unknown: &TestResponse) {
    assert_eq!(
        denied.status(),
        unknown.status(),
        "out of scope and unknown answer different statuses"
    );
    assert_eq!(
        denied.text(),
        unknown.text(),
        "out of scope and unknown answer different bodies"
    );
    for name in ["content-type", "content-length", "location", "retry-after"] {
        assert_eq!(
            denied.header(name),
            unknown.header(name),
            "out of scope and unknown answer a different `{name}`"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panic_message(f: impl FnOnce() + std::panic::UnwindSafe) -> String {
        let error = std::panic::catch_unwind(f).expect_err("panics");
        error
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| error.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_default()
    }

    const LOGIN: &str = r#"{"component":"Xitekit","props":{"schema":{"kind":"form","preset":"auth.login","id":"auth.login"},"errors":{}},"url":"/login","version":""}"#;

    #[test]
    fn a_xitekit_page_passes_its_assertions() {
        let page = XitekitPage::from_body(LOGIN);
        page.kind("form").preset("auth.login").id("auth.login");
        assert_eq!(page.page().url, "/login");
        assert_eq!(page.schema().unwrap()["kind"], "form");
        page.inertia().has("errors");

        let html = format!(
            r#"<html><body><script data-page="app" type="application/json">{}</script></body></html>"#,
            LOGIN.replace('/', "\\/")
        );
        XitekitPage::from_body(&html)
            .kind("form")
            .preset("auth.login");

        let table = r#"{"component":"Xitekit","props":{"schema":{"kind":"table","id":"admin.items"},"data":{}},"url":"/x","version":"1"}"#;
        XitekitPage::from_body(table)
            .kind("table")
            .id("admin.items")
            .no_preset();
    }

    #[test]
    fn failures_say_what_differs() {
        let message = panic_message(|| {
            XitekitPage::from_body(LOGIN).kind("table");
        });
        assert!(
            message.contains("expected `props.schema.kind` `table`, but it's `form`"),
            "{message}"
        );
        assert!(message.contains("\"preset\": \"auth.login\""), "{message}");

        let message = panic_message(|| {
            XitekitPage::from_body(LOGIN).no_preset();
        });
        assert!(
            message.contains("absent, but it's `auth.login`"),
            "{message}"
        );

        let message = panic_message(|| {
            XitekitPage::from_body(LOGIN).id("auth.forgot");
        });
        assert!(
            message.contains("`props.schema.id` `auth.forgot`"),
            "{message}"
        );

        let other = r#"{"component":"Welcome","props":{},"url":"/","version":""}"#;
        let message = panic_message(|| {
            let _ = XitekitPage::from_body(other);
        });
        assert!(
            message.contains("expected the Inertia component `Xitekit`, but it's `Welcome`"),
            "{message}"
        );

        let partial =
            r#"{"component":"Xitekit","props":{"data":{},"errors":{}},"url":"/x","version":""}"#;
        let message = panic_message(|| {
            XitekitPage::from_body(partial).kind("table");
        });
        assert!(message.contains("partial reload"), "{message}");

        let message = panic_message(|| {
            let _ = XitekitPage::from_body(r#"{"message":"Not Found"}"#);
        });
        assert!(message.contains("valid Inertia page"), "{message}");
    }

    #[test]
    fn long_props_are_shortened() {
        let long = "x".repeat(10_000);
        let shortened = excerpt(&long);
        assert!(shortened.len() < 4100);
        assert!(shortened.ends_with("(6000 more bytes)"));
        assert_eq!(excerpt("short"), "short");
    }
}

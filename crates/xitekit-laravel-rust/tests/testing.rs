//! R2b (e) and (g) against laravel-rust 0.2: `assert_xitekit()` where laravel-rust's own
//! `assert_inertia().component("Xitekit")` wants a page file, and the `409` an Inertia `GET`
//! without the asset version gets once `public/build` exists.

#![cfg(feature = "testing")]

use std::path::{Path, PathBuf};

use laravel::Application;
use laravel::inertia::{self, RootPage};
use laravel::routing::Router;
use laravel::testing::MakesHttpRequests;
use laravel::view::Html;
use xitekit_core::{Column, Page, Table, TableData, TableMeta, auth};
use xitekit_laravel_rust::testing::{AssertXitekit, inertia_visit};

/// A scratch base path for one test, removed when dropped.
struct BasePath(PathBuf);

impl BasePath {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "xitekit-rs-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn write(&self, relative: &str, contents: &str) {
        let path = self.0.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for BasePath {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The framework's default asset version (no `version()` override).
struct DefaultVersion;

impl inertia::Middleware for DefaultVersion {
    fn root_view(&self, page: &RootPage<'_>) -> laravel::Result<Html> {
        Ok(Html::raw(page.body().into_string()))
    }
}

fn routes(route: &mut Router) {
    route.get("/login", async || {
        xitekit_laravel_rust::render(Page::form(auth::login()))
    });
    route.get("/items", async || {
        let table = Table::new("admin.items").column(Column::text("name"));
        xitekit_laravel_rust::render(Page::table(
            table,
            TableData::new(Vec::new(), TableMeta::paginate(1, 25, 0)),
        ))
    });
}

fn app(base: &Path) -> Application {
    Application::configure()
        .for_testing(base)
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(xitekit_laravel_rust::DropHeadProp::default());
                web.append(inertia::middleware(DefaultVersion));
            });
        })
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create()
}

/// (e): an application with `resources/js/pages` (every Inertia app on laravel-rust has one).
/// laravel-rust's `assert_inertia().component("Xitekit")` then wants `Xitekit.vue` there and
/// fails; `assert_xitekit()` checks the component and the schema without it.
#[laravel::test]
async fn assert_xitekit_needs_no_page_file() {
    let base = BasePath::new("pages");
    base.write("resources/js/pages/Dashboard.vue", "<template />\n");
    let app = app(base.path());

    let response = inertia_visit(app.get("/login"), "").await;
    response.assert_ok();
    let framework = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        response.assert_inertia().component("Xitekit");
    }));
    let message = framework.expect_err("laravel-rust wants a page file");
    let message = message
        .downcast_ref::<String>()
        .cloned()
        .unwrap_or_default();
    assert!(message.contains("has no page file"), "{message}");

    let page = response.assert_xitekit();
    page.kind("form").preset("auth.login").id("auth.login");
    page.inertia().has("errors");
    // The first visit's HTML document works the same.
    app.get("/items")
        .header("Accept", "text/html")
        .await
        .assert_xitekit()
        .kind("table")
        .id("admin.items")
        .no_preset();
}

/// (g): with the default asset version (the hash of `public/build/manifest.json`), an Inertia
/// `GET` without `X-Inertia-Version` is a stale client once a build exists, and gets `409`
/// with `X-Inertia-Location`; sending the page's version passes. Without a build the version is
/// `""`, so a missing header matches.
#[laravel::test]
async fn inertia_visits_without_the_asset_version_conflict_once_built() {
    let base = BasePath::new("build");
    let app = app(base.path());
    // No build: version "", a visit without the header passes.
    app.get("/login")
        .header("X-Inertia", "true")
        .await
        .assert_ok();

    base.write(
        "public/build/manifest.json",
        r#"{"resources/js/app.ts":{"file":"assets/app-4f2a.js","src":"resources/js/app.ts","isEntry":true}}"#,
    );
    let app = self::app(base.path());
    let stale = app.get("/login").header("X-Inertia", "true").await;
    stale.assert_status(409);
    let location = stale.header("x-inertia-location").unwrap();
    assert!(location.ends_with("/login"), "{location}");
    let version = stale.header("x-inertia-version").unwrap().to_owned();
    assert_eq!(
        version.len(),
        16,
        "an FNV-1a hash of the manifest: {version}"
    );
    let message = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        stale.assert_xitekit();
    }))
    .expect_err("a 409 is no page");
    let message = message
        .downcast_ref::<String>()
        .cloned()
        .unwrap_or_default();
    assert!(message.contains("409 asset-version conflict"), "{message}");

    // The first visit (no `X-Inertia`) is never refused, and carries the version.
    let first = app.get("/login").header("Accept", "text/html").await;
    first.assert_ok();
    assert_eq!(first.assert_xitekit().page().version, version);
    // A visit with that version gets the page.
    inertia_visit(app.get("/login"), &version)
        .await
        .assert_xitekit()
        .kind("form");
    // Only `GET` is checked: a submit with a stale version is not refused.
    let post = app.post("/login").header("X-Inertia", "true").await;
    assert_ne!(post.status().as_u16(), 409);
}

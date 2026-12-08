//! D158: mailed links start with the configured `APP_URL`, never the request's host, and the
//! page a link opens is exactly `no-store` without a referrer.

use laravel::Application;
use laravel::http::{Request, Response};
use laravel::routing::Router;
use laravel::testing::MakesHttpRequests;

fn routes(route: &mut Router) {
    route.get(
        "/link",
        async |_request: Request| -> laravel::Result<String> {
            xitekit_laravel_rust::mail_link("/reset-password/t0k?email=a%40b.c")
        },
    );
    route.get(
        "/bad-link",
        async |_request: Request| -> laravel::Result<String> {
            xitekit_laravel_rust::mail_link("//evil.example/x")
        },
    );
    route.get("/page", async |_request: Request| -> Response {
        xitekit_laravel_rust::link_page_answer("the link page")
    });
}

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("APP_DEBUG", "false"), ("APP_URL", "https://app.example")])
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .with_middleware(|middleware, _| {
            middleware.trust_proxies(["*"]);
        })
        .create()
}

#[laravel::test]
async fn a_mail_link_ignores_a_forwarded_host() {
    let app = app();
    let link = app
        .get("/link")
        .header("X-Forwarded-Host", "evil.example")
        .header("Host", "other.example")
        .await;
    link.assert_ok();
    assert_eq!(
        link.text(),
        "https://app.example/reset-password/t0k?email=a%40b.c"
    );
    app.get("/bad-link").await.assert_status(500);
}

#[laravel::test]
async fn a_link_page_is_no_store_without_a_referrer() {
    let page = app().get("/page").await;
    page.assert_ok();
    assert_eq!(page.header("cache-control"), Some("no-store"));
    assert_eq!(page.header("referrer-policy"), Some("no-referrer"));
}

//! D127 error pages ([`ErrorPages`]) against laravel-rust 0.3's error handler.

#[path = "../../xitekit-core/tests/support/mod.rs"]
mod support;

use laravel::Application;
use laravel::http::Request;
use laravel::inertia::{self, Props, RootPage};
use laravel::routing::Router;
use laravel::testing::{MakesHttpRequests, TestRequest};
use laravel::view::Html;
use serde_json::{Value, json};
use xitekit_core::SharedProps;
use xitekit_laravel_rust::ErrorPages;

struct Shares;

impl inertia::Middleware for Shares {
    async fn share(&self, _request: &Request) -> laravel::Result<Props> {
        Ok(xitekit_laravel_rust::share(&SharedProps::guest("en")))
    }

    fn root_view(&self, page: &RootPage<'_>) -> laravel::Result<Html> {
        Ok(Html::raw(page.body().into_string()))
    }
}

fn routes(route: &mut Router) {
    route.get("/missing", async || -> laravel::Result<()> {
        Err(xitekit_laravel_rust::not_found())
    });
    route.get("/boom", async || -> laravel::Result<()> {
        Err(laravel::Error::msg(
            "SQLSTATE[42P01] relation secret_table at src/db.rs:42",
        ))
    });
    route.get("/busy", async || -> laravel::Result<()> {
        Err(laravel::abort_with(503, "down for the database upgrade"))
    });
    route.get("/limited", async || -> laravel::Result<()> {
        use laravel::rate_limit::{self, Limit};
        rate_limit::attempt("d127", Limit::per_minute(1)).await??;
        rate_limit::attempt("d127", Limit::per_minute(1)).await??;
        Ok(())
    });
    route.get("/denied", async || -> laravel::Result<()> {
        Err(laravel::abort_with(403, "not an owner of tenant 7"))
    });
    route.get("/conflict", async || -> laravel::Result<()> {
        Err(laravel::abort(409))
    });
    route.post("/missing", async || -> laravel::Result<()> {
        Err(xitekit_laravel_rust::not_found())
    });
}

fn app() -> Application {
    app_with(false, ErrorPages::new())
}

fn app_with(debug: bool, pages: ErrorPages) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("APP_DEBUG", if debug { "true" } else { "false" })])
        .with_errors(move |errors, _| {
            xitekit_laravel_rust::json_call_errors(errors);
            errors.respond(|mut response, _error, _request| {
                if response.status().as_u16() == 503 {
                    response.headers_mut().insert("retry-after", 120.into());
                }
                response
            });
            pages
                .clone()
                .reference(|request| request.header("x-request-id").map(str::to_owned))
                .register(errors);
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(xitekit_laravel_rust::DropHeadProp::default());
                web.append(inertia::middleware(Shares));
            });
        })
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create()
}

fn inertia(request: TestRequest) -> TestRequest {
    request
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", "")
        .header("X-Requested-With", "XMLHttpRequest")
}

async fn error_page(request: TestRequest, status: u16) -> Value {
    let response = inertia(request).await;
    response.assert_status(status);
    let page = response.json();
    support::assert_valid("page", Some("errorPage"), &page);
    page
}

#[laravel::test]
async fn a_page_get_error_is_the_error_page() {
    let app = app();
    let page = error_page(app.get("/missing").header("X-Request-Id", "req-42"), 404).await;
    assert_eq!(page["component"], "XitekitError");
    assert_eq!(page["url"], "/missing");
    assert_eq!(
        page["props"]["xk"],
        serde_json::to_value(SharedProps::guest("en")).unwrap()
    );
    let props = page["props"].as_object().unwrap();
    assert_eq!(props["status"], 404);
    assert_eq!(props["message"], "Not Found");
    assert_eq!(props["reference"], "req-42");

    // A full page load carries the same page in its data.
    let first = app.get("/missing").header("Accept", "text/html").await;
    first.assert_status(404);
    assert!(first.text().contains("XitekitError"), "{}", first.text());
}

#[laravel::test]
async fn a_server_error_page_says_nothing_about_the_failure() {
    let app = app();
    let page = error_page(
        app.get("/boom").header("X-Request-Id", "at src/db.rs:42"),
        500,
    )
    .await;
    assert_eq!(page["props"]["message"], "Server Error");
    // A reference that is no opaque support id is left out.
    assert!(page["props"].get("reference").is_none(), "{page}");
    let text = page.to_string();
    assert!(
        !text.contains("SQLSTATE") && !text.contains("secret_table"),
        "{text}"
    );
}

#[laravel::test]
async fn throttled_and_unavailable_pages_carry_retry_after() {
    let app = app();
    let busy = error_page(app.get("/busy"), 503).await;
    assert_eq!(busy["props"]["retryAfter"], 120);
    assert_eq!(busy["props"]["message"], "Service Unavailable");

    let _ = inertia(app.get("/limited")).await;
    let limited = inertia(app.get("/limited")).await;
    limited.assert_status(429);
    let retry = limited
        .header("retry-after")
        .expect("Retry-After")
        .parse::<u64>()
        .unwrap();
    let page = limited.json();
    support::assert_valid("page", Some("errorPage"), &page);
    assert_eq!(page["props"]["retryAfter"], retry);
}

#[laravel::test]
async fn json_calls_and_other_methods_keep_their_answers() {
    let app = app();
    // A plain-JSON call keeps the framework's answer (`RequireXitekitHeader` makes it JSON).
    let call = app.get("/missing").header("X-Xitekit", "1").await;
    call.assert_status(404);
    assert!(!call.text().contains("XitekitError"), "{}", call.text());
    app.get("/missing")
        .header("Accept", "application/json")
        .await
        .assert_status(404)
        .assert_exact_json(json!({"message": "Not Found"}));
    let post = inertia(app.post("/missing")).await;
    post.assert_status(404);
    assert!(!post.text().contains("XitekitError"), "{}", post.text());
}

#[laravel::test]
async fn debug_builds_never_show_the_error_text() {
    let app = app_with(true, ErrorPages::new());
    let page = error_page(app.get("/boom"), 500).await;
    assert_eq!(page["props"]["message"], "Server Error");
    let first = app.get("/boom").header("Accept", "text/html").await;
    first.assert_status(500);
    let html = first.text();
    assert!(html.contains("XitekitError"), "{html}");
    assert!(
        !html.contains("SQLSTATE") && !html.contains("secret_table"),
        "{html}"
    );
    let denied = error_page(app.get("/denied"), 403).await;
    assert_eq!(denied["props"]["message"], "This action is unauthorized.");
    assert!(!denied.to_string().contains("tenant 7"), "{denied}");
}

#[laravel::test]
async fn the_app_may_give_the_message() {
    let app = app_with(
        false,
        ErrorPages::new().message(|status, _request| match status {
            404 => Some("Сторінку не знайдено.".to_owned()),
            403 => Some(String::new()),
            500 => Some("x".repeat(4001)),
            _ => None,
        }),
    );
    let missing = error_page(app.get("/missing"), 404).await;
    assert_eq!(missing["props"]["message"], "Сторінку не знайдено.");
    // An empty or over-long text falls back to the generic one.
    let denied = error_page(app.get("/denied"), 403).await;
    assert_eq!(denied["props"]["message"], "This action is unauthorized.");
    let boom = error_page(app.get("/boom"), 500).await;
    assert_eq!(boom["props"]["message"], "Server Error");
}

#[laravel::test]
async fn partial_reloads_head_requests_and_conflicts_get_the_page() {
    let app = app();
    let partial = error_page(
        app.get("/missing")
            .header("X-Inertia-Partial-Component", "Xitekit")
            .header("X-Inertia-Partial-Data", "data"),
        404,
    )
    .await;
    assert_eq!(partial["props"]["status"], 404);
    let conflict = error_page(app.get("/conflict"), 409).await;
    assert_eq!(conflict["props"]["message"], "Conflict");
    let head = inertia(app.request(laravel::http::Method::HEAD, "/missing")).await;
    head.assert_status(404);
    assert_eq!(head.header("x-inertia"), Some("true"));
}

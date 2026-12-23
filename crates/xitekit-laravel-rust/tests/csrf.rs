//! A missing or stale CSRF token answers `419` ([`csrf_errors`](xitekit_laravel_rust::csrf_errors)),
//! as the spec's security model says, on laravel-rust 0.5 (which answers `403`).

use laravel::Application;
use laravel::http::IntoResponse;
use laravel::routing::Router;
use laravel::testing::MakesHttpRequests;

fn routes(route: &mut Router) {
    route.post("/_xk/form/notes", async || "saved");
    route.post("/denied", async || -> laravel::Result<()> {
        Err(xitekit_laravel_rust::forbidden())
    });
}

fn app(register: bool) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_errors(move |errors, _| {
            if register {
                xitekit_laravel_rust::csrf_errors(errors);
            }
            xitekit_laravel_rust::json_call_errors(errors);
        })
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create()
}

#[laravel::test]
async fn a_cross_site_post_without_a_token_answers_419() {
    let response = app(true)
        .post("/_xk/form/notes")
        .header("sec-fetch-site", "cross-site")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .await;
    response.assert_status(419);
    assert_eq!(response.header("x-csrf-error"), Some("token-mismatch"));
    assert!(!response.text().contains("saved"), "{}", response.text());
}

#[laravel::test]
async fn a_wrong_token_answers_419() {
    let response = app(true)
        .post("/_xk/form/notes")
        .header("sec-fetch-site", "cross-site")
        .header("X-CSRF-TOKEN", "not-the-session-token")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .await;
    response.assert_status(419);
}

#[laravel::test]
async fn a_same_origin_post_passes_and_other_refusals_keep_403() {
    let app = app(true);
    app.post("/_xk/form/notes")
        .header("X-Xitekit", "1")
        .await
        .assert_ok();
    app.post("/denied")
        .header("Accept", "application/json")
        .await
        .assert_status(403);
}

#[laravel::test]
async fn without_the_registration_laravel_rust_answers_403() {
    app(false)
        .post("/_xk/form/notes")
        .header("sec-fetch-site", "cross-site")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .await
        .assert_status(403);
}

#[laravel::test]
async fn an_inertia_post_and_a_form_post_answer_419() {
    let app = app(true);
    let inertia = app
        .post("/_xk/form/notes")
        .header("sec-fetch-site", "cross-site")
        .header("X-Inertia", "true")
        .header("X-Requested-With", "XMLHttpRequest")
        .await;
    inertia.assert_status(419);
    assert_eq!(inertia.header("x-csrf-error"), Some("token-mismatch"));
    // D230: `{message}`, not the framework's HTML error page.
    assert_eq!(inertia.text(), r#"{"message":"CSRF token mismatch."}"#);
    assert!(
        inertia
            .header("content-type")
            .is_some_and(|value| value.starts_with("application/json"))
    );
    let form = app
        .post("/_xk/form/notes")
        .header("sec-fetch-site", "cross-site")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .await;
    form.assert_status(419);
    assert_eq!(form.header("x-csrf-error"), Some("token-mismatch"));
    assert!(
        !form
            .header("content-type")
            .is_some_and(|value| value.starts_with("application/json")),
        "{}",
        form.text()
    );
}

/// D230: any `X-Inertia` header gets `{message}`.
#[laravel::test]
async fn any_inertia_header_gets_the_message() {
    let response = app(true)
        .post("/_xk/form/notes")
        .header("sec-fetch-site", "cross-site")
        .header("X-Inertia", "false")
        .await;
    response.assert_status(419);
    assert_eq!(response.text(), r#"{"message":"CSRF token mismatch."}"#);
}

/// An application's own renderer registered after `csrf_errors` wins; a later status flows
/// into the `{message}` answer.
#[laravel::test]
async fn a_later_renderer_and_status_win() {
    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_errors(|errors, _| {
            xitekit_laravel_rust::csrf_errors(errors);
            errors.render(
                |_: &laravel::http::middleware::TokenMismatch, request, status| {
                    (request.header("x-own") == Some("1"))
                        .then(|| (status, "own answer").into_response())
                },
            );
            errors.status::<laravel::http::middleware::TokenMismatch>(403);
        })
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create();
    let own = app
        .post("/_xk/form/notes")
        .header("sec-fetch-site", "cross-site")
        .header("X-Inertia", "true")
        .header("X-Own", "1")
        .await;
    own.assert_status(403);
    assert_eq!(own.text(), "own answer");
    let ours = app
        .post("/_xk/form/notes")
        .header("sec-fetch-site", "cross-site")
        .header("X-Inertia", "true")
        .await;
    ours.assert_status(403);
    assert_eq!(ours.text(), r#"{"message":"CSRF token mismatch."}"#);
}

fn session_first_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_errors(|errors, _| {
            xitekit_laravel_rust::csrf_errors(errors);
            xitekit_laravel_rust::json_call_errors(errors);
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                xitekit_laravel_rust::SessionBeforeCsrf::under("/_xk/")
                    .session_key("actor")
                    .guest("/_xk/public")
                    .install(web);
            });
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.post("/_xk/form/notes", async || "saved");
                route.post("/_xk/auth/login", async || "signed in");
                route.post("/_xk/public/contact", async || "sent");
            });
        })
        .create()
}

/// D169 item 2: no actor in the session is `401` before CSRF on a signed-in plain-JSON call.
#[laravel::test]
async fn a_cookieless_json_call_is_401_before_csrf() {
    let response = session_first_app()
        .post("/_xk/form/notes")
        .header("sec-fetch-site", "cross-site")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .await;
    response.assert_status(401);
    assert_eq!(response.text(), r#"{"message":"Unauthenticated."}"#);
}

/// A signed-in call still needs its token; guest endpoints and Inertia submits keep CSRF.
#[laravel::test]
async fn csrf_stays_after_the_session_and_on_guest_endpoints() {
    let app = session_first_app();
    app.post("/_xk/form/notes")
        .with_session(serde_json::json!({"actor": "admin"}))
        .header("sec-fetch-site", "cross-site")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .await
        .assert_status(419);
    app.post("/_xk/form/notes")
        .with_session(serde_json::json!({"actor": "admin"}))
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .await
        .assert_ok();
    app.post("/_xk/public/contact")
        .header("sec-fetch-site", "cross-site")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .await
        .assert_status(419);
    app.post("/_xk/public/contact")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .await
        .assert_ok();
    app.post("/_xk/auth/login")
        .header("sec-fetch-site", "cross-site")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .await
        .assert_status(419);
    app.post("/_xk/form/notes")
        .header("sec-fetch-site", "cross-site")
        .header("X-Inertia", "true")
        .header("X-Requested-With", "XMLHttpRequest")
        .await
        .assert_status(419);
}

#[test]
#[should_panic(expected = "right after StartSession")]
fn installing_after_other_web_middleware_panics() {
    let mut web = laravel::http::MiddlewareGroup::new()
        .with(laravel::session::StartSession)
        .with(xitekit_laravel_rust::DropHeadProp::default());
    xitekit_laravel_rust::SessionBeforeCsrf::under("/_xk/").install(&mut web);
}

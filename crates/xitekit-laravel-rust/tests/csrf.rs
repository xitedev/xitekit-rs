//! A missing or stale CSRF token answers `419` ([`csrf_errors`](xitekit_laravel_rust::csrf_errors)),
//! as the spec's security model says, on laravel-rust 0.3 (which answers `403`).

use laravel::Application;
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
    let form = app
        .post("/_xk/form/notes")
        .header("sec-fetch-site", "cross-site")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .await;
    form.assert_status(419);
    assert_eq!(form.header("x-csrf-error"), Some("token-mismatch"));
}

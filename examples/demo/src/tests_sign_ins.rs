//! Active sign-ins (D254) through the demo's own stack. The rules themselves are tested in
//! `crates/xitekit-laravel-rust/tests/sign_ins.rs`.

use laravel::Application;
use laravel::testing::{MakesHttpRequests, TestRequest, TestResponse};
use serde_json::{Value, json};
use xitekit_laravel_rust::testing::inertia_visit;
use xitekit_laravel_rust::two_factor::{Totp, TotpSecret};

use crate::sign_ins::SETTINGS_PAGE;
use crate::tests::support;
use crate::users::DEMO_PASSWORD;

#[derive(Default)]
struct Browser {
    history: Vec<TestResponse>,
}

impl Browser {
    async fn send(&mut self, request: TestRequest) -> &TestResponse {
        let request = self.history.iter().fold(request, |request, earlier| {
            request.with_cookies_from(earlier)
        });
        self.history.push(request.await);
        self.history.last().expect("just pushed")
    }
}

fn demo() -> Application {
    crate::app_with(Some(crate::DemoOptions::default()))
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("APP_DEBUG", "false")])
        .create()
}

fn call(request: TestRequest, values: &Value) -> TestRequest {
    request
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .json(json!({"values": values}))
}

async fn log_in(app: &Application, remember: bool) -> Browser {
    let mut browser = Browser::default();
    let values = json!({
        "email": "viewer@example.test", "password": DEMO_PASSWORD, "remember": remember
    });
    browser
        .send(call(app.post(xitekit_core::auth::LOGIN), &values))
        .await
        .assert_ok();
    browser
}

async fn page(app: &Application, browser: &mut Browser) -> Value {
    let page = browser
        .send(inertia_visit(app.get(SETTINGS_PAGE), ""))
        .await;
    page.assert_ok()
        .assert_header_contains("cache-control", "no-store");
    let page = page.json();
    support::assert_valid("page", None, &page);
    page["props"]["schema"].clone()
}

#[laravel::test]
async fn the_page_ends_every_other_sign_in() {
    let app = demo();
    let mut mine = log_in(&app, false).await;
    let mut other = log_in(&app, true).await;
    let form = page(&app, &mut mine).await;
    assert_eq!(form["preset"], "profile.sessions", "{form}");
    let items = form["sessions"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);

    let path = format!("{}/end-others", xitekit_core::auth::PROFILE_SESSIONS);
    mine.send(call(app.post(&path), &json!({"current_password": "wrong"})))
        .await
        .assert_status(422);
    page(&app, &mut other).await;
    let answer = mine
        .send(call(
            app.post(&path),
            &json!({"current_password": DEMO_PASSWORD}),
        ))
        .await;
    answer.assert_ok();
    support::assert_valid("auth", Some("sessionsResponse"), &answer.json());

    other
        .send(inertia_visit(app.get(SETTINGS_PAGE), ""))
        .await
        .assert_status(302)
        .assert_header("location", "/login");
    let form = page(&app, &mut mine).await;
    assert_eq!(form["sessions"]["items"].as_array().unwrap().len(), 1);
}

#[laravel::test]
async fn turning_two_factor_on_takes_the_other_sign_ins_off_the_list() {
    let app = demo();
    let mut mine = log_in(&app, false).await;
    let mut other = log_in(&app, false).await;
    let two_factor = "/_xk/profile/two-factor";
    let setup = mine
        .send(call(
            app.post(format!("{two_factor}/enable")),
            &json!({"current_password": DEMO_PASSWORD}),
        ))
        .await
        .json();
    let secret = TotpSecret::from_base32(setup["setup"]["secret"].as_str().unwrap()).unwrap();
    let now = app
        .scope(async || laravel::now().timestamp().as_second())
        .await;
    let code = Totp::new().code(&secret, Totp::step_at(now));
    mine.send(call(
        app.post(format!("{two_factor}/confirm")),
        &json!({"code": code}),
    ))
    .await
    .assert_ok();
    let form = page(&app, &mut mine).await;
    assert_eq!(form["sessions"]["reauth"], "code");
    assert_eq!(form["sessions"]["items"].as_array().unwrap().len(), 1);
    other
        .send(inertia_visit(app.get(SETTINGS_PAGE), ""))
        .await
        .assert_header("location", "/login");
}

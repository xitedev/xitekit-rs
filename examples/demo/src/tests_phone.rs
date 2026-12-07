//! Phone accounts (D109) end to end in the demo: one answer for every number, codes only where
//! they may go, single-use session-bound codes, the try and failure budgets, the sending
//! limits, sign-up, reset and number change.

use laravel::Application;
use laravel::testing::{MakesHttpRequests, TestRequest, TestResponse};
use laravel::time::ToSpan;
use serde_json::{Value, json};
use xitekit_core::auth;
use xitekit_laravel_rust::phone::{OTP_INVALID, OTP_SENT, PASSWORD_RESET};
use xitekit_laravel_rust::testing::inertia_visit;

use crate::phone::{
    CHANGE_ENDPOINT, CODE_PAGE, CONFIRM_ENDPOINT, FORGOT_ENDPOINT, REGISTER_ENDPOINT,
    RESET_ENDPOINT, RESET_PAGE, SIGN_IN_PAGE,
};
use crate::users::DEMO_PASSWORD;

const VIEWER: &str = "+380501110002";
const UNKNOWN: &str = "+380509990001";
const NEW_PASSWORD: &str = "Synthetic-New-4821";

fn demo() -> Application {
    crate::app_with(Some(crate::DemoOptions::default()))
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("APP_DEBUG", "false")])
        .create()
}

/// A browser: every request carries the cookies every earlier response set, in order.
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

fn json_client(request: TestRequest) -> TestRequest {
    request
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
}

fn phone(number: &str) -> Value {
    json!({"number": number, "country": "UA"})
}

async fn post(
    app: &Application,
    browser: &mut Browser,
    url: &str,
    values: Value,
) -> (u16, Value, Option<String>) {
    let answer = browser
        .send(json_client(app.post(url)).json(json!({"values": values})))
        .await;
    let cache = answer
        .headers()
        .get("cache-control")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let body = if answer.text().is_empty() {
        Value::Null
    } else {
        answer.json()
    };
    (answer.status().as_u16(), body, cache)
}

async fn sent(app: &Application) -> Vec<xitekit_laravel_rust::phone::OtpMessage> {
    app.scope(async || {
        laravel::container::resolve::<crate::phone::Flows>()
            .await
            .unwrap()
            .sender()
            .fake
            .sent()
    })
    .await
}

async fn last_code(app: &Application, number: &str) -> Option<String> {
    sent(app)
        .await
        .into_iter()
        .rev()
        .find(|message| message.number == number)
        .and_then(|message| message.code)
}

async fn signed_in(app: &Application, browser: &mut Browser) -> bool {
    browser
        .send(json_client(app.get("/profile")))
        .await
        .status()
        .is_success()
}

fn sent_to(page: &str) -> Value {
    json!({"redirect": page, "message": OTP_SENT})
}

fn invalid_code(body: &Value) -> bool {
    body["errors"] == json!({"code": [OTP_INVALID]})
}

#[tokio::test]
async fn sign_in_by_code_answers_every_number_alike() {
    let app = demo();
    let mut known = Browser::default();
    let mut unknown = Browser::default();
    let a = post(
        &app,
        &mut known,
        auth::LOGIN_CODE,
        json!({"phone": phone(VIEWER)}),
    )
    .await;
    let b = post(
        &app,
        &mut unknown,
        auth::LOGIN_CODE,
        json!({"phone": phone(UNKNOWN)}),
    )
    .await;
    assert_eq!(a, (200, sent_to(CODE_PAGE), Some("no-store".into())));
    assert_eq!(a, b);
    let messages = sent(&app).await;
    assert_eq!(messages.len(), 1, "a code only to the account");
    assert_eq!(messages[0].number, VIEWER);
    let code = messages[0].code.clone().unwrap();
    assert_eq!(code.len(), 6);

    // The code page exists for both sessions and names no number.
    for browser in [&mut known, &mut unknown] {
        let page = browser.send(inertia_visit(app.get(CODE_PAGE), "")).await;
        page.assert_ok();
        let page = page.json();
        assert_eq!(page["props"]["schema"]["preset"], "auth.otp");
        assert!(!page.to_string().contains("1110002"));
    }
    // A guessed code in the unknown session fails exactly like a wrong one in the known one.
    let (status, body, _) = post(&app, &mut unknown, auth::OTP, json!({"code": code})).await;
    assert_eq!(status, 422);
    assert!(invalid_code(&body), "{body}");
    // The code is bound to its session.
    let mut stranger = Browser::default();
    let (status, _, _) = post(&app, &mut stranger, auth::OTP, json!({"code": code})).await;
    assert_eq!(status, 422);

    let (status, body, cache) = post(&app, &mut known, auth::OTP, json!({"code": code})).await;
    assert_eq!((status, body), (200, json!({"redirect": "/dashboard"})));
    assert_eq!(cache.as_deref(), Some("no-store"));
    assert!(signed_in(&app, &mut known).await);
    assert!(!signed_in(&app, &mut unknown).await);
}

#[tokio::test]
async fn a_code_is_single_use_and_dies_after_three_wrong_tries() {
    let app = demo();
    let mut browser = Browser::default();
    post(
        &app,
        &mut browser,
        auth::LOGIN_CODE,
        json!({"phone": phone(VIEWER)}),
    )
    .await;
    let code = last_code(&app, VIEWER).await.unwrap();
    let wrong = if code == "000000" { "111111" } else { "000000" };
    for _ in 0..3 {
        let (status, body, _) = post(&app, &mut browser, auth::OTP, json!({"code": wrong})).await;
        assert_eq!(status, 422);
        assert!(invalid_code(&body));
    }
    let (status, _, _) = post(&app, &mut browser, auth::OTP, json!({"code": code})).await;
    assert_eq!(status, 422, "the third wrong try voids the code");
    // Without a pending request the code page goes back to the number.
    let page = browser.send(inertia_visit(app.get(CODE_PAGE), "")).await;
    assert_eq!(page.status().as_u16(), 303);
    assert_eq!(page.headers()["location"], SIGN_IN_PAGE);
}

#[tokio::test]
async fn sending_limits_are_silent_and_client_caps_are_not() {
    let app = demo();
    let mut browser = Browser::default();
    let first = post(
        &app,
        &mut browser,
        auth::LOGIN_CODE,
        json!({"phone": phone(VIEWER)}),
    )
    .await;
    let code = last_code(&app, VIEWER).await.unwrap();
    // Within the minute: the same answer, no second code, the first code still works.
    let again = post(
        &app,
        &mut browser,
        auth::LOGIN_CODE,
        json!({"phone": phone(VIEWER)}),
    )
    .await;
    assert_eq!(first, again);
    assert_eq!(sent(&app).await.len(), 1);
    // A malformed number names no account.
    let (status, body, _) = post(
        &app,
        &mut browser,
        auth::LOGIN_CODE,
        json!({"phone": {"number": "0501110002", "country": "UA"}}),
    )
    .await;
    assert_eq!(status, 422);
    assert!(body["errors"]["phone"].is_array(), "{body}");
    // Three numbers per session, then the throttle (keyed by session, not by number).
    for number in ["+380509990002", "+380509990003"] {
        let (status, _, _) = post(
            &app,
            &mut browser,
            auth::LOGIN_CODE,
            json!({"phone": phone(number)}),
        )
        .await;
        assert_eq!(status, 200);
    }
    let (status, _, _) = post(
        &app,
        &mut browser,
        auth::LOGIN_CODE,
        json!({"phone": phone("+380509990004")}),
    )
    .await;
    assert_eq!(status, 429);
    // The last request in the session replaced the pending one, so the viewer's code is void.
    let (status, _, _) = post(&app, &mut browser, auth::OTP, json!({"code": code})).await;
    assert_eq!(status, 422);
}

/// D111: the daily cap counts the codes of the last 24 hours, so a burst late in one day still
/// counts the next morning.
#[tokio::test]
async fn the_daily_cap_is_a_rolling_24_hours() {
    let app = demo();
    let mut browser = Browser::default();
    let mut request = async |app: &Application| {
        post(
            app,
            &mut browser,
            auth::LOGIN_CODE,
            json!({"phone": phone(VIEWER)}),
        )
        .await;
        app.travel(61.seconds());
    };
    request(&app).await;
    app.travel(20.hours());
    for _ in 0..4 {
        request(&app).await;
    }
    assert_eq!(sent(&app).await.len(), 5);
    request(&app).await;
    assert_eq!(sent(&app).await.len(), 5, "the cap holds within 24 hours");
    app.travel(4.hours());
    // The first code is 24 hours old; the four of the evening still count.
    request(&app).await;
    request(&app).await;
    assert_eq!(sent(&app).await.len(), 6);
}

/// Requests that send nothing (sign-ups with an existing number) never hold back the number's
/// codes: D111 counts sends, and otherwise anyone could block a number's sign-in by code.
#[tokio::test]
async fn sign_ups_with_a_taken_number_do_not_spend_its_codes() {
    let app = demo();
    let mut browser = Browser::default();
    for _ in 0..6 {
        post(
            &app,
            &mut browser,
            REGISTER_ENDPOINT,
            json!({"name": "Someone", "phone": phone(VIEWER)}),
        )
        .await;
        app.travel(61.seconds());
    }
    assert!(sent(&app).await.is_empty());
    post(
        &app,
        &mut browser,
        auth::LOGIN_CODE,
        json!({"phone": phone(VIEWER)}),
    )
    .await;
    assert!(last_code(&app, VIEWER).await.is_some());
}

#[tokio::test]
async fn a_phone_sign_up_never_signs_in_before_the_code() {
    let app = demo();
    let new = "+380509990010";
    let mut guest = Browser::default();
    let mut squatter = Browser::default();
    let answer = post(
        &app,
        &mut guest,
        REGISTER_ENDPOINT,
        json!({"name": "Ada", "phone": phone(new)}),
    )
    .await;
    assert_eq!(answer, (200, sent_to(CODE_PAGE), Some("no-store".into())));
    let taken = post(
        &app,
        &mut squatter,
        REGISTER_ENDPOINT,
        json!({"name": "Eve", "phone": phone(VIEWER)}),
    )
    .await;
    assert_eq!(answer, taken, "an existing number answers like a new one");
    assert!(
        last_code(&app, VIEWER).await.is_none(),
        "no code to an existing number"
    );
    let code = last_code(&app, new).await.unwrap();
    assert!(!signed_in(&app, &mut guest).await);

    // The code page asks for the password; its errors come first and cost no try.
    let page = guest.send(inertia_visit(app.get(CODE_PAGE), "")).await;
    let fields = page.json()["props"]["schema"]["fields"].clone();
    assert_eq!(fields[1]["name"], "password");
    for _ in 0..4 {
        let (status, body, _) = post(
            &app,
            &mut guest,
            auth::OTP,
            json!({"code": code, "password": NEW_PASSWORD, "password_confirmation": "other"}),
        )
        .await;
        assert_eq!(status, 422);
        assert!(body["errors"]["password"].is_array(), "{body}");
    }
    let (status, _, _) = post(
        &app,
        &mut guest,
        auth::OTP,
        json!({"code": code, "password": NEW_PASSWORD, "password_confirmation": NEW_PASSWORD}),
    )
    .await;
    assert_eq!(status, 200);
    assert!(signed_in(&app, &mut guest).await);
    // The account exists with that number and password.
    let user = app
        .scope(async || {
            laravel::container::resolve::<crate::users::DemoUsers>()
                .await
                .unwrap()
                .find_by_phone(new)
                .await
                .unwrap()
        })
        .await
        .unwrap();
    assert_eq!(user.name, "Ada");
}

#[tokio::test]
async fn a_reset_by_code_ends_at_the_login_page() {
    let app = demo();
    let mut browser = Browser::default();
    let answer = post(
        &app,
        &mut browser,
        FORGOT_ENDPOINT,
        json!({"phone": phone(VIEWER)}),
    )
    .await;
    assert_eq!(answer, (200, sent_to(RESET_PAGE), Some("no-store".into())));
    let code = last_code(&app, VIEWER).await.unwrap();
    assert_eq!(code.len(), 8);
    let page = browser.send(inertia_visit(app.get(RESET_PAGE), "")).await;
    page.assert_ok();
    assert_eq!(page.json()["props"]["schema"]["endpoint"], RESET_ENDPOINT);
    let (status, body, _) = post(
        &app,
        &mut browser,
        RESET_ENDPOINT,
        json!({"code": code, "password": NEW_PASSWORD, "password_confirmation": NEW_PASSWORD}),
    )
    .await;
    assert_eq!(
        (status, body),
        (
            200,
            json!({"redirect": "/login", "message": PASSWORD_RESET})
        )
    );
    assert!(
        !signed_in(&app, &mut browser).await,
        "a reset never signs in"
    );
    // The old password is gone, the new one works.
    for (password, ok) in [(DEMO_PASSWORD, false), (NEW_PASSWORD, true)] {
        let mut login = Browser::default();
        let (status, _, _) = post(
            &app,
            &mut login,
            auth::LOGIN,
            json!({"email": "viewer@example.test", "password": password}),
        )
        .await;
        assert_eq!(status == 200, ok, "{password}");
    }
    // The used code cannot reset again.
    let (status, _, _) = post(
        &app,
        &mut browser,
        RESET_ENDPOINT,
        json!({"code": code, "password": NEW_PASSWORD, "password_confirmation": NEW_PASSWORD}),
    )
    .await;
    assert_eq!(status, 422);
}

#[tokio::test]
async fn a_number_change_needs_the_password_and_the_new_number_s_code() {
    let app = demo();
    let mut browser = Browser::default();
    let (status, _, _) = post(
        &app,
        &mut browser,
        auth::LOGIN,
        json!({"email": "viewer@example.test", "password": DEMO_PASSWORD}),
    )
    .await;
    assert_eq!(status, 200);
    let (status, body, _) = post(
        &app,
        &mut browser,
        CHANGE_ENDPOINT,
        json!({"current_password": "wrong", "phone": phone("+380509990020")}),
    )
    .await;
    assert_eq!(status, 422);
    assert!(body["errors"]["current_password"].is_array());
    // A taken number answers like a free one and gets no code.
    let taken = post(
        &app,
        &mut browser,
        CHANGE_ENDPOINT,
        json!({"current_password": DEMO_PASSWORD, "phone": phone("+380501110001")}),
    )
    .await;
    assert!(sent(&app).await.is_empty());
    let free = post(
        &app,
        &mut browser,
        CHANGE_ENDPOINT,
        json!({"current_password": DEMO_PASSWORD, "phone": phone("+380509990020")}),
    )
    .await;
    assert_eq!(taken, free);
    let messages = sent(&app).await;
    assert_eq!(
        messages.len(),
        2,
        "a code to the new number, a notice to the old one"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.number == VIEWER && m.code.is_none())
    );
    let code = last_code(&app, "+380509990020").await.unwrap();
    let (status, _, _) = post(&app, &mut browser, CONFIRM_ENDPOINT, json!({"code": code})).await;
    assert_eq!(status, 200);
    let user = app
        .scope(async || {
            laravel::container::resolve::<crate::users::DemoUsers>()
                .await
                .unwrap()
                .find_by_phone("+380509990020")
                .await
                .unwrap()
        })
        .await
        .unwrap();
    assert_eq!(user.id, 2);
}

#[tokio::test]
async fn a_number_s_failure_budget_spans_sessions() {
    let app = demo();
    let mut owner = Browser::default();
    post(
        &app,
        &mut owner,
        auth::LOGIN_CODE,
        json!({"phone": phone(VIEWER)}),
    )
    .await;
    let code = last_code(&app, VIEWER).await.unwrap();
    // Twelve failed codes from other sessions spend the number's budget (10 per 15 minutes).
    for _ in 0..4 {
        let mut attacker = Browser::default();
        post(
            &app,
            &mut attacker,
            auth::LOGIN_CODE,
            json!({"phone": phone(VIEWER)}),
        )
        .await;
        for _ in 0..3 {
            let (status, body, _) =
                post(&app, &mut attacker, auth::OTP, json!({"code": "999999"})).await;
            assert_eq!(status, 422);
            assert!(invalid_code(&body));
        }
    }
    // The owner's correct code is refused while the budget is spent, with the same answer.
    let (status, body, _) = post(&app, &mut owner, auth::OTP, json!({"code": code})).await;
    assert_eq!(status, 422);
    assert!(invalid_code(&body));
    // Password sign-in is not affected.
    let mut login = Browser::default();
    let (status, _, _) = post(
        &app,
        &mut login,
        auth::LOGIN,
        json!({"email": "viewer@example.test", "password": DEMO_PASSWORD}),
    )
    .await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn an_inertia_visit_goes_to_the_code_page_with_one_toast() {
    let app = demo();
    let mut browser = Browser::default();
    for number in [VIEWER, UNKNOWN] {
        let answer = browser
            .send(
                inertia_visit(app.post(auth::LOGIN_CODE), "")
                    .json(json!({"values": {"phone": phone(number)}})),
            )
            .await;
        assert_eq!(answer.status().as_u16(), 303);
        assert_eq!(answer.headers()["location"], CODE_PAGE);
        assert_eq!(answer.headers()["cache-control"], "no-store");
        let page = browser.send(inertia_visit(app.get(CODE_PAGE), "")).await;
        page.assert_ok();
        let notify = page.json()["props"]["xk"]["notify"].clone();
        assert_eq!(notify.as_array().map(Vec::len), Some(1), "{notify}");
        assert_eq!(notify[0]["message"], OTP_SENT);
    }
    // A bad code goes back to the code page with the error under `code`.
    let answer = browser
        .send(inertia_visit(app.post(auth::OTP), "").json(json!({"values": {"code": "000000"}})))
        .await;
    assert_eq!(answer.status().as_u16(), 303);
    assert_eq!(answer.headers()["location"], CODE_PAGE);
    let page = browser.send(inertia_visit(app.get(CODE_PAGE), "")).await;
    assert_eq!(page.json()["props"]["errors"]["code"], OTP_INVALID);
}

#[tokio::test]
async fn pending_requests_live_alike_for_known_and_unknown_numbers() {
    let app = demo();
    let mut known = Browser::default();
    let mut unknown = Browser::default();
    for (browser, number) in [(&mut known, VIEWER), (&mut unknown, UNKNOWN)] {
        post(
            &app,
            browser,
            auth::LOGIN_CODE,
            json!({"phone": phone(number)}),
        )
        .await;
        for _ in 0..2 {
            post(&app, browser, auth::OTP, json!({"code": "999999"})).await;
        }
    }
    app.travel(61.seconds());
    for (browser, number) in [(&mut known, VIEWER), (&mut unknown, UNKNOWN)] {
        post(
            &app,
            browser,
            auth::LOGIN_CODE,
            json!({"phone": phone(number)}),
        )
        .await;
        // Fresh tries after the re-request, in both sessions.
        for _ in 0..2 {
            post(&app, browser, auth::OTP, json!({"code": "999999"})).await;
        }
    }
    app.travel(9.minutes());
    let a = known
        .send(inertia_visit(app.get(CODE_PAGE), ""))
        .await
        .status();
    let b = unknown
        .send(inertia_visit(app.get(CODE_PAGE), ""))
        .await
        .status();
    assert_eq!((a.as_u16(), b.as_u16()), (200, 200));
    app.travel(2.minutes());
    let a = known
        .send(inertia_visit(app.get(CODE_PAGE), ""))
        .await
        .status();
    let b = unknown
        .send(inertia_visit(app.get(CODE_PAGE), ""))
        .await
        .status();
    assert_eq!((a.as_u16(), b.as_u16()), (303, 303));
}

#[tokio::test]
async fn errors_and_code_pages_are_not_stored() {
    let app = crate::app_with(Some(crate::DemoOptions {
        security_headers: false,
        ..crate::DemoOptions::default()
    }))
    .for_testing(env!("CARGO_MANIFEST_DIR"))
    .with_envs([("APP_DEBUG", "false")])
    .create();
    let mut browser = Browser::default();
    let (status, _, cache) = post(&app, &mut browser, auth::OTP, json!({"code": "1"})).await;
    assert_eq!((status, cache.as_deref()), (422, Some("no-store")));
    let (status, _, cache) = post(
        &app,
        &mut browser,
        auth::LOGIN_CODE,
        json!({"phone": {"number": "1", "country": "UA"}}),
    )
    .await;
    assert_eq!((status, cache.as_deref()), (422, Some("no-store")));
    let page = browser.send(inertia_visit(app.get(SIGN_IN_PAGE), "")).await;
    page.assert_ok().assert_header("cache-control", "no-store");
}

#[tokio::test]
async fn password_sign_in_by_phone_fails_alike_and_sends_no_code() {
    let app = demo();
    let failed = |body: &Value| body["errors"]["phone"] == json!([crate::pages::LOGIN_FAILED]);
    for (number, password) in [(VIEWER, "wrong-password"), (UNKNOWN, DEMO_PASSWORD)] {
        let mut browser = Browser::default();
        let (status, body, _) = post(
            &app,
            &mut browser,
            crate::phone::LOGIN_ENDPOINT,
            json!({"phone": phone(number), "password": password}),
        )
        .await;
        assert_eq!(status, 422);
        assert!(failed(&body), "{body}");
    }
    let mut browser = Browser::default();
    let (status, body, _) = post(
        &app,
        &mut browser,
        crate::phone::LOGIN_ENDPOINT,
        json!({"phone": phone(VIEWER), "password": DEMO_PASSWORD}),
    )
    .await;
    assert_eq!((status, body), (200, json!({"redirect": "/dashboard"})));
    assert!(signed_in(&app, &mut browser).await);
    assert!(sent(&app).await.is_empty());
}

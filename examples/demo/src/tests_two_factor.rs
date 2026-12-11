//! Two-factor authentication (D76) end to end in the demo: the challenge, the settings actions,
//! the throttles, remember-me and remember-device, the guard, and two actors.

use laravel::Application;
use laravel::testing::{MakesHttpRequests, TestRequest, TestResponse};
use laravel::time::ToSpan;
use serde_json::{Value, json};
use xitekit_laravel_rust::testing::inertia_visit;
use xitekit_laravel_rust::two_factor::{
    CHALLENGE_EXPIRED, CODE_INVALID, DeviceRevocation, DeviceTokenHash, Totp, TotpSecret,
    TwoFactorEvent, TwoFactorStore as _,
};

use crate::tests::support;
use crate::two_factor::{CHALLENGE_PAGE, SETTINGS_PAGE};
use crate::users::DEMO_PASSWORD;

const VIEWER: &str = "viewer@example.test";
const ADMIN: &str = "admin@example.test";
const SETTINGS: &str = "/_xk/profile/two-factor";

fn demo() -> Application {
    demo_with(crate::DemoOptions::default())
}

fn demo_with(options: crate::DemoOptions) -> Application {
    crate::app_with(Some(options))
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

fn inertia(request: TestRequest) -> TestRequest {
    inertia_visit(request, "")
}

fn now() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    )
    .unwrap()
}

/// The code of the step `offset` steps from now.
fn code(secret: &TotpSecret, offset: i64) -> String {
    let step = Totp::step_at(now()).checked_add_signed(offset).unwrap();
    Totp::new().code(secret, step)
}

async fn log_in(app: &Application, browser: &mut Browser, email: &str, remember: bool) -> Value {
    let answer = browser
        .send(
            json_client(app.post(xitekit_core::auth::LOGIN)).json(json!({
                "values": {"email": email, "password": DEMO_PASSWORD, "remember": remember}
            })),
        )
        .await;
    answer.assert_ok();
    answer.json()
}

/// Sign `email` in (no two-factor yet), enable and confirm; the browser stays signed in.
async fn enroll(
    app: &Application,
    browser: &mut Browser,
    email: &str,
) -> (TotpSecret, Vec<String>) {
    assert_eq!(
        log_in(app, browser, email, false).await,
        json!({"redirect": "/dashboard"})
    );
    let setup = browser
        .send(
            json_client(app.post(format!("{SETTINGS}/enable"))).json(json!({
                "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await;
    setup.assert_ok().assert_header("cache-control", "no-store");
    let setup = setup.json();
    support::assert_valid("auth", Some("twoFactorResponse"), &setup);
    let secret = TotpSecret::from_base32(setup["setup"]["secret"].as_str().unwrap()).unwrap();
    let confirmed = browser
        .send(
            json_client(app.post(format!("{SETTINGS}/confirm"))).json(json!({
                "values": {"code": code(&secret, 0)}
            })),
        )
        .await;
    confirmed
        .assert_ok()
        .assert_header("cache-control", "no-store");
    let body = confirmed.json();
    support::assert_valid("auth", Some("twoFactorResponse"), &body);
    let codes = body["recoveryCodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|code| code.as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(codes.len(), 10);
    (secret, codes)
}

async fn submit(app: &Application, browser: &mut Browser, values: Value) -> (u16, Value) {
    let answer = browser
        .send(json_client(app.post(xitekit_core::auth::TWO_FACTOR)).json(json!({"values": values})))
        .await;
    (answer.status().as_u16(), answer.json())
}

async fn signed_in(app: &Application, browser: &mut Browser) -> bool {
    let answer = browser
        .send(json_client(app.get("/profile")).header("Accept", "application/json"))
        .await;
    answer.status().is_success()
}

#[laravel::test]
async fn settings_actions_are_plain_json_reauthenticated_and_enforced() {
    let app = demo();
    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;

    // Plain JSON only (D76 item 3, D24).
    browser
        .send(inertia(app.post(format!("{SETTINGS}/enable"))).json(json!({"values": {}})))
        .await
        .assert_status(400);
    browser
        .send(
            app.post(format!("{SETTINGS}/enable"))
                .json(json!({"values": {}})),
        )
        .await
        .assert_status(400);
    browser
        .send(json_client(app.post(format!("{SETTINGS}/unknown"))).json(json!({})))
        .await
        .assert_status(404);

    // Actions the state does not offer: 403, nothing changes.
    for action in ["disable", "recovery-codes"] {
        browser
            .send(
                json_client(app.post(format!("{SETTINGS}/{action}"))).json(json!({
                    "values": {"current_password": DEMO_PASSWORD}
                })),
            )
            .await
            .assert_status(403)
            .assert_exact_json(json!({"message": "This action is unauthorized."}));
    }
    // No setup yet.
    browser
        .send(
            json_client(app.post(format!("{SETTINGS}/confirm")))
                .json(json!({"values": {"code": "123456"}})),
        )
        .await
        .assert_status(409);
    // A wrong password.
    let wrong = browser
        .send(
            json_client(app.post(format!("{SETTINGS}/enable"))).json(json!({
                "values": {"current_password": "Synthetic-Wrong-1"}
            })),
        )
        .await;
    wrong.assert_status(422);
    assert!(wrong.json()["errors"]["current_password"].is_array());
    assert!(!wrong.text().contains("Synthetic-Wrong-1"));

    // The settings page: disabled, `enable` offered, no secret.
    let page = browser.send(inertia(app.get(SETTINGS_PAGE))).await;
    page.assert_ok();
    let props = page.json()["props"]["schema"].clone();
    assert_eq!(
        props["twoFactor"],
        json!({"status": "disabled", "actions": ["enable"]})
    );

    // Enable, then a wrong code, then the right one.
    let setup = browser
        .send(
            json_client(app.post(format!("{SETTINGS}/enable"))).json(json!({
                "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await
        .json();
    let secret_text = setup["setup"]["secret"].as_str().unwrap().to_owned();
    let secret = TotpSecret::from_base32(&secret_text).unwrap();
    let uri = setup["setup"]["otpauthUri"].as_str().unwrap();
    assert!(
        uri.starts_with("otpauth://totp/xitekit%20demo:viewer%40example.test?"),
        "{uri}"
    );
    let wrong = browser
        .send(
            json_client(app.post(format!("{SETTINGS}/confirm")))
                .json(json!({"values": {"code": "000000"}})),
        )
        .await;
    wrong.assert_status(422);
    assert_eq!(wrong.json()["errors"]["code"], json!([CODE_INVALID]));
    let confirmed = browser
        .send(
            json_client(app.post(format!("{SETTINGS}/confirm"))).json(json!({
                "values": {"code": code(&secret, 0)}
            })),
        )
        .await;
    confirmed.assert_ok();
    let first_codes = confirmed.json()["recoveryCodes"].clone();
    assert_eq!(first_codes.as_array().unwrap().len(), 10);

    // Enabled: the page offers disable and regenerate, never the secret.
    let page = browser.send(inertia(app.get(SETTINGS_PAGE))).await;
    page.assert_ok();
    assert!(!page.text().contains(&secret_text));
    assert_eq!(
        page.json()["props"]["schema"]["twoFactor"],
        json!({"status": "enabled", "actions": ["disable", "regenerate"], "recoveryCodesLeft": 10})
    );
    browser
        .send(
            json_client(app.post(format!("{SETTINGS}/enable"))).json(json!({
                "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await
        .assert_status(403);

    // Regenerate: a new set; disable: off.
    let regenerated = browser
        .send(
            json_client(app.post(format!("{SETTINGS}/recovery-codes"))).json(json!({
                "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await;
    regenerated.assert_ok();
    let new_codes = regenerated.json()["recoveryCodes"].clone();
    assert_eq!(new_codes.as_array().unwrap().len(), 10);
    assert_ne!(new_codes, first_codes);
    let disabled = browser
        .send(
            json_client(app.post(format!("{SETTINGS}/disable"))).json(json!({
                "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await;
    disabled
        .assert_ok()
        .assert_exact_json(json!({"status": "disabled"}));
    assert!(
        signed_in(&app, &mut browser).await,
        "disabling keeps this session"
    );
    // Signing in again needs no code.
    let mut other = Browser::default();
    assert_eq!(
        log_in(&app, &mut other, VIEWER, false).await,
        json!({"redirect": "/dashboard"})
    );
}

#[laravel::test]
async fn a_correct_password_opens_only_the_challenge() {
    let app = demo();
    let (secret, _) = enroll(&app, &mut Browser::default(), VIEWER).await;

    let mut browser = Browser::default();
    assert_eq!(
        log_in(&app, &mut browser, VIEWER, false).await,
        json!({"redirect": CHALLENGE_PAGE})
    );
    assert!(
        !signed_in(&app, &mut browser).await,
        "not signed in before the code"
    );

    // The challenge page names nothing of the account.
    let page = browser.send(inertia(app.get(CHALLENGE_PAGE))).await;
    page.assert_ok();
    let schema = page.json()["props"]["schema"].clone();
    assert_eq!(schema["preset"], "auth.twofactor");
    assert!(!page.text().contains(VIEWER));
    assert!(
        schema["fields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["name"] == "recovery_code")
    );

    // Both, neither, wrong, then right.
    let (status, body) = submit(&app, &mut browser, json!({"code": "", "recovery_code": ""})).await;
    assert_eq!(status, 422);
    assert!(body["errors"]["code"].is_array());
    let (status, body) = submit(&app, &mut browser, json!({"code": "000000"})).await;
    assert_eq!(
        (status, &body["errors"]["code"]),
        (422, &json!([CODE_INVALID]))
    );
    let right = code(&secret, 1);
    let (status, body) = submit(&app, &mut browser, json!({"code": right})).await;
    assert_eq!((status, body), (200, json!({"redirect": "/dashboard"})));
    assert!(signed_in(&app, &mut browser).await);

    // The same code never works twice, also in another login (no replay).
    let mut again = Browser::default();
    log_in(&app, &mut again, VIEWER, false).await;
    let (status, body) = submit(&app, &mut again, json!({"code": right})).await;
    assert_eq!(
        (status, &body["errors"]["code"]),
        (422, &json!([CODE_INVALID]))
    );

    // A wrong password opens nothing.
    let mut wrong = Browser::default();
    wrong
        .send(
            json_client(app.post(xitekit_core::auth::LOGIN)).json(json!({
                "values": {"email": VIEWER, "password": "Synthetic-Wrong-2"}
            })),
        )
        .await
        .assert_status(422);
    let (status, body) = submit(&app, &mut wrong, json!({"code": code(&secret, 0)})).await;
    assert_eq!(
        (status, &body["errors"]["code"]),
        (422, &json!([CHALLENGE_EXPIRED]))
    );
}

#[laravel::test]
async fn a_recovery_code_works_once_and_never_remembers_the_device() {
    let app = demo();
    let (_, codes) = enroll(&app, &mut Browser::default(), VIEWER).await;

    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;
    let spaced = codes[0].to_uppercase().replace('-', " - ");
    let answer = browser
        .send(
            json_client(app.post(xitekit_core::auth::TWO_FACTOR)).json(json!({
                "values": {"code": "", "recovery_code": spaced, "remember_device": true}
            })),
        )
        .await;
    answer.assert_ok();
    assert!(
        answer.cookie("__Host-xk_2fa_device").is_none(),
        "no device after a recovery code"
    );

    let mut again = Browser::default();
    log_in(&app, &mut again, VIEWER, false).await;
    let (status, body) = submit(&app, &mut again, json!({"recovery_code": codes[0]})).await;
    assert_eq!(
        (status, &body["errors"]["recovery_code"]),
        (422, &json!([CODE_INVALID]))
    );
    let (status, _) = submit(&app, &mut again, json!({"recovery_code": codes[1]})).await;
    assert_eq!(status, 200);
}

#[laravel::test]
async fn five_failures_discard_the_challenge() {
    let app = demo();
    let (secret, _) = enroll(&app, &mut Browser::default(), VIEWER).await;
    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;
    for _ in 0..5 {
        let (status, body) = submit(&app, &mut browser, json!({"code": "000000"})).await;
        assert_eq!(
            (status, &body["errors"]["code"]),
            (422, &json!([CODE_INVALID]))
        );
    }
    // Discarded: even the right code answers like an expired challenge.
    let (status, body) = submit(&app, &mut browser, json!({"code": code(&secret, 1)})).await;
    assert_eq!(
        (status, &body["errors"]["code"]),
        (422, &json!([CHALLENGE_EXPIRED]))
    );
    // An Inertia visit goes back to the login page with the message under `email`.
    let page = browser.send(inertia(app.get(CHALLENGE_PAGE))).await;
    assert!(page.status().is_redirection());
    assert!(page.header("location").unwrap().ends_with("/login"));
    let submit = browser
        .send(
            inertia(app.post(xitekit_core::auth::TWO_FACTOR))
                .json(json!({"values": {"code": "1"}})),
        )
        .await;
    submit.assert_status(303);
    assert!(submit.header("location").unwrap().ends_with("/login"));
    let login = browser.send(inertia(app.get("/login"))).await;
    assert_eq!(
        login.json()["props"]["errors"]["email"],
        json!(CHALLENGE_EXPIRED)
    );
}

#[laravel::test]
async fn the_per_actor_throttle_spans_challenges() {
    let app = demo();
    let (secret, _) = enroll(&app, &mut Browser::default(), VIEWER).await;
    // Two challenges, five failures each: ten for the actor.
    for _ in 0..2 {
        let mut browser = Browser::default();
        log_in(&app, &mut browser, VIEWER, false).await;
        for _ in 0..5 {
            submit(&app, &mut browser, json!({"code": "000000"})).await;
        }
    }
    // A third challenge still opens (the lock never confirms a password) but refuses even the
    // right code until the window passes.
    let mut browser = Browser::default();
    assert_eq!(
        log_in(&app, &mut browser, VIEWER, false).await,
        json!({"redirect": CHALLENGE_PAGE})
    );
    let locked = browser
        .send(
            json_client(app.post(xitekit_core::auth::TWO_FACTOR)).json(json!({
                "values": {"code": code(&secret, 1)}
            })),
        )
        .await;
    locked.assert_status(429);
    assert!(locked.header("retry-after").is_some());
    assert!(!signed_in(&app, &mut browser).await);
    // An Inertia submit gets the message under `email`.
    let visit = browser
        .send(
            inertia(app.post(xitekit_core::auth::TWO_FACTOR)).json(json!({
                "values": {"code": code(&secret, 1)}
            })),
        )
        .await;
    visit.assert_status(303);
    let page = browser.send(inertia(app.get(CHALLENGE_PAGE))).await;
    let message = page.json()["props"]["errors"]["email"].clone();
    assert!(
        message.as_str().unwrap().starts_with("Too many"),
        "{message}"
    );
}

#[laravel::test]
async fn confirming_signs_out_the_actors_other_sessions() {
    let app = demo();
    let mut other = Browser::default();
    log_in(&app, &mut other, VIEWER, false).await;
    assert!(signed_in(&app, &mut other).await);
    // A remember-me cookie from before enrollment does not survive it either.
    let mut remembered = Browser::default();
    log_in(&app, &mut remembered, VIEWER, true).await;

    let mut browser = Browser::default();
    enroll(&app, &mut browser, VIEWER).await;
    assert!(
        signed_in(&app, &mut browser).await,
        "the confirming session stays"
    );
    assert!(
        !signed_in(&app, &mut other).await,
        "the other session is signed out"
    );
    assert!(!signed_in(&app, &mut remembered).await);
    // Another actor is untouched.
    let mut admin = Browser::default();
    log_in(&app, &mut admin, ADMIN, false).await;
    assert!(signed_in(&app, &mut admin).await);
}

#[laravel::test]
async fn remember_me_is_issued_only_after_the_challenge() {
    let app = demo();
    let (secret, _) = enroll(&app, &mut Browser::default(), VIEWER).await;
    let mut browser = Browser::default();
    let opened = browser
        .send(
            json_client(app.post(xitekit_core::auth::LOGIN)).json(json!({
                "values": {"email": VIEWER, "password": DEMO_PASSWORD, "remember": true}
            })),
        )
        .await;
    assert!(opened.cookie("remember_web").is_none());
    let passed = browser
        .send(
            json_client(app.post(xitekit_core::auth::TWO_FACTOR)).json(json!({
                "values": {"code": code(&secret, 1)}
            })),
        )
        .await;
    passed.assert_ok();
    assert!(passed.cookie("remember_web").is_some());
    assert!(passed.cookie("xk_2fa_remember").is_some());
}

#[laravel::test]
async fn a_remembered_device_skips_only_the_challenge() {
    let app = demo();
    let mut setup = Browser::default();
    let (secret, _) = enroll(&app, &mut setup, VIEWER).await;
    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;
    let passed = browser
        .send(
            json_client(app.post(xitekit_core::auth::TWO_FACTOR)).json(json!({
                "values": {"code": code(&secret, 1), "remember_device": true}
            })),
        )
        .await;
    passed.assert_ok();
    let device = passed
        .cookie("__Host-xk_2fa_device")
        .expect("a device cookie");

    // The same device and the right password: signed in without a code.
    let mut later = Browser::default();
    let answer = later
        .send(
            json_client(app.post(xitekit_core::auth::LOGIN))
                .cookie("__Host-xk_2fa_device", &device)
                .json(json!({"values": {"email": VIEWER, "password": DEMO_PASSWORD}})),
        )
        .await;
    assert_eq!(answer.json(), json!({"redirect": "/dashboard"}));
    // A wrong password stays wrong, device or not.
    let mut wrong = Browser::default();
    wrong
        .send(
            json_client(app.post(xitekit_core::auth::LOGIN))
                .cookie("__Host-xk_2fa_device", &device)
                .json(json!({"values": {"email": VIEWER, "password": "Synthetic-Wrong-3"}})),
        )
        .await
        .assert_status(422);
    // The token is the viewer's: the admin (no two-factor yet) is unaffected, and after the
    // viewer regenerates codes, the device is forgotten.
    setup
        .send(
            json_client(app.post(format!("{SETTINGS}/recovery-codes"))).json(json!({
                "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await
        .assert_ok();
    let mut revoked = Browser::default();
    let answer = revoked
        .send(
            json_client(app.post(xitekit_core::auth::LOGIN))
                .cookie("__Host-xk_2fa_device", &device)
                .json(json!({"values": {"email": VIEWER, "password": DEMO_PASSWORD}})),
        )
        .await;
    assert_eq!(answer.json(), json!({"redirect": CHALLENGE_PAGE}));
}

#[laravel::test]
async fn the_guard_confines_an_actor_who_must_enroll() {
    let app = demo_with(crate::DemoOptions {
        require_two_factor: true,
        ..Default::default()
    });
    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;
    let page = browser.send(inertia(app.get("/dashboard"))).await;
    assert!(page.status().is_redirection());
    assert_eq!(page.header("location"), Some(SETTINGS_PAGE));
    // D76 item 8: the guard's answers and the two-factor pages are exactly `no-store`.
    assert_eq!(page.header("cache-control"), Some("no-store"));
    let refused = browser
        .send(json_client(app.get(crate::pages::TOP_ITEMS_URL)))
        .await;
    refused.assert_status(403);
    assert_eq!(refused.header("cache-control"), Some("no-store"));
    let settings = browser.send(inertia(app.get(SETTINGS_PAGE))).await;
    settings.assert_ok();
    assert_eq!(settings.header("cache-control"), Some("no-store"));

    // After enrollment the actor gets through, and `disable` is not offered.
    let setup = browser
        .send(
            json_client(app.post(format!("{SETTINGS}/enable"))).json(json!({
                "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await
        .json();
    let secret = TotpSecret::from_base32(setup["setup"]["secret"].as_str().unwrap()).unwrap();
    browser
        .send(
            json_client(app.post(format!("{SETTINGS}/confirm"))).json(json!({
                "values": {"code": code(&secret, 0)}
            })),
        )
        .await
        .assert_ok();
    browser
        .send(inertia(app.get("/dashboard")))
        .await
        .assert_ok();
    let settings = browser.send(inertia(app.get(SETTINGS_PAGE))).await;
    assert_eq!(
        settings.json()["props"]["schema"]["twoFactor"]["actions"],
        json!(["regenerate"])
    );
    browser
        .send(
            json_client(app.post(format!("{SETTINGS}/disable"))).json(json!({
                "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await
        .assert_status(403);
    // Sign-out stays open.
    browser
        .send(inertia(app.post(xitekit_core::auth::LOGOUT)))
        .await
        .assert_status(303);
}

#[laravel::test]
async fn another_actor_cannot_use_a_pending_setup_or_challenge() {
    let app = demo();
    // The viewer starts a setup; the admin's session cannot confirm it.
    let mut viewer = Browser::default();
    log_in(&app, &mut viewer, VIEWER, false).await;
    let setup = viewer
        .send(
            json_client(app.post(format!("{SETTINGS}/enable"))).json(json!({
                "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await
        .json();
    let secret = TotpSecret::from_base32(setup["setup"]["secret"].as_str().unwrap()).unwrap();
    let mut admin = Browser::default();
    log_in(&app, &mut admin, ADMIN, false).await;
    admin
        .send(
            json_client(app.post(format!("{SETTINGS}/confirm"))).json(json!({
                "values": {"code": code(&secret, 0)}
            })),
        )
        .await
        .assert_status(409);
    viewer
        .send(
            json_client(app.post(format!("{SETTINGS}/confirm"))).json(json!({
                "values": {"code": code(&secret, 0)}
            })),
        )
        .await
        .assert_ok();

    // A challenge lives in its session only: another browser has none.
    let mut challenged = Browser::default();
    log_in(&app, &mut challenged, VIEWER, false).await;
    let mut stranger = Browser::default();
    let (status, body) = submit(&app, &mut stranger, json!({"code": code(&secret, 1)})).await;
    assert_eq!(
        (status, &body["errors"]["code"]),
        (422, &json!([CHALLENGE_EXPIRED]))
    );
    // The admin's own login is not challenged (no two-factor).
    let mut admin_again = Browser::default();
    assert_eq!(
        log_in(&app, &mut admin_again, ADMIN, false).await,
        json!({"redirect": "/dashboard"})
    );
}

#[laravel::test]
async fn a_session_that_skipped_the_second_factor_is_signed_out() {
    let app = demo();
    let mut browser = Browser::default();
    enroll(&app, &mut browser, VIEWER).await;
    // `acting_as` signs in without `sign_in`, like a forgotten login path of an application.
    let viewer = app
        .scope(async || {
            use laravel::auth::UserProvider;
            crate::users::DemoUsers::default()
                .find(&2)
                .await
                .unwrap()
                .unwrap()
        })
        .await;
    let answer = app
        .get("/profile")
        .acting_as(&viewer)
        .header("Accept", "application/json")
        .await;
    assert!(!answer.status().is_success(), "{}", answer.status());
    assert!(!answer.text().contains(VIEWER));
}

fn plain_cookie(response: &TestResponse, name: &str) -> String {
    response
        .cookie(name)
        .unwrap_or_else(|| panic!("no `{name}` cookie"))
}

#[laravel::test]
async fn remember_me_survives_enrollment_elsewhere_but_not_a_stale_session() {
    let app = demo();
    let mut stale = Browser::default();
    log_in(&app, &mut stale, VIEWER, true).await;
    let stale_remember = plain_cookie(stale.history.last().unwrap(), "remember_web");
    let (secret, _) = enroll(&app, &mut Browser::default(), VIEWER).await;

    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, true).await;
    let passed = browser
        .send(
            json_client(app.post(xitekit_core::auth::TWO_FACTOR)).json(json!({
                "values": {"code": code(&secret, 1)}
            })),
        )
        .await;
    passed.assert_ok();
    let remember = plain_cookie(passed, "remember_web");
    let companion = plain_cookie(passed, "xk_2fa_remember");

    // The stale session (from before the enrollment) is signed out, and only it.
    let answer = stale.send(json_client(app.get("/profile"))).await;
    answer
        .assert_status(401)
        .assert_cookie_expired("remember_web")
        .assert_cookie_expired("xk_2fa_remember");
    // Replaying the pre-enrollment remember cookie, alone or with a forged companion, fails.
    json_client(app.get("/profile"))
        .cookie("remember_web", &stale_remember)
        .await
        .assert_status(401);
    json_client(app.get("/profile"))
        .cookie("remember_web", &stale_remember)
        .cookie("xk_2fa_remember", "0".repeat(64))
        .await
        .assert_status(401);

    // A browser that kept only the remember cookies still signs in (the session expired).
    let remembered = || {
        json_client(app.get("/profile"))
            .cookie("remember_web", &remember)
            .cookie("xk_2fa_remember", &companion)
    };
    remembered().await.assert_ok();
    // The remember cookie without its companion does not pass the guard.
    json_client(app.get("/profile"))
        .cookie("remember_web", &remember)
        .await
        .assert_status(401);
    // A logout rotates the remember token: the old pair is dead.
    browser
        .send(json_client(app.post(xitekit_core::auth::LOGOUT)))
        .await
        .assert_ok();
    assert!(!remembered().await.status().is_success());
}

#[laravel::test]
async fn challenge_answers_are_never_cached() {
    // Without the global `SecurityHeaders`: these are the library's own headers.
    let app = demo_with(crate::DemoOptions {
        security_headers: false,
        ..Default::default()
    });
    let (secret, _) = enroll(&app, &mut Browser::default(), VIEWER).await;
    let mut browser = Browser::default();
    let opened = browser
        .send(
            json_client(app.post(xitekit_core::auth::LOGIN)).json(json!({
                "values": {"email": VIEWER, "password": DEMO_PASSWORD}
            })),
        )
        .await;
    assert_eq!(opened.header("cache-control"), Some("no-store"));
    let wrong = browser
        .send(
            json_client(app.post(xitekit_core::auth::TWO_FACTOR)).json(json!({
                "values": {"code": "000000"}
            })),
        )
        .await;
    wrong.assert_status(422);
    assert_eq!(wrong.header("cache-control"), Some("no-store"));
    let neither = browser
        .send(json_client(app.post(xitekit_core::auth::TWO_FACTOR)).json(json!({"values": {}})))
        .await;
    neither.assert_status(422);
    assert_eq!(neither.header("cache-control"), Some("no-store"));
    let right = browser
        .send(
            json_client(app.post(xitekit_core::auth::TWO_FACTOR)).json(json!({
                "values": {"code": code(&secret, 1)}
            })),
        )
        .await;
    right.assert_ok();
    assert_eq!(right.header("cache-control"), Some("no-store"));
}

#[laravel::test]
async fn challenges_and_setups_expire() {
    let app = demo();
    let (secret, _) = enroll(&app, &mut Browser::default(), VIEWER).await;
    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;

    // A setup of the admin, then 16 minutes.
    let mut admin = Browser::default();
    log_in(&app, &mut admin, ADMIN, false).await;
    let setup = admin
        .send(
            json_client(app.post(format!("{SETTINGS}/enable"))).json(json!({
                "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await
        .json();
    let admin_secret = TotpSecret::from_base32(setup["setup"]["secret"].as_str().unwrap()).unwrap();
    let admin_code = code(&admin_secret, 0);
    let viewer_code = code(&secret, 1);
    app.travel(16.minutes());
    let (status, body) = submit(&app, &mut browser, json!({"code": viewer_code})).await;
    assert_eq!(
        (status, &body["errors"]["code"]),
        (422, &json!([CHALLENGE_EXPIRED]))
    );
    // The session itself is fresh enough; the setup in the cache is gone.
    admin
        .send(
            json_client(app.post(format!("{SETTINGS}/confirm"))).json(json!({
                "values": {"code": admin_code}
            })),
        )
        .await
        .assert_status(409);
}

/// D155: a pending setup ends at the actor's next sign-in, in any session; a sign-in of
/// another actor leaves it alone.
#[laravel::test]
async fn a_later_sign_in_ends_a_pending_setup_d155() {
    let app = demo();
    let enable = async |browser: &mut Browser| {
        let setup = browser
            .send(
                json_client(app.post(format!("{SETTINGS}/enable"))).json(json!({
                    "values": {"current_password": DEMO_PASSWORD}
                })),
            )
            .await
            .json();
        TotpSecret::from_base32(setup["setup"]["secret"].as_str().unwrap()).unwrap()
    };
    let mut first = Browser::default();
    log_in(&app, &mut first, VIEWER, false).await;
    let secret = enable(&mut first).await;
    log_in(&app, &mut Browser::default(), ADMIN, false).await;
    log_in(&app, &mut Browser::default(), VIEWER, false).await;
    first
        .send(
            json_client(app.post(format!("{SETTINGS}/confirm"))).json(json!({
                "values": {"code": code(&secret, 0)}
            })),
        )
        .await
        .assert_status(409);

    // A setup issued after that sign-in confirms, despite the other actor signing in.
    let secret = enable(&mut first).await;
    log_in(&app, &mut Browser::default(), ADMIN, false).await;
    first
        .send(
            json_client(app.post(format!("{SETTINGS}/confirm"))).json(json!({
                "values": {"code": code(&secret, 0)}
            })),
        )
        .await
        .assert_ok();
}

#[laravel::test]
async fn five_wrong_confirms_discard_the_setup_and_confirms_share_the_actor_throttle() {
    let app = demo();
    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;
    for _ in 0..2 {
        let setup = browser
            .send(
                json_client(app.post(format!("{SETTINGS}/enable"))).json(json!({
                    "values": {"current_password": DEMO_PASSWORD}
                })),
            )
            .await
            .json();
        let secret = TotpSecret::from_base32(setup["setup"]["secret"].as_str().unwrap()).unwrap();
        for _ in 0..5 {
            browser
                .send(
                    json_client(app.post(format!("{SETTINGS}/confirm"))).json(json!({
                        "values": {"code": "000000"}
                    })),
                )
                .await
                .assert_status(422);
        }
        // Discarded after five: even the right code is too late.
        browser
            .send(
                json_client(app.post(format!("{SETTINGS}/confirm"))).json(json!({
                    "values": {"code": code(&secret, 0)}
                })),
            )
            .await
            .assert_status(409);
    }
    // Ten failures for the actor: a fresh setup's right code is refused for now.
    let setup = browser
        .send(
            json_client(app.post(format!("{SETTINGS}/enable"))).json(json!({
                "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await
        .json();
    let secret = TotpSecret::from_base32(setup["setup"]["secret"].as_str().unwrap()).unwrap();
    let locked = browser
        .send(
            json_client(app.post(format!("{SETTINGS}/confirm"))).json(json!({
                "values": {"code": code(&secret, 0)}
            })),
        )
        .await;
    locked.assert_status(429);
    assert_eq!(locked.header("cache-control"), Some("no-store"));
    // Failed confirms escalate like the challenge: one lockout for ten failures.
    assert_eq!(lockouts(&app, 2).await, 1);
}

#[laravel::test]
async fn password_reauthentication_is_throttled() {
    let app = demo();
    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;
    for _ in 0..5 {
        browser
            .send(
                json_client(app.post(format!("{SETTINGS}/enable"))).json(json!({
                    "values": {"current_password": "Synthetic-Wrong-4"}
                })),
            )
            .await
            .assert_status(422);
    }
    let throttled = browser
        .send(
            json_client(app.post(format!("{SETTINGS}/enable"))).json(json!({
                "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await;
    throttled.assert_status(429);
    assert!(throttled.header("retry-after").is_some());
    assert!(!throttled.text().contains("secret"));
}

#[laravel::test]
async fn codes_belong_to_their_actor_and_set() {
    let app = demo();
    let mut viewer_setup = Browser::default();
    let (viewer_secret, old_codes) = enroll(&app, &mut viewer_setup, VIEWER).await;
    let (_, admin_codes) = enroll(&app, &mut Browser::default(), ADMIN).await;

    // The admin's challenge refuses the viewer's TOTP code and recovery code.
    let mut admin = Browser::default();
    log_in(&app, &mut admin, ADMIN, false).await;
    let (status, body) = submit(&app, &mut admin, json!({"code": code(&viewer_secret, 1)})).await;
    assert_eq!(
        (status, &body["errors"]["code"]),
        (422, &json!([CODE_INVALID]))
    );
    let (status, _) = submit(&app, &mut admin, json!({"recovery_code": old_codes[0]})).await;
    assert_eq!(status, 422);
    // A recovery code typed into `code` is not tried on the challenge.
    let (status, body) = submit(&app, &mut admin, json!({"code": admin_codes[0]})).await;
    assert_eq!(
        (status, &body["errors"]["code"]),
        (422, &json!([CODE_INVALID]))
    );
    let (status, _) = submit(&app, &mut admin, json!({"recovery_code": admin_codes[0]})).await;
    assert_eq!(status, 200);

    // After the viewer regenerates, the old set is dead.
    let regenerated = viewer_setup
        .send(
            json_client(app.post(format!("{SETTINGS}/recovery-codes"))).json(json!({
                "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await;
    regenerated.assert_ok();
    let new_code = regenerated.json()["recoveryCodes"][0]
        .as_str()
        .unwrap()
        .to_owned();
    let mut viewer = Browser::default();
    log_in(&app, &mut viewer, VIEWER, false).await;
    let (status, _) = submit(&app, &mut viewer, json!({"recovery_code": old_codes[1]})).await;
    assert_eq!(status, 422);
    let (status, _) = submit(&app, &mut viewer, json!({"recovery_code": new_code})).await;
    assert_eq!(status, 200);
}

#[laravel::test]
async fn a_password_change_forgets_remembered_devices() {
    let app = demo();
    let mut setup = Browser::default();
    let (secret, _) = enroll(&app, &mut setup, VIEWER).await;
    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;
    let passed = browser
        .send(
            json_client(app.post(xitekit_core::auth::TWO_FACTOR)).json(json!({
                "values": {"code": code(&secret, 1), "remember_device": true}
            })),
        )
        .await;
    let device = plain_cookie(passed, "__Host-xk_2fa_device");
    setup
        .send(
            json_client(app.post(xitekit_core::auth::PROFILE_PASSWORD)).json(json!({
                "values": {
                    "current_password": DEMO_PASSWORD,
                    "password": DEMO_PASSWORD,
                    "password_confirmation": DEMO_PASSWORD,
                }
            })),
        )
        .await
        .assert_ok();
    let answer = Browser::default()
        .send(
            json_client(app.post(xitekit_core::auth::LOGIN))
                .cookie("__Host-xk_2fa_device", &device)
                .json(json!({"values": {"email": VIEWER, "password": DEMO_PASSWORD}})),
        )
        .await
        .json();
    assert_eq!(answer, json!({"redirect": CHALLENGE_PAGE}));
}

/// The code of the step `offset` steps from the application's clock (moved by `travel`).
async fn code_now(app: &Application, secret: &TotpSecret, offset: i64) -> String {
    let now = app
        .scope(async || laravel::now().timestamp().as_second())
        .await;
    let step = Totp::step_at(now).checked_add_signed(offset).unwrap();
    Totp::new().code(secret, step)
}

/// Ten wrong codes over two challenges: one lockout of the actor.
async fn fail_ten(app: &Application, email: &str) {
    for _ in 0..2 {
        let mut browser = Browser::default();
        log_in(app, &mut browser, email, false).await;
        for _ in 0..5 {
            let (status, _) = submit(app, &mut browser, json!({"code": "000000"})).await;
            assert_eq!(status, 422);
        }
    }
}

/// A fresh challenge answered with the right code: `Ok(())` when signed in, else the
/// `Retry-After` seconds of the `429`.
async fn try_right_code(app: &Application, email: &str, secret: &TotpSecret) -> Result<(), u64> {
    let mut browser = Browser::default();
    assert_eq!(
        log_in(app, &mut browser, email, false).await,
        json!({"redirect": CHALLENGE_PAGE})
    );
    let answer = browser
        .send(
            json_client(app.post(xitekit_core::auth::TWO_FACTOR)).json(json!({
                "values": {"code": code_now(app, secret, 1).await}
            })),
        )
        .await;
    if answer.status().as_u16() == 429 {
        return Err(answer
            .header("retry-after")
            .expect("Retry-After on 429")
            .parse()
            .unwrap());
    }
    answer.assert_ok();
    assert!(signed_in(app, &mut browser).await);
    Ok(())
}

async fn lockouts(app: &Application, user_id: i64) -> usize {
    app.scope(async || {
        let flows = laravel::container::resolve::<crate::two_factor::Flows>()
            .await
            .unwrap();
        flows
            .store()
            .events
            .read()
            .unwrap()
            .iter()
            .filter(|(id, event)| *id == user_id && *event == TwoFactorEvent::LockedOut)
            .count()
    })
    .await
}

#[laravel::test]
async fn repeated_lockouts_lengthen_the_lock() {
    let app = demo();
    let (secret, _) = enroll(&app, &mut Browser::default(), VIEWER).await;
    let (admin_secret, _) = enroll(&app, &mut Browser::default(), ADMIN).await;
    let viewer = 2;

    fail_ten(&app, VIEWER).await;
    let first = try_right_code(&app, VIEWER, &secret).await.unwrap_err();
    assert!((1..=900).contains(&first), "{first}");
    assert_eq!(lockouts(&app, viewer).await, 1);
    // Another actor is not locked.
    try_right_code(&app, ADMIN, &admin_secret).await.unwrap();

    // The window passed: ten more guesses, then a lock twice as long, from the tenth failure.
    app.travel(16.minutes());
    try_right_code(&app, VIEWER, &secret).await.unwrap();
    fail_ten(&app, VIEWER).await;
    let second = try_right_code(&app, VIEWER, &secret).await.unwrap_err();
    assert!((1700..=1800).contains(&second), "{second}");
    assert_eq!(lockouts(&app, viewer).await, 2);

    // Past the 15-minute window the lock still holds and costs no attempts.
    app.travel(16.minutes());
    let rest = try_right_code(&app, VIEWER, &secret).await.unwrap_err();
    assert!((700..=840).contains(&rest), "{rest}");
    assert_eq!(lockouts(&app, viewer).await, 2);

    app.travel(15.minutes());
    try_right_code(&app, VIEWER, &secret).await.unwrap();
}

#[laravel::test]
async fn the_lock_is_capped_and_the_level_decays() {
    let app = demo();
    let (secret, _) = enroll(&app, &mut Browser::default(), VIEWER).await;
    let expected_locks = [900, 1800, 3600, 7200, 14_400, 14_400];
    for expected in expected_locks {
        fail_ten(&app, VIEWER).await;
        let lock = try_right_code(&app, VIEWER, &secret).await.unwrap_err();
        assert!(
            (expected - 120..=expected).contains(&lock),
            "{lock} for {expected}"
        );
        app.travel((i64::try_from(lock).unwrap() + 60).seconds());
    }
    assert_eq!(lockouts(&app, 2).await, expected_locks.len());
    // A day without a failure: back to the first level.
    app.travel(25.hours());
    fail_ten(&app, VIEWER).await;
    let lock = try_right_code(&app, VIEWER, &secret).await.unwrap_err();
    assert!((1..=900).contains(&lock), "{lock}");
    assert_eq!(lockouts(&app, 2).await, expected_locks.len() + 1);
}

#[laravel::test]
async fn spreading_failures_over_windows_still_locks() {
    let app = demo();
    let (secret, _) = enroll(&app, &mut Browser::default(), VIEWER).await;
    // Eight guesses, then two more in a new window: no success in between.
    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;
    for _ in 0..4 {
        submit(&app, &mut browser, json!({"code": "000000"})).await;
    }
    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;
    for _ in 0..4 {
        submit(&app, &mut browser, json!({"code": "000000"})).await;
    }
    app.travel(16.minutes());
    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;
    submit(&app, &mut browser, json!({"code": "000000"})).await;
    // The ninth and tenth failure of the actor: the tenth locks.
    submit(&app, &mut browser, json!({"code": "000000"})).await;
    let lock = try_right_code(&app, VIEWER, &secret).await.unwrap_err();
    assert!((800..=900).contains(&lock), "{lock}");
    assert_eq!(lockouts(&app, 2).await, 1);
}

/// D191: a successful sign-in clears the failures toward the next lockout; the lockouts
/// already served still lengthen the next one.
#[laravel::test]
async fn a_success_clears_the_failures_but_not_the_served_lockouts() {
    let app = demo();
    let (secret, _) = enroll(&app, &mut Browser::default(), VIEWER).await;
    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;
    for _ in 0..4 {
        submit(&app, &mut browser, json!({"code": "000000"})).await;
    }
    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;
    for _ in 0..4 {
        submit(&app, &mut browser, json!({"code": "000000"})).await;
    }
    try_right_code(&app, VIEWER, &secret).await.unwrap();
    // Two more failures right after the success: ten in the window, but no lock.
    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;
    submit(&app, &mut browser, json!({"code": "000000"})).await;
    submit(&app, &mut browser, json!({"code": "000000"})).await;
    app.travel(1.minutes());
    try_right_code(&app, VIEWER, &secret).await.unwrap();
    assert_eq!(lockouts(&app, 2).await, 0);
    // A served lockout survives a success: the next one is twice as long.
    fail_ten(&app, VIEWER).await;
    assert_eq!(lockouts(&app, 2).await, 1);
    app.travel(16.minutes());
    // Three failures after the lockout, then a success: they no longer count.
    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;
    for _ in 0..3 {
        submit(&app, &mut browser, json!({"code": "000000"})).await;
    }
    try_right_code(&app, VIEWER, &secret).await.unwrap();
    // Nine more do not lock; the tenth since the success does, at the second level.
    for round in [5, 4] {
        let mut browser = Browser::default();
        log_in(&app, &mut browser, VIEWER, false).await;
        for _ in 0..round {
            submit(&app, &mut browser, json!({"code": "000000"})).await;
        }
    }
    assert_eq!(lockouts(&app, 2).await, 1);
    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;
    submit(&app, &mut browser, json!({"code": "000000"})).await;
    assert_eq!(lockouts(&app, 2).await, 2);
    let second = try_right_code(&app, VIEWER, &secret).await.unwrap_err();
    assert!((1700..=1800).contains(&second), "{second}");
}

#[laravel::test]
async fn a_lock_refuses_recovery_codes_and_inertia_visits_without_spending_them() {
    let app = demo();
    let (secret, codes) = enroll(&app, &mut Browser::default(), VIEWER).await;
    fail_ten(&app, VIEWER).await;
    app.travel(16.minutes());
    fail_ten(&app, VIEWER).await;

    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;
    let answer = browser
        .send(
            json_client(app.post(xitekit_core::auth::TWO_FACTOR)).json(json!({
                "values": {"code": "", "recovery_code": codes[0]}
            })),
        )
        .await;
    answer.assert_status(429);
    let retry: u64 = answer.header("retry-after").unwrap().parse().unwrap();
    assert!((1700..=1800).contains(&retry), "{retry}");
    assert!(!signed_in(&app, &mut browser).await);

    let mut visitor = Browser::default();
    log_in(&app, &mut visitor, VIEWER, false).await;
    visitor
        .send(
            inertia(app.post(xitekit_core::auth::TWO_FACTOR)).json(json!({
                "values": {"code": code_now(&app, &secret, 1).await}
            })),
        )
        .await
        .assert_status(303);
    let page = visitor.send(inertia(app.get(CHALLENGE_PAGE))).await;
    let message = page.json()["props"]["errors"]["email"].clone();
    assert!(
        message.as_str().unwrap().starts_with("Too many"),
        "{message}"
    );

    // After the lock the same recovery code still works: the refusal did not consume it.
    app.travel(31.minutes());
    let mut browser = Browser::default();
    log_in(&app, &mut browser, VIEWER, false).await;
    let (status, _) = submit(
        &app,
        &mut browser,
        json!({"code": "", "recovery_code": codes[0]}),
    )
    .await;
    assert_eq!(status, 200);
    assert!(signed_in(&app, &mut browser).await);
}

#[laravel::test]
async fn a_password_change_lifts_the_lockout() {
    let app = demo();
    let mut owner = Browser::default();
    let (secret, _) = enroll(&app, &mut owner, VIEWER).await;
    fail_ten(&app, VIEWER).await;
    app.travel(16.minutes());
    fail_ten(&app, VIEWER).await;
    try_right_code(&app, VIEWER, &secret).await.unwrap_err();

    owner
        .send(
            json_client(app.post(xitekit_core::auth::PROFILE_PASSWORD)).json(json!({
                "values": {
                    "current_password": DEMO_PASSWORD,
                    "password": DEMO_PASSWORD,
                    "password_confirmation": DEMO_PASSWORD,
                }
            })),
        )
        .await
        .assert_ok();
    app.travel(1.minutes());
    try_right_code(&app, VIEWER, &secret).await.unwrap();
    // The escalation starts over too: the next lockout is the first level.
    fail_ten(&app, VIEWER).await;
    let lock = try_right_code(&app, VIEWER, &secret).await.unwrap_err();
    assert!((1..=900).contains(&lock), "{lock}");
}

/// D76 item 8: guests get `no-store` redirects from the two-factor pages too.
#[laravel::test]
async fn two_factor_redirects_are_not_stored() {
    let app = demo();
    for url in [SETTINGS_PAGE, crate::two_factor::CHALLENGE_PAGE] {
        let answer = inertia(app.get(url)).await;
        assert!(answer.status().is_redirection(), "{url}");
        assert_eq!(answer.header("cache-control"), Some("no-store"), "{url}");
    }
}

/// The viewer's remembered device: enrolled, signed in with the box, the device cookie.
async fn remembered_viewer(app: &Application) -> (TotpSecret, String) {
    let (secret, _) = enroll(app, &mut Browser::default(), VIEWER).await;
    let mut browser = Browser::default();
    log_in(app, &mut browser, VIEWER, false).await;
    let passed = browser
        .send(
            json_client(app.post(xitekit_core::auth::TWO_FACTOR)).json(json!({
                "values": {"code": code(&secret, 1), "remember_device": true}
            })),
        )
        .await;
    passed.assert_ok();
    let device = plain_cookie(passed, "__Host-xk_2fa_device");
    (secret, device)
}

/// Where a sign-in of `email` with the right password and `device` goes.
async fn sign_in_with_device(app: &Application, email: &str, device: &str) -> Value {
    Browser::default()
        .send(
            json_client(app.post(xitekit_core::auth::LOGIN))
                .cookie("__Host-xk_2fa_device", device)
                .json(json!({"values": {"email": email, "password": DEMO_PASSWORD}})),
        )
        .await
        .json()
}

#[laravel::test]
async fn a_device_skips_the_challenge_only_for_its_own_actor_d138() {
    let app = demo();
    let (_, device) = remembered_viewer(&app).await;
    enroll(&app, &mut Browser::default(), ADMIN).await;
    assert_eq!(
        sign_in_with_device(&app, VIEWER, &device).await,
        json!({"redirect": "/dashboard"})
    );
    // SEC-5 compensating control (D138): the viewer's cookie with the admin's password.
    assert_eq!(
        sign_in_with_device(&app, ADMIN, &device).await,
        json!({"redirect": CHALLENGE_PAGE})
    );
}

#[laravel::test]
async fn every_revocation_ends_a_remembered_device_d138() {
    for reason in [
        DeviceRevocation::PasswordChanged,
        DeviceRevocation::PasswordReplaced,
        DeviceRevocation::OtherSessionsEnded,
        DeviceRevocation::AdminReset,
    ] {
        let app = demo();
        let (_, device) = remembered_viewer(&app).await;
        assert_eq!(
            sign_in_with_device(&app, VIEWER, &device).await,
            json!({"redirect": "/dashboard"}),
            "{reason:?}"
        );
        app.scope(async || {
            let flows = laravel::container::resolve::<crate::two_factor::Flows>()
                .await
                .unwrap();
            let users = laravel::container::resolve::<crate::users::DemoUsers>()
                .await
                .unwrap();
            let viewer = laravel::auth::UserProvider::find_for_login(&*users, VIEWER)
                .await
                .unwrap()
                .unwrap();
            flows.revoke_devices(&viewer, reason).await.unwrap();
            // The device itself is gone, whatever re-enrolling does afterwards.
            assert!(
                !flows
                    .store()
                    .device_remembered(&viewer, &DeviceTokenHash::of(&device))
                    .await
                    .unwrap(),
                "{reason:?}"
            );
        })
        .await;
        if reason == DeviceRevocation::AdminReset {
            // Turned off: the actor enrolls again, and the old device still does not count.
            enroll(&app, &mut Browser::default(), VIEWER).await;
        }
        assert_eq!(
            sign_in_with_device(&app, VIEWER, &device).await,
            json!({"redirect": CHALLENGE_PAGE}),
            "{reason:?}"
        );
    }
}

//! Sign-in through an external provider (D215) end to end in the demo, with laravel-rust's
//! social fake standing in for Google: the flow record, one answer for every refusal, the
//! second step, the settings page, link and unlink.

use laravel::Application;
use laravel::auth::UserProvider as _;
use laravel::auth::social::{self, SocialFake};
use laravel::testing::{MakesHttpRequests, TestRequest, TestResponse};
use serde_json::{Value, json};
use xitekit_laravel_rust::new_browser::{BrowserCode, NewBrowser, NewBrowserAccounts};
use xitekit_laravel_rust::sign_ins::SignIns;
use xitekit_laravel_rust::social::{PROVIDER_FAILED, RefusalReason, SocialEvent};
use xitekit_laravel_rust::testing::inertia_visit;
use xitekit_laravel_rust::two_factor::{Totp, TotpSecret};

use crate::social::{SETTINGS_PAGE, Social};
use crate::tests::support;
use crate::users::{DEMO_PASSWORD, DemoUsers, User};

pub(crate) const VIEWER: &str = "viewer@example.test";
const CLIENT: &str = "demo-client.apps.example.test";
const START: &str = "/auth/google/redirect";
const CALLBACK: &str = "/auth/google/callback";
pub(crate) const ACTIONS: &str = "/_xk/profile/social";
const SUBJECT: &str = "109876543210";

fn demo() -> Application {
    crate::app_with(Some(crate::DemoOptions::default()))
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_DEBUG", "false"),
            ("GOOGLE_CLIENT_ID", CLIENT),
            ("GOOGLE_CLIENT_SECRET", "synthetic-secret"),
        ])
        .create()
}

fn unconfigured() -> Application {
    crate::app_with(Some(crate::DemoOptions::default()))
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("APP_DEBUG", "false")])
        .create()
}

#[derive(Default)]
pub(crate) struct Browser {
    history: Vec<TestResponse>,
}

impl Browser {
    pub(crate) async fn send(&mut self, request: TestRequest) -> &TestResponse {
        let request = self.history.iter().fold(request, |request, earlier| {
            request.with_cookies_from(earlier)
        });
        self.history.push(request.await);
        self.history.last().expect("just pushed")
    }
}

pub(crate) fn json_client(request: TestRequest) -> TestRequest {
    request
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
}

pub(crate) fn now() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    )
    .unwrap()
}

fn claims(subject: &str) -> Value {
    json!({
        "iss": "https://accounts.google.com",
        "aud": CLIENT,
        "sub": subject,
        "exp": now() + 3600,
        "iat": now() - 5,
        "email": "dana@example.test",
        "email_verified": true,
    })
}

async fn google(app: &Application, subject: &str, raw: Value) -> SocialFake {
    let subject = subject.to_owned();
    app.scope(async move || {
        social::fake().with(
            "google",
            social::User::fake(subject)
                .name("Dana Example")
                .verified_email("dana@example.test")
                .raw(raw),
        )
    })
    .await
}

pub(crate) async fn social_flows(app: &Application) -> laravel::container::Inject<Social> {
    app.scope(async || laravel::container::resolve::<Social>().await.unwrap())
        .await
}

async fn seed(app: &Application, user: i64, subject: &str) {
    social_flows(app)
        .await
        .accounts()
        .seed(user, "google", subject);
}

pub(crate) async fn events(app: &Application) -> Vec<(Option<i64>, SocialEvent)> {
    social_flows(app)
        .await
        .accounts()
        .events
        .read()
        .unwrap()
        .clone()
}

pub(crate) async fn log_in(app: &Application, browser: &mut Browser) {
    browser
        .send(
            json_client(app.post(xitekit_core::auth::LOGIN)).json(json!({
                "values": {"email": VIEWER, "password": DEMO_PASSWORD, "remember": false}
            })),
        )
        .await
        .assert_ok();
}

pub(crate) async fn signed_in(app: &Application, browser: &mut Browser) -> bool {
    browser
        .send(json_client(app.get("/profile")))
        .await
        .status()
        .is_success()
}

pub(crate) fn location(response: &TestResponse) -> String {
    response
        .header("location")
        .expect("a redirect")
        .trim_start_matches("http://localhost")
        .to_owned()
}

/// The callback answer headers of D215 item 5.
pub(crate) fn assert_callback(response: &TestResponse, to: &str) {
    response.assert_status(303);
    assert_eq!(location(response), to);
    response
        .assert_header("cache-control", "no-store")
        .assert_header("referrer-policy", "no-referrer");
}

/// The message under `email` on the next login page.
pub(crate) async fn login_error(app: &Application, browser: &mut Browser) -> Value {
    let page = browser.send(inertia_visit(app.get("/login"), "")).await;
    page.json()["props"]["errors"]["email"].clone()
}

fn refused() -> Value {
    json!(PROVIDER_FAILED.replace("{provider}", "Google"))
}

/// A start and a callback in `browser`; the callback's answer.
async fn round_trip<'a>(app: &Application, browser: &'a mut Browser) -> &'a TestResponse {
    let start = browser.send(app.get(START)).await;
    start.assert_status(302);
    start
        .assert_header("cache-control", "no-store")
        .assert_header("referrer-policy", "no-referrer");
    browser
        .send(app.get(format!("{CALLBACK}?code=x&state=y")))
        .await
}

#[laravel::test]
async fn the_login_page_offers_only_configured_providers() {
    let app = demo();
    let page = app.get("/login").header("X-Inertia", "true").await;
    let form = &page.json()["props"]["schema"];
    support::assert_valid("form", None, form);
    assert_eq!(
        form["providers"],
        json!([{"id": "google", "label": "Continue with Google", "href": START}])
    );

    let bare = unconfigured();
    let page = bare.get("/login").header("X-Inertia", "true").await;
    assert!(page.json()["props"]["schema"].get("providers").is_none());
    bare.get(START).await.assert_status(404);
    bare.get(CALLBACK).await.assert_status(404);
    // Not offered at all.
    app.get("/auth/github/redirect").await.assert_status(404);
}

#[laravel::test]
async fn a_linked_identity_signs_in_through_the_second_step() {
    let app = demo();
    seed(&app, 2, SUBJECT).await;
    let social = google(&app, SUBJECT, claims(SUBJECT)).await;
    let mut browser = Browser::default();
    let callback = round_trip(&app, &mut browser).await;
    callback
        .assert_header("cache-control", "no-store")
        .assert_header("referrer-policy", "no-referrer");
    assert!(callback.status().is_redirection());
    assert_eq!(location(callback), "/dashboard");
    social.assert_redirected("google");
    assert!(signed_in(&app, &mut browser).await);
    assert!(events(&app).await.contains(&(
        Some(2),
        SocialEvent::SignedIn {
            provider: "google".into()
        }
    )));
}

/// A step for the demo's accounts whose mails go nowhere.
pub(crate) fn new_browser(sign_ins: SignIns<User>) -> NewBrowser<User> {
    struct Accounts;
    impl NewBrowserAccounts<User> for Accounts {
        async fn user(&self, id: &i64) -> laravel::Result<Option<User>> {
            let users = laravel::container::resolve::<DemoUsers>().await?;
            users.find(id).await
        }

        async fn enrolled(&self, _: &User) -> laravel::Result<bool> {
            Ok(false)
        }

        async fn verified_address(&self, user: &User) -> laravel::Result<Option<String>> {
            Ok(Some(user.email.clone()))
        }

        async fn send(&self, _: BrowserCode<User>) -> laravel::Result<()> {
            Ok(())
        }
    }
    NewBrowser::new(Accounts, sign_ins, "/login", "/login/browser")
}

/// D256 item 1: a provider's yes is a first factor like a password.
#[laravel::test]
async fn a_new_browser_is_asked_for_a_code_after_the_provider_too() {
    let app = crate::app_with(Some(crate::DemoOptions {
        new_browser: true,
        ..Default::default()
    }))
    .for_testing(env!("CARGO_MANIFEST_DIR"))
    .with_envs([
        ("APP_DEBUG", "false"),
        ("GOOGLE_CLIENT_ID", CLIENT),
        ("GOOGLE_CLIENT_SECRET", "synthetic-secret"),
    ])
    .create();
    seed(&app, 2, SUBJECT).await;
    let _social = google(&app, SUBJECT, claims(SUBJECT)).await;
    let mut browser = Browser::default();
    let callback = round_trip(&app, &mut browser).await;
    assert_eq!(location(callback), "/login/browser");
    assert!(!signed_in(&app, &mut browser).await);
    let events = events(&app).await;
    let opened = SocialEvent::NewBrowserOpened {
        provider: "google".into(),
    };
    assert_eq!(events, [(Some(2), opened)]);
}

#[laravel::test]
async fn two_factor_actors_get_the_challenge() {
    let app = demo();
    seed(&app, 2, SUBJECT).await;
    let mut browser = Browser::default();
    // Enroll the viewer, then sign out.
    log_in(&app, &mut browser).await;
    let setup = browser
        .send(
            json_client(app.post("/_xk/profile/two-factor/enable"))
                .json(json!({"values": {"current_password": DEMO_PASSWORD}})),
        )
        .await
        .json();
    let secret = TotpSecret::from_base32(setup["setup"]["secret"].as_str().unwrap()).unwrap();
    let code = Totp::new().code(&secret, Totp::step_at(now()));
    browser
        .send(
            json_client(app.post("/_xk/profile/two-factor/confirm"))
                .json(json!({"values": {"code": code}})),
        )
        .await
        .assert_ok();

    let _social = google(&app, SUBJECT, claims(SUBJECT)).await;
    let mut fresh = Browser::default();
    let callback = round_trip(&app, &mut fresh).await;
    assert_callback(callback, crate::two_factor::CHALLENGE_PAGE);
    assert!(!signed_in(&app, &mut fresh).await, "not past the challenge");
    assert!(events(&app).await.contains(&(
        Some(2),
        SocialEvent::ChallengeOpened {
            provider: "google".into()
        }
    )));
}

#[laravel::test]
async fn every_refusal_answers_alike() {
    let app = demo();
    seed(&app, 2, SUBJECT).await;

    // A callback without a start (the fake would hand out the user).
    let _social = google(&app, SUBJECT, claims(SUBJECT)).await;
    let mut browser = Browser::default();
    let answer = browser.send(app.get(CALLBACK)).await;
    assert_callback(answer, "/login");
    assert_eq!(login_error(&app, &mut browser).await, refused());
    assert!(!signed_in(&app, &mut browser).await);

    // A reused record.
    let mut browser = Browser::default();
    round_trip(&app, &mut browser).await;
    // The start's cookies again: the record is gone.
    let again = app
        .get(CALLBACK)
        .with_cookies_from(&browser.history[0])
        .await;
    assert_callback(&again, "/login");
    drop(_social);

    // An unknown identity.
    let _social = google(&app, "unknown-subject", claims("unknown-subject")).await;
    let mut browser = Browser::default();
    assert_callback(round_trip(&app, &mut browser).await, "/login");
    assert_eq!(login_error(&app, &mut browser).await, refused());
    drop(_social);

    // A token for another client, an expired one, one without claims.
    for raw in [
        {
            let mut raw = claims(SUBJECT);
            raw["aud"] = json!("another-client");
            raw
        },
        {
            let mut raw = claims(SUBJECT);
            raw["exp"] = json!(now() - 3600);
            raw
        },
        Value::Null,
    ] {
        let _social = google(&app, SUBJECT, raw).await;
        let mut browser = Browser::default();
        assert_callback(round_trip(&app, &mut browser).await, "/login");
        assert_eq!(login_error(&app, &mut browser).await, refused());
        assert!(!signed_in(&app, &mut browser).await);
    }

    // Five failed callbacks of this address throttle the next one, with the same answer.
    assert!(events(&app).await.iter().any(|(_, event)| matches!(
        event,
        SocialEvent::SignInRefused {
            reason: RefusalReason::Throttled,
            ..
        }
    )));
    app.scope(async || laravel::cache::flush().await.unwrap())
        .await;

    // A blocked actor.
    social_flows(&app)
        .await
        .accounts()
        .blocked
        .write()
        .unwrap()
        .push(2);
    let _social = google(&app, SUBJECT, claims(SUBJECT)).await;
    let mut browser = Browser::default();
    assert_callback(round_trip(&app, &mut browser).await, "/login");
    assert_eq!(login_error(&app, &mut browser).await, refused());
    let refusals: Vec<RefusalReason> = events(&app)
        .await
        .into_iter()
        .filter_map(|(_, event)| match event {
            SocialEvent::SignInRefused { reason, .. } => Some(reason),
            _ => None,
        })
        .collect();
    assert!(refusals.contains(&RefusalReason::NoFlow));
    assert!(refusals.contains(&RefusalReason::Unknown));
    assert!(refusals.contains(&RefusalReason::Claims));
    assert!(refusals.contains(&RefusalReason::Inactive));
    // Nothing of the subject reaches a page.
    assert!(
        !browser
            .history
            .iter()
            .any(|answer| answer.text().contains(SUBJECT))
    );
}

#[laravel::test]
async fn a_cancel_returns_quietly() {
    let app = demo();
    let _social = app.scope(async || social::fake().denied("google")).await;
    let mut browser = Browser::default();
    assert_callback(round_trip(&app, &mut browser).await, "/login");
    assert_eq!(login_error(&app, &mut browser).await, Value::Null);
}

#[laravel::test]
async fn starts_ignore_queries_send_signed_in_actors_home_and_are_throttled() {
    let app = demo();
    let _social = google(&app, SUBJECT, claims(SUBJECT)).await;
    let inertia = app.get(START).header("X-Inertia", "true").await;
    inertia.assert_status(409);
    assert!(inertia.header("x-inertia-location").is_some());

    let mut browser = Browser::default();
    log_in(&app, &mut browser).await;
    let home = browser
        .send(app.get(format!("{START}?next=https://evil.test")))
        .await;
    home.assert_status(303);
    assert_eq!(location(home), "/dashboard");

    // A sign-in record whose callback finds an actor signed in by then.
    let mut late = Browser::default();
    late.send(app.get(START)).await.assert_status(302);
    log_in(&app, &mut late).await;
    let answer = late.send(app.get(CALLBACK)).await;
    answer.assert_status(303);

    let mut last = None;
    for _ in 0..12 {
        last = Some(app.get(START).await.status().as_u16());
    }
    assert_eq!(last, Some(429));
}

#[laravel::test]
async fn linking_needs_reauthentication_and_ends_other_sessions() {
    let app = demo();
    let _social = google(&app, SUBJECT, claims(SUBJECT)).await;
    let mut other = Browser::default();
    log_in(&app, &mut other).await;
    let mut browser = Browser::default();
    log_in(&app, &mut browser).await;

    // The settings page.
    let page = browser
        .send(inertia_visit(app.get(SETTINGS_PAGE), ""))
        .await;
    let form = page.json()["props"]["schema"].clone();
    support::assert_valid("form", None, &form);
    assert_eq!(
        form["social"]["providers"],
        json!([{"id": "google", "label": "Google", "status": "unlinked", "actions": ["link"]}])
    );

    // Plain JSON only; a provider not offered; a wrong password.
    browser
        .send(inertia_visit(app.post(format!("{ACTIONS}/link")), "").json(json!({})))
        .await
        .assert_status(400);
    browser
        .send(
            json_client(app.post(format!("{ACTIONS}/link"))).json(json!({
                "provider": "github", "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await
        .assert_status(422);
    let wrong = browser
        .send(
            json_client(app.post(format!("{ACTIONS}/link"))).json(json!({
                "provider": "google", "values": {"current_password": "Synthetic-Wrong-1"}
            })),
        )
        .await;
    wrong
        .assert_status(422)
        .assert_header("cache-control", "no-store");
    assert!(wrong.json()["errors"]["current_password"].is_array());

    // Another session's intent does not link here: this session's start is a signed-in start.
    other
        .send(
            json_client(app.post(format!("{ACTIONS}/link"))).json(json!({
                "provider": "google", "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await
        .assert_ok();
    let home = browser.send(app.get(START)).await;
    assert_eq!(location(home), "/dashboard");

    let asked = browser
        .send(
            json_client(app.post(format!("{ACTIONS}/link"))).json(json!({
                "provider": "google", "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await;
    asked.assert_ok().assert_header("cache-control", "no-store");
    let body = asked.json();
    support::assert_valid("auth", Some("socialResponse"), &body);
    assert_eq!(body, json!({"redirect": START}));

    let callback = round_trip(&app, &mut browser).await;
    assert_callback(callback, SETTINGS_PAGE);
    assert!(social_flows(&app).await.accounts().linked(2, "google"));
    let page = browser
        .send(inertia_visit(app.get(SETTINGS_PAGE), ""))
        .await;
    let page = page.json();
    assert_eq!(page["props"]["xk"]["notify"][0]["type"], json!("success"));
    assert_eq!(
        page["props"]["schema"]["social"]["providers"][0]["status"],
        json!("linked")
    );
    assert!(!page.to_string().contains(SUBJECT));
    assert!(signed_in(&app, &mut browser).await, "this session stays");
    assert!(
        !signed_in(&app, &mut other).await,
        "the other session ended"
    );

    // The same identity for another actor: taken.
    let mut admin = Browser::default();
    admin
        .send(
            json_client(app.post(xitekit_core::auth::LOGIN)).json(json!({
                "values": {"email": "admin@example.test", "password": DEMO_PASSWORD}
            })),
        )
        .await
        .assert_ok();
    admin
        .send(
            json_client(app.post(format!("{ACTIONS}/link"))).json(json!({
                "provider": "google", "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await
        .assert_ok();
    assert_callback(round_trip(&app, &mut admin).await, SETTINGS_PAGE);
    let page = admin
        .send(inertia_visit(app.get(SETTINGS_PAGE), ""))
        .await
        .json();
    assert_eq!(page["props"]["xk"]["notify"][0]["type"], json!("error"));
    assert!(!social_flows(&app).await.accounts().linked(1, "google"));
}

#[laravel::test]
async fn a_link_callback_after_sign_out_is_refused() {
    let app = demo();
    let _social = google(&app, SUBJECT, claims(SUBJECT)).await;
    let mut browser = Browser::default();
    log_in(&app, &mut browser).await;
    browser
        .send(
            json_client(app.post(format!("{ACTIONS}/link"))).json(json!({
                "provider": "google", "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await
        .assert_ok();
    browser.send(app.get(START)).await.assert_status(302);
    browser
        .send(json_client(app.post(xitekit_core::auth::LOGOUT)))
        .await;
    let answer = browser.send(app.get(CALLBACK)).await;
    answer.assert_status(303);
    assert!(!social_flows(&app).await.accounts().linked(2, "google"));
}

#[laravel::test]
async fn unlinking_ends_other_sessions() {
    let app = demo();
    seed(&app, 2, SUBJECT).await;
    let mut other = Browser::default();
    log_in(&app, &mut other).await;
    let mut browser = Browser::default();
    log_in(&app, &mut browser).await;
    let page = browser
        .send(inertia_visit(app.get(SETTINGS_PAGE), ""))
        .await;
    assert_eq!(
        page.json()["props"]["schema"]["social"]["providers"][0]["actions"],
        json!(["unlink"])
    );
    // Linking a second Google identity is not offered.
    browser
        .send(
            json_client(app.post(format!("{ACTIONS}/link"))).json(json!({
                "provider": "google", "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await
        .assert_status(403);
    let unlinked = browser
        .send(
            json_client(app.post(format!("{ACTIONS}/unlink"))).json(json!({
                "provider": "google", "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await;
    unlinked
        .assert_ok()
        .assert_header("cache-control", "no-store");
    assert_eq!(unlinked.json(), json!({"status": "unlinked"}));
    support::assert_valid("auth", Some("socialResponse"), &unlinked.json());
    assert!(!social_flows(&app).await.accounts().linked(2, "google"));
    assert!(signed_in(&app, &mut browser).await);
    assert!(!signed_in(&app, &mut other).await);
    // A second unlink is not offered.
    browser
        .send(
            json_client(app.post(format!("{ACTIONS}/unlink"))).json(json!({
                "provider": "google", "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await
        .assert_status(403);
}

async fn log_in_remembered(app: &Application, browser: &mut Browser) {
    browser
        .send(
            json_client(app.post(xitekit_core::auth::LOGIN)).json(json!({
                "values": {"email": VIEWER, "password": DEMO_PASSWORD, "remember": true}
            })),
        )
        .await
        .assert_ok();
}

async fn unlink(app: &Application, browser: &mut Browser) {
    browser
        .send(
            json_client(app.post(format!("{ACTIONS}/unlink"))).json(json!({
                "provider": "google", "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await
        .assert_ok();
}

#[laravel::test]
async fn another_devices_remember_me_does_not_survive_an_unlink() {
    let app = demo();
    seed(&app, 2, SUBJECT).await;
    let mut device = Browser::default();
    log_in_remembered(&app, &mut device).await;
    let remember_web = device.history[0]
        .cookie("remember_web")
        .expect("remember_web");
    let companion = device.history[0]
        .cookie("xk_2fa_remember")
        .expect("companion");

    let mut browser = Browser::default();
    log_in_remembered(&app, &mut browser).await;
    // A request of this session that left before the unlink answered (old cookies).
    let parallel = browser
        .history
        .iter()
        .fold(json_client(app.get("/profile")), |request, earlier| {
            request.with_cookies_from(earlier)
        });
    unlink(&app, &mut browser).await;
    assert!(signed_in(&app, &mut browser).await);
    let parallel = parallel.await;
    assert!(
        parallel.status().is_success(),
        "the acting session keeps its place"
    );

    // The other device: its session ends, and its remember-me pair alone no longer signs in.
    assert!(!signed_in(&app, &mut device).await);
    let restored = json_client(app.get("/profile"))
        .cookie("remember_web", remember_web)
        .cookie("xk_2fa_remember", companion)
        .await;
    assert!(!restored.status().is_success());
}

#[laravel::test]
async fn a_lost_generation_ends_the_sessions_that_held_it() {
    let app = demo();
    seed(&app, 2, SUBJECT).await;
    let mut browser = Browser::default();
    log_in(&app, &mut browser).await;
    unlink(&app, &mut browser).await;
    assert!(signed_in(&app, &mut browser).await);
    app.scope(async || laravel::cache::flush().await.unwrap())
        .await;
    assert!(!signed_in(&app, &mut browser).await, "fail closed");
}

#[laravel::test]
async fn forgetting_links_removes_them_and_notifies() {
    let app = demo();
    seed(&app, 2, SUBJECT).await;
    let flows = social_flows(&app).await;
    let user = app
        .scope(async || {
            laravel::container::resolve::<crate::users::DemoUsers>()
                .await
                .unwrap()
                .find(&2)
                .await
                .unwrap()
                .unwrap()
        })
        .await;
    app.scope(async || flows.forget_links(&user).await.unwrap())
        .await;
    assert!(!flows.accounts().linked(2, "google"));
    assert!(
        events(&app)
            .await
            .contains(&(Some(2), SocialEvent::LinksRemoved))
    );
}

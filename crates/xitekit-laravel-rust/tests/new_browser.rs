//! Confirmation of a new browser (D256, XIT-606): every denial the brief asks for.

mod sign_ins_app;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use laravel::testing::{MakesHttpRequests, TestRequest};
use serde_json::{Value, json};
use sign_ins_app::{App, Browser, CHROME, FIREFOX, Logs, RIGHT, World, call, minutes};
use xitekit_laravel_rust::new_browser::{NewBrowser, NewBrowserEvent};
use xitekit_laravel_rust::testing::inertia_visit;

const INVALID: &str = "This code is invalid or has expired. Ask for a new one.";

fn seconds(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

async fn session(app: &App, browser: &mut Browser) -> String {
    let id = browser.send(app.http.get("/session-id")).await.text();
    assert!(id.len() > 20);
    id
}

/// Past the first factor; the step is open.
async fn asked(app: &App, browser: &mut Browser, more: &str) {
    browser
        .send(call(app.http.post(format!("/login?as=1{more}"))))
        .await
        .assert_header("location", "/login/browser")
        .assert_header("cache-control", "no-store");
    app.assert_signed_out(browser).await;
}

/// Mails go out after the answer: how many there are once the tasks had their time.
async fn mails(app: &App) -> usize {
    tokio::time::sleep(Duration::from_millis(30)).await;
    app.world.mails().len()
}

async fn code(app: &App) -> String {
    for _ in 0..200 {
        if let Some(mail) = app.world.mails().last() {
            return mail.code.clone();
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("no mail");
}

fn entry(app: &App, values: Value) -> TestRequest {
    call(app.http.post("/_xk/auth/browser")).json(json!({"values": values}))
}

async fn enter(app: &App, browser: &mut Browser, code: &str) -> u16 {
    browser
        .send(entry(app, json!({"code": code})))
        .await
        .status()
        .as_u16()
}

async fn resend(app: &App, browser: &mut Browser) {
    browser
        .send(call(app.http.post("/_xk/auth/browser/resend")))
        .await
        .assert_ok()
        .assert_header("cache-control", "no-store")
        .assert_exact_json(json!({"status": "sent"}));
}

/// A submit of the page, as Inertia makes it.
fn visit(app: &App, body: Value) -> TestRequest {
    inertia_visit(app.http.post("/_xk/auth/browser"), "").json(body)
}

/// A wrong code of the right shape.
fn wrong(code: &str) -> String {
    format!("{:08}", (code.parse::<u32>().unwrap() + 1) % 100_000_000)
}

/// Signs in from a new browser and trusts it.
async fn trusted(app: &App, agent: &'static str) -> Browser {
    let before = app.world.mails().len();
    let mut browser = Browser::new(agent);
    asked(app, &mut browser, "").await;
    while app.world.mails().len() == before {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let code = code(app).await;
    browser
        .send(entry(app, json!({"code": code, "remember_device": true})))
        .await
        .assert_ok();
    assert!(browser.is_trusted());
    app.http.travel(seconds(61));
    browser
}

/// Whether the browser signs in without a code, from nothing but its cookies.
async fn is_known(app: &App, browser: &mut Browser) -> bool {
    let response = browser.send(call(app.http.post("/login?as=1"))).await;
    response.header("location") == Some("/home")
}

async fn pass(app: &App, id: i64) -> String {
    let step = app.http.resolve::<NewBrowser<sign_ins_app::User>>().await;
    let user = app.user(id);
    app.http
        .scope(async || step.issue_pass(&user).await.unwrap().code().to_owned())
        .await
}

// ---------------------------------------------------------------------------------------------
// The step
// ---------------------------------------------------------------------------------------------

#[laravel::test]
async fn off_there_is_no_step() {
    let app = App::remembering().await;
    let browser = app.sign_in(1, CHROME).await;
    assert!(!browser.is_trusted());
    assert_eq!(mails(&app).await, 0);
}

#[laravel::test]
async fn a_mailed_code_signs_in() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    browser.open(&app, "/home").await.assert_status(401);
    asked(&app, &mut browser, "&remember=1").await;
    let form = browser.open(&app, "/login/browser").await.json();
    assert_eq!(form["preset"], "auth.browser");
    assert_eq!(form["values"], json!({"code": "", "remember_device": true}));
    assert!(!form.to_string().contains("example.test"));
    assert!(browser.token().is_none(), "no token before the code");
    let code = code(&app).await;
    let mail = &app.world.mails()[0];
    assert_eq!(mail.to, "user1@example.test");
    assert_eq!(mail.browser.as_deref(), Some("Chrome"));
    browser
        .send(entry(&app, json!({"code": code, "remember_device": false})))
        .await
        .assert_ok()
        .assert_header("cache-control", "no-store");
    app.assert_signed_in_as(&mut browser, 1).await;
    assert!(browser.token().is_some(), "the tick waited for the code");
    assert!(!browser.is_trusted());
    let told = app.world.told();
    assert_eq!(told, [NewBrowserEvent::Asked, NewBrowserEvent::Confirmed]);
}

#[laravel::test]
async fn the_step_works_without_two_factor() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    browser
        .send(call(app.http.post("/plain/login")))
        .await
        .assert_header("location", "/login/browser");
    app.assert_signed_out(&mut browser).await;
    let code = code(&app).await;
    browser
        .send(call(app.http.post("/plain/browser")).json(json!({"values": {"code": code}})))
        .await
        .assert_header("location", "/home");
    app.assert_signed_in_as(&mut browser, 1).await;
    assert!(browser.token().is_some());
}

#[laravel::test]
async fn the_session_id_changes_twice() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    browser.send(call(app.http.post("/note"))).await.assert_ok();
    let first = session(&app, &mut browser).await;
    asked(&app, &mut browser, "").await;
    let second = session(&app, &mut browser).await;
    let code = code(&app).await;
    assert_eq!(enter(&app, &mut browser, &code).await, 200);
    let third = session(&app, &mut browser).await;
    assert!(first != second && second != third && first != third);
}

#[laravel::test]
async fn without_an_attempt_everything_leads_to_the_login_page() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    browser
        .open(&app, "/login/browser")
        .await
        .assert_status(303)
        .assert_header("location", "/login");
    assert_eq!(enter(&app, &mut browser, "12345678").await, 422);
    browser
        .send(call(app.http.post("/_xk/auth/browser/resend")))
        .await
        .assert_status(409)
        .assert_header("cache-control", "no-store");
    browser
        .send(visit(&app, json!({"code": "12345678"})))
        .await
        .assert_status(303)
        .assert_header("location", "/login");
    asked(&app, &mut browser, "").await;
    browser
        .send(call(app.http.post("/_xk/auth/browser/resend")).header("X-Inertia", "true"))
        .await
        .assert_status(400);
}

#[laravel::test]
async fn an_inertia_submit_goes_back_to_the_page_with_the_message() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "").await;
    browser
        .send(visit(&app, json!({"code": "12345678x"})))
        .await
        .assert_status(303)
        .assert_header("location", "/login/browser");
}

// ---------------------------------------------------------------------------------------------
// The code
// ---------------------------------------------------------------------------------------------

#[laravel::test]
async fn a_code_belongs_to_its_attempt_and_works_once() {
    let app = App::asking().await;
    let (mut one, mut two) = (Browser::new(CHROME), Browser::new(FIREFOX));
    asked(&app, &mut one, "").await;
    let first = code(&app).await;
    app.http.travel(seconds(61));
    asked(&app, &mut two, "").await;
    assert_eq!(mails(&app).await, 2);
    assert_eq!(enter(&app, &mut two, &first).await, 422);
    // Of another actor.
    let mut other = Browser::new(CHROME);
    other.send(call(app.http.post("/login?as=2"))).await;
    assert_eq!(enter(&app, &mut other, &first).await, 422);

    let mut copy = one.copy();
    assert_eq!(enter(&app, &mut one, &first).await, 200);
    assert_eq!(enter(&app, &mut copy, &first).await, 422);
    app.assert_signed_out(&mut copy).await;
    app.assert_signed_in_as(&mut one, 1).await;
}

#[laravel::test]
async fn a_code_ends_after_ten_minutes_and_an_attempt_after_fifteen() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "").await;
    let old = code(&app).await;
    app.http.travel(seconds(601));
    browser
        .send(entry(&app, json!({"code": old})))
        .await
        .assert_status(422)
        .assert_header("cache-control", "no-store")
        .assert_json_path("errors.code.0", INVALID);
    resend(&app, &mut browser).await;
    assert_eq!(mails(&app).await, 2);
    let new = code(&app).await;
    app.http.travel(seconds(300));
    assert_eq!(enter(&app, &mut browser, &new).await, 422);
    app.assert_signed_out(&mut browser).await;
    browser
        .open(&app, "/login/browser")
        .await
        .assert_header("location", "/login");
}

#[laravel::test]
async fn a_new_code_replaces_the_old_only_when_it_goes_out() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "").await;
    let first = code(&app).await;
    resend(&app, &mut browser).await;
    assert_eq!(mails(&app).await, 1, "one in a minute");
    let mut other = browser.copy();
    app.http.travel(seconds(61));
    resend(&app, &mut browser).await;
    assert_eq!(mails(&app).await, 2);
    assert_eq!(enter(&app, &mut browser, &first).await, 422);
    let second = code(&app).await;
    resend(&app, &mut browser).await;
    assert_eq!(mails(&app).await, 2);
    assert_eq!(enter(&app, &mut other, &second).await, 200);
}

#[laravel::test]
async fn the_fifth_wrong_code_ends_the_attempt() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "").await;
    let right = code(&app).await;
    for _ in 0..5 {
        assert_eq!(enter(&app, &mut browser, &wrong(&right)).await, 422);
    }
    assert_eq!(enter(&app, &mut browser, &right).await, 422);
    app.assert_signed_out(&mut browser).await;
    browser
        .open(&app, "/login/browser")
        .await
        .assert_status(303)
        .assert_header("location", "/login");
}

#[laravel::test]
async fn parallel_wrong_codes_each_count_and_parallel_right_ones_sign_in_once() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "").await;
    let right = code(&app).await;
    let bad = wrong(&right);
    let mut copies: Vec<Browser> = (0..4).map(|_| browser.copy()).collect();
    let [a, b, c, d] = &mut copies[..] else {
        unreachable!()
    };
    tokio::join!(
        enter(&app, a, &bad),
        enter(&app, b, &bad),
        enter(&app, c, &bad),
        enter(&app, d, &bad),
    );
    assert_eq!(enter(&app, &mut browser, &bad).await, 422);
    assert_eq!(enter(&app, &mut browser, &right).await, 422);

    app.http.travel(seconds(61));
    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "").await;
    assert_eq!(mails(&app).await, 2);
    let right = code(&app).await;
    let mut copies: Vec<Browser> = (0..3).map(|_| browser.copy()).collect();
    let [a, b, c] = &mut copies[..] else {
        unreachable!()
    };
    let (a, b, c) = tokio::join!(
        enter(&app, a, &right),
        enter(&app, b, &right),
        enter(&app, c, &right),
    );
    assert_eq!([a, b, c].iter().filter(|status| **status == 200).count(), 1);
    assert!(!app.world.told().contains(&NewBrowserEvent::LockedOut));
}

// ---------------------------------------------------------------------------------------------
// Limits and the lock
// ---------------------------------------------------------------------------------------------

#[laravel::test]
async fn mails_have_limits_over_all_attempts() {
    let app = App::asking().await;
    let (mut one, mut two) = (Browser::new(CHROME), Browser::new(FIREFOX));
    asked(&app, &mut one, "").await;
    assert_eq!(mails(&app).await, 1);
    asked(&app, &mut two, "").await;
    assert_eq!(mails(&app).await, 1, "a first mail within the minute");
    // Three more for one attempt.
    for sent in [2, 3, 4, 4] {
        app.http.travel(seconds(61));
        resend(&app, &mut one).await;
        assert_eq!(mails(&app).await, sent);
    }
    // Ten in an hour.
    for sent in 5..=12 {
        app.http.travel(seconds(61));
        asked(&app, &mut Browser::new(CHROME), "").await;
        assert_eq!(mails(&app).await, sent.min(10));
    }
    app.http.travel(minutes(61));
    asked(&app, &mut Browser::new(CHROME), "").await;
    assert_eq!(mails(&app).await, 11);
}

async fn reset_completed(app: &App) {
    let step = app.http.resolve::<NewBrowser<sign_ins_app::User>>().await;
    let user = app.user(1);
    app.http
        .scope(async || step.reset_completed(&user).await.unwrap())
        .await;
}

/// Ten wrong codes, over two attempts.
async fn lock(app: &App) {
    for _ in 0..2 {
        let mut thief = Browser::new(FIREFOX);
        asked(app, &mut thief, "").await;
        for _ in 0..5 {
            assert_eq!(enter(app, &mut thief, "00000001").await, 422);
        }
    }
    assert!(app.world.told().contains(&NewBrowserEvent::LockedOut));
}

#[laravel::test]
async fn a_locked_actor_sees_the_same_page_and_gets_no_mail() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "").await;
    let right = code(&app).await;
    let open = browser.open(&app, "/login/browser").await.json();
    lock(&app).await;
    app.http.travel(seconds(61));
    for _ in 0..6 {
        let answer = browser.send(entry(&app, json!({"code": right}))).await;
        answer.assert_status(429);
        assert!(answer.header("retry-after").is_some());
    }
    resend(&app, &mut browser).await;
    let mut new = Browser::new(CHROME);
    asked(&app, &mut new, "").await;
    assert_eq!(mails(&app).await, 1);
    assert_eq!(new.open(&app, "/login/browser").await.json(), open);
    browser
        .send(visit(&app, json!({"code": right})))
        .await
        .assert_status(303)
        .assert_header("location", "/login/browser");
    // Nothing of that counted: without the lock the attempt has its tries and its code.
    reset_completed(&app).await;
    assert_eq!(enter(&app, &mut browser, &right).await, 200);
}

#[laravel::test]
async fn only_a_completed_reset_lifts_the_lock_and_the_limits() {
    let app = App::asking().await;
    for sent in 1..=10 {
        asked(&app, &mut Browser::new(CHROME), "").await;
        assert_eq!(mails(&app).await, sent);
        app.http.travel(seconds(61));
    }
    lock(&app).await;
    asked(&app, &mut Browser::new(CHROME), "").await;
    assert_eq!(mails(&app).await, 10);
    reset_completed(&app).await;
    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "").await;
    assert_eq!(mails(&app).await, 11);
    let code = code(&app).await;
    assert_eq!(enter(&app, &mut browser, &code).await, 200);
}

// ---------------------------------------------------------------------------------------------
// Who is asked
// ---------------------------------------------------------------------------------------------

#[laravel::test]
async fn a_wrong_password_and_an_unknown_account_get_no_mail() {
    let app = App::asking().await;
    let mut trusting = trusted(&app, CHROME).await;
    let sent = mails(&app).await;
    let mut bodies = Vec::new();
    for query in ["1.wrong", "99.wrong"] {
        for browser in [&mut Browser::new(CHROME), &mut trusting] {
            browser.only_trusted();
            let answer = browser
                .send(call(app.http.post(format!("/password-login?{query}"))))
                .await;
            answer.assert_status(422);
            bodies.push(answer.json());
        }
    }
    assert!(bodies.windows(2).all(|pair| pair[0] == pair[1]));
    assert_eq!(mails(&app).await, sent);
    let mut right = Browser::new(CHROME);
    right
        .send(call(app.http.post(format!("/password-login?1.{RIGHT}"))))
        .await
        .assert_header("location", "/login/browser");
}

#[laravel::test]
async fn an_actor_with_two_factor_gets_the_app_code_and_no_mail() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    browser
        .send(call(app.http.post("/login?as=3")))
        .await
        .assert_header("location", "/two-factor");
    assert_eq!(mails(&app).await, 0);
    browser
        .open(&app, "/login/browser")
        .await
        .assert_header("location", "/login");
}

#[laravel::test]
async fn trust_by_mail_never_skips_the_second_factor() {
    let app = App::asking().await;
    let mut browser = trusted(&app, CHROME).await;
    app.world.second_factor(true);
    browser.only_trusted();
    browser
        .send(call(app.http.post("/login?as=1")))
        .await
        .assert_header("location", "/two-factor");
    // And is over when it is turned off again.
    app.world.second_factor(false);
    browser.only_trusted();
    assert!(!is_known(&app, &mut browser).await);
}

#[laravel::test]
async fn a_phone_code_is_not_asked_again() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    browser
        .send(call(app.http.post("/phone-login")))
        .await
        .assert_header("location", "/home");
    assert_eq!(mails(&app).await, 0);
}

#[laravel::test]
async fn without_a_verified_address() {
    let app = App::asking().await;
    app.world.unverified.store(true, Ordering::SeqCst);
    let _ = app.sign_in(1, CHROME).await;
    assert_eq!(app.world.told(), [NewBrowserEvent::NotAsked]);

    let world = Arc::new(World::default());
    world.refuses.store(true, Ordering::SeqCst);
    world.unverified.store(true, Ordering::SeqCst);
    let app = App::asking_in(&world).await;
    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "").await;
    resend(&app, &mut browser).await;
    assert_eq!(mails(&app).await, 0);
    assert_eq!(app.world.told(), [NewBrowserEvent::Refused]);
    let pass = pass(&app, 1).await;
    assert_eq!(enter(&app, &mut browser, &pass).await, 200);
    app.assert_signed_in_as(&mut browser, 1).await;
}

#[laravel::test]
async fn an_attempt_ends_with_the_password_a_block_and_two_factor() {
    for how in ["password", "block", "factor"] {
        let app = App::asking().await;
        let mut browser = Browser::new(CHROME);
        asked(&app, &mut browser, "").await;
        let code = code(&app).await;
        match how {
            "password" => app.set_password(1, "another password").await,
            "block" => app.world.block(),
            _ => app.world.second_factor(true),
        }
        assert_eq!(enter(&app, &mut browser, &code).await, 422, "{how}");
        app.assert_signed_out(&mut browser).await;
    }
}

#[laravel::test]
async fn another_actors_sign_in_ends_the_attempt_and_the_same_ones_goes_on() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "").await;
    let first = code(&app).await;
    for _ in 0..3 {
        assert_eq!(enter(&app, &mut browser, &wrong(&first)).await, 422);
    }
    app.http.travel(seconds(61));
    // The same attempt: no new mail, no new tries.
    asked(&app, &mut browser, "").await;
    assert_eq!(mails(&app).await, 1);
    let mut copy = browser.copy();
    browser.send(call(app.http.post("/login?as=2"))).await;
    assert_eq!(enter(&app, &mut browser, &first).await, 422);
    assert_eq!(enter(&app, &mut copy, &first).await, 422);
}

#[laravel::test]
async fn a_remembered_browser_does_not_return_while_the_step_is_open() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "&remember=1").await;
    let first = code(&app).await;
    assert_eq!(enter(&app, &mut browser, &first).await, 200);
    browser.close_it();
    app.http.travel(seconds(61));
    let before = mails(&app).await;
    // The first actor's browser is a new one for the second.
    browser
        .send(call(app.http.post("/login?as=2")))
        .await
        .assert_header("location", "/login/browser");
    assert_eq!(mails(&app).await, before + 1);
    assert_eq!(app.world.mails()[before].to, "user2@example.test");
    browser.open(&app, "/home").await.assert_status(401);
}

// ---------------------------------------------------------------------------------------------
// Known browsers
// ---------------------------------------------------------------------------------------------

#[laravel::test]
async fn a_trusted_and_a_remembered_browser_are_not_asked() {
    let app = App::asking().await;
    let mut browser = trusted(&app, CHROME).await;
    browser.only_trusted();
    assert!(is_known(&app, &mut browser).await);
    app.http.travel(minutes(30 * 24 * 60));
    browser.only_trusted();
    assert!(!is_known(&app, &mut browser).await);

    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "&remember=1").await;
    let first = code(&app).await;
    assert_eq!(enter(&app, &mut browser, &first).await, 200);
    browser.close_it();
    let token = browser.token();
    let mut old = browser.copy();
    assert!(is_known(&app, &mut browser).await);
    assert_ne!(browser.token(), token);
    // The token that sign-in ended.
    assert!(!is_known(&app, &mut old).await);
}

#[laravel::test]
async fn a_replaced_secret_of_a_remembered_browser_is_reuse_here_too() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "&remember=1").await;
    let first = code(&app).await;
    assert_eq!(enter(&app, &mut browser, &first).await, 200);
    browser.close_it();
    let mut copy = browser.copy();
    browser.open(&app, "/home").await.assert_ok();
    app.http.travel(seconds(61));
    assert!(!is_known(&app, &mut copy).await);
    assert_eq!(app.world.reused(), 1);
    app.assert_signed_out(&mut browser).await;
}

#[laravel::test]
async fn another_actor_is_asked_in_a_trusted_browser() {
    let app = App::asking().await;
    let mut browser = trusted(&app, CHROME).await;
    browser.only_trusted();
    browser
        .send(call(app.http.post("/login?as=2")))
        .await
        .assert_header("location", "/login/browser");
    // Their token does not take the first one's place.
    browser.only_trusted();
    assert!(is_known(&app, &mut browser).await);
}

#[laravel::test]
async fn trust_ends_with_the_password_a_block_a_provider_and_its_item() {
    for how in ["password", "block", "provider"] {
        let app = App::asking().await;
        let mut browser = trusted(&app, CHROME).await;
        match how {
            "password" => app.set_password(1, "another password").await,
            "block" => {
                app.http.post("/end-every").await.assert_ok();
            }
            _ => {
                browser
                    .send(call(app.http.post("/end-other-sessions")))
                    .await
                    .assert_ok();
            }
        }
        browser.only_trusted();
        assert!(!is_known(&app, &mut browser).await, "{how}");
    }

    let right = json!({"values": {"current_password": RIGHT}});
    // `end` takes the trust of that browser, `end-others` of all but this one.
    for others in [false, true] {
        let app = App::asking().await;
        let mut away = trusted(&app, FIREFOX).await;
        let mut mine = trusted(&app, CHROME).await;
        let mut path = "end-others".to_owned();
        if !others {
            let items = app.page(&mut mine).await["sessions"]["items"].clone();
            path = format!("{}/end", items[1]["id"].as_str().unwrap());
        }
        mine.send(call(app.http.post(format!("/_xk/profile/sessions/{path}"))).json(right.clone()))
            .await
            .assert_ok();
        away.only_trusted();
        assert!(!is_known(&app, &mut away).await);
        mine.only_trusted();
        assert!(is_known(&app, &mut mine).await);
    }
}

#[laravel::test]
async fn ending_a_sign_in_by_phone_code_ends_the_trust_of_its_browser() {
    for path in ["/phone-login", "/plain/phone-login"] {
        let app = App::asking().await;
        let mut away = trusted(&app, FIREFOX).await;
        away.only_trusted();
        away.send(call(app.http.post(path)))
            .await
            .assert_header("location", "/home");
        let mut mine = trusted(&app, CHROME).await;
        let items = app.page(&mut mine).await["sessions"]["items"].clone();
        // Its latest sign-in, by the phone code.
        let id = items[1]["id"].as_str().unwrap();
        mine.send(
            call(app.http.post(format!("/_xk/profile/sessions/{id}/end")))
                .json(json!({"values": {"current_password": RIGHT}})),
        )
        .await
        .assert_ok();
        away.only_trusted();
        assert!(!is_known(&app, &mut away).await);
        assert!(!away.is_trusted(), "a token that is over is taken out");
    }
}

#[laravel::test]
async fn a_block_ends_the_attempt_also_when_it_is_lifted_at_once() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "").await;
    let code = code(&app).await;
    app.http.post("/end-every").await.assert_ok();
    assert_eq!(enter(&app, &mut browser, &code).await, 422);
    asked(&app, &mut browser, "").await;
    assert_eq!(
        browser.open(&app, "/login/browser").await.json()["preset"],
        "auth.browser"
    );
}

#[laravel::test]
async fn a_second_right_password_keeps_the_wanted_page() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    browser.send(call(app.http.post("/want"))).await;
    asked(&app, &mut browser, "").await;
    asked(&app, &mut browser, "").await;
    let code = code(&app).await;
    browser
        .send(entry(&app, json!({"code": code})))
        .await
        .assert_json_path("redirect", "/wanted");
}

// ---------------------------------------------------------------------------------------------
// Mail and the operator
// ---------------------------------------------------------------------------------------------

#[laravel::test]
async fn no_mail_lets_nobody_in_and_nothing_is_logged() {
    let logs = Logs::default();
    let _guard = tracing::subscriber::set_default(logs.clone());
    let app = App::asking().await;
    app.world.mail_fails.store(true, Ordering::SeqCst);
    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "").await;
    mails(&app).await;
    assert!(app.world.told().contains(&NewBrowserEvent::MailFailed));
    app.assert_signed_out(&mut browser).await;
    app.world.mail_fails.store(false, Ordering::SeqCst);
    app.http.travel(seconds(61));
    resend(&app, &mut browser).await;
    let code = code(&app).await;
    let pass = pass(&app, 1).await;
    assert_eq!(enter(&app, &mut browser, &code).await, 200);
    let logs = logs.0.lock().unwrap().clone();
    assert!(logs.contains("was not sent") && logs.contains("made a pass"));
    for secret in [code.as_str(), pass.as_str(), "user1@example.test"] {
        assert!(!logs.contains(secret));
    }
}

#[laravel::test]
async fn a_mail_that_fails_does_not_replace_the_code() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "").await;
    let first = code(&app).await;
    app.world.mail_fails.store(true, Ordering::SeqCst);
    app.http.travel(seconds(61));
    resend(&app, &mut browser).await;
    assert_eq!(mails(&app).await, 1);
    // Nor do two failures in a row.
    app.http.travel(seconds(61));
    resend(&app, &mut browser).await;
    assert_eq!(mails(&app).await, 1);
    assert_eq!(enter(&app, &mut browser, &first).await, 200);
}

#[laravel::test]
async fn after_a_failed_first_mail_the_next_right_password_sends_one() {
    let app = App::asking().await;
    app.world.mail_fails.store(true, Ordering::SeqCst);
    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "").await;
    assert_eq!(mails(&app).await, 0);
    app.world.mail_fails.store(false, Ordering::SeqCst);
    app.http.travel(seconds(61));
    asked(&app, &mut browser, "").await;
    assert_eq!(mails(&app).await, 1);
}

#[laravel::test]
async fn the_operators_pass_opens_a_locked_actor_once() {
    let app = App::asking().await;
    lock(&app).await;
    let pass = pass(&app, 1).await;
    // Whoever has the password locks them again at once.
    app.http.travel(seconds(61));
    lock(&app).await;
    // Ten wrong long entries do not end it, and lock nobody.
    for _ in 0..2 {
        let mut thief = Browser::new(FIREFOX);
        asked(&app, &mut thief, "").await;
        for _ in 0..5 {
            assert_eq!(enter(&app, &mut thief, "aaaaa-bbbbb-ccc").await, 422);
        }
        assert_eq!(enter(&app, &mut thief, &pass).await, 422, "no attempt left");
    }
    // The pass alone is nothing.
    assert_eq!(enter(&app, &mut Browser::new(CHROME), &pass).await, 422);
    // Nor is it for another actor.
    let mut other = Browser::new(CHROME);
    other.send(call(app.http.post("/login?as=2"))).await;
    assert_eq!(enter(&app, &mut other, &pass).await, 422);

    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "&remember=1").await;
    let mut second = Browser::new(CHROME);
    asked(&app, &mut second, "").await;
    browser
        .send(entry(&app, json!({"code": pass, "remember_device": true})))
        .await
        .assert_ok();
    app.assert_signed_in_as(&mut browser, 1).await;
    assert!(!browser.is_trusted() && browser.token().is_none());
    assert_eq!(enter(&app, &mut second, &pass).await, 422);
}

#[laravel::test]
async fn an_entry_answers_alike_with_and_without_a_live_pass() {
    let app = App::asking().await;
    let mut browser = Browser::new(CHROME);
    asked(&app, &mut browser, "").await;
    let without = browser
        .send(entry(&app, json!({"code": "aaaaa-bbbbb-ccc"})))
        .await
        .json();
    let _ = pass(&app, 1).await;
    let with = browser
        .send(entry(&app, json!({"code": "aaaaa-bbbbb-ccc"})))
        .await
        .json();
    assert_eq!(with, without);
}

#[laravel::test]
async fn a_pass_ends_with_time_the_password_a_block_and_two_factor() {
    for how in ["time", "password", "block", "factor", "nothing"] {
        let app = App::asking().await;
        let pass = pass(&app, 1).await;
        match how {
            "time" => {
                app.http.travel(minutes(16));
            }
            "password" => app.set_password(1, "another password").await,
            "block" => {
                app.http.post("/end-every").await.assert_ok();
            }
            "factor" => {
                app.world.second_factor(true);
                Browser::new(CHROME)
                    .send(call(app.http.post("/login?as=1")))
                    .await;
                app.world.second_factor(false);
            }
            _ => {}
        }
        let mut browser = Browser::new(CHROME);
        asked(&app, &mut browser, "").await;
        let expected = if how == "nothing" { 200 } else { 422 };
        assert_eq!(enter(&app, &mut browser, &pass).await, expected, "{how}");
    }
    let app = App::asking().await;
    let step = app.http.resolve::<NewBrowser<sign_ins_app::User>>().await;
    let user = app.user(3);
    app.http
        .scope(async || assert!(step.issue_pass(&user).await.is_err()))
        .await;
}

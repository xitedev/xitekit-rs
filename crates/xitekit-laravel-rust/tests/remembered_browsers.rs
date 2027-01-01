//! A remembered browser (D255, XIT-603): what it opens, what ends it, and that a copy shows.

mod sign_ins_app;

use std::sync::Arc;
use std::time::Duration;

use laravel::testing::{MakesHttpRequests, TestRequest};
use serde_json::{Value, json};
use sign_ins_app::{
    App, Browser, CHROME, FIREFOX, Logs, NEW, RIGHT, TestStore, World, call, minutes,
};
use xitekit_laravel_rust::sign_ins::MemorySignIns;

const SESSIONS: &str = "/_xk/profile/sessions";
const DAY: u64 = 24 * 60;

fn seconds(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

async fn remembered(app: &App, id: i64) -> Browser {
    app.sign_in_with(id, CHROME, "&remember=1").await
}

fn items(state: &Value) -> Vec<Value> {
    state["sessions"]["items"]
        .as_array()
        .expect("items")
        .clone()
}

/// The browser comes back with its cookie alone.
async fn comes_back(app: &App, browser: &mut Browser) {
    browser.close_it();
    browser.open(app, "/home").await.assert_ok();
    assert!(browser.token().is_some());
}

/// The browser does not come back and has no cookie any more.
async fn is_forgotten(app: &App, browser: &mut Browser) {
    browser.close_it();
    browser.open(app, "/home").await.assert_status(401);
    assert_eq!(browser.token(), None);
}

async fn end(app: &App, browser: &mut Browser, path: &str, values: Value) -> u16 {
    browser
        .send(call(app.http.post(format!("{SESSIONS}/{path}"))).json(json!({"values": values})))
        .await
        .status()
        .as_u16()
}

// ---------------------------------------------------------------------------------------------
// The token
// ---------------------------------------------------------------------------------------------

#[laravel::test]
async fn without_the_tick_or_the_feature_there_is_no_token() {
    let app = App::remembering().await;
    let plain = app.sign_in(1, CHROME).await;
    assert_eq!(plain.token(), None);
    let token = remembered(&app, 1).await.token().unwrap();
    assert!(token.0.starts_with("__Host-xk_browser_"), "{}", token.0);

    let off = App::new().await;
    let mut browser = Browser::new(CHROME);
    browser.set_token(token);
    browser.open(&off, "/home").await.assert_status(401);
}

#[laravel::test]
async fn the_cookie_is_bound_to_the_host_and_hidden_from_scripts() {
    let app = App::remembering().await;
    let answer = app.http.post("/login?as=1&remember=1").await;
    let cookie = answer
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|cookie| cookie.to_str().ok())
        .find(|cookie| cookie.contains("xk_browser"))
        .unwrap()
        .to_lowercase();
    for part in ["; secure", "; httponly", "; samesite=lax", "; path=/"] {
        assert!(cookie.contains(part), "{part}: {cookie}");
    }
    assert!(!cookie.contains("domain"));
    assert!(cookie.contains("max-age=2592000") || cookie.contains("max-age=2591999"));
}

#[laravel::test]
async fn the_secret_is_in_no_store_and_no_list() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    let state = app.page(&mut browser).await;
    let (_, value) = browser.token().unwrap();
    let (name, secret) = value.split_once('.').unwrap();
    assert!(name.len() >= 22 && secret.len() >= 43);
    assert!(!app.world.dump().contains(secret));
    let text = state.to_string();
    assert!(!text.contains(secret) && !text.contains(name));
    // The record is encrypted; inside it there are only hashes.
    for _ in 0..2 {
        let token = browser.token().unwrap().1;
        let secret = token.split_once('.').unwrap().1;
        let record = app
            .http
            .scope(async || laravel::crypt::decrypt_string(&app.world.record(name)).unwrap())
            .await;
        let record: Value = serde_json::from_str(&record).unwrap();
        assert!(record["secret"].as_str().unwrap().len() >= 64);
        assert!(!record.to_string().contains(secret));
        comes_back(&app, &mut browser).await;
        let next = browser.token().unwrap().1;
        assert!(!record.to_string().contains(next.split_once('.').unwrap().1));
    }
    let item = &items(&state)[0];
    assert!(item["rememberedUntil"].as_str().unwrap().ends_with('Z'));
    // One that is not remembered says nothing.
    let mut plain = app.sign_in(2, CHROME).await;
    assert!(
        items(&app.page(&mut plain).await)[0]
            .get("rememberedUntil")
            .is_none()
    );
}

#[laravel::test]
async fn there_is_no_token_before_the_second_factor() {
    let app = App::remembering().await;
    let mut browser = Browser::new(CHROME);
    browser
        .send(call(app.http.post("/login?as=3&remember=1")))
        .await
        .assert_header("location", "/two-factor");
    assert_eq!(browser.token(), None);
    app.challenge(&mut browser).await;
    assert!(browser.token().is_some());
    comes_back(&app, &mut browser).await;
}

#[laravel::test]
async fn nobody_has_more_than_twenty() {
    let app = App::remembering().await;
    let mut first = remembered(&app, 1).await;
    for _ in 0..19 {
        app.http.travel(seconds(1));
        remembered(&app, 1).await;
    }
    comes_back(&app, &mut first).await;
    remembered(&app, 1).await;
    is_forgotten(&app, &mut first).await;
}

#[laravel::test]
async fn without_https_nothing_starts() {
    let world = Arc::new(World::default());
    world.remember_for(30);
    let envs = [
        ("SESSION_DRIVER", "memory"),
        ("APP_URL", "http://acme.example.test"),
    ];
    let store = MemorySignIns::default();
    let app = App::on(&world, store, &envs).await;
    app.http.get("/login").await.assert_status(500);
}

#[laravel::test]
async fn a_hard_idle_limit_needs_an_idle_window() {
    let world = Arc::new(World::default());
    world.without_an_idle_window();
    let envs = [("SESSION_DRIVER", "memory")];
    for (forgets, status) in [(false, 200), (true, 500)] {
        world.remember_for(30);
        world.idle_forgets(forgets);
        let app = App::on(&world, MemorySignIns::default(), &envs).await;
        app.http.get("/login").await.assert_status(status);
    }
}

#[laravel::test]
async fn a_token_of_another_kind_of_account_opens_nothing() {
    let world = Arc::new(World::default());
    world.remember_for(30);
    // One store for both kinds, whose ids are equal.
    let key = format!("base64:{}YWE=", "YWFh".repeat(10));
    let envs = [("SESSION_DRIVER", "memory"), ("APP_KEY", key.as_str())];
    let users = App::on(&world, TestStore(Arc::clone(&world)), &envs).await;
    world.another_kind();
    let clients = App::on(&world, TestStore(Arc::clone(&world)), &envs).await;
    // User 4 has no password, so the digest of the password is the same for both.
    for id in [1, 4] {
        let user = remembered(&users, id).await.token().unwrap();
        let client = remembered(&clients, id).await.token().unwrap();
        assert_ne!(user.0, client.0);
        let mut browser = Browser::new(CHROME);
        browser.set_token(user.clone());
        browser.open(&clients, "/home").await.assert_status(401);
        browser.set_token((client.0, user.1.clone()));
        browser.open(&clients, "/home").await.assert_status(401);
        // Nor does a sign-out there end anything of the other kind.
        browser.send(clients.http.post("/logout")).await;
        let mut browser = Browser::new(CHROME);
        browser.set_token(user);
        comes_back(&users, &mut browser).await;
        assert_eq!(world.reused(), 0);
    }
}

#[laravel::test]
async fn no_log_line_has_a_token() {
    let app = App::remembering().await;
    let logs = Logs::default();
    let _guard = tracing::subscriber::set_default(logs.clone());
    let mut browser = remembered(&app, 1).await;
    browser.close_it();
    let mut old = browser.copy();
    let mut tokens = vec![browser.token().unwrap().1];
    comes_back(&app, &mut browser).await;
    tokens.push(browser.token().unwrap().1);
    for op in ["browser", "swap"] {
        app.world.fail(op);
        browser.close_it();
        browser.open(&app, "/home").await.assert_status(500);
    }
    app.world.fail("browser");
    browser.send(app.http.post("/logout")).await;
    app.world.fail("");
    app.http.travel(seconds(61));
    is_forgotten(&app, &mut old).await;
    let logged = logs.0.lock().unwrap().clone();
    assert!(logged.contains("replaced secret"), "{logged}");
    assert!(logged.contains("could not end"), "{logged}");
    for token in &tokens {
        let (name, secret) = token.split_once('.').unwrap();
        assert!(!logged.contains(name) && !logged.contains(secret));
    }
}

// ---------------------------------------------------------------------------------------------
// The return
// ---------------------------------------------------------------------------------------------

#[laravel::test]
async fn a_return_is_a_new_empty_session_of_the_same_item() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    let before = items(&app.page(&mut browser).await)[0].clone();
    let first = browser.token().unwrap();
    app.http.travel(minutes(DAY));
    browser.close_it();
    browser.send(call(app.http.post("/note"))).await.assert_ok();
    let guest = browser.copy();
    let answer = browser.open(&app, "/note").await;
    // Of what the guest session held only the locale is left.
    answer.assert_exact_json(json!([null, "uk"]));
    assert!(
        answer.headers()["cache-control"]
            .to_str()
            .unwrap()
            .contains("no-store")
    );
    assert_ne!(browser.token().unwrap(), first);
    let after = items(&app.page(&mut browser).await);
    assert_eq!(after.len(), 1);
    for key in ["id", "signedInAt", "rememberedUntil"] {
        assert_eq!(after[0][key], before[key], "{key}");
    }
    // The guest's session id opens nothing.
    let mut guest = guest;
    guest.set_token((first.0, "x".to_owned()));
    app.assert_signed_out(&mut guest).await;
}

#[laravel::test]
async fn only_a_page_visit_returns() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    browser.close_it();
    let token = browser.token();
    let get = |path: &str| {
        app.http
            .get(path)
            .header("Accept", "text/html")
            .header("Sec-Fetch-Mode", "navigate")
            .header("Sec-Fetch-Dest", "document")
    };
    let inertia = || {
        app.http
            .get("/home")
            .header("X-Inertia", "true")
            .header("X-Requested-With", "XMLHttpRequest")
            .header("Sec-Fetch-Site", "same-origin")
    };
    let refused: Vec<(&str, TestRequest)> = vec![
        ("a plain call", call(app.http.get("/home"))),
        (
            "a call for JSON",
            app.http.get("/home").header("Accept", "application/json"),
        ),
        ("a write", app.http.post("/echo")),
        ("a poll", get("/_xk/charts/sales")),
        ("an emailed link", get("/reset-password/abc")),
        ("a prefetch", get("/home").header("Purpose", "prefetch")),
        (
            "a prerender",
            get("/home").header("Sec-Purpose", "prefetch;prerender"),
        ),
        (
            "a partial reload",
            inertia()
                .header("X-Inertia-Partial-Component", "Home")
                .header("X-Inertia-Partial-Data", "rows"),
        ),
        (
            "a frame",
            app.http
                .get("/home")
                .header("Accept", "text/html")
                .header("Sec-Fetch-Mode", "navigate")
                .header("Sec-Fetch-Dest", "iframe"),
        ),
        (
            "an image",
            app.http
                .get("/home")
                .header("Sec-Fetch-Mode", "no-cors")
                .header("Sec-Fetch-Dest", "image"),
        ),
    ];
    for (what, request) in refused {
        browser.send(request).await;
        assert_eq!(browser.token(), token, "{what}");
        app.assert_signed_out(&mut browser).await;
        browser.close_it();
    }
    browser.open(&app, "/home").await.assert_ok();
    assert_ne!(browser.token(), token);
}

#[laravel::test]
async fn a_pending_second_factor_is_not_passed_by_a_return() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    browser.close_it();
    let token = browser.token();
    browser
        .send(call(app.http.post("/login?as=3")))
        .await
        .assert_header("location", "/two-factor");
    browser.open(&app, "/two-factor").await.assert_ok();
    browser.open(&app, "/home").await.assert_status(401);
    assert_eq!(browser.token(), token);
}

#[laravel::test]
async fn a_return_on_the_login_page_goes_on() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    browser.close_it();
    browser
        .open(&app, "/login")
        .await
        .assert_status(302)
        .assert_header("location", "/home");
    app.assert_signed_in(&mut browser).await;
    // After the idle end: to the page that was asked for.
    app.http.travel(minutes(31));
    browser
        .open(&app, "/note")
        .await
        .assert_redirect()
        .assert_header("location", "/login");
    let location = browser.open(&app, "/login").await.header("location");
    assert!(location.is_some_and(|page| page.ends_with("/note")));
    app.assert_signed_in(&mut browser).await;
}

#[laravel::test]
async fn unknown_and_malformed_cookies_are_taken_away() {
    let app = App::remembering().await;
    let (name, value) = remembered(&app, 1).await.token().unwrap();
    for other in [
        "x".to_owned(),
        value.replace('.', ""),
        format!("{}.{}", "A".repeat(24), "B".repeat(43)),
        format!("{value}.more"),
    ] {
        let mut browser = Browser::new(CHROME);
        browser.set_token((name.clone(), other));
        is_forgotten(&app, &mut browser).await;
    }
    assert_eq!(app.world.reused(), 0);
}

#[laravel::test]
async fn it_ends_when_it_said_however_often_it_returned() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    for _ in 0..29 {
        app.http.travel(minutes(DAY));
        comes_back(&app, &mut browser).await;
    }
    app.http.travel(minutes(DAY + 1));
    is_forgotten(&app, &mut browser).await;
}

#[laravel::test]
async fn a_sign_in_it_came_back_with_ends_with_it() {
    let app = App::remembering_with(1, false).await;
    let mut browser = remembered(&app, 1).await;
    app.http.travel(minutes(DAY - 10));
    comes_back(&app, &mut browser).await;
    app.assert_signed_in(&mut browser).await;
    app.http.travel(minutes(11));
    app.assert_signed_out(&mut browser).await;
    is_forgotten(&app, &mut browser).await;
}

#[laravel::test]
async fn a_store_that_fails_lets_nobody_in_and_takes_nothing() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    browser.close_it();
    let token = browser.token();
    for op in ["browser", "swap", "create"] {
        app.world.fail(op);
        browser.open(&app, "/home").await.assert_status(500);
        assert_eq!(browser.token(), token, "{op}");
        app.world.fail("");
        app.assert_signed_out(&mut browser).await;
        browser.close_it();
    }
    // Also when it took a while to mend: the secret it has is still the right one.
    app.http.travel(seconds(61));
    comes_back(&app, &mut browser).await;
    assert_eq!(app.world.reused(), 0);
    // A return that fails ends no live sign-in, and the next one does.
    let mut live = browser.copy();
    browser.close_it();
    for op in ["swap", "create", "create"] {
        app.world.fail(op);
        browser.open(&app, "/home").await.assert_status(500);
        app.world.fail("");
        app.assert_signed_in(&mut live).await;
        app.http.travel(seconds(61));
    }
    assert_eq!(items(&app.page(&mut live).await).len(), 1);
    comes_back(&app, &mut browser).await;
    app.assert_signed_out(&mut live).await;
    assert_eq!(items(&app.page(&mut browser).await).len(), 1);
}

#[laravel::test]
async fn a_return_that_fails_beside_another_changes_nothing_for_it() {
    let app = App::remembering().await;
    let mut fails = remembered(&app, 1).await;
    fails.close_it();
    let (mut joins, mut thief) = (fails.copy(), fails.copy());
    app.world.pause_the_return();
    tokio::join!(
        async {
            fails.open(&app, "/home").await.assert_status(500);
        },
        async {
            app.world.started.notified().await;
            joins.open(&app, "/home").await.assert_ok();
            app.world.fail("create");
            app.world.release.notify_one();
        },
    );
    app.world.fail("");
    app.http.travel(seconds(61));
    comes_back(&app, &mut joins).await;
    assert_eq!(app.world.reused(), 0);
    // The one that went well counts: the secret before is over.
    is_forgotten(&app, &mut thief).await;
    assert_eq!(app.world.reused(), 1);
    app.assert_signed_out(&mut joins).await;
}

// ---------------------------------------------------------------------------------------------
// Rotation and reuse
// ---------------------------------------------------------------------------------------------

#[laravel::test]
async fn the_secret_before_works_for_a_minute_in_the_same_sign_in() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    browser.close_it();
    let mut late = browser.copy();
    let mut later = browser.copy();
    browser.open(&app, "/home").await.assert_ok();
    app.http.travel(seconds(59));
    late.open(&app, "/home").await.assert_ok();
    assert_eq!(late.token(), browser.token());
    app.assert_signed_in(&mut browser).await;
    assert_eq!(items(&app.page(&mut late).await).len(), 1);

    app.http.travel(seconds(2));
    later.open(&app, "/home").await.assert_status(401);
    assert_eq!(later.token(), None);
    assert_eq!(app.world.reused(), 1);
    app.assert_signed_out(&mut browser).await;
    app.assert_signed_out(&mut late).await;
    is_forgotten(&app, &mut browser).await;
}

#[laravel::test]
async fn two_generations_old_is_reuse_at_once() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    browser.close_it();
    let mut old = browser.copy();
    comes_back(&app, &mut browser).await;
    comes_back(&app, &mut browser).await;
    is_forgotten(&app, &mut old).await;
    assert_eq!(app.world.reused(), 1);
    is_forgotten(&app, &mut browser).await;
}

#[laravel::test]
async fn a_wrong_secret_under_a_known_name_is_reuse() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    let (name, value) = browser.token().unwrap();
    let mut thief = Browser::new(FIREFOX);
    thief.set_token((
        name,
        format!("{}.{}", value.split_once('.').unwrap().0, "B".repeat(43)),
    ));
    is_forgotten(&app, &mut thief).await;
    assert_eq!(app.world.reused(), 1);
    app.assert_signed_out(&mut browser).await;
}

#[laravel::test]
async fn parallel_returns_make_one_sign_in() {
    let app = App::remembering().await;
    let mut one = remembered(&app, 1).await;
    one.close_it();
    let (mut two, mut three) = (one.copy(), one.copy());
    // Two read the same record, and one of them is too late to replace it.
    app.world.meet_in_the_store(2);
    tokio::join!(
        async {
            one.open(&app, "/home").await.assert_ok();
        },
        async {
            two.open(&app, "/home").await.assert_ok();
        },
        async {
            three.open(&app, "/home").await.assert_ok();
        },
    );
    assert_eq!(one.token(), two.token());
    assert_eq!(one.token(), three.token());
    let mut ids = Vec::new();
    for browser in [&mut one, &mut two, &mut three] {
        let secrets = browser
            .send(call(app.http.get("/session-secrets")))
            .await
            .json();
        ids.push(secrets);
    }
    assert!(ids[0][0] != ids[1][0] && ids[1][0] != ids[2][0]);
    assert!(ids[0][1] == ids[1][1] && ids[1][1] == ids[2][1]);
    assert_eq!(items(&app.page(&mut one).await).len(), 1);
    assert_eq!(app.world.reused(), 0);
}

#[laravel::test]
async fn a_copy_shows_at_the_owners_next_visit() {
    let app = App::remembering().await;
    let mut owner = remembered(&app, 1).await;
    let mut thief = owner.copy();
    thief.close_it();
    thief.open(&app, "/home").await.assert_ok();
    app.http.travel(seconds(61));
    // The thief's return ended the owner's session, and left the cookie that will show it.
    app.assert_signed_out(&mut owner).await;
    assert!(owner.token().is_some());
    owner.open(&app, "/home").await.assert_status(401);
    assert_eq!(app.world.reused(), 1);
    assert_eq!(owner.token(), None);
    app.assert_signed_out(&mut thief).await;
    is_forgotten(&app, &mut thief).await;
}

// ---------------------------------------------------------------------------------------------
// Its end
// ---------------------------------------------------------------------------------------------

#[laravel::test]
async fn a_sign_out_forgets_the_browser() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    let mut copy = browser.copy();
    browser
        .send(call(app.http.post("/logout")))
        .await
        .assert_ok();
    assert_eq!(browser.token(), None);
    is_forgotten(&app, &mut copy).await;
    assert_eq!(app.world.reused(), 0);
}

#[laravel::test]
async fn a_sign_out_works_without_a_session_and_with_a_stale_token() {
    for stale in [false, true] {
        let app = App::remembering().await;
        let mut browser = remembered(&app, 1).await;
        browser.close_it();
        let mut copy = browser.copy();
        let mut request = app.http.post("/logout");
        if stale {
            request = request.header("X-CSRF-TOKEN", "stale");
        }
        browser.send(request).await;
        assert_eq!(browser.token(), None);
        is_forgotten(&app, &mut copy).await;
        assert_eq!(app.world.reused(), 0);
    }
}

#[laravel::test]
async fn a_strangers_sign_out_changes_nothing() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    browser.close_it();
    let token = browser.token();
    for request in [
        app.http.get("/logout"),
        app.http
            .post("/logout")
            .header("Sec-Fetch-Site", "cross-site"),
        app.http
            .post("/logout")
            .header("Origin", "https://other.example.test"),
        app.http.post("/echo"),
    ] {
        browser.send(request).await;
        assert_eq!(browser.token(), token);
    }
    comes_back(&app, &mut browser).await;
}

#[laravel::test]
async fn a_sign_out_with_an_old_secret_is_reuse() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    browser.close_it();
    let mut old = browser.copy();
    browser.open(&app, "/home").await.assert_ok();
    app.http.travel(seconds(61));
    old.send(app.http.post("/logout")).await;
    assert_eq!(old.token(), None);
    assert_eq!(app.world.reused(), 1);
    app.assert_signed_out(&mut browser).await;
}

#[laravel::test]
async fn a_sign_out_with_a_wrong_secret_is_reuse() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    let mut other = remembered(&app, 2).await;
    let (name, value) = browser.token().unwrap();
    let secret = other.token().unwrap().1;
    // The name of one actor with the secret of another.
    let mixed = format!(
        "{}.{}",
        value.split_once('.').unwrap().0,
        secret.split_once('.').unwrap().1
    );
    let mut thief = Browser::new(FIREFOX);
    thief.set_token((name, mixed));
    thief.send(app.http.post("/logout")).await;
    assert_eq!(thief.token(), None);
    assert_eq!(app.world.reused(), 1);
    app.assert_signed_out(&mut browser).await;
    app.assert_signed_in(&mut other).await;
    comes_back(&app, &mut other).await;
}

#[laravel::test]
async fn a_sign_out_takes_the_cookie_also_when_the_store_is_silent() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    browser.close_it();
    app.world.fail("browser");
    browser.send(app.http.post("/logout")).await;
    assert_eq!(browser.token(), None);
}

#[laravel::test]
async fn the_next_sign_in_ends_the_token_with_and_without_the_tick() {
    for (more, kept) in [("", false), ("&remember=1", true)] {
        let app = App::remembering().await;
        let mut browser = remembered(&app, 1).await;
        let mut old = browser.copy();
        browser.close_it();
        browser
            .send(call(app.http.post(format!("/login?as=2{more}"))))
            .await
            .assert_header("location", "/home");
        assert_eq!(browser.token().is_some(), kept);
        is_forgotten(&app, &mut old).await;
        app.assert_signed_in_as(&mut browser, 2).await;
        assert_eq!(items(&app.page(&mut browser).await).len(), 1);
        assert_eq!(app.world.reused(), 0);
    }
}

#[laravel::test]
async fn a_sign_in_over_an_old_secret_is_reuse() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    browser.close_it();
    let mut old = browser.copy();
    browser.open(&app, "/home").await.assert_ok();
    app.http.travel(seconds(61));
    old.send(call(app.http.post("/login?as=1&remember=1")))
        .await;
    assert_eq!(app.world.reused(), 1);
    app.assert_signed_out(&mut browser).await;
    comes_back(&app, &mut old).await;
}

#[laravel::test]
async fn a_new_password_keeps_only_the_browser_that_made_it() {
    let app = App::remembering().await;
    let mut mine = remembered(&app, 1).await;
    let mut live = remembered(&app, 1).await;
    let mut away = remembered(&app, 1).await;
    away.close_it();
    mine.send(call(app.http.post("/password")).json(json!({"new": NEW})))
        .await
        .assert_ok();
    assert_eq!(app.world.ended(), [(1, true, 2)]);
    is_forgotten(&app, &mut live).await;
    is_forgotten(&app, &mut away).await;
    comes_back(&app, &mut mine).await;
    // By another application, such as a reset there.
    app.set_password(1, RIGHT).await;
    is_forgotten(&app, &mut mine).await;
}

#[laravel::test]
async fn a_blocked_actor_does_not_return() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    app.world.block();
    is_forgotten(&app, &mut browser).await;

    let app = App::remembering().await;
    let mut live = remembered(&app, 1).await;
    let mut away = remembered(&app, 1).await;
    app.http.post("/end-every").await.assert_ok();
    app.assert_signed_out(&mut live).await;
    is_forgotten(&app, &mut live).await;
    is_forgotten(&app, &mut away).await;
}

#[laravel::test]
async fn another_second_factor_ends_it() {
    // Turned on or off where the registry does not see it.
    for (id, on) in [(1, true), (3, false)] {
        let app = App::remembering().await;
        let mut browser = remembered(&app, id).await;
        app.assert_signed_in(&mut browser).await;
        app.world.second_factor(on);
        browser.close_it();
        browser.open(&app, "/home").await;
        app.assert_signed_out(&mut browser).await;
        is_forgotten(&app, &mut browser).await;

        // The return is on a page that redirects before the guard.
        let app = App::remembering().await;
        let mut browser = remembered(&app, id).await;
        app.assert_signed_in(&mut browser).await;
        app.world.second_factor(on);
        browser.close_it();
        browser.open(&app, "/login").await;
        app.assert_signed_out(&mut browser).await;
        is_forgotten(&app, &mut browser).await;
    }
    // While the browser is signed in.
    let app = App::remembering().await;
    let mut browser = remembered(&app, 3).await;
    app.assert_signed_in(&mut browser).await;
    app.world.second_factor(false);
    app.assert_signed_in(&mut browser).await;
    is_forgotten(&app, &mut browser).await;
    // Reset and set up again, by an administrator.
    for live in [true, false] {
        let app = App::remembering().await;
        let mut browser = remembered(&app, 3).await;
        app.assert_signed_in(&mut browser).await;
        app.world.reset_the_factor();
        if live {
            app.assert_signed_out(&mut browser).await;
        } else {
            browser.close_it();
            browser.open(&app, "/home").await;
            app.assert_signed_out(&mut browser).await;
        }
        is_forgotten(&app, &mut browser).await;
    }
    // Turned off in this browser.
    let app = App::remembering().await;
    let mut mine = remembered(&app, 3).await;
    let mut other = remembered(&app, 3).await;
    let code = app.totp_code().await;
    mine.send(
        call(app.http.post("/two-factor/disable"))
            .json(json!({"values": {"current_password": RIGHT, "code": code}})),
    )
    .await
    .assert_ok();
    app.assert_signed_in(&mut mine).await;
    is_forgotten(&app, &mut mine).await;
    is_forgotten(&app, &mut other).await;
}

#[laravel::test]
async fn other_flows_that_end_the_other_sessions_forget_every_browser() {
    let app = App::remembering().await;
    let mut mine = remembered(&app, 1).await;
    let mut away = remembered(&app, 1).await;
    mine.send(call(app.http.post("/end-other-sessions")))
        .await
        .assert_ok();
    app.assert_signed_in(&mut mine).await;
    is_forgotten(&app, &mut mine).await;
    is_forgotten(&app, &mut away).await;
}

#[laravel::test]
async fn the_list_ends_a_browser_that_is_away() {
    let app = App::remembering().await;
    let mut mine = app.sign_in(1, FIREFOX).await;
    let mut away = remembered(&app, 1).await;
    for live in [true, false] {
        if !live {
            app.http.travel(minutes(20));
            app.assert_signed_in(&mut mine).await;
            app.http.travel(minutes(20));
        }
        let listed = items(&app.page(&mut mine).await);
        assert_eq!(listed.len(), 2, "{listed:?}");
        assert!(listed[1]["rememberedUntil"].is_string());
        assert_eq!(listed[1]["actions"], json!(["end"]));
    }
    let id = items(&app.page(&mut mine).await)[1]["id"].clone();
    let path = format!("{}/end", id.as_str().unwrap());
    let wrong = json!({"current_password": "wrong"});
    assert_eq!(end(&app, &mut mine, &path, wrong).await, 422);
    let mut thief = app.sign_in(2, FIREFOX).await;
    let right = json!({"current_password": RIGHT});
    assert_eq!(end(&app, &mut thief, &path, right.clone()).await, 404);
    comes_back(&app, &mut away).await;
    assert_eq!(end(&app, &mut mine, &path, right.clone()).await, 200);
    app.assert_signed_out(&mut away).await;
    is_forgotten(&app, &mut away).await;
    assert_eq!(end(&app, &mut mine, &path, right).await, 404);
}

#[laravel::test]
async fn end_others_keeps_only_this_browser() {
    let app = App::remembering().await;
    let mut mine = remembered(&app, 1).await;
    let mut live = remembered(&app, 1).await;
    let mut away = remembered(&app, 1).await;
    away.close_it();
    let right = json!({"current_password": RIGHT});
    assert_eq!(end(&app, &mut mine, "end-others", right).await, 200);
    assert_eq!(app.world.ended(), [(1, true, 2)]);
    is_forgotten(&app, &mut live).await;
    is_forgotten(&app, &mut away).await;
    comes_back(&app, &mut mine).await;
}

/// Each end comes while a return has replaced the secret and not signed in yet.
#[laravel::test]
async fn an_end_wins_over_a_return_that_is_running() {
    for how in [
        "end",
        "end-others",
        "sign-out",
        "block",
        "provider",
        "blocked",
    ] {
        let app = App::remembering().await;
        let mut mine = app.sign_in(1, FIREFOX).await;
        let mut away = remembered(&app, 1).await;
        let mut same = away.copy();
        let id = items(&app.page(&mut mine).await)[1]["id"].clone();
        away.close_it();
        app.world.pause_the_return();
        let right = json!({"current_password": RIGHT});
        tokio::join!(
            async {
                away.open(&app, "/home").await.assert_status(401);
            },
            async {
                app.world.started.notified().await;
                match how {
                    "end" => {
                        let path = format!("{}/end", id.as_str().unwrap());
                        assert_eq!(end(&app, &mut mine, &path, right).await, 200);
                    }
                    "end-others" => {
                        assert_eq!(end(&app, &mut mine, "end-others", right).await, 200);
                    }
                    "sign-out" => {
                        same.close_it();
                        same.send(app.http.post("/logout")).await;
                    }
                    "block" => {
                        app.http.post("/end-every").await.assert_ok();
                    }
                    "provider" => {
                        mine.send(call(app.http.post("/end-other-sessions")))
                            .await
                            .assert_ok();
                    }
                    _ => app.world.block(),
                }
                app.world.release.notify_one();
            },
        );
        app.assert_signed_out(&mut away).await;
        assert_eq!(away.token(), None, "{how}");
        is_forgotten(&app, &mut same).await;
    }
}

#[laravel::test]
async fn an_idle_end_forgets_it_only_when_asked() {
    for forgets in [false, true] {
        let app = App::remembering_with(30, forgets).await;
        let mut browser = remembered(&app, 1).await;
        let warned = browser.send(call(app.http.get("/session-settings"))).await;
        warned.assert_exact_json(json!(forgets));
        app.http.travel(minutes(31));
        browser
            .open(&app, "/home")
            .await
            .assert_redirect()
            .assert_header("location", "/login");
        assert_eq!(browser.token().is_some(), !forgets);
        if !forgets {
            comes_back(&app, &mut browser).await;
        }
        // Without its session, which would have said that it is over.
        let mut browser = remembered(&app, 1).await;
        app.http.travel(minutes(33));
        if forgets {
            let mut mine = app.sign_in(1, FIREFOX).await;
            assert_eq!(items(&app.page(&mut mine).await).len(), 1);
            is_forgotten(&app, &mut browser).await;
        } else {
            comes_back(&app, &mut browser).await;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Not a proof
// ---------------------------------------------------------------------------------------------

#[laravel::test]
async fn a_return_proves_nothing() {
    let app = App::remembering().await;
    // User 4 has neither password nor second factor: a fresh sign-in is the proof.
    let mut browser = remembered(&app, 4).await;
    assert_eq!(end(&app, &mut browser, "end-others", json!({})).await, 200);
    comes_back(&app, &mut browser).await;
    assert_eq!(end(&app, &mut browser, "end-others", json!({})).await, 422);
    // The password and the code are asked for as before.
    for id in [1, 3] {
        let mut browser = remembered(&app, id).await;
        comes_back(&app, &mut browser).await;
        assert_eq!(end(&app, &mut browser, "end-others", json!({})).await, 422);
    }
}

#[laravel::test]
async fn a_return_has_not_confirmed_the_password() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    for status in [200, 423] {
        if status == 200 {
            browser
                .send(
                    call(app.http.post("/_xk/auth/confirm-password"))
                        .json(json!({"password": RIGHT})),
                )
                .await
                .assert_status(204);
        } else {
            comes_back(&app, &mut browser).await;
        }
        browser
            .send(call(app.http.post("/confirmed")))
            .await
            .assert_status(status);
    }
}

#[laravel::test]
async fn a_return_is_no_new_counter_of_wrong_passwords() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    let wrong = json!({"current_password": "wrong"});
    for _ in 0..5 {
        assert_eq!(
            end(&app, &mut browser, "end-others", wrong.clone()).await,
            422
        );
        comes_back(&app, &mut browser).await;
    }
    assert_eq!(end(&app, &mut browser, "end-others", wrong).await, 429);
}

#[laravel::test]
async fn a_sign_in_still_asks_for_the_second_factor() {
    let app = App::remembering().await;
    let mut browser = Browser::new(CHROME);
    browser
        .send(call(app.http.post("/login?as=3&remember=1")))
        .await;
    let code = app.totp_code().await;
    browser
        .send(call(app.http.post("/challenge")).json(json!({"values": {"code": code}})))
        .await
        .assert_header("location", "/home");
    comes_back(&app, &mut browser).await;
    browser
        .send(call(app.http.post("/login?as=3&remember=1")))
        .await
        .assert_header("location", "/two-factor");
}

#[laravel::test]
async fn an_impersonation_ends_no_token_and_a_return_is_the_impersonator() {
    for flush in ["", "?flush"] {
        let app = App::remembering().await;
        let mut browser = remembered(&app, 1).await;
        let token = browser.token();
        browser
            .send(call(app.http.post(format!("/impersonate{flush}"))))
            .await
            .assert_ok();
        app.assert_signed_in_as(&mut browser, 2).await;
        browser
            .send(call(app.http.post(format!("/leave{flush}"))))
            .await
            .assert_ok();
        assert_eq!(browser.token(), token);
        assert_eq!(items(&app.page(&mut browser).await).len(), 1);
        browser
            .send(call(app.http.post("/impersonate")))
            .await
            .assert_ok();
        comes_back(&app, &mut browser).await;
        app.assert_signed_in_as(&mut browser, 1).await;
    }
}

#[laravel::test]
async fn the_frameworks_remember_me_is_neither_given_nor_taken() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    assert!(!browser.has("remember_web"));
    // Code of the application asks for it all the same.
    let mut other = Browser::new(FIREFOX);
    other
        .send(call(app.http.post("/framework-login")))
        .await
        .assert_ok();
    assert!(!other.has("remember_web"));
    app.assert_signed_in(&mut browser).await;
}

/// The return went well, only the store was not told: the next request tells it.
#[laravel::test]
async fn a_return_that_was_not_confirmed_is_at_the_next_request() {
    let app = App::remembering().await;
    let mut browser = remembered(&app, 1).await;
    browser.close_it();
    let mut thief = browser.copy();
    app.world.fail("second swap");
    browser.open(&app, "/home").await.assert_ok();
    app.world.fail("");
    app.assert_signed_in(&mut browser).await;
    app.http.travel(seconds(61));
    is_forgotten(&app, &mut thief).await;
    assert_eq!(app.world.reused(), 1);
}

#[laravel::test]
async fn a_sign_in_within_a_session_that_came_back_stands_alone() {
    for more in ["", "&remember=1"] {
        let app = App::remembering_with(1, false).await;
        let mut browser = remembered(&app, 1).await;
        app.http.travel(minutes(DAY - 10));
        comes_back(&app, &mut browser).await;
        browser
            .send(call(app.http.post(format!("/login?as=1{more}"))))
            .await
            .assert_header("location", "/home");
        assert_eq!(browser.token().is_some(), !more.is_empty());
        app.assert_signed_in(&mut browser).await;
        // Past the end of the token it had.
        app.http.travel(minutes(11));
        app.assert_signed_in(&mut browser).await;
        assert_eq!(items(&app.page(&mut browser).await).len(), 1);
    }
}

#[laravel::test]
async fn a_browser_remembered_after_another_second_factor_stays() {
    let app = App::remembering().await;
    let mut old = remembered(&app, 3).await;
    let mut away = remembered(&app, 3).await;
    app.assert_signed_in(&mut old).await;
    app.assert_signed_in(&mut away).await;
    app.world.second_factor(false);
    let mut new = Browser::new(FIREFOX);
    new.send(call(app.http.post("/login?as=3&remember=1")))
        .await
        .assert_header("location", "/home");
    app.assert_signed_in(&mut new).await;
    app.assert_signed_in(&mut old).await;
    assert_eq!(app.world.ended(), [(3, true, 1)]);
    app.assert_signed_out(&mut away).await;
    app.assert_signed_in(&mut new).await;
    comes_back(&app, &mut new).await;
    is_forgotten(&app, &mut old).await;
}

#[laravel::test]
async fn an_impersonation_is_no_idle_time() {
    let app = App::remembering_with(30, true).await;
    let mut browser = remembered(&app, 1).await;
    browser
        .send(call(app.http.post("/impersonate")))
        .await
        .assert_ok();
    for _ in 0..3 {
        app.http.travel(minutes(20));
        app.assert_signed_in_as(&mut browser, 2).await;
    }
    let mut mine = app.sign_in(1, FIREFOX).await;
    assert_eq!(items(&app.page(&mut mine).await).len(), 2);
    app.assert_signed_in_as(&mut browser, 2).await;
}

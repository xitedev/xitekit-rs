//! The registry of sign-ins in Redis (D254, XIT-600), beside sessions in the same Redis, with
//! two servers of one application. Needs a scratch server: `XK_TEST_REDIS_URL`, such as
//! `redis://127.0.0.1:6399`; without it these tests do nothing.

mod sign_ins_app;

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use laravel::redis::Commands;
use laravel::testing::MakesHttpRequests;
use serde_json::{Value, json};
use sign_ins_app::{App, Browser, CHROME, FIREFOX, RIGHT, World, call, minutes};
use xitekit_laravel_rust::sign_ins::RedisSignIns;

/// Two servers over one Redis, one set of users and one cache prefix.
async fn servers() -> Option<(App, App, String)> {
    servers_with(false).await
}

/// The second server has a new application key already, and the first one's as a previous key.
async fn servers_with(rotated: bool) -> Option<(App, App, String)> {
    servers_of(Arc::new(World::default()), rotated).await
}

async fn servers_of(world: Arc<World>, rotated: bool) -> Option<(App, App, String)> {
    let Ok(url) = std::env::var("XK_TEST_REDIS_URL") else {
        eprintln!("skipped: XK_TEST_REDIS_URL is not set");
        return None;
    };
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let prefix = format!("xk-test-{nanos}-{:?}:", std::thread::current().id());
    // Both servers of an application have its key: here 32 times the letter a.
    let key = format!("base64:{}YWE=", "YWFh".repeat(10));
    let envs = [
        ("APP_KEY", key.as_str()),
        ("SESSION_DRIVER", "redis"),
        ("CACHE_STORE", "redis"),
        ("REDIS_URL", url.as_str()),
        ("CACHE_PREFIX", prefix.as_str()),
    ];
    let one = App::on(&world, RedisSignIns, &envs).await;
    let new = format!("base64:{}YmI=", "YmJi".repeat(10));
    let mut envs = envs.to_vec();
    if rotated {
        envs[0] = ("APP_KEY", new.as_str());
        envs.push(("APP_PREVIOUS_KEYS", key.as_str()));
    }
    let two = App::on(&world, RedisSignIns, &envs).await;
    Some((one, two, prefix))
}

fn others(state: &Value) -> Vec<String> {
    state["sessions"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .skip(1)
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect()
}

async fn end(app: &App, browser: &mut Browser, path: &str) {
    browser
        .send(
            call(app.http.post(format!("/_xk/profile/sessions/{path}")))
                .json(json!({"values": {"current_password": RIGHT}})),
        )
        .await
        .assert_ok()
        .assert_exact_json(json!({"status": "ended"}));
}

/// Every key of this test, with its time to live in milliseconds as the client words it.
async fn keys(app: &App, prefix: &str) -> Vec<(String, String)> {
    app.http
        .scope(async || {
            let mut redis = laravel::redis::default_connection().unwrap();
            let names: Vec<String> = redis.keys(format!("*{prefix}*")).await.unwrap();
            let mut keys = Vec::new();
            for name in names {
                let ttl = format!("{:?}", redis.pttl(&name).await.unwrap());
                keys.push((name, ttl));
            }
            keys
        })
        .await
}

#[laravel::test]
async fn a_sign_in_ended_on_one_server_is_over_on_the_other() {
    let Some((one, two, prefix)) = servers().await else {
        return;
    };
    let mut mine = one.sign_in(1, CHROME).await;
    let mut other = two.sign_in(1, FIREFOX).await;
    let mut third = two.sign_in(1, FIREFOX).await;
    let mut theirs = two.sign_in(2, CHROME).await;
    two.assert_signed_in(&mut mine).await;

    let listed = others(&one.page(&mut mine).await);
    assert_eq!(listed.len(), 2);
    end(&one, &mut mine, &format!("{}/end", listed[0])).await;
    assert_eq!(others(&two.page(&mut mine).await), listed[1..]);
    end(&two, &mut mine, "end-others").await;
    for app in [&one, &two] {
        app.assert_signed_out(&mut other).await;
        app.assert_signed_out(&mut third).await;
        app.assert_signed_in(&mut mine).await;
        app.assert_signed_in(&mut theirs).await;
    }

    // Everything of the registry expires by itself.
    let keys = keys(&one, &prefix).await;
    assert!(
        keys.iter()
            .any(|(name, _)| name.contains("xk-sign-in:entry:"))
    );
    assert!(keys.iter().any(|(name, _)| name.contains("xk-sign-in:of:")));
    for (name, ttl) in &keys {
        if name.contains("xk-sign-in:") {
            assert!(ttl.starts_with("IntegerReply"), "a key that never expires");
        }
    }
}

#[laravel::test]
async fn a_session_from_before_the_registry_is_taken_in_and_ended() {
    let Some((one, two, _)) = servers().await else {
        return;
    };
    one.world.registry(false);
    let mut old = one.sign_in(1, FIREFOX).await;
    let mut unseen = one.sign_in(1, FIREFOX).await;
    one.world.registry(true);
    let mut mine = one.sign_in(1, CHROME).await;
    let (mut a, mut b) = (old.copy(), old.copy());
    tokio::join!(one.assert_signed_in(&mut a), two.assert_signed_in(&mut b));
    assert_eq!(others(&one.page(&mut mine).await).len(), 1);
    end(&one, &mut mine, "end-others").await;
    two.assert_signed_out(&mut old).await;
    two.assert_signed_out(&mut unseen).await;
    two.assert_signed_in(&mut mine).await;
}

#[laravel::test]
async fn a_running_request_does_not_write_an_ended_entry_again() {
    let Some((one, two, _)) = servers().await else {
        return;
    };
    let mut mine = one.sign_in(1, CHROME).await;
    let mut other = two.sign_in(1, FIREFOX).await;
    one.http.travel(minutes(2));
    two.http.travel(minutes(2));
    tokio::join!(
        async {
            other.send(call(two.http.get("/slow"))).await.assert_ok();
        },
        async {
            one.world.started.notified().await;
            end(&one, &mut mine, "end-others").await;
            one.world.release.notify_one();
        },
    );
    one.assert_signed_out(&mut other).await;
    assert!(others(&one.page(&mut mine).await).is_empty());
}

#[laravel::test]
async fn a_new_application_key_signs_nobody_out() {
    let Some((one, two, _)) = servers_with(true).await else {
        return;
    };
    let mut mine = one.sign_in(1, CHROME).await;
    let mut other = one.sign_in(1, FIREFOX).await;
    two.http.travel(minutes(2));
    two.assert_signed_in(&mut other).await;
    assert_eq!(others(&two.page(&mut mine).await).len(), 1);
    two.assert_signed_in(&mut other).await;
    assert_eq!(two.world.ended(), []);
}

#[laravel::test]
async fn a_handle_is_listed_before_its_entry_is_written() {
    let Some((one, two, prefix)) = servers().await else {
        return;
    };
    let mut mine = one.sign_in(1, CHROME).await;
    let all = keys(&one, &prefix).await;
    let entries = |all: &[(String, String)]| {
        all.iter()
            .filter(|(name, _)| name.contains("xk-sign-in:entry:"))
            .count()
    };
    assert_eq!(entries(&all), 1);
    // The list of handles cannot be written: no entry may appear either.
    let (list, _) = all
        .iter()
        .find(|(name, _)| name.contains("xk-sign-in:of:"))
        .unwrap();
    one.http
        .scope(async || {
            let mut redis = laravel::redis::default_connection().unwrap();
            redis.set(list, "not a set").await.unwrap();
        })
        .await;
    let mut half = Browser::new(FIREFOX);
    half.send(call(two.http.post("/login?as=1")))
        .await
        .assert_status(500);
    assert_eq!(entries(&keys(&one, &prefix).await), 1);
    two.assert_signed_out(&mut half).await;
    two.assert_signed_in(&mut mine).await;
}

/// Servers that remember browsers (D255).
#[laravel::test]
async fn parallel_returns_on_two_servers_make_one_sign_in() {
    let world = Arc::new(World::default());
    world.remember_for(30);
    let Some((one, two, prefix)) = servers_of(world, false).await else {
        return;
    };
    let mut first = one.sign_in_with(1, CHROME, "&remember=1").await;
    let (_, value) = first.token().unwrap();
    first.close_it();
    let mut second = first.copy();
    let mut late = first.copy();
    tokio::join!(
        async {
            first.open(&one, "/home").await.assert_ok();
        },
        async {
            second.open(&two, "/home").await.assert_ok();
        },
    );
    assert_eq!(first.token(), second.token());
    assert!(others(&two.page(&mut first).await).is_empty());
    assert_eq!(one.world.reused(), 0);

    let keys = keys(&one, &prefix).await;
    for kind in ["xk-sign-in:browser:", "xk-sign-in:browsers:"] {
        let (_, ttl) = keys.iter().find(|(name, _)| name.contains(kind)).unwrap();
        assert!(ttl.starts_with("IntegerReply"), "a key that never expires");
    }
    let secret = value.split_once('.').unwrap().1;
    assert!(keys.iter().all(|(name, _)| !name.contains(secret)));

    let mut mine = two.sign_in(1, FIREFOX).await;
    end(&two, &mut mine, "end-others").await;
    for browser in [&mut first, &mut second, &mut late] {
        one.assert_signed_out(browser).await;
        browser.close_it();
        browser.open(&one, "/home").await.assert_status(401);
        assert_eq!(browser.token(), None);
    }
}

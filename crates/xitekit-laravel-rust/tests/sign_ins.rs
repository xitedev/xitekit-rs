//! Active sign-ins (D254, XIT-600): `sign_ins::SignIns` against laravel-rust 0.7's session
//! guard. Denials first. The same rules over a real Redis: `tests/sign_ins_redis.rs`.

mod sign_ins_app;

use std::time::Duration;

use laravel::testing::{MakesHttpRequests, TestResponse};
use serde_json::{Value, json};
use sign_ins_app::{App, Browser, CHROME, FIREFOX, NEW, RIGHT, call, minutes};
use xitekit_laravel_rust::testing::inertia_visit;

const SESSIONS: &str = "/_xk/profile/sessions";

fn ids(state: &Value) -> Vec<String> {
    state["sessions"]["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_str().expect("id").to_owned())
        .collect()
}

/// The form's state and the id of the one other sign-in.
async fn other_id(app: &App, browser: &mut Browser) -> String {
    let ids = ids(&app.page(browser).await);
    assert_eq!(ids.len(), 2, "{ids:?}");
    ids[1].clone()
}

fn password(password: &str) -> Value {
    json!({"values": {"current_password": password}})
}

async fn end<'a>(app: &App, browser: &'a mut Browser, path: &str, body: Value) -> &'a TestResponse {
    browser
        .send(call(app.http.post(format!("{SESSIONS}/{path}"))).json(body))
        .await
}

fn assert_bare(response: &TestResponse, status: u16) {
    response.assert_status(status);
    assert!(
        response.headers()["cache-control"]
            .to_str()
            .unwrap()
            .contains("no-store")
    );
}

fn assert_signed_out(response: &TestResponse) {
    response
        .assert_status(401)
        .assert_exact_json(json!({"message": "Unauthenticated."}));
}

// ---------------------------------------------------------------------------------------------
// Refusals of the page and its calls
// ---------------------------------------------------------------------------------------------

#[laravel::test]
async fn a_foreign_an_unknown_and_an_ended_id_answer_alike_and_change_nothing() {
    let app = App::new().await;
    let mut mine = app.sign_in(1, CHROME).await;
    let mut ended = app.sign_in(1, FIREFOX).await;
    let mut theirs = app.sign_in(2, CHROME).await;
    let ended_id = other_id(&app, &mut mine).await;
    let foreign_id = ids(&app.page(&mut theirs).await)[0].clone();
    end(&app, &mut mine, &format!("{ended_id}/end"), password(RIGHT))
        .await
        .assert_ok();

    let mut answers = Vec::new();
    for id in [
        foreign_id.as_str(),
        ended_id.as_str(),
        "AAAAAAAAAAAAAAAAAAAAAAAA",
        "1",
    ] {
        let answer = end(&app, &mut mine, &format!("{id}/end"), password(RIGHT)).await;
        assert_bare(answer, 404);
        answers.push(answer.text());
    }
    answers.dedup();
    assert_eq!(answers.len(), 1, "{answers:?}");
    app.assert_signed_in(&mut theirs).await;
    app.assert_signed_in(&mut mine).await;
    app.assert_signed_out(&mut ended).await;
}

#[laravel::test]
async fn an_id_is_judged_only_after_the_password() {
    let app = App::new().await;
    let mut mine = app.sign_in(1, CHROME).await;
    let mut other = app.sign_in(1, FIREFOX).await;
    let state = app.page(&mut mine).await;
    let (current, real) = (ids(&state)[0].clone(), ids(&state)[1].clone());
    let mut answers = Vec::new();
    for id in [current.as_str(), real.as_str(), "AAAAAAAAAAAAAAAAAAAAAAAA"] {
        let answer = end(&app, &mut mine, &format!("{id}/end"), password("wrong")).await;
        answer.assert_status(422);
        answers.push(answer.text());
    }
    answers.dedup();
    assert_eq!(answers.len(), 1, "{answers:?}");
    app.assert_signed_in(&mut other).await;
    // The current one is refused, never ended.
    assert_bare(
        end(&app, &mut mine, &format!("{current}/end"), password(RIGHT)).await,
        403,
    );
    app.assert_signed_in(&mut mine).await;
}

#[laravel::test]
async fn a_guest_an_inertia_visit_and_an_impersonated_session_are_refused() {
    let app = App::new().await;
    let mut guest = Browser::new(CHROME);
    end(&app, &mut guest, "end-others", password(RIGHT))
        .await
        .assert_status(401);

    let mut admin = app.sign_in(1, CHROME).await;
    let mut other = app.sign_in(1, FIREFOX).await;
    let path = format!("{SESSIONS}/end-others");
    admin
        .send(inertia_visit(app.http.post(&path), "").json(password(RIGHT)))
        .await
        .assert_status(400);
    admin
        .send(app.http.post(&path).json(password(RIGHT)))
        .await
        .assert_status(400);

    admin
        .send(call(app.http.post("/impersonate")))
        .await
        .assert_ok();
    admin
        .send(call(app.http.get(SESSIONS)))
        .await
        .assert_status(403);
    assert_bare(
        end(&app, &mut admin, "end-others", password(RIGHT)).await,
        403,
    );
    app.assert_signed_in(&mut other).await;
}

#[laravel::test]
async fn a_wrong_or_missing_password_ends_nothing_and_too_many_are_refused() {
    let app = App::new().await;
    let mut mine = app.sign_in(1, CHROME).await;
    let mut other = app.sign_in(1, FIREFOX).await;
    for body in [
        json!({}),
        json!({"values": {}}),
        json!({"values": {"current_password": ["x"]}}),
        password(""),
        password("wrong"),
    ] {
        let answer = end(&app, &mut mine, "end-others", body).await;
        assert_bare(answer, 422);
        assert!(answer.json()["errors"]["current_password"].is_array());
    }
    // The sixth within a minute, a right one included, on the counter of every prompt.
    let answer = end(&app, &mut mine, "end-others", password(RIGHT)).await;
    assert_bare(answer, 429);
    assert!(answer.headers().contains_key("retry-after"));
    mine.send(call(app.http.post("/_xk/auth/confirm-password")).json(json!({"password": RIGHT})))
        .await
        .assert_status(429);
    app.assert_signed_in(&mut other).await;
}

#[laravel::test]
async fn an_actor_with_two_factor_gives_a_code() {
    let app = App::new().await;
    let mut mine = app.sign_in(3, CHROME).await;
    let mut other = app.sign_in(3, FIREFOX).await;
    let state = app.page(&mut mine).await;
    assert_eq!(state["sessions"]["reauth"], "code");
    for body in [
        password(RIGHT),
        json!({"values": {"code": ""}}),
        json!({"values": {"code": "000000"}}),
    ] {
        let answer = end(&app, &mut mine, "end-others", body).await;
        assert_bare(answer, 422);
        assert!(answer.json()["errors"]["code"].is_array());
    }
    app.assert_signed_in(&mut other).await;
    let code = app.totp_code().await;
    end(
        &app,
        &mut mine,
        "end-others",
        json!({"values": {"code": code}}),
    )
    .await
    .assert_ok();
    app.assert_signed_out(&mut other).await;
    app.assert_signed_in(&mut mine).await;
}

#[laravel::test]
async fn an_actor_with_neither_needs_a_fresh_sign_in_of_this_browser() {
    let app = App::new().await;
    let mut mine = app.sign_in_with(4, CHROME, "&remember=1").await;
    let state = app.page(&mut mine).await;
    assert_eq!(state["sessions"]["reauth"], "signin");
    assert_eq!(state["fields"], json!([]));
    app.http.travel(minutes(6));
    // Somebody signs in elsewhere just now: that proves nothing here.
    let mut other = app.sign_in(4, FIREFOX).await;
    let answer = end(&app, &mut mine, "end-others", json!({"values": {}})).await;
    assert_bare(answer, 422);
    assert_eq!(
        answer.json()["errors"],
        json!({"reauth": ["Sign in again to confirm it's you, then try again."]})
    );
    // Nor does a new sign-in that a remember-me cookie opens.
    mine.forget_session();
    app.assert_signed_in(&mut mine).await;
    end(&app, &mut mine, "end-others", json!({"values": {}}))
        .await
        .assert_status(422);
    app.assert_signed_in(&mut other).await;
    end(&app, &mut other, "end-others", json!({"values": {}}))
        .await
        .assert_ok();
    app.assert_signed_out(&mut mine).await;
}

// ---------------------------------------------------------------------------------------------
// What ending means
// ---------------------------------------------------------------------------------------------

#[laravel::test]
async fn an_ended_sign_in_is_out_at_its_next_request() {
    let app = App::new().await;
    let mut mine = app.sign_in(1, CHROME).await;
    let mut other = app.sign_in(1, FIREFOX).await;
    // Signing in elsewhere left this one alone.
    app.assert_signed_in(&mut mine).await;
    let id = other_id(&app, &mut mine).await;
    let answer = end(&app, &mut mine, &format!("{id}/end"), password(RIGHT)).await;
    assert_bare(answer, 200);
    answer.assert_exact_json(json!({"status": "ended"}));

    let calls = app.world.handled();
    let visit = other.send(inertia_visit(app.http.get("/home"), "")).await;
    visit.assert_status(302).assert_header("location", "/login");
    assert_eq!(visit.headers()["clear-site-data"], "\"cache\"");
    assert_eq!(app.world.handled(), calls, "the handler ran");
    assert_eq!(ids(&app.page(&mut mine).await).len(), 1);
    assert_eq!(app.world.ended(), [(1, false, 1)]);
}

#[laravel::test]
async fn everywhere_else_ends_all_but_this_one_also_one_in_no_list() {
    let app = App::new().await;
    // Only the registry ends them here.
    app.world.guard(false);
    app.world.registry(false);
    let mut unseen = app.sign_in(1, FIREFOX).await;
    app.world.registry(true);
    let mut mine = app.sign_in(1, CHROME).await;
    let mut other = app.sign_in(1, FIREFOX).await;
    assert_eq!(ids(&app.page(&mut mine).await).len(), 2);
    end(&app, &mut mine, "end-others", password(RIGHT))
        .await
        .assert_ok()
        .assert_exact_json(json!({"status": "ended"}));
    app.assert_signed_out(&mut other).await;
    app.assert_signed_out(&mut unseen).await;
    app.assert_signed_in(&mut mine).await;
    assert_eq!(app.world.ended(), [(1, true, 1)]);
}

#[laravel::test]
async fn a_request_that_was_running_does_not_bring_the_sign_in_back() {
    let app = App::new().await;
    let mut mine = app.sign_in(1, CHROME).await;
    let mut other = app.sign_in(1, FIREFOX).await;
    let id = other_id(&app, &mut mine).await;
    // Late enough that the running request writes its entry when it ends.
    app.http.travel(minutes(2));
    let slow = async {
        other.send(call(app.http.get("/slow"))).await.assert_ok();
    };
    let ending = async {
        app.world.started.notified().await;
        end(&app, &mut mine, &format!("{id}/end"), password(RIGHT))
            .await
            .assert_ok();
        app.world.release.notify_one();
    };
    tokio::join!(slow, ending);
    app.assert_signed_out(&mut other).await;
    assert_eq!(ids(&app.page(&mut mine).await).len(), 1);
}

#[laravel::test]
async fn an_ended_browser_is_not_signed_in_again_by_remember_me() {
    let app = App::new().await;
    let mut mine = app.sign_in_with(1, CHROME, "&remember=1").await;
    let mut other = app.sign_in_with(1, FIREFOX, "&remember=1").await;
    let mut lapsed = app.sign_in_with(1, FIREFOX, "&remember=1").await;
    let id = ids(&app.page(&mut other).await)[0].clone();
    end(&app, &mut mine, &format!("{id}/end"), password(RIGHT))
        .await
        .assert_ok();
    // With everything it had: refused, and the cookie is taken away.
    let mut thief = other.copy();
    let refused = other.send(call(app.http.get("/home"))).await;
    assert_signed_out(refused);
    assert_eq!(refused.cookie("remember_web").unwrap_or_default(), "");
    app.assert_signed_out(&mut other).await;
    // With the remember-me cookie alone.
    thief.forget_session();
    app.assert_signed_out(&mut thief).await;
    lapsed.forget_session();
    app.assert_signed_out(&mut lapsed).await;
    // This browser has a new one that works.
    app.assert_signed_in(&mut mine).await;
    mine.forget_session();
    app.assert_signed_in(&mut mine).await;
}

#[laravel::test]
async fn remember_me_of_the_browser_that_ended_others_goes_on() {
    for (id, everywhere) in [(1, false), (1, true), (3, false), (3, true)] {
        let app = App::new().await;
        // A generation from before, which a remember-me sign-in must match.
        let mut first = app.sign_in(id, CHROME).await;
        first
            .send(call(app.http.post("/end-other-sessions")))
            .await
            .assert_ok();
        let mut mine = app.sign_in_with(id, CHROME, "&remember=1").await;
        let mut other = app.sign_in_with(id, FIREFOX, "&remember=1").await;
        let path = if everywhere {
            "end-others".to_owned()
        } else {
            format!("{}/end", ids(&app.page(&mut other).await)[0])
        };
        let values = if id == 3 {
            json!({"code": app.totp_code().await})
        } else {
            json!({"current_password": RIGHT})
        };
        end(&app, &mut mine, &path, json!({"values": values}))
            .await
            .assert_ok();
        mine.forget_session();
        app.assert_signed_in(&mut mine).await;
        other.forget_session();
        app.assert_signed_out(&mut other).await;
    }
}

#[laravel::test]
async fn an_ended_browser_passes_the_second_factor_again() {
    let app = App::new().await;
    let mut mine = app.sign_in(3, CHROME).await;
    let mut other = app.sign_in(3, FIREFOX).await;
    // Its device is remembered: the password alone signs it in.
    let again = other.send(call(app.http.post("/login?as=3"))).await;
    again.assert_header("location", "/home");
    let id = ids(&app.page(&mut other).await)[0].clone();
    let code = app.totp_code().await;
    end(
        &app,
        &mut mine,
        &format!("{id}/end"),
        json!({"values": {"code": code}}),
    )
    .await
    .assert_ok();
    app.assert_signed_out(&mut other).await;
    let again = other.send(call(app.http.post("/login?as=3"))).await;
    again.assert_header("location", "/two-factor");
    app.assert_signed_out(&mut other).await;
}

#[laravel::test]
async fn a_remember_me_sign_in_never_proves_who_it_is() {
    let app = App::new().await;
    let mut mine = app.sign_in_with(4, CHROME, "&remember=1").await;
    let mut other = app.sign_in(4, FIREFOX).await;
    mine.forget_session();
    mine.send(call(app.http.post("/login-again")))
        .await
        .assert_ok();
    end(&app, &mut mine, "end-others", json!({"values": {}}))
        .await
        .assert_status(422);
    app.assert_signed_in(&mut other).await;
}

#[laravel::test]
async fn a_sign_in_the_list_leaves_out_is_over() {
    let app = App::new().await;
    let mut mine = app.sign_in(1, CHROME).await;
    let mut old = app.sign_in(1, FIREFOX).await;
    let id = other_id(&app, &mut mine).await;
    for _ in 0..4 {
        app.http.travel(minutes(10));
        app.assert_signed_in(&mut mine).await;
    }
    // Not listed any more, so there is nothing to end.
    assert_bare(
        end(&app, &mut mine, &format!("{id}/end"), password(RIGHT)).await,
        404,
    );
    // Also if nothing but the registry looks at its requests.
    old.send(call(app.http.get("/home")).header("X-Test-No-Idle", "1"))
        .await
        .assert_status(401);

    let mut aged = app.sign_in(1, FIREFOX).await;
    // Active all the time, and past the application's limit of eight days.
    for _ in 0..(8 * 24 * 3 + 1) {
        app.http.travel(minutes(20));
        app.assert_signed_in(&mut aged).await;
    }
    let mut mine = app.sign_in(1, CHROME).await;
    assert_eq!(ids(&app.page(&mut mine).await).len(), 1);
    app.assert_signed_out(&mut aged).await;
}

#[laravel::test]
async fn a_remember_me_sign_in_is_listed_on_its_first_request() {
    let app = App::new().await;
    let mut mine = app.sign_in_with(1, CHROME, "&remember=1").await;
    mine.forget_session();
    let state = app.page(&mut mine).await;
    assert_eq!(ids(&state).len(), 2);
    assert_eq!(ids(&app.page(&mut mine).await)[0], ids(&state)[0]);
}

#[laravel::test]
async fn a_sign_out_the_idle_end_and_a_new_password_leave_no_entry() {
    let app = App::new().await;
    let mut mine = app.sign_in(1, CHROME).await;
    let mut leaves = app.sign_in(1, FIREFOX).await;
    assert_eq!(ids(&app.page(&mut mine).await).len(), 2);
    leaves
        .send(call(app.http.post("/logout")))
        .await
        .assert_ok();
    assert_eq!(ids(&app.page(&mut mine).await).len(), 1);

    let mut idles = app.sign_in(1, FIREFOX).await;
    for _ in 0..4 {
        app.http.travel(minutes(10));
        app.assert_signed_in(&mut mine).await;
    }
    // Past its window: not listed, whether it came back or not.
    assert_eq!(ids(&app.page(&mut mine).await).len(), 1);
    app.assert_signed_out(&mut idles).await;

    let mut stays = app.sign_in(1, FIREFOX).await;
    mine.send(call(app.http.post("/password")).json(json!({"new": NEW})))
        .await
        .assert_ok();
    // Told at once, not when somebody looks at the list.
    assert_eq!(app.world.ended(), [(1, true, 1)]);
    app.assert_signed_in(&mut mine).await;
    assert_eq!(ids(&app.page(&mut mine).await).len(), 1);
    app.assert_signed_out(&mut stays).await;
    app.assert_signed_in(&mut mine).await;
}

#[laravel::test]
async fn a_password_changed_outside_this_application_empties_the_list() {
    let app = App::new().await;
    let mut before = app.sign_in(1, CHROME).await;
    app.set_password(1, NEW).await;
    let mut mine = app.sign_in(1, FIREFOX).await;
    assert_eq!(ids(&app.page(&mut mine).await).len(), 1);
    app.assert_signed_out(&mut before).await;
}

#[laravel::test]
async fn two_sign_ins_that_end_each_other_are_both_out() {
    let app = App::new().await;
    let mut one = app.sign_in(1, CHROME).await;
    let mut two = app.sign_in(1, FIREFOX).await;
    let (of_two, of_one) = (
        other_id(&app, &mut one).await,
        other_id(&app, &mut two).await,
    );
    app.world.meet_in_the_store(2);
    let (first, second) = (format!("{of_two}/end"), format!("{of_one}/end"));
    tokio::join!(
        async {
            end(&app, &mut one, &first, password(RIGHT))
                .await
                .assert_ok();
        },
        async {
            end(&app, &mut two, &second, password(RIGHT))
                .await
                .assert_ok();
        },
    );
    app.assert_signed_out(&mut one).await;
    app.assert_signed_out(&mut two).await;
}

#[laravel::test]
async fn a_stale_token_gets_419() {
    let app = App::new().await;
    let mut mine = app.sign_in(1, CHROME).await;
    let mut other = app.sign_in(1, FIREFOX).await;
    let path = format!("{SESSIONS}/end-others");
    mine.send(
        call(app.http.post(&path))
            .header("Sec-Fetch-Site", "cross-site")
            .json(password(RIGHT)),
    )
    .await
    .assert_status(419);
    app.assert_signed_in(&mut other).await;
    // An ended session too, as after the idle end.
    end(&app, &mut mine, "end-others", password(RIGHT))
        .await
        .assert_ok();
    other
        .send(call(app.http.post("/echo")).header("Sec-Fetch-Site", "cross-site"))
        .await
        .assert_status(419);
    app.assert_signed_out(&mut other).await;
}

// ---------------------------------------------------------------------------------------------
// Impersonation
// ---------------------------------------------------------------------------------------------

#[laravel::test]
async fn an_impersonating_session_stays_the_impersonators() {
    let app = App::new().await;
    let mut owner = app.sign_in(1, CHROME).await;
    let mut thief = app.sign_in(1, FIREFOX).await;
    let mut target = app.sign_in(2, CHROME).await;
    thief
        .send(call(app.http.post("/impersonate")))
        .await
        .assert_ok();
    app.assert_signed_in_as(&mut thief, 2).await;
    // The impersonated user neither sees nor ends it.
    assert_eq!(ids(&app.page(&mut target).await).len(), 1);
    end(&app, &mut target, "end-others", password(RIGHT))
        .await
        .assert_ok();
    app.assert_signed_in_as(&mut thief, 2).await;
    // The impersonator sees and ends it, and it cannot go back.
    assert_eq!(ids(&app.page(&mut owner).await).len(), 2);
    end(&app, &mut owner, "end-others", password(RIGHT))
        .await
        .assert_ok();
    assert_signed_out(thief.send(call(app.http.post("/leave"))).await);
    app.assert_signed_out(&mut thief).await;
    app.assert_signed_in(&mut target).await;
}

#[laravel::test]
async fn the_impersonators_new_password_ends_an_impersonating_session() {
    let app = App::new().await;
    let mut owner = app.sign_in(1, CHROME).await;
    let mut here = app.sign_in(1, FIREFOX).await;
    let mut elsewhere = app.sign_in(1, FIREFOX).await;
    for browser in [&mut here, &mut elsewhere] {
        browser
            .send(call(app.http.post("/impersonate")))
            .await
            .assert_ok();
    }
    owner
        .send(call(app.http.post("/password")).json(json!({"new": NEW})))
        .await
        .assert_ok();
    app.assert_signed_out(&mut here).await;
    assert_signed_out(elsewhere.send(call(app.http.post("/leave"))).await);

    // Changed by another application: the session ends when the impersonation does.
    let mut back = app.sign_in(1, CHROME).await;
    back.send(call(app.http.post("/impersonate")))
        .await
        .assert_ok();
    app.set_password(1, RIGHT).await;
    assert_signed_out(back.send(call(app.http.post("/leave"))).await);
    app.assert_signed_out(&mut back).await;
}

#[laravel::test]
async fn an_impersonation_under_a_wrong_id_ends() {
    let app = App::new().await;
    let mut admin = app.sign_in(1, CHROME).await;
    admin
        .send(call(app.http.post("/impersonate?as=text")))
        .await
        .assert_status(401);
    app.assert_signed_out(&mut admin).await;
}

#[laravel::test]
async fn an_impersonation_keeps_the_sign_in_and_its_tries() {
    for flush in ["", "?flush"] {
        let app = App::new().await;
        let mut admin = app.sign_in(1, CHROME).await;
        let before = ids(&app.page(&mut admin).await);
        for _ in 0..5 {
            end(&app, &mut admin, "end-others", password("wrong"))
                .await
                .assert_status(422);
        }
        for path in ["/impersonate", "/leave"] {
            admin
                .send(call(app.http.post(format!("{path}{flush}"))))
                .await
                .assert_ok();
        }
        end(&app, &mut admin, "end-others", password("wrong"))
            .await
            .assert_status(429);
        assert_eq!(ids(&app.page(&mut admin).await), before);
    }
}

#[laravel::test]
async fn the_end_of_an_impersonation_is_no_fresh_sign_in() {
    for flush in ["", "?flush"] {
        let app = App::new().await;
        let mut admin = app.sign_in(4, CHROME).await;
        let mut other = app.sign_in(4, FIREFOX).await;
        app.http.travel(minutes(6));
        for path in ["/impersonate", "/leave"] {
            admin
                .send(call(app.http.post(format!("{path}{flush}"))))
                .await
                .assert_ok();
        }
        end(&app, &mut admin, "end-others", json!({"values": {}}))
            .await
            .assert_status(422);
        app.assert_signed_in(&mut other).await;
    }
}

// ---------------------------------------------------------------------------------------------
// Sessions from before the registry
// ---------------------------------------------------------------------------------------------

#[laravel::test]
async fn a_session_from_before_the_registry_is_taken_in() {
    let app = App::new().await;
    app.world.registry(false);
    let mut old = app.sign_in(1, CHROME).await;
    app.world.registry(true);
    // Two parallel first requests make one entry.
    let (mut a, mut b) = (old.copy(), old.copy());
    app.world.meet_in_the_store(2);
    tokio::join!(async { app.assert_signed_in(&mut a).await }, async {
        app.assert_signed_in(&mut b).await
    },);
    let state = app.page(&mut old).await;
    assert_eq!(ids(&state).len(), 1);
    assert!(state["sessions"]["items"][0].get("signedInAt").is_none());
}

#[laravel::test]
async fn an_impersonating_session_from_before_the_registry_is_over() {
    let app = App::new().await;
    app.world.registry(false);
    let mut old = app.sign_in(1, CHROME).await;
    old.send(call(app.http.post("/impersonate")))
        .await
        .assert_ok();
    app.world.registry(true);
    app.assert_signed_out(&mut old).await;
}

#[laravel::test]
async fn an_ended_session_from_before_the_registry_does_not_come_back() {
    let app = App::new().await;
    app.world.registry(false);
    let mut asks = app.sign_in(1, FIREFOX).await;
    let mut rolls = app.sign_in(1, FIREFOX).await;
    app.world.registry(true);
    let mut mine = app.sign_in(1, CHROME).await;
    // Seen only by a request whose session is not saved: no handle stays in the session.
    asks.send(call(app.http.get("/home")).precognitive())
        .await
        .assert_status(400);
    // And one that an older version saved again without its handle.
    app.assert_signed_in(&mut rolls).await;
    app.world.registry(false);
    rolls
        .send(call(app.http.post("/forget-handle")))
        .await
        .assert_ok();
    app.world.registry(true);
    let listed = ids(&app.page(&mut mine).await);
    assert_eq!(listed.len(), 3);
    for id in &listed[1..] {
        end(&app, &mut mine, &format!("{id}/end"), password(RIGHT))
            .await
            .assert_ok();
    }
    app.assert_signed_out(&mut asks).await;
    app.assert_signed_out(&mut rolls).await;
}

// ---------------------------------------------------------------------------------------------
// In doubt, closed
// ---------------------------------------------------------------------------------------------

#[laravel::test]
async fn the_handler_does_not_run_when_the_entry_is_in_doubt() {
    let app = App::new().await;
    let mut mine = app.sign_in(1, CHROME).await;
    let mut theirs = app.sign_in(2, CHROME).await;
    let calls = app.world.handled();
    app.world.fail("entry");
    mine.send(call(app.http.get("/home")))
        .await
        .assert_status(500);
    app.world.fail("");
    assert_eq!(app.world.handled(), calls);
    app.assert_signed_in(&mut mine).await;

    // An entry of another user under this session's handle.
    app.world.swap_entries();
    let calls = app.world.handled();
    app.assert_signed_out(&mut mine).await;
    app.assert_signed_out(&mut theirs).await;
    assert_eq!(app.world.handled(), calls);

    // One that cannot be read.
    let mut mine = app.sign_in(1, CHROME).await;
    app.world.spoil_entries();
    let calls = app.world.handled();
    app.assert_signed_out(&mut mine).await;
    assert_eq!(app.world.handled(), calls);
}

#[laravel::test]
async fn a_store_that_fails_at_the_sign_in_leaves_no_unlisted_sign_in() {
    let app = App::new().await;
    let mut mine = app.sign_in(1, CHROME).await;
    app.world.fail("create");
    let mut half = Browser::new(FIREFOX);
    half.send(call(app.http.post("/login?as=1")))
        .await
        .assert_status(500);
    app.world.fail("");
    assert_eq!(ids(&app.page(&mut mine).await).len(), 1);
    app.assert_signed_out(&mut half).await;
}

#[laravel::test]
async fn the_cookie_session_driver_is_refused() {
    let app = App::with("cookie").await;
    let mut browser = Browser::new(CHROME);
    browser
        .send(call(app.http.post("/login?as=1")))
        .await
        .assert_status(500);
    // Nor does a session that an older version left in the cookie get in.
    app.world.registry(false);
    let mut old = app.sign_in(1, CHROME).await;
    app.world.registry(true);
    let calls = app.world.handled();
    old.send(call(app.http.get("/home")))
        .await
        .assert_status(500);
    assert_eq!(app.world.handled(), calls);
}

// ---------------------------------------------------------------------------------------------
// The password counter (D254 item 6)
// ---------------------------------------------------------------------------------------------

#[laravel::test]
async fn a_thief_cannot_spend_the_owners_tries() {
    let app = App::new().await;
    let mut owner = app.sign_in(1, CHROME).await;
    let mut thief = app.sign_in(1, FIREFOX).await;
    for _ in 0..6 {
        end(&app, &mut thief, "end-others", password("wrong")).await;
    }
    // A new session id is not a new counter.
    thief
        .send(call(app.http.post("/regenerate")))
        .await
        .assert_ok();
    end(&app, &mut thief, "end-others", password("wrong"))
        .await
        .assert_status(429);
    end(&app, &mut owner, "end-others", password(RIGHT))
        .await
        .assert_ok();
    app.assert_signed_out(&mut thief).await;
}

#[laravel::test]
async fn a_sign_in_has_twenty_tries_an_hour_and_an_actor_sixty() {
    let app = App::new().await;
    let mut tried = 0;
    for sign_in in 0..3 {
        let mut browser = app.sign_in(1, FIREFOX).await;
        for _ in 0..4 {
            for _ in 0..5 {
                end(&app, &mut browser, "end-others", password("wrong"))
                    .await
                    .assert_status(422);
                tried += 1;
            }
            app.http.travel(Duration::from_secs(61));
        }
        end(&app, &mut browser, "end-others", password("wrong"))
            .await
            .assert_status(429);
        assert_eq!(tried, (sign_in + 1) * 20);
    }
    // Sixty over three sign-ins: the next one has none, and a right password has none either.
    let mut fourth = app.sign_in(1, FIREFOX).await;
    end(&app, &mut fourth, "end-others", password(RIGHT))
        .await
        .assert_status(429);
}

// ---------------------------------------------------------------------------------------------
// The list
// ---------------------------------------------------------------------------------------------

#[laravel::test]
async fn the_page_shows_names_and_times_and_no_secret() {
    let app = App::new().await;
    let mut mine = app.sign_in(1, CHROME).await;
    let mut other = app.sign_in(1, FIREFOX).await;
    let state = app.page(&mut mine).await;
    let current = &state["sessions"]["items"][0];
    assert_eq!(current["current"], true);
    assert_eq!(current["actions"], json!([]));
    assert_eq!(
        current["client"],
        json!({"browser": "Chrome", "system": "macOS", "device": "desktop"})
    );
    assert_eq!(current["address"], "203.0.113.24");
    assert_eq!(current["place"], "Testville");
    assert_eq!(state["sessions"]["accessHref"], "/profile/access");
    assert_eq!(state["sessions"]["items"][1]["actions"], json!(["end"]));

    let text = state.to_string();
    for browser in [&mut mine, &mut other] {
        let session = browser
            .send(call(app.http.get("/session-secrets")))
            .await
            .json();
        for secret in session.as_array().unwrap() {
            let secret = secret.as_str().unwrap();
            assert!(secret.len() >= 20);
            assert!(!text.contains(secret), "{secret}");
        }
    }
    assert!(!text.contains("Mozilla") && !text.contains("140.0"));
    // Nor is it in the store in the clear.
    let stored = app.world.dump();
    assert!(
        !stored.contains("Chrome") && !stored.contains("203.0.113"),
        "{stored}"
    );
}

#[laravel::test]
async fn no_answer_and_no_log_line_names_a_session() {
    let app = App::new().await;
    let logs = Logs::default();
    let _guard = tracing::subscriber::set_default(logs.clone());
    let mut mine = app.sign_in(1, CHROME).await;
    let mut other = app.sign_in(1, FIREFOX).await;
    let mut secrets = Vec::new();
    for browser in [&mut mine, &mut other] {
        let pair = browser
            .send(call(app.http.get("/session-secrets")))
            .await
            .json();
        secrets.extend(
            pair.as_array()
                .unwrap()
                .iter()
                .map(|secret| secret.as_str().unwrap().to_owned()),
        );
    }
    secrets.push("Mozilla".to_owned());
    let state = ids(&app.page(&mut mine).await);
    let mut text = String::new();
    for (path, given, status) in [
        (format!("{}/end", state[1]), "wrong", 422),
        (format!("{}/end", state[0]), RIGHT, 403),
        (format!("{}/end", "A".repeat(24)), RIGHT, 404),
        (format!("{}/end", state[1]), RIGHT, 200),
    ] {
        let answer = end(&app, &mut mine, &path, password(given)).await;
        answer.assert_status(status);
        text += &answer.text();
    }
    text += &other.send(call(app.http.get("/home"))).await.text();
    // A failure and an entry that cannot be read are logged.
    app.world.fail("entry");
    text += &mine.send(call(app.http.get("/home"))).await.text();
    app.world.fail("");
    app.world.spoil_entries();
    text += &mine.send(call(app.http.get("/home"))).await.text();
    let logged = logs.0.lock().unwrap().clone();
    assert!(logged.contains("cannot be read"), "{logged}");
    for secret in &secrets {
        assert!(!text.contains(secret.as_str()), "an answer");
        assert!(!logged.contains(secret.as_str()), "a log line");
    }
}

/// Every event and span, as text.
#[derive(Clone, Default)]
struct Logs(std::sync::Arc<std::sync::Mutex<String>>);

impl tracing::field::Visit for Logs {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        use std::fmt::Write;
        writeln!(self.0.lock().unwrap(), "{}={value:?}", field.name()).unwrap();
    }
}

impl tracing::Subscriber for Logs {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        span.record(&mut self.clone());
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, values: &tracing::span::Record<'_>) {
        values.record(&mut self.clone());
    }

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        event.record(&mut self.clone());
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

#[laravel::test]
async fn a_private_address_is_left_out() {
    let app = App::new().await;
    let mut mine = app.sign_in(1, CHROME).await;
    for ip in [
        "10.0.0.7",
        "127.0.0.1",
        "100.64.3.1",
        "fd00::1",
        "fe80::1",
        "0.0.0.0",
        "::ffff:10.0.0.7",
    ] {
        app.http.travel(minutes(2));
        mine.ip = ip.parse().unwrap();
        app.assert_signed_in(&mut mine).await;
        let state = app.page(&mut mine).await;
        assert!(
            state["sessions"]["items"][0].get("address").is_none(),
            "{ip}"
        );
    }
}

#[laravel::test]
async fn a_poll_moves_the_expiry_and_not_the_last_activity() {
    let app = App::new().await;
    let mut mine = app.sign_in(1, CHROME).await;
    let mut polls = app.sign_in(1, FIREFOX).await;
    app.http.travel(minutes(1));
    app.assert_signed_in(&mut mine).await;
    let at = |state: &Value| state["sessions"]["items"][1]["lastActiveAt"].clone();
    let before = at(&app.page(&mut mine).await);
    let writes = app.world.writes();
    for _ in 0..3 {
        app.http.travel(Duration::from_secs(20));
        polls
            .send(call(app.http.get("/_xk/charts/sales")))
            .await
            .assert_ok();
    }
    assert!(app.world.writes() > writes, "the expiry did not move");
    assert_eq!(at(&app.page(&mut mine).await), before);
    // At most one write a minute.
    let writes = app.world.writes();
    for _ in 0..5 {
        app.assert_signed_in(&mut mine).await;
    }
    assert!(app.world.writes() <= writes + 1);
}

#[laravel::test]
async fn more_than_fifty_are_counted() {
    let app = App::new().await;
    let mut mine = app.sign_in(1, CHROME).await;
    for _ in 0..51 {
        app.sign_in(1, FIREFOX).await;
    }
    let state = app.page(&mut mine).await;
    assert_eq!(ids(&state).len(), 50);
    assert_eq!(state["sessions"]["more"], 2);
}

#[laravel::test]
async fn other_flows_that_end_the_other_sessions_empty_the_list() {
    let app = App::new().await;
    let mut mine = app.sign_in(1, CHROME).await;
    let mut other = app.sign_in(1, FIREFOX).await;
    mine.send(call(app.http.post("/end-other-sessions")))
        .await
        .assert_ok();
    assert_eq!(ids(&app.page(&mut mine).await).len(), 1);
    assert_eq!(app.world.ended(), [(1, true, 1)]);
    app.assert_signed_out(&mut other).await;
}

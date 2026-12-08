//! D82 realtime: content-free broadcasts on the run and notifications channels, and channel
//! authorization bound to the actor and the login session.

#![cfg(feature = "testing")]

use laravel::Application;
use laravel::broadcast;
use laravel::broadcast::Channels;
use laravel::http::Request;
use laravel::routing::{Params, Router};
use laravel::testing::{MakesHttpRequests, TestResponse};
use serde_json::json;
use xitekit_core::{
    NOTIFICATIONS_CHANGED_EVENT, NotificationSettings, RUN_PROGRESS_EVENT, RunId, RunProgress,
};
use xitekit_laravel_rust::{
    MAX_BOUND_RUNS, authorize_notifications_channel, authorize_run_channel, bind_run,
    broadcast_notifications_changed, broadcast_run_progress, notification_channel, run_is_bound,
    unbind_run,
};

/// A run id of `actor` long enough to name a channel.
fn run(actor: &str, n: usize) -> String {
    format!("{actor}-run-{n:018}")
}

fn actor(request: &Request) -> Option<String> {
    request.header("X-Actor").map(str::to_owned)
}

/// The application's own lookup: a run belongs to the actor its id starts with; `x-` runs fail
/// and `open-` runs are allowed for anyone (a careless re-check).
fn owns(actor: Option<&str>, run: &RunId) -> laravel::Result<bool> {
    if run.as_str().starts_with("x-") {
        return Err(laravel::Error::msg("lookup failed"));
    }
    if run.as_str().starts_with("open-") {
        return Ok(true);
    }
    Ok(actor.is_some_and(|actor| run.as_str().starts_with(&format!("{actor}-"))))
}

fn routes(route: &mut Router) {
    route.post(
        "/signin",
        async |request: Request| -> laravel::Result<&'static str> {
            xitekit_laravel_rust::revoke_locked_states(&request)?;
            Ok("ok")
        },
    );
    route.post(
        "/runs/{run}",
        async |Params(run): Params<String>, request: Request| -> laravel::Result<&'static str> {
            let run = RunId::new(run).ok_or_else(|| laravel::Error::msg("bad run id"))?;
            let actor = actor(&request).ok_or_else(|| laravel::Error::msg("guest"))?;
            bind_run(&request, &actor, &run)?;
            Ok("started")
        },
    );
    route.delete(
        "/runs/{run}",
        async |Params(run): Params<String>, request: Request| -> laravel::Result<&'static str> {
            let run = RunId::new(run).ok_or_else(|| laravel::Error::msg("bad run id"))?;
            unbind_run(&request, &run)?;
            Ok("over")
        },
    );
    route.get(
        "/runs/{run}",
        async |Params(run): Params<String>, request: Request| -> laravel::Result<&'static str> {
            let run = RunId::new(run).ok_or_else(|| laravel::Error::msg("bad run id"))?;
            let actor = actor(&request).unwrap_or_default();
            Ok(if run_is_bound(&request, &actor, &run)? {
                "bound"
            } else {
                "unbound"
            })
        },
    );
    route.post(
        "/runs/{run}/progress",
        async |Params(run): Params<String>| -> laravel::Result<&'static str> {
            let run = RunId::new(run).ok_or_else(|| laravel::Error::msg("bad run id"))?;
            broadcast_run_progress(&run, &RunProgress::new(3, 10, 1, false)).await?;
            Ok("sent")
        },
    );
    route.post(
        "/notify/{actor}",
        async |Params(actor): Params<String>| -> laravel::Result<&'static str> {
            broadcast_notifications_changed(&actor).await?;
            Ok("sent")
        },
    );
}

fn channels(channel: &mut Channels) {
    channel.private(
        "xk.run.{run}",
        async |Params(run): Params<String>, request: Request| -> laravel::Result<bool> {
            let actor = actor(&request);
            authorize_run_channel(&request, actor.as_deref(), &run, async |run| {
                owns(actor.as_deref(), run)
            })
            .await
        },
    );
    channel.private(
        "xk.notifications.{actor}",
        async |Params(channel_actor): Params<String>, request: Request| -> bool {
            authorize_notifications_channel(&channel_actor, actor(&request).as_deref())
        },
    );
}

fn app_with(connection: &'static str) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_DEBUG", "false"),
            ("BROADCAST_CONNECTION", connection),
            ("REVERB_APP_ID", "app"),
            ("REVERB_APP_KEY", "key"),
            ("REVERB_APP_SECRET", "secret"),
        ])
        .with_middleware(|middleware, _| {
            middleware.append(xitekit_laravel_rust::ChannelAuthNoStore::at(
                "/broadcasting/auth",
            ));
        })
        .with_routing(|routing, _| {
            routing.web(routes);
            routing.channels(channels);
        })
        .create()
}

fn app() -> Application {
    app_with("reverb")
}

async fn signed_in(app: &Application) -> TestResponse {
    let response = app.post("/signin").await;
    response.assert_ok();
    response
}

async fn start(app: &Application, session: &TestResponse, actor: &str, run: &str) -> TestResponse {
    let started = app
        .post(format!("/runs/{run}"))
        .header("X-Actor", actor)
        .with_cookies_from(session)
        .await;
    started.assert_ok();
    started
}

async fn subscribe(
    app: &Application,
    session: Option<&TestResponse>,
    actor: Option<&str>,
    channel: &str,
) -> TestResponse {
    let mut request = app
        .post("/broadcasting/auth")
        .json(json!({"socket_id": "123.456", "channel_name": channel}));
    if let Some(actor) = actor {
        request = request.header("X-Actor", actor);
    }
    if let Some(session) = session {
        request = request.with_cookies_from(session);
    }
    request.await
}

fn run_channel(run: &str) -> String {
    format!("private-xk.run.{run}")
}

#[laravel::test]
async fn run_progress_goes_out_with_counts_only_on_the_run_channel() {
    let app = app();
    let broadcasts = app.scope(async || broadcast::fake()).await;
    app.post("/runs/a-1/progress").await.assert_ok();
    let sent = broadcasts.broadcast_named(RUN_PROGRESS_EVENT);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].channels, ["private-xk.run.a-1"]);
    assert_eq!(
        sent[0].payload,
        json!({"done": 3, "total": 10, "failed": 1, "finished": false})
    );
}

#[laravel::test]
async fn notifications_changed_is_an_empty_signal_on_the_actor_channel() {
    let app = app();
    let broadcasts = app.scope(async || broadcast::fake()).await;
    app.post("/notify/admin-7").await.assert_ok();
    let sent = broadcasts.broadcast_named(NOTIFICATIONS_CHANGED_EVENT);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].channels, ["private-xk.notifications.admin-7"]);
    assert_eq!(sent[0].payload, json!({}));

    // A key that is not one channel segment is refused before anything is sent.
    for bad in ["admin.7", "Admin", "a:7", "a%407"] {
        assert_eq!(
            app.post(format!("/notify/{bad}")).await.status(),
            500,
            "{bad}"
        );
    }
    assert_eq!(
        broadcasts
            .broadcast_named(NOTIFICATIONS_CHANGED_EVENT)
            .len(),
        1
    );
}

#[test]
fn notification_channel_names_the_actor_channel_and_refuses_other_keys() {
    let settings = notification_channel(NotificationSettings::default(), "admin-7").unwrap();
    assert_eq!(
        settings.channel.as_deref(),
        Some("private-xk.notifications.admin-7")
    );
    for bad in ["", "admin.7", "a b", "ADMIN", &"a".repeat(65)] {
        assert!(
            notification_channel(NotificationSettings::default(), bad).is_err(),
            "{bad:?}"
        );
    }
}

#[laravel::test]
async fn only_the_actor_and_session_that_started_a_run_may_follow_it() {
    let app = app();
    let session = signed_in(&app).await;
    let a1 = run("a", 1);
    let started = start(&app, &session, "a", &a1).await;

    let granted = subscribe(&app, Some(&started), Some("a"), &run_channel(&a1)).await;
    granted.assert_ok();
    assert!(granted.json()["auth"].as_str().unwrap().starts_with("key:"));
    // D132: the grant is never cached (`ChannelAuthNoStore`).
    assert_eq!(granted.header("cache-control"), Some("no-store"));

    // Another login session of the same actor, a guest session, no actor, a run never bound.
    let other = signed_in(&app).await;
    for (session, actor, channel) in [
        (Some(&other), Some("a"), run_channel(&a1)),
        (None, Some("a"), run_channel(&a1)),
        (Some(&started), None, run_channel(&a1)),
        (Some(&started), Some("a"), run_channel(&run("a", 2))),
        // A malformed id, an encrypted or presence name for the same channel.
        (
            Some(&started),
            Some("a"),
            format!("{}x,y", run_channel(&a1)),
        ),
        (
            Some(&started),
            Some("a"),
            format!("private-encrypted-xk.run.{a1}"),
        ),
        (Some(&started), Some("a"), format!("presence-xk.run.{a1}")),
    ] {
        subscribe(&app, session, actor, &channel)
            .await
            .assert_status(403);
    }
}

#[laravel::test]
async fn the_binding_holds_its_actor_even_when_the_recheck_allows_anyone() {
    let app = app();
    let session = signed_in(&app).await;
    let open = run("open", 1);
    let started = start(&app, &session, "a", &open).await;
    subscribe(&app, Some(&started), Some("a"), &run_channel(&open))
        .await
        .assert_ok();
    // Same session, another actor (a second guard or a sign-in that skipped the revoke).
    subscribe(&app, Some(&started), Some("b"), &run_channel(&open))
        .await
        .assert_status(403);
    // Binding for another actor forgets the earlier actor's runs.
    let b1 = run("b", 1);
    let switched = start(&app, &started, "b", &b1).await;
    subscribe(&app, Some(&switched), Some("a"), &run_channel(&open))
        .await
        .assert_status(403);
    subscribe(&app, Some(&switched), Some("b"), &run_channel(&open))
        .await
        .assert_status(403);
    subscribe(&app, Some(&switched), Some("b"), &run_channel(&b1))
        .await
        .assert_ok();
}

#[laravel::test]
async fn a_bound_run_still_needs_the_application_recheck() {
    let app = app();
    let session = signed_in(&app).await;
    // The re-check refuses: the actor is no longer the run's owner.
    let foreign = run("c", 1);
    let started = start(&app, &session, "a", &foreign).await;
    subscribe(&app, Some(&started), Some("a"), &run_channel(&foreign))
        .await
        .assert_status(403);
    // The re-check fails: no grant.
    let failing = run("x", 1);
    let started = start(&app, &started, "a", &failing).await;
    let failed = subscribe(&app, Some(&started), Some("a"), &run_channel(&failing)).await;
    failed.assert_status(500);
    assert!(!failed.text().contains("auth"));
}

#[laravel::test]
async fn short_run_ids_are_not_bound() {
    let app = app();
    let session = signed_in(&app).await;
    let short = app
        .post("/runs/a-1")
        .header("X-Actor", "a")
        .with_cookies_from(&session)
        .await;
    short.assert_status(500);
    subscribe(&app, Some(&short), Some("a"), "private-xk.run.a-1")
        .await
        .assert_status(403);
}

#[laravel::test]
async fn a_new_sign_in_or_the_end_of_a_run_forgets_it() {
    let app = app();
    let session = signed_in(&app).await;
    let a1 = run("a", 1);
    let started = start(&app, &session, "a", &a1).await;
    let again = app.post("/signin").with_cookies_from(&started).await;
    subscribe(&app, Some(&again), Some("a"), &run_channel(&a1))
        .await
        .assert_status(403);

    let started = start(&app, &again, "a", &a1).await;
    let over = app
        .delete(format!("/runs/{a1}"))
        .with_cookies_from(&started)
        .await;
    over.assert_ok();
    subscribe(&app, Some(&over), Some("a"), &run_channel(&a1))
        .await
        .assert_status(403);
}

#[laravel::test]
async fn a_session_keeps_only_the_latest_runs() {
    let app = app();
    let mut last = signed_in(&app).await;
    for n in 0..=MAX_BOUND_RUNS {
        last = start(&app, &last, "a", &run("a", n)).await;
    }
    // Binding run 1 again makes it the newest, so the next bind evicts run 2 instead.
    last = start(&app, &last, "a", &run("a", 1)).await;
    last = start(&app, &last, "a", &run("a", MAX_BOUND_RUNS + 1)).await;
    for (n, status) in [
        (0, 403),
        (1, 200),
        (2, 403),
        (3, 200),
        (MAX_BOUND_RUNS + 1, 200),
    ] {
        subscribe(&app, Some(&last), Some("a"), &run_channel(&run("a", n)))
            .await
            .assert_status(status);
    }
}

#[laravel::test]
async fn only_the_signed_in_actor_may_follow_its_notifications() {
    let app = app();
    let session = signed_in(&app).await;
    let channel = "private-xk.notifications.admin-7";
    subscribe(&app, Some(&session), Some("admin-7"), channel)
        .await
        .assert_ok();
    // Another actor's channel, no actor, a key that is not a channel key, presence.
    subscribe(&app, Some(&session), Some("admin-8"), channel)
        .await
        .assert_status(403);
    subscribe(&app, None, None, channel)
        .await
        .assert_status(403);
    subscribe(
        &app,
        Some(&session),
        Some("a_B"),
        "private-xk.notifications.a_B",
    )
    .await
    .assert_status(403);
    subscribe(
        &app,
        Some(&session),
        Some("admin-7"),
        "presence-xk.notifications.admin-7",
    )
    .await
    .assert_status(403);
}

#[laravel::test]
async fn without_a_reverb_connection_nothing_is_granted() {
    let app = app_with("log");
    let session = signed_in(&app).await;
    subscribe(
        &app,
        Some(&session),
        Some("admin-7"),
        "private-xk.notifications.admin-7",
    )
    .await
    .assert_status(403);
}

#[laravel::test]
async fn a_poll_sees_the_binding_of_its_actor_and_login_session() {
    let app = app();
    let session = signed_in(&app).await;
    let a1 = run("a", 1);
    let started = start(&app, &session, "a", &a1).await;
    let bound = async |session: &TestResponse, actor: &str| {
        app.get(format!("/runs/{a1}"))
            .header("X-Actor", actor)
            .with_cookies_from(session)
            .await
            .text()
    };
    assert_eq!(bound(&started, "a").await, "bound");
    assert_eq!(bound(&started, "b").await, "unbound");
    let again = app.post("/signin").with_cookies_from(&started).await;
    again.assert_ok();
    assert_eq!(bound(&again, "a").await, "unbound");
}

/// D132: every answer of the channel authorization endpoint is `no-store`, refusals and bad
/// requests too; other paths keep their own headers. D137: a request the framework cannot read
/// is the same bare `403` as a refused name.
#[laravel::test]
async fn channel_auth_answers_are_never_stored() {
    let app = app();
    let session = signed_in(&app).await;
    let refused = subscribe(&app, Some(&session), Some("a"), &run_channel(&run("a", 1))).await;
    refused.assert_status(403);
    assert_eq!(refused.header("cache-control"), Some("no-store"));
    let bad = app
        .post("/broadcasting/auth")
        .json(json!({"channel_name": run_channel(&run("a", 1))}))
        .with_cookies_from(&session)
        .await;
    assert_eq!(bad.status().as_u16(), 403);
    assert_eq!(bad.text(), refused.text());
    let cookie_names = |response: &TestResponse| -> Vec<String> {
        response
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|line| line.to_str().ok()?.split('=').next().map(str::to_owned))
            .collect()
    };
    assert_eq!(cookie_names(&bad), cookie_names(&refused));
    assert_eq!(bad.header("content-type"), refused.header("content-type"));
    assert_eq!(bad.header("cache-control"), Some("no-store"));
    let slash = app
        .post("/broadcasting/auth/")
        .json(json!({"socket_id": "123.456", "channel_name": "private-xk.nope"}))
        .with_cookies_from(&session)
        .await;
    assert_eq!(slash.header("cache-control"), Some("no-store"));
    assert_ne!(session.header("cache-control"), Some("no-store"));
}

#[test]
fn channel_auth_no_store_drops_a_trailing_slash() {
    assert_eq!(
        format!(
            "{:?}",
            xitekit_laravel_rust::ChannelAuthNoStore::at("/broadcasting/auth/")
        ),
        format!(
            "{:?}",
            xitekit_laravel_rust::ChannelAuthNoStore::at("/broadcasting/auth")
        ),
    );
}

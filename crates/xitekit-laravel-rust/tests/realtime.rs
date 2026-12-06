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
    broadcast_notifications_changed, broadcast_run_progress, notification_channel,
};

fn actor(request: &Request) -> Option<String> {
    request.header("X-Actor").map(str::to_owned)
}

/// The application's own lookup: a run belongs to the actor its id starts with.
fn owns(actor: Option<&str>, run: &RunId) -> bool {
    actor.is_some_and(|actor| run.as_str().starts_with(&format!("{actor}-")))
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
            bind_run(&request, &run)?;
            Ok("started")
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
            authorize_run_channel(&request, &run, async |run| Ok(owns(actor.as_deref(), run))).await
        },
    );
    channel.private(
        "xk.notifications.{actor}",
        async |Params(channel_actor): Params<String>, request: Request| -> laravel::Result<bool> {
            let signed_in = actor(&request);
            authorize_notifications_channel(&request, &channel_actor, signed_in.as_deref())
        },
    );
}

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_DEBUG", "false"),
            ("BROADCAST_CONNECTION", "reverb"),
            ("REVERB_APP_ID", "app"),
            ("REVERB_APP_KEY", "key"),
            ("REVERB_APP_SECRET", "secret"),
        ])
        .with_routing(|routing, _| {
            routing.web(routes);
            routing.channels(channels);
        })
        .create()
}

async fn signed_in(app: &Application) -> TestResponse {
    let response = app.post("/signin").await;
    response.assert_ok();
    response
}

async fn subscribe(
    app: &Application,
    session: Option<&TestResponse>,
    actor: &str,
    channel: &str,
) -> TestResponse {
    let mut request = app
        .post("/broadcasting/auth")
        .header("X-Actor", actor)
        .json(json!({"socket_id": "123.456", "channel_name": channel}));
    if let Some(session) = session {
        request = request.with_cookies_from(session);
    }
    request.await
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
async fn only_the_session_that_started_a_run_may_follow_it() {
    let app = app();
    let session = signed_in(&app).await;
    let started = app.post("/runs/a-1").with_cookies_from(&session).await;
    started.assert_ok();

    let granted = subscribe(&app, Some(&started), "a", "private-xk.run.a-1").await;
    granted.assert_ok();
    assert!(granted.json()["auth"].as_str().unwrap().starts_with("key:"));

    // Another login session of the same actor, a guest, a run never bound here.
    let other = signed_in(&app).await;
    subscribe(&app, Some(&other), "a", "private-xk.run.a-1")
        .await
        .assert_status(403);
    subscribe(&app, None, "a", "private-xk.run.a-1")
        .await
        .assert_status(403);
    subscribe(&app, Some(&started), "a", "private-xk.run.a-2")
        .await
        .assert_status(403);
    // A malformed id, and a public or encrypted name for the same channel.
    subscribe(&app, Some(&started), "a", "private-xk.run.a-1,x")
        .await
        .assert_status(403);
    subscribe(&app, Some(&started), "a", "private-encrypted-xk.run.a-1")
        .await
        .assert_status(403);
}

#[laravel::test]
async fn a_bound_run_still_needs_the_application_recheck() {
    let app = app();
    let session = signed_in(&app).await;
    // The session started it, but the actor on this request is not its owner.
    let started = app.post("/runs/a-1").with_cookies_from(&session).await;
    subscribe(&app, Some(&started), "b", "private-xk.run.a-1")
        .await
        .assert_status(403);
}

#[laravel::test]
async fn a_new_sign_in_forgets_bound_runs() {
    let app = app();
    let session = signed_in(&app).await;
    let started = app.post("/runs/a-1").with_cookies_from(&session).await;
    let again = app.post("/signin").with_cookies_from(&started).await;
    subscribe(&app, Some(&again), "a", "private-xk.run.a-1")
        .await
        .assert_status(403);
}

#[laravel::test]
async fn a_session_keeps_only_the_latest_runs() {
    let app = app();
    let mut last = signed_in(&app).await;
    for n in 0..=MAX_BOUND_RUNS {
        last = app
            .post(format!("/runs/a-{n}"))
            .with_cookies_from(&last)
            .await;
        last.assert_ok();
    }
    subscribe(&app, Some(&last), "a", "private-xk.run.a-0")
        .await
        .assert_status(403);
    subscribe(&app, Some(&last), "a", "private-xk.run.a-1")
        .await
        .assert_ok();
    subscribe(
        &app,
        Some(&last),
        "a",
        &format!("private-xk.run.a-{MAX_BOUND_RUNS}"),
    )
    .await
    .assert_ok();
}

#[laravel::test]
async fn only_the_signed_in_actor_may_follow_its_notifications() {
    let app = app();
    let session = signed_in(&app).await;
    subscribe(
        &app,
        Some(&session),
        "admin-7",
        "private-xk.notifications.admin-7",
    )
    .await
    .assert_ok();

    // Another actor's channel, a guest session, no actor at all.
    subscribe(
        &app,
        Some(&session),
        "admin-8",
        "private-xk.notifications.admin-7",
    )
    .await
    .assert_status(403);
    subscribe(&app, None, "admin-7", "private-xk.notifications.admin-7")
        .await
        .assert_status(403);
    let anonymous = app
        .post("/broadcasting/auth")
        .json(json!({"socket_id": "1.2", "channel_name": "private-xk.notifications.admin-7"}))
        .with_cookies_from(&session)
        .await;
    anonymous.assert_status(403);
}

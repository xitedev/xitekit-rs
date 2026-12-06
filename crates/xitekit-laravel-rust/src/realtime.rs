//! Realtime channels of D82: run progress (`private-xk.run.{runId}`, event `xk.run.progress`)
//! and the notifications signal (`private-xk.notifications.{actor}`, event
//! `xk.notifications.changed`, payload `{}`), over laravel-rust broadcasting.
//!
//! Payloads carry no content: run counts only, and an empty signal for notifications, so
//! everything the renderer shows still comes through the scoped HTTP poll. Subscriptions are
//! authorized against the actor and the login session: a run channel only for the session
//! that started the run ([`bind_run`]) and whose actor the application confirms again, the
//! notifications channel only for its own actor in a signed-in login session.
//!
//! ```no_run
//! use laravel::broadcast::Channels;
//! use laravel::http::Request;
//! use laravel::routing::Params;
//!
//! pub fn routes(channel: &mut Channels) {
//!     channel.private("xk.run.{run}", run);
//!     channel.private("xk.notifications.{actor}", notifications);
//! }
//!
//! async fn run(Params(run): Params<String>, request: Request) -> laravel::Result<bool> {
//!     // look the run up again: started by this actor, for a table the actor still may use
//!     xitekit_laravel_rust::authorize_run_channel(&request, &run, async |_id| Ok(true)).await
//! }
//!
//! async fn notifications(Params(actor): Params<String>, request: Request) -> laravel::Result<bool> {
//!     let signed_in = Some("7"); // the authenticated user's channel key, None for a guest
//!     xitekit_laravel_rust::authorize_notifications_channel(&request, &actor, signed_in)
//! }
//! ```

use laravel::broadcast;
use laravel::http::Request;
use xitekit_core::{
    NOTIFICATIONS_CHANGED_EVENT, NotificationSettings, NotificationsChanged, RUN_PROGRESS_EVENT,
    RunId, RunProgress,
};

/// Session key of the run ids this login session started.
const RUNS_KEY: &str = "_xk_runs";

/// Most run ids a session keeps for channel authorization; the oldest go first.
pub const MAX_BOUND_RUNS: usize = 32;

/// Whether `actor` may name a notifications channel: `[a-z0-9_-]{1,64}`, one channel segment
/// (`admin-7` with several guards, never `admin:7` or an e-mail).
#[must_use]
pub fn is_channel_actor(actor: &str) -> bool {
    (1..=64).contains(&actor.len())
        && actor
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// The notification settings whose `channel` is `actor`'s notifications channel,
/// `private-xk.notifications.{actor}` (D82). Send it only to that actor.
///
/// # Errors
///
/// A server error when `actor` is not a channel key ([`is_channel_actor`]).
pub fn notification_channel(
    settings: NotificationSettings,
    actor: &str,
) -> laravel::Result<NotificationSettings> {
    if !is_channel_actor(actor) {
        return Err(laravel::Error::msg(
            "notifications channel: the actor key is not `[a-z0-9_-]{1,64}`",
        ));
    }
    let mut settings = settings;
    settings.channel = Some(format!("private-xk.notifications.{actor}"));
    Ok(settings)
}

/// Bind `run` to this login session when the run starts (with [`crate::run_request`]): only
/// this session may then subscribe to its progress channel ([`authorize_run_channel`]). A new
/// sign-in ([`crate::revoke_locked_states`]) forgets every bound run.
///
/// # Errors
///
/// A server error when the route runs without the session.
pub fn bind_run(request: &Request, run: &RunId) -> laravel::Result<()> {
    let session = request.session()?;
    let mut runs = session.get::<Vec<String>>(RUNS_KEY).unwrap_or_default();
    runs.retain(|bound| bound != run.as_str());
    runs.push(run.as_str().to_owned());
    let excess = runs.len().saturating_sub(MAX_BOUND_RUNS);
    runs.drain(..excess);
    session.put(RUNS_KEY, runs);
    Ok(())
}

pub(crate) fn end_login(session: &laravel::session::Session) {
    session.forget(RUNS_KEY);
}

/// Authorize a subscription to `private-xk.run.{run}` (D82 item 4): `run` is a run id this
/// login session started ([`bind_run`]), and `still_allowed` (the application's own lookup:
/// the run belongs to the signed-in actor, who may still use its table) says yes. A run of
/// another session or actor, an unknown or malformed id, and a guest are all `false`, so the
/// framework answers the same `403`.
///
/// # Errors
///
/// A server error without the session, and `still_allowed`'s own error.
pub async fn authorize_run_channel<F>(
    request: &Request,
    run: &str,
    still_allowed: F,
) -> laravel::Result<bool>
where
    F: AsyncFnOnce(&RunId) -> laravel::Result<bool>,
{
    let Some(run) = RunId::new(run) else {
        return Ok(false);
    };
    let bound = request
        .session()?
        .get::<Vec<String>>(RUNS_KEY)
        .is_some_and(|runs| runs.iter().any(|bound| bound == run.as_str()));
    if !bound {
        return Ok(false);
    }
    still_allowed(&run).await
}

/// Authorize a subscription to `private-xk.notifications.{channel_actor}` (D82 item 4): only
/// for `signed_in`, the authenticated actor's own channel key (`None` for a guest), in a login
/// session that went through [`crate::signed_in`] or [`crate::revoke_locked_states`].
///
/// # Errors
///
/// A server error without the session.
pub fn authorize_notifications_channel(
    request: &Request,
    channel_actor: &str,
    signed_in: Option<&str>,
) -> laravel::Result<bool> {
    let Some(signed_in) = signed_in else {
        return Ok(false);
    };
    Ok(is_channel_actor(signed_in)
        && channel_actor == signed_in
        && crate::parent::login_secret(request, false)?.is_some())
}

/// Broadcast `progress` on the run's channel as `xk.run.progress` (D82 item 2), the payload
/// exactly `runProgress`. Send it when the counts change (at most about four a second) and once
/// with `finished: true`; polling stays the authority.
///
/// # Errors
///
/// The broadcast's own error (connection not configured, queue unavailable) or a progress that
/// breaks the contract.
pub async fn broadcast_run_progress(run: &RunId, progress: &RunProgress) -> laravel::Result<()> {
    broadcast::private(format!("xk.run.{}", run.as_str()))
        .send(RUN_PROGRESS_EVENT, progress)
        .await
}

/// Broadcast `xk.notifications.changed` with `{}` on `actor`'s notifications channel (D82
/// item 3): the renderer refetches page 1 of `GET /_xk/notifications`, scoped like every poll.
///
/// # Errors
///
/// A server error when `actor` is not a channel key; the broadcast's own error.
pub async fn broadcast_notifications_changed(actor: &str) -> laravel::Result<()> {
    if !is_channel_actor(actor) {
        return Err(laravel::Error::msg(
            "notifications channel: the actor key is not `[a-z0-9_-]{1,64}`",
        ));
    }
    broadcast::private(format!("xk.notifications.{actor}"))
        .send(NOTIFICATIONS_CHANGED_EVENT, NotificationsChanged::default())
        .await
}

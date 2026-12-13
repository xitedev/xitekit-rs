//! Realtime channels of D82: run progress (`private-xk.run.{runId}`, event `xk.run.progress`)
//! and the notifications signal (`private-xk.notifications.{actor}`, event
//! `xk.notifications.changed`, payload `{}`), over laravel-rust broadcasting.
//!
//! Payloads carry no content: run counts only, and an empty signal for notifications, so
//! everything the renderer shows still comes through the scoped HTTP poll. Subscriptions are
//! authorized against the actor and the login session: a run channel only for the actor and
//! session that started the run ([`bind_run`]) and only while the application's own re-check
//! agrees, the notifications channel only for the signed-in actor's own key.
//!
//! Signing out does not close a socket that already subscribed: the framework has no hook for
//! it. The renderer reconnects on the next full load, and the payloads carry nothing, so a
//! stale subscription learns only that something changed. Applications that need more close
//! the Reverb connection themselves.
//!
//! ```no_run
//! use laravel::broadcast::Channels;
//! use laravel::http::Request;
//! use laravel::routing::Params;
//!
//! fn actor_key(request: &Request) -> Option<String> {
//!     // the authenticated user's channel key, such as `admin-7`; None for a guest
//! #   None
//! }
//!
//! async fn still_allowed(actor: &str, run: &xitekit_core::RunId) -> laravel::Result<bool> {
//!     // look the run up again: started by `actor`, not expired, its table still allowed
//! #   Ok(false)
//! }
//!
//! pub fn routes(channel: &mut Channels) {
//!     channel.private("xk.run.{run}", run);
//!     channel.private("xk.notifications.{actor}", notifications);
//! }
//!
//! async fn run(Params(run): Params<String>, request: Request) -> laravel::Result<bool> {
//!     let actor = actor_key(&request);
//!     xitekit_laravel_rust::authorize_run_channel(&request, actor.as_deref(), &run, async |id| {
//!         still_allowed(actor.as_deref().unwrap_or_default(), id).await
//!     })
//!     .await
//! }
//!
//! async fn notifications(Params(channel): Params<String>, request: Request) -> laravel::Result<bool> {
//!     let actor = actor_key(&request);
//!     Ok(xitekit_laravel_rust::authorize_notifications_channel(&channel, actor.as_deref()))
//! }
//! ```

use laravel::broadcast;
use laravel::http::{Middleware, Next, Request, Response};
use serde::{Deserialize, Serialize};
use xitekit_core::{
    NOTIFICATIONS_CHANGED_EVENT, NotificationSettings, NotificationsChanged, RUN_PROGRESS_EVENT,
    RunId, RunProgress,
};

/// The fields of a channel authorization request (`channel_name`, `socket_id`), which
/// [`trim_strings`](crate::trim_strings) never trims: a name with a trailing space is refused,
/// not trimmed into the actor's own channel and granted (D137).
pub const CHANNEL_AUTH_FIELDS: [&str; 2] = ["channel_name", "socket_id"];

/// Global middleware for the framework's channel authorization endpoint (`POST
/// /broadcasting/auth` by default): every answer there gets `Cache-Control: no-store` exactly
/// (D132), where the framework sends `no-store, private`. A signed channel grant is a
/// credential, and no cache may keep it. The framework's `400` for a malformed channel name
/// becomes the same bare `403` as every refused name (D137).
///
/// ```no_run
/// use laravel::prelude::*;
///
/// Application::configure().with_middleware(|middleware, _| {
///     middleware.append(xitekit_laravel_rust::ChannelAuthNoStore::at("/broadcasting/auth"));
/// });
/// ```
#[derive(Debug, Clone)]
pub struct ChannelAuthNoStore {
    path: String,
}

impl ChannelAuthNoStore {
    /// For the channel authorization endpoint at `path`, which starts with `/`. A trailing `/`
    /// does not matter, on `path` or on the request: the router reaches the endpoint either way.
    #[must_use]
    pub fn at(path: impl Into<String>) -> Self {
        let path = path.into();
        debug_assert!(path.starts_with('/'), "a channel auth path starts with /");
        let trimmed = path.trim_end_matches('/');
        Self {
            path: if trimmed.is_empty() {
                "/".to_owned()
            } else {
                trimmed.to_owned()
            },
        }
    }
}

impl Middleware for ChannelAuthNoStore {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let path = request.uri().path();
        let here = path == self.path || path.trim_end_matches('/') == self.path;
        let response = next.run(request).await;
        if !here {
            return Ok(response);
        }
        // D137: a name the framework cannot read (a trailing space) is refused like any other
        // name, with the bare `403`, never a `400` that tells malformed from foreign.
        let response = if response.status() == laravel::http::StatusCode::BAD_REQUEST {
            // Status and body of the framework's own refusal; the other headers the inner
            // layers set (session, `XSRF-TOKEN`) stay.
            let mut refusal = laravel::http::IntoResponse::into_response((
                laravel::http::StatusCode::FORBIDDEN,
                laravel::http::Json(serde_json::json!({"message": "Forbidden"})),
            ));
            let body_headers = [
                laravel::http::header::CONTENT_TYPE,
                laravel::http::header::CONTENT_LENGTH,
            ];
            for (name, value) in response.headers() {
                if !body_headers.contains(name) {
                    refusal.headers_mut().append(name.clone(), value.clone());
                }
            }
            refusal
        } else {
            response
        };
        Ok(crate::two_factor::no_store(response))
    }
}

/// Session key of the runs this login session started, with their actor.
const RUNS_KEY: &str = "_xk_runs";

/// Most run ids a session keeps for channel authorization; the oldest go first, and their
/// polls and channels then answer as for an unknown run.
pub const MAX_BOUND_RUNS: usize = 32;

/// Shortest run id [`bind_run`] accepts: 22 URL-safe characters carry at least 128 bits, as D82
/// asks of an id that names a channel.
pub const MIN_CHANNEL_RUN_ID: usize = 22;

#[derive(Debug, Default, Serialize, Deserialize)]
struct BoundRuns {
    actor: String,
    runs: Vec<String>,
}

/// Whether `actor` may name a notifications channel: `[a-z0-9_-]{1,64}`, one channel segment.
/// Compose a key from guard and id with one fixed separator and no separator inside either part
/// (`admin-7`), so two actors never share a key.
#[must_use]
pub fn is_channel_actor(actor: &str) -> bool {
    (1..=64).contains(&actor.len())
        && actor
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn notifications_name(actor: &str) -> laravel::Result<String> {
    if is_channel_actor(actor) {
        Ok(format!("xk.notifications.{actor}"))
    } else {
        Err(laravel::Error::msg(
            "notifications channel: the actor key is not `[a-z0-9_-]{1,64}`",
        ))
    }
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
    let mut settings = settings;
    settings.channel = Some(format!("private-{}", notifications_name(actor)?));
    Ok(settings)
}

/// Bind `run` to `actor` in this login session when the run starts (with
/// [`crate::run_request`]): only this actor in this session may then subscribe to its progress
/// channel ([`authorize_run_channel`]). Binding for another actor than the one bound before
/// forgets the earlier runs, and so does a new sign-in ([`crate::revoke_locked_states`]).
///
/// The id must come from a CSPRNG ([`crate::new_run_id`], or `laravel::str::random(32)`): the length check
/// cannot tell a counter or a timestamp padded to 22 characters from a random one.
///
/// # Errors
///
/// A server error when the route runs without the session, or when `run` is shorter than
/// [`MIN_CHANNEL_RUN_ID`] (a guessable channel name).
pub fn bind_run(request: &Request, actor: &str, run: &RunId) -> laravel::Result<()> {
    if run.as_str().len() < MIN_CHANNEL_RUN_ID {
        return Err(laravel::Error::msg(
            "run channel: a run id needs at least 22 characters (128 bits)",
        ));
    }
    let session = request.session()?;
    let mut bound = session
        .get::<BoundRuns>(RUNS_KEY)
        .filter(|bound| bound.actor == actor)
        .unwrap_or_else(|| BoundRuns {
            actor: actor.to_owned(),
            runs: Vec::new(),
        });
    bound.runs.retain(|id| id != run.as_str());
    bound.runs.push(run.as_str().to_owned());
    let excess = bound.runs.len().saturating_sub(MAX_BOUND_RUNS);
    bound.runs.drain(..excess);
    session.put(RUNS_KEY, &bound);
    Ok(())
}

/// Forget `run` in this session once it is over and nobody needs its progress any more.
///
/// # Errors
///
/// A server error when the route runs without the session.
pub fn unbind_run(request: &Request, run: &RunId) -> laravel::Result<()> {
    let session = request.session()?;
    if let Some(mut bound) = session.get::<BoundRuns>(RUNS_KEY) {
        bound.runs.retain(|id| id != run.as_str());
        session.put(RUNS_KEY, &bound);
    }
    Ok(())
}

pub(crate) fn end_login(session: &laravel::session::Session) {
    session.forget(RUNS_KEY);
}

/// Authorize a subscription to `private-xk.run.{run}` (D82 item 4): `signed_in` (the
/// authenticated actor's key, `None` for a guest) bound `run` in this login session
/// ([`bind_run`]), and `still_allowed` (the application's own lookup: the run belongs to that
/// actor, is not expired, and its table is still allowed) says yes. Anything else is `false`,
/// so the framework answers the same `403`; `still_allowed` runs only after the binding holds.
///
/// # Errors
///
/// A server error without the session, and `still_allowed`'s own error.
pub async fn authorize_run_channel<F>(
    request: &Request,
    signed_in: Option<&str>,
    run: &str,
    still_allowed: F,
) -> laravel::Result<bool>
where
    F: AsyncFnOnce(&RunId) -> laravel::Result<bool>,
{
    let (Some(signed_in), Some(run)) = (signed_in, RunId::new(run)) else {
        return Ok(false);
    };
    if !run_is_bound(request, signed_in, &run)? {
        return Ok(false);
    }
    still_allowed(&run).await
}

/// Whether `actor` bound `run` in this login session ([`bind_run`]). Gate a run poll on it
/// before looking the run up (D132): a run another actor or an earlier sign-in started then
/// gets the same `404` as an unknown one, wherever the application keeps the progress. Runs
/// evicted past [`MAX_BOUND_RUNS`] and runs forgotten with [`unbind_run`] are no longer bound.
///
/// # Errors
///
/// A server error when the route runs without the session.
pub fn run_is_bound(request: &Request, actor: &str, run: &RunId) -> laravel::Result<bool> {
    Ok(request
        .session()?
        .get::<BoundRuns>(RUNS_KEY)
        .is_some_and(|bound| {
            bound.actor == actor && bound.runs.iter().any(|id| id == run.as_str())
        }))
}

/// Authorize a subscription to `private-xk.notifications.{channel_actor}` (D82 item 4): only
/// for `signed_in`, the authenticated actor's own channel key (`None` for a guest), which must
/// be a channel key ([`is_channel_actor`]).
#[must_use]
pub fn authorize_notifications_channel(channel_actor: &str, signed_in: Option<&str>) -> bool {
    signed_in.is_some_and(|signed_in| is_channel_actor(signed_in) && channel_actor == signed_in)
}

/// Broadcast `progress` on the run's channel as `xk.run.progress` (D82 item 2), the payload
/// exactly `runProgress`. Send it when the counts change (at most about four a second) and once
/// with `finished: true`. The send is queued, so with several workers events may arrive out of
/// order; the renderer ignores counts that go backwards and polling stays the authority.
///
/// # Errors
///
/// The broadcast's own error (connection not configured, queue unavailable).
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
    broadcast::private(notifications_name(actor)?)
        .send(NOTIFICATIONS_CHANGED_EVENT, NotificationsChanged::default())
        .await
}

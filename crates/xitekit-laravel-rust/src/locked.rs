//! Locked state tokens (D66): handles issued by the backend that owns a table or a form, kept
//! in the session and bound to actor, login session, target, use and record.
//!
//! A token only names the state the application stores itself (the selection of a table for
//! an actor, the locked values of a form for an actor and record), so it carries nothing but
//! 240 random bits. [`issue_locked_state`] hands one out in the answer that carries the state
//! (the page, a selection answer, a form load); [`check_locked_state`] tells whether a returned
//! token still resolves.
//!
//! The login session is the set of tokens kept under one actor in the session: it survives a
//! session-id regeneration and is replaced as soon as an issue or check comes from another
//! actor, so a token issued to a guest never resolves after sign-in. Signing out invalidates
//! the session, and its tokens with it. **Call [`revoke_locked_states`] right after every
//! sign-in** (`auth.login(..)` keeps the session data) and every impersonation start or stop,
//! so a sign-in as the same actor, or A → B → A without a xitekit call in between, starts a
//! new login session too; and after a password change in the session that made it. Name the
//! actor with its guard when there are several (`"admin:7"`).
//!
//! Tokens live in the session, so use a server-side session driver (`database`, `redis`): with
//! the `cookie` driver a replayed older cookie brings revoked and rotated tokens back, and 64
//! tokens do not fit a cookie. The session is read, changed and written per request without a
//! lock, so two requests that issue tokens at the same moment can lose one of them; the
//! client then gets a refusal and reloads.
//!
//! Order (D66 item 6): session, CSRF, ability and scope first, then the token, then
//! validation of `fields` or `values`, the lock comparison and any side effect. A token that
//! does not resolve is refused with [`refuse_locked_state`], the same answer for every reason,
//! never by trusting the body and never with a `409`. The token is never logged nor put in a
//! URL, `return`, `Location`, toast or message: [`LockedState`]'s `Debug` leaves it out.
//!
//! The routes need the session (the `web` group). A plain-JSON client without a session binds
//! to its credential instead, which this module does not cover.

use laravel::http::Request;
use serde::{Deserialize, Serialize};
use xitekit_core::{Key, LockedState};

/// How long a token resolves after it is issued, in seconds: its `expiresAt`.
pub const LOCKED_STATE_TTL: i64 = 12 * 60 * 60;

/// How long a token keeps resolving after a newer one was issued for the same target, use and
/// record, in seconds (D66 item 4): a request in flight or a second tab still resolves.
pub const LOCKED_STATE_GRACE: i64 = 5 * 60;

/// Live tokens kept per target, use and record; the oldest is dropped first.
pub const MAX_LOCKED_STATES_PER_SCOPE: usize = 4;

/// Live tokens kept per login session; the one that expires first is dropped first, so with
/// more scopes open than this, the oldest are refused and reload.
pub const MAX_LOCKED_STATES: usize = 64;

/// The message of a refused token (D66 item 8).
pub const LOCKED_STATE_MESSAGE: &str = "This page is out of date. Reload it and try again.";

const SESSION_KEY: &str = "_xk_locked";

/// Characters of a token: `laravel::str::random` draws letters and digits from the operating
/// system's CSPRNG, so 40 of them hold about 238 bits.
const TOKEN_LENGTH: usize = 40;

/// What a token is bound to besides the login session: the actor, the table or form id, the
/// use, and for locked form values the record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockScope {
    actor: String,
    scope: String,
}

impl LockScope {
    /// The state of table `table` (its selection and the run on it, one token for both) for
    /// `actor`, the authenticated user's id (`""` for a guest).
    pub fn table(actor: impl Into<String>, table: &str) -> Self {
        Self {
            actor: actor.into(),
            scope: format!("table:{}:{table}", table.len()),
        }
    }

    /// The locked values of form `form` for `actor` on `record`, or on a create with `None`.
    pub fn form(actor: impl Into<String>, form: &str, record: Option<&Key>) -> Self {
        let record = match record {
            Some(Key::Int(int)) => format!("i{int}"),
            Some(Key::Str(key)) => format!("s{}:{key}", key.len()),
            None => "create".to_owned(),
        };
        Self {
            actor: actor.into(),
            scope: format!("form:{}:{form}:{record}", form.len()),
        }
    }
}

/// Whether a returned token resolves ([`check_locked_state`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum LockedStateCheck {
    /// No token was sent: use the stored state as before (D66 item 7).
    Absent,
    /// The token resolves: use the stored state it names.
    Resolved,
    /// The token does not resolve: answer [`refuse_locked_state`] and change nothing.
    Refused,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Login {
    actor: String,
    tokens: Vec<Issued>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Issued {
    token: String,
    scope: String,
    expires: i64,
}

fn now() -> i64 {
    laravel::now().timestamp().as_second()
}

/// The login session of `actor`: the stored one, or a new, empty one when the session holds
/// another actor's (which revokes every token it held).
fn login(session: &laravel::session::Session, actor: &str) -> (Login, bool) {
    match session.get::<Login>(SESSION_KEY) {
        Some(login) if login.actor == actor => (login, false),
        _ => (
            Login {
                actor: actor.to_owned(),
                tokens: Vec::new(),
            },
            true,
        ),
    }
}

/// Issue a token for `scope` and keep it in the session. Older tokens of the same scope stay
/// resolvable for [`LOCKED_STATE_GRACE`] seconds at most.
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_core::{SelectedRows, Selection};
/// use xitekit_laravel_rust::{LockScope, issue_locked_state};
///
/// async fn selection(request: Request) -> laravel::Result<Json<Selection>> {
///     let rows = SelectedRows::default(); // the stored selection for (table id, actor)
///     let mut selection = rows.selection(0);
///     selection.state = Some(issue_locked_state(&request, &LockScope::table("7", "items"))?);
///     Ok(Json(selection))
/// }
/// ```
///
/// # Errors
///
/// A server error when the route runs without the session.
pub fn issue_locked_state(request: &Request, scope: &LockScope) -> laravel::Result<LockedState> {
    let session = request.session()?;
    let (mut login, _) = login(session, &scope.actor);
    let now = now();
    login.tokens.retain(|issued| issued.expires > now);
    for issued in login
        .tokens
        .iter_mut()
        .filter(|issued| issued.scope == scope.scope)
    {
        issued.expires = issued.expires.min(now + LOCKED_STATE_GRACE);
    }
    let expires = now + LOCKED_STATE_TTL;
    let token = laravel::str::random(TOKEN_LENGTH);
    login.tokens.push(Issued {
        token: token.clone(),
        scope: scope.scope.clone(),
        expires,
    });
    // Oldest first within the scope, then the soonest to expire across the login session.
    while login
        .tokens
        .iter()
        .filter(|issued| issued.scope == scope.scope)
        .count()
        > MAX_LOCKED_STATES_PER_SCOPE
    {
        if let Some(at) = login
            .tokens
            .iter()
            .position(|issued| issued.scope == scope.scope)
        {
            login.tokens.remove(at);
        }
    }
    while login.tokens.len() > MAX_LOCKED_STATES {
        if let Some(at) = login
            .tokens
            .iter()
            .enumerate()
            .min_by_key(|(_, issued)| issued.expires)
            .map(|(at, _)| at)
        {
            login.tokens.remove(at);
        }
    }
    session.put(SESSION_KEY, &login);
    let expires_at = laravel::time::Timestamp::from_second(expires)
        .map_err(|_| laravel::abort(500))?
        .strftime("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    Ok(LockedState::new(token).expires_at(expires_at))
}

/// Whether `sent`, the token a request returned, resolves for `scope`. A token that is unknown,
/// expired, dropped, revoked, or bound to another actor, login session, target, use or record
/// is [`LockedStateCheck::Refused`], one answer for all of them. The tokens are compared in
/// constant time, every live one each time.
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_core::{CommandKind, CommandScope, Command, RunStarted, Table};
/// use xitekit_laravel_rust::{LockScope, LockedStateCheck, check_locked_state, refuse_locked_state};
///
/// async fn run(Params(key): Params<String>, mut request: Request) -> laravel::Result<Json<RunStarted>> {
///     let table = Table::new("items").command(Command::new("archive", CommandScope::Bulk, CommandKind::Action).icon("i-lucide-archive"));
///     let (action, run) = xitekit_laravel_rust::run_request(&mut request, &table, &key).await?;
///     // ability (403) first, then the token, then `fields` (422) and the run
///     let scope = LockScope::table("7", "items");
///     if check_locked_state(&request, &scope, run.state.as_ref())? == LockedStateCheck::Refused {
///         return Err(refuse_locked_state(action.key.clone()));
///     }
///     # unimplemented!()
/// }
/// ```
///
/// # Errors
///
/// A server error when the route runs without the session.
pub fn check_locked_state(
    request: &Request,
    scope: &LockScope,
    sent: Option<&LockedState>,
) -> laravel::Result<LockedStateCheck> {
    let Some(sent) = sent else {
        return Ok(LockedStateCheck::Absent);
    };
    let session = request.session()?;
    let (login, replaced) = login(session, &scope.actor);
    if replaced {
        session.put(SESSION_KEY, &login);
    }
    let now = now();
    let resolves = login.tokens.iter().fold(false, |found, issued| {
        let same = constant_time_eq(issued.token.as_bytes(), sent.token.as_bytes());
        found | (same & (issued.scope == scope.scope) & (issued.expires > now))
    });
    Ok(if resolves {
        LockedStateCheck::Resolved
    } else {
        LockedStateCheck::Refused
    })
}

/// End the tokens of this session's login session, the D69 upload tokens and the D73 parent
/// handles included. Call it
/// right after a sign-in or an impersonation start or stop, and after a password change in the
/// session that made it.
/// It reaches this session only: other sessions of the actor lose their tokens when they are
/// signed out.
///
/// # Errors
///
/// A server error when the route runs without the session.
pub fn revoke_locked_states(request: &Request) -> laravel::Result<()> {
    let session = request.session()?;
    session.forget(SESSION_KEY);
    crate::upload::end_login(session);
    crate::parent::end_login(session);
    crate::realtime::end_login(session);
    crate::confirm::end_login(session);
    Ok(())
}

/// The refusal of a token that does not resolve (D66 item 8): `422` with
/// `validation-error.schema.json` and [`LOCKED_STATE_MESSAGE`] under `key`, the command key of
/// a run or a key of the server's choice on a form submit (D27). Behind
/// [`PageForm`](crate::PageForm), an Inertia submit gets the `303` of D20 instead.
pub fn refuse_locked_state(key: impl Into<String>) -> laravel::Error {
    crate::invalid(&xitekit_core::validation_error(
        key.into(),
        crate::tr(LOCKED_STATE_MESSAGE),
    ))
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter()
        .zip(right)
        .fold(0u8, |diff, (a, b)| diff | (a ^ b))
        == 0
}

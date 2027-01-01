//! The `profile.mcp` page and its calls (D242) for personal tokens: list, create, change the
//! level, revoke; and the agents connected through OAuth (one per live grant): change the level,
//! revoke.
//!
//! Wiring, in the web group (session and CSRF), for a signed-in actor:
//!
//! - `GET` the settings page with [`McpServer::profile_form`];
//! - `POST /_xk/profile/mcp/{*path}` to [`McpServer::profile_action`] with the path after the
//!   endpoint (`tokens`, `tokens/{id}/level`, `tokens/{id}/revoke`, `connections/{id}/level`,
//!   `connections/{id}/revoke`).

use laravel::auth::Auth;
use laravel::http::StatusCode;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde_json::{Map, Value};
use xitekit_core::auth::{
    self as core_auth, McpItemAction, McpLevel, McpMaxLevel, McpReauth, McpResponse, McpState,
    McpToken,
};
use xitekit_core::{Form, validation_error};

use xitekit_core::auth::{McpClient, McpConnection};
use xitekit_mcp::oauth::uri::check_redirect;

use super::clients;
use super::consent::client_view;
use super::grants::{self, Grant};
use super::tokens::{self, Owner, Refused, StoredToken};
use super::{McpApp, McpServer, OAuthAudit};
use crate::two_factor::{TwoFactor, TwoFactorStore, no_store};

/// What the profile shows for a connection whose client cannot be shown as stored.
const UNKNOWN_CLIENT: &str = "Unknown app";
const UNKNOWN_HOST: &str = "unknown.invalid";

/// How recent a primary sign-in re-authenticates an actor without password or two-factor.
const SIGNIN_SECONDS: i64 = 5 * 60;

/// What the actor is told about (D242 item 3); the application sends it by its own channels.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum McpEvent {
    /// A personal token was created.
    TokenCreated {
        /// Its name.
        name: String,
        /// Its level.
        level: McpLevel,
    },
    /// A personal token's level was raised (its secret rotated).
    TokenRaised {
        /// Its name.
        name: String,
        /// The new level.
        level: McpLevel,
    },
    /// An app was connected over OAuth: its first code was exchanged.
    Connected {
        /// The client's name.
        client: String,
        /// The level it reaches now.
        level: McpLevel,
    },
    /// A connection's level was raised.
    ConnectionRaised {
        /// The client's name.
        client: String,
        /// The new level.
        level: McpLevel,
    },
    /// A connection was ended by a security rule: `code_replay` or `refresh_reuse`.
    ConnectionEnded {
        /// The client's name.
        client: String,
        /// Why.
        reason: &'static str,
    },
}

/// `YYYY-MM-DDTHH:MM:SSZ`, the instant format of the wire (D242).
fn instant(at: Timestamp) -> String {
    at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn wire_token(token: &StoredToken, cap: McpMaxLevel) -> Option<McpToken> {
    let level = token.level()?;
    let mut wire = McpToken::new(
        token.id,
        token.name.clone().unwrap_or_default(),
        level,
        token.prefix.clone(),
        instant(token.created_at),
        instant(token.expires_at),
    );
    if let Some(used) = token.last_used_at {
        wire = wire.last_used_at(instant(used));
    }
    if cap == McpMaxLevel::None {
        wire = wire.actions([McpItemAction::Revoke]);
    }
    Some(wire)
}

pub(super) fn error_body(status: StatusCode, message: &str) -> Response {
    no_store((status, Json(xitekit_core::ErrorBody::new(message))).into_response())
}

pub(super) fn forbidden() -> Response {
    error_body(
        StatusCode::FORBIDDEN,
        xitekit_core::forbidden().message.as_str(),
    )
}

fn not_found() -> Response {
    error_body(StatusCode::NOT_FOUND, &crate::tr("Not Found"))
}

pub(super) fn unprocessable(field: &str, message: &str) -> Response {
    no_store(crate::invalid(&validation_error(field, crate::tr(message))).into_response())
}

fn answer(response: &McpResponse) -> Response {
    no_store(match serde_json::to_value(response) {
        Ok(body) => Json(body).into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(xitekit_core::ErrorBody::new("Server Error")),
        )
            .into_response(),
    })
}

pub(super) fn level_of(body: &Map<String, Value>) -> Option<McpLevel> {
    let text = body.get("level")?.as_str()?;
    McpLevel::ALL
        .into_iter()
        .find(|level| level.as_str() == text)
}

pub(super) async fn read_body(
    request: &mut Request,
) -> laravel::Result<(Map<String, Value>, Map<String, Value>)> {
    request.load_input().await?;
    let body = request
        .content()
        .filter(|bytes| !bytes.is_empty())
        .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok());
    let Some(Value::Object(mut body)) = body else {
        return Ok((Map::new(), Map::new()));
    };
    let values = match body.remove("values") {
        Some(Value::Object(values)) => values,
        _ => Map::new(),
    };
    Ok((values, body))
}

impl<A: McpApp> McpServer<A> {
    /// The actor's `profile.mcp` state: personal tokens, the cap, limits, and how create and a
    /// raise re-authenticate (two-factor code, else password, else a recent sign-in).
    ///
    /// # Errors
    ///
    /// Store failures.
    pub async fn profile_state<S: TwoFactorStore<A::User>>(
        &self,
        two_factor: &TwoFactor<A::User, S>,
        user: &A::User,
    ) -> laravel::Result<McpState> {
        let owner = owner::<A>(user)?;
        let cap = self.app().max_level(user).await?;
        let tokens = tokens::list(&owner)
            .await?
            .iter()
            .filter_map(|token| wire_token(token, cap))
            .collect();
        let mut connections = Vec::new();
        for grant in grants::list(&owner).await? {
            if let Some(connection) = self.wire_connection(&grant, cap).await? {
                connections.push(connection);
            }
        }
        Ok(McpState::new(
            self.app().mcp_url(),
            cap,
            reauth_kind(two_factor, user).await?,
            tokens,
            connections,
            self.app().limits(),
        ))
    }

    /// The `profile.mcp` form of the signed-in actor; `None` while the session is
    /// impersonated: answer `403` then (D242 item 1).
    ///
    /// # Errors
    ///
    /// Store failures.
    pub async fn profile_form<S: TwoFactorStore<A::User>>(
        &self,
        request: &Request,
        two_factor: &TwoFactor<A::User, S>,
        user: &A::User,
    ) -> laravel::Result<Option<Form>> {
        if self.app().impersonated(request) {
            return Ok(None);
        }
        Ok(Some(core_auth::profile_mcp(
            self.profile_state(two_factor, user).await?,
        )))
    }

    /// `POST {endpoint}/{path}` of `profile.mcp` (D242 item 3): a plain-JSON call
    /// (`X-Xitekit: 1`; `400` with `X-Inertia`) of a signed-in actor (`401`), `403` while
    /// impersonated or for an action the state does not offer, the bare `404` for an id that is
    /// unknown or another actor's. Every answer is `no-store`; the body is never logged.
    ///
    /// # Errors
    ///
    /// Store, cache and session failures.
    pub async fn profile_action<S: TwoFactorStore<A::User>>(
        &self,
        request: &mut Request,
        auth: &Auth<A::User>,
        two_factor: &TwoFactor<A::User, S>,
        path: &str,
    ) -> laravel::Result<Response> {
        if request.header("x-inertia").is_some()
            || request.header(crate::XITEKIT_HEADER).map(str::trim) != Some("1")
        {
            return Ok(error_body(StatusCode::BAD_REQUEST, "Bad Request"));
        }
        let Some(user) = auth.user().await? else {
            return Ok(error_body(StatusCode::UNAUTHORIZED, "Unauthenticated."));
        };
        if self.app().impersonated(request) {
            return Ok(forbidden());
        }
        let segments: Vec<&str> = path.trim_matches('/').split('/').collect();
        match segments.as_slice() {
            ["tokens"] => self.create(request, auth, two_factor, &user).await,
            ["tokens", id, "level"] => match id.parse::<i64>() {
                Ok(id) => self.change(request, auth, two_factor, &user, id).await,
                Err(_) => Ok(not_found()),
            },
            ["connections", id, "level"] => match id.parse::<i64>() {
                Ok(id) => {
                    self.change_connection(request, auth, two_factor, &user, id)
                        .await
                }
                Err(_) => Ok(not_found()),
            },
            ["connections", id, "revoke"] => match id.parse::<i64>() {
                Ok(id) => {
                    let owner = owner::<A>(&user)?;
                    let client_id = match grants::find_live(&owner, id).await? {
                        Some(grant) => client_id_of(&grant).await,
                        None => return Ok(not_found()),
                    };
                    if !grants::revoke(&owner, id).await? {
                        return Ok(not_found());
                    }
                    let audit = OAuthAudit::new("mcp.oauth.connection_revoked", &owner, &client_id)
                        .grant(id);
                    self.audit_oauth(&audit).await;
                    Ok(answer(&McpResponse::Revoked))
                }
                Err(_) => Ok(not_found()),
            },
            ["tokens", id, "revoke"] => match id.parse::<i64>() {
                Ok(id) => {
                    let owner = owner::<A>(&user)?;
                    Ok(if tokens::revoke(&owner, id).await? {
                        answer(&McpResponse::Revoked)
                    } else {
                        not_found()
                    })
                }
                Err(_) => Ok(not_found()),
            },
            _ => Ok(not_found()),
        }
    }

    async fn create<S: TwoFactorStore<A::User>>(
        &self,
        request: &mut Request,
        auth: &Auth<A::User>,
        two_factor: &TwoFactor<A::User, S>,
        user: &A::User,
    ) -> laravel::Result<Response> {
        let (values, body) = read_body(request).await?;
        let state = self.profile_state(two_factor, user).await?;
        if !state.offers_create() {
            return Ok(forbidden());
        }
        let Some(level) = level_of(&body) else {
            return Ok(unprocessable("level", "Choose a level."));
        };
        let name = body.get("name").and_then(Value::as_str).unwrap_or("");
        let days = match body.get("days") {
            None | Some(Value::Null) => None,
            Some(value) => match value.as_u64().and_then(|days| u32::try_from(days).ok()) {
                Some(days) => Some(days),
                None => return Ok(unprocessable("days", "Choose a lifetime in days.")),
            },
        };
        // Refused before re-authenticating: a request that cannot pass never spends a code.
        if let Err(refused) =
            tokens::check_create(name, level, days, state.max_level, &state.limits)
        {
            return Ok(refusal(refused));
        }
        if let Err(refusal) = self
            .reauthenticate(request, auth, two_factor, user, &values, state.reauth)
            .await?
        {
            return Ok(refusal);
        }
        let owner = owner::<A>(user)?;
        let issued = match tokens::create(&owner, name, level, days, state.max_level, &state.limits)
            .await?
        {
            Ok(issued) => issued,
            Err(refused) => return Ok(refusal(refused)),
        };
        let Some(token) = wire_token(&issued.token, state.max_level) else {
            return Err(laravel::Error::msg("a created MCP token has no level"));
        };
        self.notify(
            user,
            McpEvent::TokenCreated {
                name: token.name.clone(),
                level,
            },
        )
        .await;
        Ok(answer(&McpResponse::Secret {
            token,
            secret: issued.secret.expose().to_owned(),
        }))
    }

    async fn change<S: TwoFactorStore<A::User>>(
        &self,
        request: &mut Request,
        auth: &Auth<A::User>,
        two_factor: &TwoFactor<A::User, S>,
        user: &A::User,
        id: i64,
    ) -> laravel::Result<Response> {
        let (values, body) = read_body(request).await?;
        let state = self.profile_state(two_factor, user).await?;
        let Some(current) = state
            .tokens
            .iter()
            .find(|token| token.id == xitekit_core::Key::from(id))
        else {
            return Ok(not_found());
        };
        if !current.actions.contains(&McpItemAction::Level) {
            return Ok(forbidden());
        }
        let Some(level) = level_of(&body) else {
            return Ok(unprocessable("level", "Choose a level."));
        };
        let owner = owner::<A>(user)?;
        let was =
            match tokens::check_level(&owner, id, level, state.max_level, &state.limits).await? {
                Ok(was) => was,
                Err(refused) => return Ok(level_refusal(refused)),
            };
        if level > was
            && let Err(refusal) = self
                .reauthenticate(request, auth, two_factor, user, &values, state.reauth)
                .await?
        {
            return Ok(refusal);
        }
        let (token, secret) =
            match tokens::change_level(&owner, id, was, level, state.max_level, &state.limits)
                .await?
            {
                Ok(changed) => changed,
                Err(refused) => return Ok(level_refusal(refused)),
            };
        let Some(wire) = wire_token(&token, state.max_level) else {
            return Err(laravel::Error::msg("a changed MCP token has no level"));
        };
        Ok(match secret {
            Some(secret) => {
                self.notify(
                    user,
                    McpEvent::TokenRaised {
                        name: wire.name.clone(),
                        level,
                    },
                )
                .await;
                answer(&McpResponse::Secret {
                    token: wire,
                    secret: secret.expose().to_owned(),
                })
            }
            None => answer(&McpResponse::Token(wire)),
        })
    }

    /// A grant as the profile lists it; `None` when its client is gone or cannot be shown.
    async fn wire_connection(
        &self,
        grant: &Grant,
        cap: McpMaxLevel,
    ) -> laravel::Result<Option<McpConnection>> {
        let Some(level) = grant.level() else {
            return Ok(None);
        };
        let Some(client) = clients::find_by_ref(grant.client_ref).await? else {
            return Ok(Some(
                McpConnection::new(
                    grant.id,
                    McpClient::new(crate::tr(UNKNOWN_CLIENT), UNKNOWN_HOST),
                    level,
                    instant(grant.created_at),
                    instant(grant.expires_at),
                )
                .actions([McpItemAction::Revoke]),
            ));
        };
        let shown = grant
            .redirect_uri
            .as_deref()
            .and_then(|uri| check_redirect(uri).ok())
            .map(|redirect| client_view(self.app(), &client, &redirect));
        let build = |client: McpClient, actions: &[McpItemAction]| {
            let mut wire = McpConnection::new(
                grant.id,
                client,
                level,
                instant(grant.created_at),
                instant(grant.expires_at),
            )
            .actions(actions.iter().copied());
            if let Some(used) = grant.last_used_at {
                wire = wire.last_used_at(instant(used));
            }
            wire
        };
        let actions: &[McpItemAction] = if cap == McpMaxLevel::None {
            &[McpItemAction::Revoke]
        } else {
            &[McpItemAction::Level, McpItemAction::Revoke]
        };
        if let Some(shown) = shown {
            let wire = build(shown, actions);
            if wire.problem().is_none() {
                return Ok(Some(wire));
            }
        }
        // A grant the page cannot show as stored (an old row, a name a refetched document
        // broke) is still listed, unverified and only revocable, so the actor can end it.
        tracing::warn!(target: "xitekit::mcp", grant = grant.id, "MCP connection shown degraded");
        Ok(Some(build(
            McpClient::new(crate::tr(UNKNOWN_CLIENT), UNKNOWN_HOST),
            &[McpItemAction::Revoke],
        )))
    }

    async fn change_connection<S: TwoFactorStore<A::User>>(
        &self,
        request: &mut Request,
        auth: &Auth<A::User>,
        two_factor: &TwoFactor<A::User, S>,
        user: &A::User,
        id: i64,
    ) -> laravel::Result<Response> {
        let (values, body) = read_body(request).await?;
        let state = self.profile_state(two_factor, user).await?;
        let Some(current) = state
            .connections
            .iter()
            .find(|connection| connection.id == xitekit_core::Key::from(id))
        else {
            return Ok(not_found());
        };
        if !current.actions.contains(&McpItemAction::Level) {
            return Ok(forbidden());
        }
        let Some(level) = level_of(&body) else {
            return Ok(unprocessable("level", "Choose a level."));
        };
        if state.max_level.level().is_none_or(|max| level > max) {
            return Ok(forbidden());
        }
        let was = current.level;
        let client = current.client.name.clone();
        let owner = owner::<A>(user)?;
        // Refused before re-authenticating: a change that cannot pass never spends a code.
        match grants::check_level(&owner, id, level, self.app().grant_days()).await? {
            Ok(_) => {}
            Err(grants::Refused::BadDays) => {
                return Ok(unprocessable(
                    "level",
                    "This connection is older than the level allows.",
                ));
            }
            Err(_) => return Ok(not_found()),
        }
        if level > was
            && let Err(refusal) = self
                .reauthenticate(request, auth, two_factor, user, &values, state.reauth)
                .await?
        {
            return Ok(refusal);
        }
        let grant = match grants::change_level(
            &owner,
            id,
            was,
            level,
            self.app().grant_days(),
            self.app().refresh_days(),
        )
        .await?
        {
            Ok(grant) => grant,
            Err(grants::Refused::NotFound) => return Ok(not_found()),
            Err(grants::Refused::BadDays) => {
                return Ok(unprocessable(
                    "level",
                    "This connection is older than the level allows.",
                ));
            }
            Err(_) => {
                return Ok(error_body(
                    StatusCode::CONFLICT,
                    &crate::tr("The connection changed meanwhile. Reload and try again."),
                ));
            }
        };
        if level != was {
            let audit = OAuthAudit::new(
                "mcp.oauth.connection_level",
                &owner,
                &client_id_of(&grant).await,
            )
            .grant(id)
            .level(level);
            self.audit_oauth(&audit).await;
        }
        let Some(wire) = self.wire_connection(&grant, state.max_level).await? else {
            return Err(laravel::Error::msg(
                "a changed MCP connection cannot be shown",
            ));
        };
        if level > was {
            self.notify(user, McpEvent::ConnectionRaised { client, level })
                .await;
        }
        Ok(answer(&McpResponse::Connection(wire)))
    }

    /// D242 item 1 and D243 item 6: a fresh two-factor code, else the current password, else a
    /// primary sign-in within the last 5 minutes.
    pub(super) async fn reauthenticate<S: TwoFactorStore<A::User>>(
        &self,
        request: &Request,
        auth: &Auth<A::User>,
        two_factor: &TwoFactor<A::User, S>,
        user: &A::User,
        values: &Map<String, Value>,
        kind: McpReauth,
    ) -> laravel::Result<Result<(), Response>> {
        Ok(match kind {
            McpReauth::Code => match two_factor
                .check_settings_code(request, user, values)
                .await?
            {
                Some(checked) => checked.map_err(no_store),
                None => Err(forbidden()),
            },
            McpReauth::Password => {
                crate::two_factor::check_password_field(request, auth, user, values)
                    .await?
                    .map_err(no_store)
            }
            _ => {
                if self.recent_signin(request) {
                    Ok(())
                } else {
                    Err(unprocessable(
                        "level",
                        "Sign in again, then repeat this within 5 minutes.",
                    ))
                }
            }
        })
    }

    /// Whether the actor's primary sign-in is at most 5 minutes old.
    pub(super) fn recent_signin(&self, request: &Request) -> bool {
        let now = Timestamp::from(laravel::now()).as_second();
        self.app()
            .signed_in_at(request)
            .is_some_and(|at| (0..=SIGNIN_SECONDS).contains(&(now - at.as_second())))
    }

    pub(super) async fn notify(&self, user: &A::User, event: McpEvent) {
        if let Err(cause) = self.app().notify(user, &event).await {
            tracing::error!(error = %cause, "MCP notification failed");
        }
    }

    pub(super) async fn audit_oauth(&self, entry: &OAuthAudit) {
        if let Err(cause) = self.app().oauth_audit(entry).await {
            tracing::error!(error = %cause, action = entry.action, "MCP OAuth audit failed");
        }
    }
}

/// The OAuth client id of `grant`, for an audit entry; `unknown` once the client row is gone.
/// A lookup failure is logged and also reads `unknown`: the change it describes stands.
async fn client_id_of(grant: &Grant) -> String {
    match clients::find_by_ref(grant.client_ref).await {
        Ok(Some(client)) => client.client_id,
        Ok(None) => "unknown".to_owned(),
        Err(cause) => {
            tracing::error!(error = %cause, "MCP client lookup for the audit failed");
            "unknown".to_owned()
        }
    }
}

fn refusal(refused: Refused) -> Response {
    match refused {
        Refused::TooMany | Refused::AboveCap => forbidden(),
        Refused::BadName => unprocessable("name", "Name it in 1 to 80 characters."),
        Refused::BadDays => unprocessable("days", "This lifetime is not allowed for the level."),
        Refused::Changed => error_body(
            StatusCode::CONFLICT,
            &crate::tr("The token changed meanwhile. Reload and try again."),
        ),
        _ => not_found(),
    }
}

/// A level change's refusal: the lifetime is the level's, so it is reported under `level`.
fn level_refusal(refused: Refused) -> Response {
    match refused {
        Refused::BadDays => unprocessable("level", "This token is older than the level allows."),
        other => refusal(other),
    }
}

pub(super) fn owner<A: McpApp>(user: &A::User) -> laravel::Result<Owner> {
    Owner::of(A::USER_TYPE, user)
        .ok_or_else(|| laravel::Error::msg("the actor's id cannot own MCP tokens"))
}

pub(super) async fn reauth_kind<U, S>(
    two_factor: &TwoFactor<U, S>,
    user: &U,
) -> laravel::Result<McpReauth>
where
    U: laravel::auth::Authenticatable,
    S: TwoFactorStore<U>,
{
    Ok(if two_factor.store().enrollment(user).await?.is_some() {
        McpReauth::Code
    } else if user.auth_password().is_some() {
        McpReauth::Password
    } else {
        McpReauth::Signin
    })
}

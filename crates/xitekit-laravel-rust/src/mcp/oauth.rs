//! The authorization server's back channel (brief §5.1, §5.4 steps 5 and 6, §5.5): the
//! discovery documents, the token endpoint and the revocation endpoint. Mount them outside the
//! `web` group: no session, no CSRF.
//!
//! A code exchange and a refresh run in one transaction with the code or refresh token row
//! locked: of two concurrent requests one claims it, the other sees the claim. Notifications
//! and bookkeeping follow the commit and never fail the answer.

use http_body_util::{BodyExt, Limited};
use laravel::db::{self, Driver};
use laravel::http::{StatusCode, header};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use xitekit_mcp::McpLevel;
use xitekit_mcp::oauth::metadata;
use xitekit_mcp::oauth::params::{MAX_PARAMS_BYTES, Params};
use xitekit_mcp::oauth::token::{
    self as token_request, ClientCredentials, RevokeTarget, TokenRequest, TokenResponse,
};
use xitekit_mcp::oauth::{OAuthError, OAuthErrorCode, pkce};
use xitekit_mcp::secret::{self, TokenKind};

use super::clients::{self, Client};
use super::grants::{self, ACCESS_SECONDS, Grant, LEEWAY_SECONDS};
use super::tokens::{self, Pair};
use super::{McpApp, McpEvent, McpServer, OAuthAudit};

/// Refused token and revocation requests from one address (an IPv6 /64) per minute before
/// any request from it answers `429`. Requests that succeed are never counted: hosted agents
/// share egress addresses.
const FAILURES_PER_MINUTE: u32 = 30;

/// The pair a rotation answered, sealed with the application key on the spent refresh token
/// so the same token presented again by its client within [`LEEWAY_SECONDS`] gets the same
/// pair (brief §5.4 step 6). Cleared by [`tokens::prune`].
#[derive(Serialize, Deserialize)]
struct Rotated {
    access: String,
    refresh: String,
    expires_in: u64,
    level: String,
}

#[derive(db::FromRow)]
struct CodeRow {
    id: i64,
    grant_id: i64,
    redirect_uri: String,
    code_challenge: String,
    expires_at: Timestamp,
    used_at: Option<Timestamp>,
}

#[derive(db::FromRow)]
struct RefreshRow {
    id: i64,
    grant_id: Option<i64>,
    level: String,
    expires_at: Timestamp,
    revoked_at: Option<Timestamp>,
    used_at: Option<Timestamp>,
    successor: Option<String>,
}

/// Something to tell an actor once the transaction committed.
struct Notice {
    user_id: String,
    audit: OAuthAudit,
    event: McpEvent,
}

/// The outcome of a grant request: the answer and what to tell.
struct Outcome {
    answer: Result<TokenResponse, OAuthError>,
    notices: Vec<Notice>,
}

impl Outcome {
    fn invalid() -> Self {
        Self::refused(OAuthError::invalid_grant("the grant is invalid"))
    }

    fn refused(error: OAuthError) -> Self {
        Self {
            answer: Err(error),
            notices: Vec::new(),
        }
    }

    fn answered(answer: TokenResponse) -> Self {
        Self {
            answer: Ok(answer),
            notices: Vec::new(),
        }
    }

    fn tell(mut self, grant: &Grant, client: &Client, event: McpEvent) -> Self {
        let (action, level, reason) = match &event {
            McpEvent::Connected { level, .. } => ("mcp.oauth.connected", Some(*level), None),
            McpEvent::ConnectionEnded { reason, .. } => {
                ("mcp.oauth.connection_ended", None, Some(*reason))
            }
            other => {
                debug_assert!(false, "not an OAuth connection event: {other:?}");
                ("mcp.oauth.connection_event", None, None)
            }
        };
        let mut audit = OAuthAudit::new(action, &grant.owner(), &client.client_id).grant(grant.id);
        audit.level = level;
        audit.reason = reason;
        self.notices.push(Notice {
            user_id: grant.user_id.clone(),
            audit,
            event,
        });
        self
    }
}

fn level_of(text: &str) -> Option<McpLevel> {
    McpLevel::ALL
        .into_iter()
        .find(|level| level.as_str() == text)
}

fn no_store(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    headers.insert(header::PRAGMA, header::HeaderValue::from_static("no-cache"));
    response
}

fn oauth_error(error: OAuthError, basic: bool) -> Response {
    let status = StatusCode::from_u16(error.status()).unwrap_or(StatusCode::BAD_REQUEST);
    let mut response = (status, Json(error.body())).into_response();
    if basic && status == StatusCode::UNAUTHORIZED {
        response.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            header::HeaderValue::from_static("Basic realm=\"oauth\""),
        );
    }
    no_store(response)
}

fn too_many(retry_after: u64) -> Response {
    let body = Json(OAuthError::invalid_request("too many refused requests").body());
    let mut response = (StatusCode::TOO_MANY_REQUESTS, body).into_response();
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, header::HeaderValue::from(retry_after));
    no_store(response)
}

fn public_document(document: Value) -> Response {
    let mut response = Json(document).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        header::HeaderValue::from_static("*"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("public, max-age=3600"),
    );
    response
}

/// The throttle key of `ip`: an IPv6 address by its /64.
fn failure_key(ip: std::net::IpAddr) -> String {
    let address = match ip {
        std::net::IpAddr::V6(v6) if v6.to_ipv4_mapped().is_none() => {
            let s = v6.segments();
            format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
        }
        other => other.to_canonical().to_string(),
    };
    format!("xkmcp:oauth-failed:{address}")
}

/// Counts a refused request of the address behind `key`.
async fn count_failure(key: &str) {
    if let Err(cause) = rate_limit::hit(key, Limit::per_minute(FAILURES_PER_MINUTE)).await {
        tracing::error!(error = %cause, "MCP OAuth rate limiter failed");
    }
}

/// Whether row locks are taken with `FOR UPDATE` (SQLite serializes writers instead).
fn locks_rows(driver: Driver) -> bool {
    !matches!(driver, Driver::Sqlite)
}

/// What a back-channel request carried: its form parameters and client credentials.
struct Form {
    params: Params,
    credentials: ClientCredentials,
}

impl<A: McpApp> McpServer<A> {
    /// `GET /.well-known/oauth-authorization-server` (and the path-inserted form when the
    /// issuer has a path): RFC 8414 metadata, CORS-open, cached an hour.
    pub fn authorization_server_metadata(&self) -> Response {
        public_document(metadata::authorization_server(self.issuer(), false))
    }

    /// `GET /.well-known/oauth-protected-resource/mcp` and
    /// `/.well-known/oauth-protected-resource`: RFC 9728 metadata, CORS-open, cached an hour.
    pub fn protected_resource_metadata(&self) -> Response {
        let info = self.app().info();
        public_document(metadata::protected_resource(
            self.resource(),
            self.issuer(),
            &info.name,
        ))
    }

    /// `POST /oauth/token`: the `authorization_code` and `refresh_token` grants
    /// (form-urlencoded, `no-store`).
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn oauth_token(&self, request: Request) -> laravel::Result<Response> {
        let key = failure_key(request.ip());
        let (form, client) = match self.back_channel(request, &key).await? {
            Ok(found) => found,
            Err(response) => return Ok(response),
        };
        let basic = form.credentials.basic;
        let parsed =
            token_request::parse_token_request(&form.params, self.resource(), self.allow_http());
        let outcome = match parsed {
            Err(error) => Outcome::refused(error),
            Ok(TokenRequest::AuthorizationCode {
                code,
                redirect_uri,
                code_verifier,
            }) => {
                db::transaction(async |tx| {
                    let lock = locks_rows(tx.driver());
                    self.exchange(&client, &code, &redirect_uri, &code_verifier, lock)
                        .await
                })
                .await?
            }
            Ok(TokenRequest::RefreshToken {
                refresh_token,
                level,
            }) => {
                db::transaction(async |tx| {
                    let lock = locks_rows(tx.driver());
                    self.refresh(&client, &refresh_token, level, lock).await
                })
                .await?
            }
            Ok(_) => Outcome::refused(OAuthError::new(
                OAuthErrorCode::UnsupportedGrantType,
                "only authorization_code and refresh_token are supported",
            )),
        };
        for notice in outcome.notices {
            self.audit_oauth(&notice.audit).await;
            self.tell(&notice.user_id, notice.event).await;
        }
        Ok(match outcome.answer {
            Ok(answer) => {
                if let Err(cause) = clients::touch(client.id).await {
                    tracing::error!(error = %cause, "MCP client bookkeeping failed");
                }
                no_store(Json(answer).into_response())
            }
            Err(error) => {
                count_failure(&key).await;
                oauth_error(error, basic)
            }
        })
    }

    /// `POST /oauth/revoke` (RFC 7009): an access or refresh token of the calling client ends
    /// its whole grant; any other token answers `200` and nothing changes.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn oauth_revoke(&self, request: Request) -> laravel::Result<Response> {
        let key = failure_key(request.ip());
        let (form, client) = match self.back_channel(request, &key).await? {
            Ok(found) => found,
            Err(response) => return Ok(response),
        };
        let target = match token_request::parse_revoke_request(&form.params) {
            Ok(target) => target,
            Err(error) => {
                count_failure(&key).await;
                return Ok(oauth_error(error, form.credentials.basic));
            }
        };
        if let RevokeTarget::Grant(presented) = target {
            let hash = secret::hash(&presented);
            let found = db::query!(
                "SELECT grant_id FROM xk_mcp_tokens WHERE token_hash = {hash} \
                 AND kind IN ('access', 'refresh')"
            )
            .select_one_as::<(Option<i64>,)>()
            .await?;
            if let Some((Some(grant_id),)) = found
                && let Some(grant) = grants::find(grant_id).await?
                && grant.client_ref == client.id
                && grants::end(grant.id, "client").await?
            {
                let audit = OAuthAudit::new(
                    "mcp.oauth.connection_ended",
                    &grant.owner(),
                    &client.client_id,
                )
                .grant(grant.id)
                .reason("client_revoked");
                self.audit_oauth(&audit).await;
            }
        }
        Ok(no_store(StatusCode::OK.into_response()))
    }

    /// The throttle, the form body and the client authentication shared by the token and
    /// revocation endpoints. Every refusal is counted against the address.
    async fn back_channel(
        &self,
        request: Request,
        key: &str,
    ) -> laravel::Result<Result<(Form, Client), Response>> {
        if let Err(throttled) =
            rate_limit::check(key, Limit::per_minute(FAILURES_PER_MINUTE)).await?
        {
            let wait = throttled.retry_after().as_secs().max(1);
            return Ok(Err(too_many(wait)));
        }
        let answer = self.read_client(request).await?;
        if answer.is_err() {
            count_failure(key).await;
        }
        Ok(answer)
    }

    async fn read_client(
        &self,
        request: Request,
    ) -> laravel::Result<Result<(Form, Client), Response>> {
        let form_type = request
            .header(header::CONTENT_TYPE)
            .and_then(|value| value.split(';').next())
            .is_some_and(|value| {
                value
                    .trim()
                    .eq_ignore_ascii_case("application/x-www-form-urlencoded")
            });
        let authorization = request.header(header::AUTHORIZATION).map(str::to_owned);
        let bad = |description: &'static str| {
            Ok(Err(oauth_error(
                OAuthError::invalid_request(description),
                false,
            )))
        };
        if !form_type {
            return bad("the body must be application/x-www-form-urlencoded");
        }
        let (_, body) = request.into_http().into_parts();
        let Ok(body) = Limited::new(body, MAX_PARAMS_BYTES).collect().await else {
            return bad("the body is too large or unreadable");
        };
        let body = body.to_bytes();
        let Ok(text) = std::str::from_utf8(&body) else {
            return bad("the body is not UTF-8");
        };
        let params = match Params::parse(text) {
            Ok(params) => params,
            Err(error) => return Ok(Err(oauth_error(error, false))),
        };
        let credentials = match token_request::client_credentials(authorization.as_deref(), &params)
        {
            Ok(credentials) => credentials,
            Err(error) => return Ok(Err(oauth_error(error, authorization.is_some()))),
        };
        // One description for every refusal: an unknown, a disabled and a wrongly
        // authenticated client look the same.
        let refused = Ok(Err(oauth_error(
            OAuthError::invalid_client("client authentication failed"),
            credentials.basic,
        )));
        let Some(client_id) = credentials.client_id.as_deref() else {
            return refused;
        };
        let Some(client) = clients::find(client_id).await? else {
            return refused;
        };
        if client.disabled_at.is_some() {
            return refused;
        }
        match (&credentials.secret, client.is_confidential()) {
            (None, false) => {}
            (Some(presented), true) if clients::secret_matches(&client, presented).await? => {}
            _ => return refused,
        }
        Ok(Ok((
            Form {
                params,
                credentials,
            },
            client,
        )))
    }

    /// The `authorization_code` grant (brief §5.4 step 5), in a transaction.
    async fn exchange(
        &self,
        client: &Client,
        code: &str,
        redirect_uri: &str,
        verifier: &str,
        lock: bool,
    ) -> laravel::Result<Outcome> {
        let hash = secret::hash(code);
        let row = if lock {
            db::query!(
                "SELECT id, grant_id, redirect_uri, code_challenge, expires_at, used_at \
                 FROM xk_mcp_codes WHERE code_hash = {hash} FOR UPDATE"
            )
            .select_one_as::<CodeRow>()
            .await?
        } else {
            db::query!(
                "SELECT id, grant_id, redirect_uri, code_challenge, expires_at, used_at \
                 FROM xk_mcp_codes WHERE code_hash = {hash}"
            )
            .select_one_as::<CodeRow>()
            .await?
        };
        let Some(row) = row else {
            return Ok(Outcome::invalid());
        };
        let Some(grant) = grants::find(row.grant_id).await? else {
            return Ok(Outcome::invalid());
        };
        if grant.client_ref != client.id {
            // Another client's code: refused without spending it.
            return Ok(Outcome::invalid());
        }
        let now = grants::now();
        let code_id = row.id;
        // Spent here, whatever follows: a code is tried once. A code spent before is a
        // replay, and a replay ends the whole grant.
        let claimed = row.used_at.is_none()
            && db::query!(
                "UPDATE xk_mcp_codes SET used_at = {now} WHERE id = {code_id} AND used_at IS NULL"
            )
            .update()
            .await?
                == 1;
        if !claimed {
            let outcome = Outcome::invalid();
            return Ok(if grants::end(grant.id, "code_replay").await? {
                outcome.tell(
                    &grant,
                    client,
                    McpEvent::ConnectionEnded {
                        client: client.name.clone(),
                        reason: "code_replay",
                    },
                )
            } else {
                outcome
            });
        }
        if row.expires_at <= now
            || row.redirect_uri != redirect_uri
            || !pkce::verify(verifier, &row.code_challenge)
            || grant.revoked_at.is_some()
            || grant.activated_at.is_some()
            || grant.expires_at <= now
            || grant.user_type != A::USER_TYPE
            || grant.resource != self.resource()
        {
            return Ok(Outcome::invalid());
        }
        let Some(granted) = grant.level() else {
            return Ok(Outcome::invalid());
        };
        let Some(level) = self.eligible(&grant, granted).await? else {
            return Ok(Outcome::invalid());
        };
        let grant_id = grant.id;
        let activated = db::query!(
            "UPDATE xk_mcp_grants SET activated_at = {now} WHERE id = {grant_id} \
             AND activated_at IS NULL AND revoked_at IS NULL"
        )
        .update()
        .await?;
        if activated != 1 {
            return Ok(Outcome::invalid());
        }
        let refresh_expires_at = self.refresh_expiry(&grant, granted, now)?;
        let pair = tokens::issue_pair(&grant, granted, refresh_expires_at).await?;
        Ok(Outcome::answered(answer(&pair, level)).tell(
            &grant,
            client,
            McpEvent::Connected {
                client: client.name.clone(),
                level,
            },
        ))
    }

    /// The `refresh_token` grant (brief §5.4 step 6), in a transaction: rotation with reuse
    /// detection and a 30-second leeway for the client's own retry.
    async fn refresh(
        &self,
        client: &Client,
        presented: &str,
        asked: Option<McpLevel>,
        lock: bool,
    ) -> laravel::Result<Outcome> {
        if !secret::is_shaped(presented, TokenKind::Refresh) {
            return Ok(Outcome::invalid());
        }
        let hash = secret::hash(presented);
        // The grant row first, then the token row: the order a level change takes, so the two
        // never interleave (a raise racing a refresh would leave the new pair at the old level).
        if lock {
            let owner: Option<(Option<i64>,)> = db::query!(
                "SELECT grant_id FROM xk_mcp_tokens WHERE token_hash = {hash} AND kind = 'refresh'"
            )
            .select_one_as()
            .await?;
            if let Some((Some(grant_id),)) = owner {
                grants::lock(grant_id).await?;
            }
        }
        let Some(row) = refresh_row(&hash, lock).await? else {
            return Ok(Outcome::invalid());
        };
        let grant = match row.grant_id {
            Some(id) => grants::find(id).await?,
            None => None,
        };
        let Some(grant) = grant else {
            return Ok(Outcome::invalid());
        };
        if grant.client_ref != client.id {
            // A refresh token in another client's hands leaked: end the grant.
            return self
                .end_for_reuse(&grant, client, "refresh_foreign_client")
                .await;
        }
        let now = grants::now();
        if !grant.is_live(now)
            || grant.user_type != A::USER_TYPE
            || grant.resource != self.resource()
        {
            return Ok(Outcome::invalid());
        }
        if let Some(used_at) = row.used_at {
            return self.reused(client, &grant, &row, now, used_at).await;
        }
        if row.revoked_at.is_some() || row.expires_at <= now {
            return Ok(Outcome::invalid());
        }
        let (Some(held), Some(granted)) = (level_of(&row.level), grant.level()) else {
            return Ok(Outcome::invalid());
        };
        let held = held.min(granted);
        let level = match asked {
            Some(asked) if asked > held => {
                return Ok(Outcome::refused(OAuthError::new(
                    OAuthErrorCode::InvalidScope,
                    "a refresh may narrow the scope, never widen it",
                )));
            }
            Some(asked) => asked,
            None => held,
        };
        let Some(effective) = self.eligible(&grant, level).await? else {
            return Ok(Outcome::invalid());
        };
        let token_id = row.id;
        let rotated = db::query!(
            "UPDATE xk_mcp_tokens SET used_at = {now} WHERE id = {token_id} \
             AND used_at IS NULL AND revoked_at IS NULL"
        )
        .update()
        .await?;
        if rotated != 1 {
            return Ok(Outcome::invalid());
        }
        let refresh_expires_at = self.refresh_expiry(&grant, level, now)?;
        let pair = tokens::issue_pair(&grant, level, refresh_expires_at).await?;
        let response = answer(&pair, effective);
        let sealed = laravel::crypt::encrypt(&Rotated {
            access: response.access_token.clone(),
            refresh: response.refresh_token.clone(),
            expires_in: response.expires_in,
            level: effective.as_str().to_owned(),
        })?;
        db::query!("UPDATE xk_mcp_tokens SET successor = {sealed} WHERE id = {token_id}")
            .update()
            .await?;
        Ok(Outcome::answered(response))
    }

    /// A refresh token presented after it was spent. Within the leeway, when the pair it was
    /// rotated into is still unused, its client gets that pair again; otherwise the grant ends
    /// (reuse = theft).
    async fn reused(
        &self,
        client: &Client,
        grant: &Grant,
        row: &RefreshRow,
        now: Timestamp,
        used_at: Timestamp,
    ) -> laravel::Result<Outcome> {
        if now.as_second() - used_at.as_second() <= LEEWAY_SECONDS
            && let Some(sealed) = &row.successor
            && let Ok(rotated) = laravel::crypt::decrypt::<Rotated>(sealed)
            && let Some(level) = level_of(&rotated.level)
            && successor_unused(&rotated.refresh).await?
        {
            return Ok(Outcome::answered(TokenResponse::new(
                rotated.access,
                rotated.refresh,
                rotated.expires_in,
                level,
            )));
        }
        self.end_for_reuse(grant, client, "refresh_reuse").await
    }

    /// Ends `grant` after its refresh token was replayed, or presented by `presenter` when that
    /// is not the grant's own client: the actor is told about the grant's own client.
    async fn end_for_reuse(
        &self,
        grant: &Grant,
        presenter: &Client,
        reason: &'static str,
    ) -> laravel::Result<Outcome> {
        let outcome = Outcome::invalid();
        if !grants::end(grant.id, "refresh_reuse").await? {
            return Ok(outcome);
        }
        let own = if grant.client_ref == presenter.id {
            Some(presenter.clone())
        } else {
            clients::find_by_ref(grant.client_ref).await?
        };
        Ok(match own {
            Some(client) => outcome.tell(
                grant,
                &client,
                McpEvent::ConnectionEnded {
                    client: client.name.clone(),
                    reason,
                },
            ),
            None => outcome,
        })
    }

    /// The level the grant's actor reaches now: the lower of `level` and its cap; `None`
    /// when the actor may not use MCP now. A cap of `none` ends every grant and token of the
    /// actor.
    async fn eligible(&self, grant: &Grant, level: McpLevel) -> laravel::Result<Option<McpLevel>> {
        let Some(user) = self.app().user(&grant.user_id).await? else {
            return Ok(None);
        };
        let Some(cap) = self.app().max_level(&user).await?.level() else {
            tokens::revoke_all(&grant.owner()).await?;
            return Ok(None);
        };
        Ok(Some(level.min(cap)))
    }

    /// A refresh token's expiry: the level's life from now, never past the grant's ceiling.
    fn refresh_expiry(
        &self,
        grant: &Grant,
        level: McpLevel,
        now: Timestamp,
    ) -> laravel::Result<Timestamp> {
        let days = self.app().refresh_days().of(level);
        grants::plus_days(now, days)
            .map(|at| at.min(grant.expires_at))
            .ok_or_else(|| laravel::Error::msg("the refresh token expiry overflows"))
    }

    /// Tells the actor `user_id` about `event` when the actor still exists; a failure is
    /// logged.
    async fn tell(&self, user_id: &str, event: McpEvent) {
        match self.app().user(user_id).await {
            Ok(Some(user)) => self.notify(&user, event).await,
            Ok(None) => {}
            Err(cause) => tracing::error!(error = %cause, "MCP notification failed"),
        }
    }
}

async fn refresh_row(hash: &str, lock: bool) -> laravel::Result<Option<RefreshRow>> {
    if lock {
        db::query!(
            "SELECT id, grant_id, level, expires_at, revoked_at, used_at, successor \
             FROM xk_mcp_tokens WHERE token_hash = {hash} AND kind = 'refresh' FOR UPDATE"
        )
        .select_one_as::<RefreshRow>()
        .await
    } else {
        db::query!(
            "SELECT id, grant_id, level, expires_at, revoked_at, used_at, successor \
             FROM xk_mcp_tokens WHERE token_hash = {hash} AND kind = 'refresh'"
        )
        .select_one_as::<RefreshRow>()
        .await
    }
}

/// Whether the refresh token `refresh` is still unspent and unrevoked.
async fn successor_unused(refresh: &str) -> laravel::Result<bool> {
    let hash = secret::hash(refresh);
    Ok(db::query!(
        "SELECT id FROM xk_mcp_tokens WHERE token_hash = {hash} AND kind = 'refresh' \
         AND used_at IS NULL AND revoked_at IS NULL"
    )
    .select_one_as::<(i64,)>()
    .await?
    .is_some())
}

fn answer(pair: &Pair, level: McpLevel) -> TokenResponse {
    TokenResponse::new(
        pair.access.expose().to_owned(),
        pair.refresh.expose().to_owned(),
        u64::try_from(ACCESS_SECONDS).unwrap_or(3600),
        level,
    )
}

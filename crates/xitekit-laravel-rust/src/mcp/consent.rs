//! The authorization endpoint and the consent page (D241, brief §5.4): the agent's request is
//! checked and stored on the server, the actor approves or denies it on `auth.consent`, and the
//! decision answers the agent's redirect URI with a code or `access_denied`.
//!
//! Wiring, in the web group (session and CSRF), behind the application's sign-in and
//! two-factor middleware (a guest goes to log in and comes back through the intended URL):
//!
//! - `GET /oauth/authorize` to [`McpServer::authorize`];
//! - `GET` [`McpApp::consent_url`] to [`McpServer::consent_page`];
//! - `POST /_xk/auth/consent` to [`McpServer::consent_decision`].
//!
//! Keep `frame-ancestors 'none'` in the application's CSP (the default of
//! [`crate::SecurityHeaders`]); the page adds `X-Frame-Options: DENY` itself.

use laravel::auth::Auth;
use laravel::db;
use laravel::http::StatusCode;
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::time::Timestamp;
use serde_json::Value;
use xitekit_core::Page;
use xitekit_core::auth::{
    self as core_auth, ConsentResponse, ConsentState, McpClient, McpLevel, McpMaxLevel, McpReauth,
};
use xitekit_mcp::oauth::authorize::{self, AuthorizeError};
use xitekit_mcp::oauth::error::{OAuthError, OAuthErrorCode};
use xitekit_mcp::oauth::params::Params;
use xitekit_mcp::oauth::uri::{self, Redirect, check_redirect, client_document_url};
use xitekit_mcp::secret;

use super::clients::{self, Client};
use super::grants::{self, Approval};
use super::profile::{
    error_body, forbidden, level_of, owner, read_body, reauth_kind, unprocessable,
};
use super::tokens::Owner;
use super::{McpApp, McpServer, OAuthAudit};
use crate::two_factor::{TwoFactor, TwoFactorStore};

/// How long a stored authorization request waits for the decision.
const REQUEST_SECONDS: i64 = 10 * 60;
/// Requests pending per login session; the oldest beyond are dropped.
const PENDING_PER_SESSION: usize = 5;
/// A random value of the login session; its hash binds the stored requests to the session.
const SESSION_BINDING: &str = "xitekit.mcp.consent.binding";
/// The id of the request the consent page shows: the latest one.
const SESSION_CURRENT: &str = "xitekit.mcp.consent.current";
/// The longest authorization query read.
const MAX_QUERY_BYTES: usize = 8 * 1024;
/// Authorization requests per actor and minute: each may fetch a client metadata document.
const AUTHORIZE_PER_MINUTE: u32 = 20;

/// A stored authorization request.
#[derive(Debug, db::FromRow)]
struct Stored {
    id: i64,
    session_hash: String,
    user_type: String,
    user_id: String,
    client_ref: i64,
    redirect_uri: String,
    code_challenge: String,
    resource: String,
    state: Option<String>,
    level: String,
    expires_at: Timestamp,
    used_at: Option<Timestamp>,
}

fn now() -> Timestamp {
    Timestamp::from(laravel::now())
}

fn bad_request() -> laravel::Error {
    laravel::abort_with(400, "Bad Request")
}

fn see_other(location: &str) -> Response {
    (StatusCode::SEE_OTHER, [("location", location)]).into_response()
}

fn private(response: Response) -> Response {
    response
        .with_header("cache-control", "no-store")
        .with_header("referrer-policy", "no-referrer")
}

fn expired() -> Response {
    private(error_body(
        StatusCode::CONFLICT,
        &crate::tr("This authorization request has expired. Start again in the app."),
    ))
}

/// The session's binding value, made on first use.
fn binding(request: &Request) -> laravel::Result<String> {
    let session = request.session()?;
    if let Some(binding) = session.get::<String>(SESSION_BINDING) {
        return Ok(binding);
    }
    let binding = secret::random_text()
        .ok_or_else(|| laravel::Error::msg("no random bytes for the consent session"))?;
    session.put(SESSION_BINDING, &binding);
    Ok(binding)
}

/// The stored request `id` when it is unspent, unexpired, the actor's and this session's.
async fn pending(request: &Request, id: &str, owner: &Owner) -> laravel::Result<Option<Stored>> {
    let Some(binding) = request.session()?.get::<String>(SESSION_BINDING) else {
        return Ok(None);
    };
    let hash = secret::hash(id);
    let stored = db::query!(
        "SELECT id, session_hash, user_type, user_id, client_ref, redirect_uri, code_challenge, \
         resource, state, level, expires_at, used_at FROM xk_mcp_requests \
         WHERE request_hash = {hash}"
    )
    .select_one_as::<Stored>()
    .await?;
    Ok(stored.filter(|stored| {
        stored.used_at.is_none()
            && stored.expires_at > now()
            && stored.user_type == owner.user_type
            && stored.user_id == owner.user_id
            && stored.session_hash == secret::hash(&binding)
    }))
}

/// Spends the stored request; `false` when another decision spent it first.
async fn spend(stored: &Stored) -> laravel::Result<bool> {
    let (id, at) = (stored.id, now());
    let changed =
        db::query!("UPDATE xk_mcp_requests SET used_at = {at} WHERE id = {id} AND used_at IS NULL")
            .update()
            .await?;
    Ok(changed > 0)
}

fn level_text(level: &str) -> Option<McpLevel> {
    McpLevel::ALL
        .into_iter()
        .find(|candidate| candidate.as_str() == level)
}

/// The levels an actor may approve: the cap, and only `read` for an actor without password or
/// two-factor whose primary sign-in is older than 5 minutes (D241 item 3).
fn grantable(cap: McpMaxLevel, reauth: McpReauth, recent_signin: bool) -> Option<McpLevel> {
    let cap = cap.level()?;
    Some(if reauth == McpReauth::Signin && !recent_signin {
        McpLevel::Read
    } else {
        cap
    })
}

/// The host the page names for `client`: the metadata document's host, else the redirect's.
fn client_host(client: &Client, redirect: &Redirect) -> String {
    if client.kind == "cimd"
        && let Some(url) = client_document_url(&client.client_id)
        && let Some(host) = url.host_str()
    {
        return host.to_owned();
    }
    redirect.host_display()
}

impl<A: McpApp> McpServer<A> {
    /// Whether [`McpApp::redirect_hosts`] lets `redirect` through: loopback always, an `https`
    /// host only when on the list (exact, case-insensitive) or when there is no list.
    fn redirect_host_allowed(&self, redirect: &Redirect) -> bool {
        if redirect.is_loopback() {
            return true;
        }
        self.app().redirect_hosts().is_none_or(|hosts| {
            let host = redirect.host_display();
            hosts
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(&host))
        })
    }
}

/// The client as the consent page and the profile show it: its name, the host of its metadata
/// document (else of `redirect`), and `verified` when both that host and the `https` redirect
/// host are on [`McpApp::trusted_client_hosts`] (D243 item 4), recomputed on every load.
pub(super) fn client_view<A: McpApp>(app: &A, client: &Client, redirect: &Redirect) -> McpClient {
    let host = client_host(client, redirect);
    let trusted = app.trusted_client_hosts();
    let is_trusted = |name: &str| trusted.iter().any(|item| item.eq_ignore_ascii_case(name));
    let verified = client.kind == "cimd"
        && !redirect.is_loopback()
        && redirect.as_str().starts_with("https://")
        && is_trusted(&host)
        && is_trusted(&redirect.host_display());
    McpClient::new(client.name.clone(), host).verified(verified)
}

impl<A: McpApp> McpServer<A> {
    /// `GET /oauth/authorize` for the signed-in actor (D241 items 1 and 2, brief §5.4 steps 1
    /// and 2). An unknown or disabled client, a redirect URI it did not register, or a client
    /// metadata document that cannot be used is an error page (`400`); later errors redirect to
    /// the agent with `error`, `state` and `iss`. A valid request is stored for 10 minutes
    /// (at most 5 pending per login session) and the browser goes to
    /// [`McpApp::consent_url`] with `303`. `403` while impersonated; `409` with
    /// `X-Inertia-Location` for an Inertia visit, so the page is a full document load.
    ///
    /// # Errors
    ///
    /// The `400` and `403` pages, store, session and database failures.
    pub async fn authorize(&self, request: &Request, user: &A::User) -> laravel::Result<Response> {
        if self.app().impersonated(request) {
            return Err(crate::forbidden());
        }
        if request.header("x-inertia").is_some() {
            // The path and query only, never an origin taken from `Host`.
            let location = request
                .uri()
                .path_and_query()
                .map_or("/", |path| path.as_str())
                .to_owned();
            return Ok(private(
                (
                    StatusCode::CONFLICT,
                    [("x-inertia-location", location.as_str())],
                )
                    .into_response(),
            ));
        }
        let owner = owner::<A>(user)?;
        // Refused before any fetch: an actor without MCP access never makes this server fetch
        // a document.
        if self.app().max_level(user).await? == McpMaxLevel::None {
            return Err(crate::forbidden());
        }
        let key = format!(
            "xitekit:mcp:authorize:{}:{}",
            owner.user_type, owner.user_id
        );
        if rate_limit::attempt(&key, Limit::per_minute(AUTHORIZE_PER_MINUTE))
            .await?
            .is_err()
        {
            return Err(laravel::abort_with(429, "Too Many Requests"));
        }
        let query = request.uri().query().unwrap_or_default();
        if query.len() > MAX_QUERY_BYTES {
            return Err(bad_request());
        }
        let params = Params::parse(query).map_err(|_| bad_request())?;
        let matched = authorize::client_and_redirect(&params).map_err(|_| bad_request())?;
        let client = match client_document_url(&matched.client_id) {
            Some(url) => match clients::cimd_client(self.app(), &url).await? {
                Ok(client) => client,
                Err(refusal) => {
                    tracing::info!(target: "xitekit::mcp", ?refusal, "MCP client document refused");
                    return Err(bad_request());
                }
            },
            None => clients::find(&matched.client_id)
                .await?
                .filter(|client| client.kind != "cimd")
                .ok_or_else(bad_request)?,
        };
        let registered = client
            .redirect_uris()
            .iter()
            .any(|uri| uri::redirect_matches(uri, matched.redirect.as_str()));
        if client.disabled_at.is_some()
            || !registered
            || !self.redirect_host_allowed(&matched.redirect)
        {
            return Err(bad_request());
        }
        let issuer = self.issuer();
        let checked =
            match authorize::validate(&params, &matched, self.resource(), self.allow_http()) {
                Ok(checked) => checked,
                Err(AuthorizeError { error, state }) => {
                    return Ok(private(see_other(&authorize::error_redirect(
                        &matched.redirect,
                        error,
                        state.as_deref(),
                        issuer,
                    ))));
                }
            };
        let id = secret::random_text()
            .ok_or_else(|| laravel::Error::msg("no random bytes for an authorization request"))?;
        let session_hash = secret::hash(&binding(request)?);
        let created_at = now();
        let expires_at = created_at + REQUEST_SECONDS.seconds();
        db::table("xk_mcp_requests")
            .insert(db::values! {
                request_hash: secret::hash(&id),
                session_hash: session_hash.as_str(),
                user_type: owner.user_type.as_str(),
                user_id: owner.user_id.as_str(),
                client_ref: client.id,
                redirect_uri: checked.redirect_uri.as_str(),
                code_challenge: checked.code_challenge.as_str(),
                resource: checked.resource.as_str(),
                state: checked.state.as_deref(),
                level: checked.requested.as_str(),
                created_at: created_at,
                expires_at: expires_at,
            })
            .await?;
        let pending: Vec<(i64,)> = db::query!(
            "SELECT id FROM xk_mcp_requests WHERE session_hash = {session_hash} \
             AND used_at IS NULL ORDER BY id DESC"
        )
        .select_as()
        .await?;
        for (old,) in pending.into_iter().skip(PENDING_PER_SESSION) {
            db::query!("DELETE FROM xk_mcp_requests WHERE id = {old}")
                .delete()
                .await?;
        }
        request.session()?.put(SESSION_CURRENT, &id);
        Ok(private(see_other(&self.app().consent_url())))
    }

    /// The consent page (`auth.consent`, D241) for the request [`authorize`](Self::authorize)
    /// stored last in this session: `no-store`, `no-referrer`, `X-Frame-Options: DENY`. An
    /// expired or spent request is a `400` page; `403` while impersonated or when the actor
    /// may not use MCP.
    ///
    /// # Errors
    ///
    /// The `400` and `403` pages, store, session and database failures.
    pub async fn consent_page<S: TwoFactorStore<A::User>>(
        &self,
        request: &Request,
        two_factor: &TwoFactor<A::User, S>,
        user: &A::User,
    ) -> laravel::Result<Response> {
        if self.app().impersonated(request) {
            return Err(crate::forbidden());
        }
        let owner = owner::<A>(user)?;
        let Some(id) = request.session()?.get::<String>(SESSION_CURRENT) else {
            return Err(bad_request());
        };
        let stored = pending(request, &id, &owner)
            .await?
            .ok_or_else(bad_request)?;
        let client = clients::find_by_ref(stored.client_ref)
            .await?
            .filter(|client| client.disabled_at.is_none())
            .ok_or_else(bad_request)?;
        let redirect = check_redirect(&stored.redirect_uri).map_err(|_| bad_request())?;
        if !self.redirect_host_allowed(&redirect) {
            return Err(bad_request());
        }
        let reauth = reauth_kind(two_factor, user).await?;
        let max = grantable(
            self.app().max_level(user).await?,
            reauth,
            self.recent_signin(request),
        )
        .ok_or_else(crate::forbidden)?;
        let requested = level_text(&stored.level).unwrap_or(McpLevel::Read);
        let shown = client_view(self.app(), &client, &redirect);
        let loopback_only = client
            .redirect_uris()
            .iter()
            .all(|uri| check_redirect(uri).is_ok_and(|redirect| redirect.is_loopback()));
        let state = ConsentState::new(
            id,
            shown,
            redirect.host_display(),
            self.app().account(user),
            max,
            requested,
        )
        .loopback_only(loopback_only && redirect.is_loopback())
        .grant_days(self.app().grant_days());
        if let Some(problem) = state.problem() {
            // A name or host the page cannot show (such as an underscore in a host name).
            tracing::info!(target: "xitekit::mcp", %problem, "MCP consent state refused");
            return Err(bad_request());
        }
        let page = crate::render(Page::form(core_auth::consent(state, reauth))).into_response();
        Ok(private(page).with_header("x-frame-options", "DENY"))
    }

    /// `POST {endpoint}` of `auth.consent` (D241 item 5): a plain-JSON call (`X-Xitekit: 1`;
    /// `400` with `X-Inertia`) of the signed-in actor (`401`), `403` while impersonated. A
    /// request that is missing, spent, expired or not this actor's and session's is a `409`; a
    /// failed re-authentication or a level the actor may not approve is a `422`, which leaves
    /// the request unspent. Approve creates a pending grant and a code; deny spends the
    /// request. Both answer `{redirect}`; every answer is `no-store` and `no-referrer`.
    ///
    /// # Errors
    ///
    /// Store, session and database failures.
    pub async fn consent_decision<S: TwoFactorStore<A::User>>(
        &self,
        request: &mut Request,
        auth: &Auth<A::User>,
        two_factor: &TwoFactor<A::User, S>,
    ) -> laravel::Result<Response> {
        if request.header("x-inertia").is_some()
            || request.header(crate::XITEKIT_HEADER).map(str::trim) != Some("1")
        {
            return Ok(private(error_body(StatusCode::BAD_REQUEST, "Bad Request")));
        }
        let Some(user) = auth.user().await? else {
            return Ok(private(error_body(
                StatusCode::UNAUTHORIZED,
                "Unauthenticated.",
            )));
        };
        if self.app().impersonated(request) {
            return Ok(private(forbidden()));
        }
        let (values, body) = read_body(request).await?;
        let owner = owner::<A>(&user)?;
        let Some(id) = body.get("request").and_then(Value::as_str) else {
            return Ok(expired());
        };
        let Some(stored) = pending(request, id, &owner).await? else {
            return Ok(expired());
        };
        let Some(client) = clients::find_by_ref(stored.client_ref)
            .await?
            .filter(|client| client.disabled_at.is_none())
        else {
            return Ok(expired());
        };
        let redirect = check_redirect(&stored.redirect_uri)
            .map_err(|_| laravel::Error::msg("a stored redirect URI is invalid"))?;
        // The list may have narrowed since the request was stored: nothing goes to that host.
        if !self.redirect_host_allowed(&redirect) {
            return Ok(expired());
        }
        let issuer = self.issuer();
        let state = stored.state.as_deref();
        let deny = |error: OAuthError| authorize::error_redirect(&redirect, error, state, issuer);

        let location = match body.get("decision").and_then(Value::as_str) {
            Some("deny") => {
                if !spend(&stored).await? {
                    return Ok(expired());
                }
                self.audit_oauth(&OAuthAudit::new(
                    "mcp.oauth.denied",
                    &owner,
                    &client.client_id,
                ))
                .await;
                deny(OAuthError::new(
                    OAuthErrorCode::AccessDenied,
                    "the user denied the request",
                ))
            }
            Some("approve") => {
                let Some(level) = level_of(&body) else {
                    return Ok(private(unprocessable("level", "Choose a level.")));
                };
                let reauth = reauth_kind(two_factor, &user).await?;
                let max = grantable(
                    self.app().max_level(&user).await?,
                    reauth,
                    self.recent_signin(request),
                );
                if reauth == McpReauth::Signin
                    && level > McpLevel::Read
                    && !self.recent_signin(request)
                {
                    return Ok(private(unprocessable(
                        "level",
                        "Sign in again, then repeat this within 5 minutes.",
                    )));
                }
                if max.is_none_or(|max| level > max) {
                    return Ok(private(unprocessable(
                        "level",
                        "This level is not allowed for your account.",
                    )));
                }
                if level > McpLevel::Read
                    && let Err(refusal) = self
                        .reauthenticate(request, auth, two_factor, &user, &values, reauth)
                        .await?
                {
                    return Ok(private(refusal));
                }
                // A document fetched again since may have dropped the redirect URI.
                let registered = client
                    .redirect_uris()
                    .iter()
                    .any(|uri| uri::redirect_matches(uri, &stored.redirect_uri));
                if !registered || !spend(&stored).await? {
                    return Ok(expired());
                }
                let ip = request.ip().to_string();
                let mut approval = Approval::new(
                    &owner,
                    &client,
                    level,
                    &stored.resource,
                    &stored.redirect_uri,
                    &stored.code_challenge,
                )
                .ip(&ip);
                approval.ceiling = self.app().grant_days();
                match grants::approve(approval).await? {
                    Ok(issued) => {
                        self.audit_oauth(
                            &OAuthAudit::new("mcp.oauth.authorized", &owner, &client.client_id)
                                .grant(issued.grant_id)
                                .level(level),
                        )
                        .await;
                        authorize::code_redirect(&redirect, &issued.code, state, issuer)
                    }
                    Err(grants::Refused::TooMany) => deny(OAuthError::new(
                        OAuthErrorCode::AccessDenied,
                        "the account holds too many connections",
                    )),
                    Err(grants::Refused::BadRequest | grants::Refused::Disabled) => {
                        return Ok(expired());
                    }
                    Err(_) => deny(OAuthError::new(
                        OAuthErrorCode::ServerError,
                        "the authorization could not be stored",
                    )),
                }
            }
            _ => return Ok(private(unprocessable("decision", "Approve or deny."))),
        };
        let answer = ConsentResponse::new(location)
            .ok_or_else(|| laravel::Error::msg("a consent redirect is not one D241 allows"))?;
        Ok(private(Json(serde_json::to_value(answer)?).into_response()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_actor_without_password_or_code_approves_read_only_after_a_while() {
        assert_eq!(
            grantable(McpMaxLevel::Full, McpReauth::Signin, false),
            Some(McpLevel::Read)
        );
        assert_eq!(
            grantable(McpMaxLevel::Full, McpReauth::Signin, true),
            Some(McpLevel::Full)
        );
        assert_eq!(
            grantable(McpMaxLevel::Write, McpReauth::Password, false),
            Some(McpLevel::Write)
        );
        assert_eq!(grantable(McpMaxLevel::None, McpReauth::Code, true), None);
    }
}

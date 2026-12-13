//! The authorization request (D243 item 4, brief §5.4 step 1).
//!
//! Checking runs in two stages. [`client_and_redirect`] reads the client id and redirect URI;
//! its errors are an error page, never a redirect, because the redirect is not trusted yet.
//! Once the application found the client and matched the redirect URI against it
//! ([`super::uri::redirect_matches`]), [`validate`] checks the rest; its errors go back to the
//! client through [`error_redirect`], with `state` and `iss`.

use super::error::{OAuthError, OAuthErrorCode};
use super::params::Params;
use super::pkce;
use super::uri::{self, Redirect, RedirectRefusal};
use crate::level::{McpLevel, level_from_scopes};

/// The longest `client_id` accepted.
pub const MAX_CLIENT_ID_BYTES: usize = 512;
/// The longest `redirect_uri` accepted.
pub const MAX_REDIRECT_BYTES: usize = 1024;
/// The longest `state` accepted.
pub const MAX_STATE_BYTES: usize = 1024;

/// Why an authorization request is refused before its redirect URI is trusted: answered with
/// an error page (`400`), never a redirect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PageError {
    /// The query is too large or repeats a parameter.
    Malformed,
    /// No `client_id`, or one too long.
    Client,
    /// No `redirect_uri`, or one too long.
    MissingRedirect,
    /// The redirect URI breaks the profile's rules.
    Redirect(RedirectRefusal),
    /// The client is unknown or disabled (the application's answer).
    UnknownClient,
    /// The redirect URI is not one the client registered (the application's answer).
    UnregisteredRedirect,
}

/// The client id and redirect URI of an authorization request, before the client is looked up.
#[derive(Debug, Clone)]
pub struct ClientAndRedirect {
    /// The `client_id` as sent.
    pub client_id: String,
    /// The checked `redirect_uri`.
    pub redirect: Redirect,
}

/// Stage 1: the client id and the redirect URI (required: every MCP client sends it, and a
/// default would hide a mismatch).
///
/// # Errors
///
/// [`PageError`]: show an error page.
pub fn client_and_redirect(params: &Params) -> Result<ClientAndRedirect, PageError> {
    let client_id = params
        .one("client_id")
        .map_err(|_| PageError::Malformed)?
        .filter(|id| id.len() <= MAX_CLIENT_ID_BYTES)
        .ok_or(PageError::Client)?;
    let redirect_uri = params
        .one("redirect_uri")
        .map_err(|_| PageError::Malformed)?
        .filter(|uri| uri.len() <= MAX_REDIRECT_BYTES)
        .ok_or(PageError::MissingRedirect)?;
    let redirect = uri::check_redirect(redirect_uri).map_err(PageError::Redirect)?;
    Ok(ClientAndRedirect {
        client_id: client_id.to_owned(),
        redirect,
    })
}

/// A checked authorization request, ready to be stored server-side for the consent page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizeRequest {
    /// The client id.
    pub client_id: String,
    /// The redirect URI, as sent and matched.
    pub redirect_uri: String,
    /// The S256 code challenge.
    pub code_challenge: String,
    /// The client's `state`, returned unchanged.
    pub state: Option<String>,
    /// Our canonical resource the tokens will be bound to.
    pub resource: String,
    /// The level asked for: the highest `mcp:*` scope, read when none.
    pub requested: McpLevel,
}

/// A refusal after the redirect URI is trusted: redirect with [`error_redirect`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizeError {
    /// The error.
    pub error: OAuthError,
    /// The `state` to return, when it could be read.
    pub state: Option<String>,
}

/// Stage 2: checks the rest of the request for the matched client and redirect URI.
/// `resource` is our canonical resource; `allow_http` allows an `http` resource (development).
///
/// # Errors
///
/// [`AuthorizeError`]: redirect it to the client.
pub fn validate(
    params: &Params,
    matched: &ClientAndRedirect,
    resource: &str,
    allow_http: bool,
) -> Result<AuthorizeRequest, AuthorizeError> {
    // A state that cannot be read (repeated or too long) is not echoed.
    let state = match params.one("state") {
        Err(error) => return Err(AuthorizeError { error, state: None }),
        Ok(Some(state)) if state.len() > MAX_STATE_BYTES => {
            return Err(AuthorizeError {
                error: OAuthError::invalid_request("state is too long"),
                state: None,
            });
        }
        Ok(state) => state.map(str::to_owned),
    };
    let fail = |error: OAuthError| AuthorizeError {
        error,
        state: state.clone(),
    };
    let one = |name: &str| params.one(name).map_err(fail);

    if params.has("request") || params.has("request_uri") {
        return Err(fail(OAuthError::new(
            OAuthErrorCode::InvalidRequest,
            "request objects are not supported",
        )));
    }
    match one("response_type")? {
        Some("code") => {}
        None => {
            return Err(fail(OAuthError::invalid_request(
                "response_type is required",
            )));
        }
        Some(_) => {
            return Err(fail(OAuthError::new(
                OAuthErrorCode::UnsupportedResponseType,
                "only response_type=code is supported",
            )));
        }
    }
    match one("response_mode")? {
        None | Some("query") => {}
        Some(_) => {
            return Err(fail(OAuthError::invalid_request(
                "only response_mode=query is supported",
            )));
        }
    }
    let challenge = one("code_challenge")?
        .ok_or_else(|| fail(OAuthError::invalid_request("code_challenge is required")))?;
    if one("code_challenge_method")? != Some("S256") {
        return Err(fail(OAuthError::invalid_request(
            "code_challenge_method must be S256",
        )));
    }
    if !pkce::is_well_formed_challenge(challenge) {
        return Err(fail(OAuthError::invalid_request(
            "code_challenge is malformed",
        )));
    }
    if let Some(presented) = one("resource")?
        && !uri::same_resource(resource, presented, allow_http)
    {
        return Err(fail(OAuthError::new(
            OAuthErrorCode::InvalidTarget,
            "the resource is not served here",
        )));
    }
    let requested = one("scope")?
        .and_then(level_from_scopes)
        .unwrap_or(McpLevel::Read);

    Ok(AuthorizeRequest {
        client_id: matched.client_id.clone(),
        redirect_uri: matched.redirect.as_str().to_owned(),
        code_challenge: challenge.to_owned(),
        state,
        resource: resource.to_owned(),
        requested,
    })
}

/// The redirect carrying a code: `redirect_uri?code&state&iss` (RFC 9207).
#[must_use]
pub fn code_redirect(redirect: &Redirect, code: &str, state: Option<&str>, issuer: &str) -> String {
    let mut params = vec![("code", code)];
    if let Some(state) = state {
        params.push(("state", state));
    }
    params.push(("iss", issuer));
    redirect.with_query(&params)
}

/// The redirect carrying an error: `redirect_uri?error&error_description&state&iss`.
#[must_use]
pub fn error_redirect(
    redirect: &Redirect,
    error: OAuthError,
    state: Option<&str>,
    issuer: &str,
) -> String {
    let mut params = vec![
        ("error", error.code.as_str()),
        ("error_description", error.description),
    ];
    if let Some(state) = state {
        params.push(("state", state));
    }
    params.push(("iss", issuer));
    redirect.with_query(&params)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RESOURCE: &str = "https://app.example.com/mcp";
    const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

    fn query(extra: &str) -> String {
        format!(
            "client_id=https%3A%2F%2Fclaude.ai%2Fmeta&redirect_uri=https%3A%2F%2Fclaude.ai%2Fcb\
             &response_type=code&code_challenge={CHALLENGE}&code_challenge_method=S256&state=st{extra}"
        )
    }

    fn run(raw: &str) -> Result<AuthorizeRequest, AuthorizeError> {
        let params = Params::parse(raw).unwrap();
        let matched = client_and_redirect(&params).unwrap();
        validate(&params, &matched, RESOURCE, false)
    }

    #[test]
    fn a_plain_request_asks_for_read() {
        let request = run(&query("&scope=offline_access")).unwrap();
        assert_eq!(request.requested, McpLevel::Read);
        assert_eq!(request.resource, RESOURCE);
        assert_eq!(request.state.as_deref(), Some("st"));
        assert_eq!(request.redirect_uri, "https://claude.ai/cb");
        let full = run(&query(
            "&scope=mcp%3Aread+mcp%3Afull+other&resource=https%3A%2F%2FAPP.example.com%2Fmcp%2F",
        ))
        .unwrap();
        assert_eq!(full.requested, McpLevel::Full);
    }

    #[test]
    fn stage_one_never_redirects() {
        let page = |raw: &str| client_and_redirect(&Params::parse(raw).unwrap()).unwrap_err();
        assert_eq!(
            page("redirect_uri=https%3A%2F%2Fclaude.ai%2Fcb"),
            PageError::Client
        );
        assert_eq!(page("client_id=x"), PageError::MissingRedirect);
        assert_eq!(
            page("client_id=x&client_id=y&redirect_uri=a"),
            PageError::Malformed
        );
        assert_eq!(
            page("client_id=x&redirect_uri=https%3A%2F%2F10.0.0.1%2Fcb"),
            PageError::Redirect(RedirectRefusal::NotPublic)
        );
        assert_eq!(
            page(
                "client_id=x&redirect_uri=https%3A%2F%2Fa.example.com%2Fcb&redirect_uri=https%3A%2F%2Fb.example.com%2Fcb"
            ),
            PageError::Malformed
        );
    }

    #[test]
    fn stage_two_refuses_with_state() {
        let code = |raw: &str| run(raw).unwrap_err();
        let wrong = code(&query("&resource=https%3A%2F%2Fother.example.com%2Fmcp"));
        assert_eq!(wrong.error.code, OAuthErrorCode::InvalidTarget);
        assert_eq!(wrong.state.as_deref(), Some("st"));
        assert_eq!(
            code(&query("&request=x")).error.code,
            OAuthErrorCode::InvalidRequest
        );
        assert_eq!(
            code(&query("&request_uri=")).error.code,
            OAuthErrorCode::InvalidRequest
        );
        assert_eq!(
            code(&query("&scope=a&scope=b")).error.code,
            OAuthErrorCode::InvalidRequest
        );
        let repeated_state = code(&query("&state=two"));
        assert_eq!(repeated_state.error.code, OAuthErrorCode::InvalidRequest);
        assert_eq!(repeated_state.state, None);
        let long = code(&query(&"x".repeat(MAX_STATE_BYTES)));
        assert_eq!(long.state, None);
        assert_eq!(
            code(&query("").replace("response_type=code", "response_type=token"))
                .error
                .code,
            OAuthErrorCode::UnsupportedResponseType
        );
        assert_eq!(
            code(&query("").replace("S256", "plain")).error.code,
            OAuthErrorCode::InvalidRequest
        );
        assert_eq!(
            code(&query("").replace(CHALLENGE, "short")).error.code,
            OAuthErrorCode::InvalidRequest
        );
        assert_eq!(
            code(&query("&response_mode=fragment")).error.code,
            OAuthErrorCode::InvalidRequest
        );
    }

    #[test]
    fn redirects_carry_state_and_issuer() {
        let redirect = uri::check_redirect("https://claude.ai/cb?keep=1").unwrap();
        assert_eq!(
            code_redirect(&redirect, "c", Some("s"), "https://app.example.com"),
            "https://claude.ai/cb?keep=1&code=c&state=s&iss=https%3A%2F%2Fapp.example.com"
        );
        assert_eq!(
            error_redirect(
                &redirect,
                OAuthError::new(OAuthErrorCode::AccessDenied, "denied"),
                None,
                "https://app.example.com"
            ),
            "https://claude.ai/cb?keep=1&error=access_denied&error_description=denied&iss=https%3A%2F%2Fapp.example.com"
        );
    }
}

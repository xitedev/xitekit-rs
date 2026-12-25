//! Token and revocation endpoint requests (brief §5.4 steps 5 and 6, §5.1 revoke): client
//! credentials, the two grants, the answer, and the revocation request.

use base64::Engine as _;
use serde::Serialize;

use super::authorize::MAX_CLIENT_ID_BYTES;
use super::error::{OAuthError, OAuthErrorCode};
use super::params::{self, Params};
use super::{pkce, uri};
use crate::level::{McpLevel, level_from_scopes, scope_of};
use crate::secret::TokenKind;

/// The longest code, refresh token or revoked token accepted.
pub const MAX_TOKEN_BYTES: usize = 256;

/// How the client identified itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientCredentials {
    /// The client id, when sent.
    pub client_id: Option<String>,
    /// The secret of a confidential client, when sent.
    pub secret: Option<String>,
    /// Whether the credentials came in an `Authorization: Basic` header (a failure then
    /// answers `401` with `WWW-Authenticate: Basic`).
    pub basic: bool,
}

/// The longest client secret accepted.
pub const MAX_SECRET_BYTES: usize = 256;

/// One part of a Basic header (RFC 6749 §2.3.1: form-urlencoded, `+` is a space), strictly
/// decoded, non-empty, within `max` bytes, without control characters.
fn decode_basic_part(part: &str, max: usize) -> Option<String> {
    params::decode(part).filter(|decoded| {
        !decoded.is_empty() && decoded.len() <= max && !decoded.chars().any(char::is_control)
    })
}

/// The client credentials from the `Authorization` header and the form body (RFC 6749
/// §2.3.1): one method only; a `client_id` in both places must agree.
///
/// # Errors
///
/// `invalid_request` for a repeated parameter or secrets in both places; `invalid_client`
/// for a malformed Basic header or a mismatched client id.
pub fn client_credentials(
    authorization: Option<&str>,
    params: &Params,
) -> Result<ClientCredentials, OAuthError> {
    let body_id = params.one("client_id")?.map(str::to_owned);
    let body_secret = params.one("client_secret")?.map(str::to_owned);
    let Some(header) = authorization else {
        return Ok(ClientCredentials {
            client_id: body_id,
            secret: body_secret,
            basic: false,
        });
    };
    let malformed = || OAuthError::invalid_client("malformed client authentication");
    let (scheme, encoded) = header.trim().split_once(' ').ok_or_else(malformed)?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return Err(malformed());
    }
    if body_secret.is_some() {
        return Err(OAuthError::invalid_request(
            "use one client authentication method",
        ));
    }
    let raw = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .map_err(|_| malformed())?;
    let text = String::from_utf8(raw).map_err(|_| malformed())?;
    let (id, secret) = text.split_once(':').ok_or_else(malformed)?;
    let id = decode_basic_part(id, MAX_CLIENT_ID_BYTES).ok_or_else(malformed)?;
    let secret = decode_basic_part(secret, MAX_SECRET_BYTES).ok_or_else(malformed)?;
    if body_id.as_ref().is_some_and(|body| *body != id) {
        return Err(OAuthError::invalid_client("client ids differ"));
    }
    Ok(ClientCredentials {
        client_id: Some(id),
        secret: Some(secret),
        basic: true,
    })
}

/// A token request.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TokenRequest {
    /// `grant_type=authorization_code`.
    AuthorizationCode {
        /// The code.
        code: String,
        /// The redirect URI sent at authorize, which must match the code's.
        redirect_uri: String,
        /// The PKCE verifier (well formed; check it with [`pkce::verify`]).
        code_verifier: String,
    },
    /// `grant_type=refresh_token`.
    RefreshToken {
        /// The refresh token.
        refresh_token: String,
        /// A narrower level asked for, when `scope` names one; the application refuses one
        /// above the grant's with `invalid_scope`.
        level: Option<McpLevel>,
    },
}

/// Parses a token request; `resource` is our canonical resource.
///
/// # Errors
///
/// `unsupported_grant_type`, `invalid_request` (missing or repeated parameter, malformed
/// verifier) or `invalid_target` (a `resource` that is not ours).
pub fn parse_token_request(
    params: &Params,
    resource: &str,
    allow_http: bool,
) -> Result<TokenRequest, OAuthError> {
    if let Some(presented) = params.one("resource")?
        && !uri::same_resource(resource, presented, allow_http)
    {
        return Err(OAuthError::new(
            OAuthErrorCode::InvalidTarget,
            "the resource is not served here",
        ));
    }
    let token = |name: &'static str, missing: &'static str| match params.one(name)? {
        None => Err(OAuthError::invalid_request(missing)),
        Some(value) if value.len() > MAX_TOKEN_BYTES => {
            Err(OAuthError::invalid_grant("the grant is invalid"))
        }
        Some(value) => Ok(value.to_owned()),
    };
    match params.one("grant_type")? {
        Some("authorization_code") => {
            let code = token("code", "code is required")?;
            let redirect_uri = params
                .one("redirect_uri")?
                .ok_or(OAuthError::invalid_request("redirect_uri is required"))?
                .to_owned();
            let code_verifier = params
                .one("code_verifier")?
                .filter(|verifier| pkce::is_well_formed(verifier))
                .ok_or(OAuthError::invalid_request(
                    "code_verifier is missing or malformed",
                ))?
                .to_owned();
            Ok(TokenRequest::AuthorizationCode {
                code,
                redirect_uri,
                code_verifier,
            })
        }
        Some("refresh_token") => {
            let refresh_token = token("refresh_token", "refresh_token is required")?;
            let level = params.one("scope")?.and_then(level_from_scopes);
            Ok(TokenRequest::RefreshToken {
                refresh_token,
                level,
            })
        }
        None => Err(OAuthError::invalid_request("grant_type is required")),
        Some(_) => Err(OAuthError::new(
            OAuthErrorCode::UnsupportedGrantType,
            "only authorization_code and refresh_token are supported",
        )),
    }
}

/// The token endpoint's answer (send with `Cache-Control: no-store`).
#[derive(Debug, Clone, Serialize)]
pub struct TokenResponse {
    /// The access token.
    pub access_token: String,
    /// Always `Bearer`.
    pub token_type: &'static str,
    /// Seconds until the access token expires.
    pub expires_in: u64,
    /// The rotated refresh token.
    pub refresh_token: String,
    /// The granted scope (`mcp:read`, `mcp:write` or `mcp:full`).
    pub scope: String,
}

impl TokenResponse {
    /// An answer at `level`.
    #[must_use]
    pub fn new(
        access_token: String,
        refresh_token: String,
        expires_in: u64,
        level: McpLevel,
    ) -> Self {
        Self {
            access_token,
            token_type: "Bearer",
            expires_in,
            refresh_token,
            scope: scope_of(level),
        }
    }
}

/// What a revocation request names.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RevokeTarget {
    /// An access or refresh token: revoke its grant when it belongs to the client.
    Grant(String),
    /// Nothing we issued to this endpoint's callers: answer `200` and do nothing (RFC 7009
    /// §2.2).
    Unknown,
}

/// Parses a revocation request (RFC 7009). The hint is ignored: a token's prefix says what it
/// is.
///
/// # Errors
///
/// `invalid_request` (missing or repeated `token`), `unsupported_token_type` for a personal
/// token (revoked in the profile only).
pub fn parse_revoke_request(params: &Params) -> Result<RevokeTarget, OAuthError> {
    params.one("token_type_hint")?;
    let token = params
        .one("token")?
        .ok_or(OAuthError::invalid_request("token is required"))?;
    match TokenKind::of(token) {
        Some(TokenKind::Personal) => Err(OAuthError::new(
            OAuthErrorCode::UnsupportedTokenType,
            "personal tokens are revoked in the profile",
        )),
        Some(TokenKind::Access | TokenKind::Refresh) if token.len() <= MAX_TOKEN_BYTES => {
            Ok(RevokeTarget::Grant(token.to_owned()))
        }
        _ => Ok(RevokeTarget::Unknown),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RESOURCE: &str = "https://app.example.com/mcp";
    const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

    fn params(raw: &str) -> Params {
        Params::parse(raw).unwrap()
    }

    #[test]
    fn code_and_refresh_grants() {
        let request = parse_token_request(
            &params(&format!("grant_type=authorization_code&code=c&redirect_uri=https%3A%2F%2Fclaude.ai%2Fcb&code_verifier={VERIFIER}&resource=https%3A%2F%2Fapp.example.com%2Fmcp")),
            RESOURCE,
            false,
        )
        .unwrap();
        assert!(matches!(request, TokenRequest::AuthorizationCode { ref code, .. } if code == "c"));
        let refresh = parse_token_request(
            &params("grant_type=refresh_token&refresh_token=r&scope=mcp%3Aread"),
            RESOURCE,
            false,
        )
        .unwrap();
        assert_eq!(
            refresh,
            TokenRequest::RefreshToken {
                refresh_token: "r".into(),
                level: Some(McpLevel::Read)
            }
        );
        let err = |raw: &str| {
            parse_token_request(&params(raw), RESOURCE, false)
                .unwrap_err()
                .code
        };
        assert_eq!(
            err("grant_type=password"),
            OAuthErrorCode::UnsupportedGrantType
        );
        // A client document may list this grant; the token endpoint still refuses it.
        assert_eq!(
            err("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion=a.b.c"),
            OAuthErrorCode::UnsupportedGrantType
        );
        assert_eq!(err("code=c"), OAuthErrorCode::InvalidRequest);
        assert_eq!(
            err("grant_type=refresh_token&refresh_token=a&refresh_token=b"),
            OAuthErrorCode::InvalidRequest
        );
        assert_eq!(
            err("grant_type=authorization_code&code=c&redirect_uri=x&code_verifier=short"),
            OAuthErrorCode::InvalidRequest
        );
        assert_eq!(
            err(
                "grant_type=refresh_token&refresh_token=r&resource=https%3A%2F%2Fevil.example.com%2Fmcp"
            ),
            OAuthErrorCode::InvalidTarget
        );
        assert_eq!(
            err(&format!(
                "grant_type=refresh_token&refresh_token={}",
                "r".repeat(MAX_TOKEN_BYTES + 1)
            )),
            OAuthErrorCode::InvalidGrant
        );
    }

    #[test]
    fn client_authentication() {
        let public = client_credentials(None, &params("client_id=abc")).unwrap();
        assert_eq!(public.client_id.as_deref(), Some("abc"));
        assert!(!public.basic);
        // RFC 6749 §2.3.1: both parts form-urlencoded, `+` is a space.
        let header = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode("my%20client:s+cr%3At")
        );
        let basic = client_credentials(Some(&header), &params("")).unwrap();
        assert_eq!(basic.client_id.as_deref(), Some("my client"));
        assert_eq!(basic.secret.as_deref(), Some("s cr:t"));
        assert!(basic.basic);
        assert_eq!(
            client_credentials(Some(&header), &params("client_secret=x"))
                .unwrap_err()
                .code,
            OAuthErrorCode::InvalidRequest
        );
        assert_eq!(
            client_credentials(Some(&header), &params("client_id=other"))
                .unwrap_err()
                .code,
            OAuthErrorCode::InvalidClient
        );
        assert_eq!(
            client_credentials(Some("Bearer x"), &params(""))
                .unwrap_err()
                .code,
            OAuthErrorCode::InvalidClient
        );
        assert_eq!(
            client_credentials(Some("Basic !!"), &params(""))
                .unwrap_err()
                .code,
            OAuthErrorCode::InvalidClient
        );
    }

    #[test]
    fn revocation() {
        assert_eq!(
            parse_revoke_request(&params("token=xkmcp_rt_abc")).unwrap(),
            RevokeTarget::Grant("xkmcp_rt_abc".into())
        );
        assert_eq!(
            parse_revoke_request(&params("token=xkmcp_at_abc&token_type_hint=whatever")).unwrap(),
            RevokeTarget::Grant("xkmcp_at_abc".into())
        );
        assert_eq!(
            parse_revoke_request(&params("token=random")).unwrap(),
            RevokeTarget::Unknown
        );
        assert_eq!(
            parse_revoke_request(&params("token=xkmcp_pat_abc"))
                .unwrap_err()
                .code,
            OAuthErrorCode::UnsupportedTokenType
        );
        assert_eq!(
            parse_revoke_request(&params("")).unwrap_err().code,
            OAuthErrorCode::InvalidRequest
        );
        let answer = serde_json::to_value(TokenResponse::new(
            "a".into(),
            "r".into(),
            3600,
            McpLevel::Write,
        ))
        .unwrap();
        assert_eq!(answer["token_type"], "Bearer");
        assert_eq!(answer["scope"], "mcp:write");
    }
}

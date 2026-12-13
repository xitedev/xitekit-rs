//! Discovery documents: RFC 8414 authorization server metadata and RFC 9728 protected resource
//! metadata (brief §5.1). Every URL comes from configuration, never from the `Host` header.

use serde_json::{Value, json};
use url::Url;

/// The endpoint paths under the issuer.
pub const AUTHORIZE_PATH: &str = "/oauth/authorize";
/// The token endpoint path.
pub const TOKEN_PATH: &str = "/oauth/token";
/// The revocation endpoint path.
pub const REVOKE_PATH: &str = "/oauth/revoke";
/// The registration endpoint path (only with DCR on).
pub const REGISTER_PATH: &str = "/oauth/register";

const AUTH_METHODS: [&str; 3] = ["none", "client_secret_basic", "client_secret_post"];

/// The authorization server metadata of `issuer` (canonical, no trailing slash).
/// `registration` advertises the DCR endpoint; CIMD is always advertised.
#[must_use]
pub fn authorization_server(issuer: &str, registration: bool) -> Value {
    let mut document = json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{issuer}{AUTHORIZE_PATH}"),
        "token_endpoint": format!("{issuer}{TOKEN_PATH}"),
        "revocation_endpoint": format!("{issuer}{REVOKE_PATH}"),
        "response_types_supported": ["code"],
        "response_modes_supported": ["query"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": AUTH_METHODS,
        "revocation_endpoint_auth_methods_supported": AUTH_METHODS,
        "scopes_supported": ["mcp:read", "mcp:write", "mcp:full", "offline_access"],
        "client_id_metadata_document_supported": true,
        "authorization_response_iss_parameter_supported": true,
    });
    if registration {
        document["registration_endpoint"] = json!(format!("{issuer}{REGISTER_PATH}"));
    }
    document
}

/// The protected resource metadata of `resource` (canonical), served by `issuer`.
#[must_use]
pub fn protected_resource(resource: &str, issuer: &str, name: &str) -> Value {
    json!({
        "resource": resource,
        "authorization_servers": [issuer],
        "scopes_supported": ["mcp:read"],
        "bearer_methods_supported": ["header"],
        "resource_name": name,
    })
}

/// The well-known URL `name` of `base` with its path inserted after the well-known segment
/// (RFC 8414 §3.1, RFC 9728 §3.1): `https://a.example/x` gives
/// `https://a.example/.well-known/{name}/x`. `None` when `base` is not an absolute URL.
#[must_use]
pub fn well_known(base: &str, name: &str) -> Option<String> {
    let url = Url::parse(base).ok()?;
    if url.query().is_some() || url.fragment().is_some() {
        return None;
    }
    let path = url.path().trim_end_matches('/');
    let origin = url.origin().ascii_serialization();
    (origin != "null").then(|| format!("{origin}/.well-known/{name}{path}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_name_the_configured_urls() {
        let server = authorization_server("https://app.example.com", false);
        assert_eq!(
            server["token_endpoint"],
            "https://app.example.com/oauth/token"
        );
        assert_eq!(server["client_id_metadata_document_supported"], true);
        assert!(server.get("registration_endpoint").is_none());
        assert_eq!(
            authorization_server("https://app.example.com", true)["registration_endpoint"],
            "https://app.example.com/oauth/register"
        );
        let resource = protected_resource(
            "https://app.example.com/mcp",
            "https://app.example.com",
            "App",
        );
        assert_eq!(
            resource["authorization_servers"][0],
            "https://app.example.com"
        );
        assert_eq!(resource["scopes_supported"], json!(["mcp:read"]));
    }

    #[test]
    fn paths_are_inserted() {
        assert_eq!(
            well_known("https://app.example.com/mcp", "oauth-protected-resource").unwrap(),
            "https://app.example.com/.well-known/oauth-protected-resource/mcp"
        );
        assert_eq!(
            well_known("https://app.example.com", "oauth-authorization-server").unwrap(),
            "https://app.example.com/.well-known/oauth-authorization-server"
        );
        assert_eq!(
            well_known(
                "https://app.example.com:8443/admin/",
                "oauth-authorization-server"
            )
            .unwrap(),
            "https://app.example.com:8443/.well-known/oauth-authorization-server/admin"
        );
        assert!(well_known("nope", "x").is_none());
        assert!(well_known("https://a.example.com/?x=1", "x").is_none());
    }
}

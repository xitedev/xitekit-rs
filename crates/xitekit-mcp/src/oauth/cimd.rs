//! Client ID metadata documents (CIMD, D243 item 4, brief §5.3): checking a fetched document,
//! sanitising its name and how long to cache it. The fetch itself (SSRF guard, timeouts) is
//! the adapter's; [`super::ip::is_global_unicast`] vets the addresses it connects to.

use serde_json::Value;

use super::authorize::MAX_REDIRECT_BYTES;
use super::uri;
use url::Url;

/// The largest document accepted.
pub const MAX_DOCUMENT_BYTES: usize = 16 * 1024;
/// The most redirect URIs a document may list.
pub const MAX_REDIRECT_URIS: usize = 20;
/// The longest client name shown, in characters.
pub const MAX_NAME_CHARS: usize = 100;
/// Cache floor in seconds.
pub const MIN_CACHE_SECONDS: u64 = 300;
/// Cache ceiling in seconds.
pub const MAX_CACHE_SECONDS: u64 = 86_400;

/// A checked client metadata document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientDocument {
    /// The client id, equal to the document URL.
    pub client_id: String,
    /// The sanitised name.
    pub name: String,
    /// The client's home page, only when `https`.
    pub client_uri: Option<String>,
    /// The redirect URIs, each passing [`uri::check_redirect`].
    pub redirect_uris: Vec<String>,
}

/// Why a document is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DocumentRefusal {
    /// Larger than [`MAX_DOCUMENT_BYTES`].
    TooLarge,
    /// Not a JSON object.
    NotObject,
    /// `client_id` is not the document URL byte for byte.
    IdMismatch,
    /// No usable `client_name`.
    Name,
    /// `redirect_uris` missing, empty, too many, or one breaks the rules.
    RedirectUris,
    /// `token_endpoint_auth_method` other than `none` (a CIMD client is public).
    AuthMethod,
    /// `grant_types` without `authorization_code`, `response_types` without `code`, or either
    /// not an array of strings. Other types beside ours are ignored.
    Types,
}

fn strings(value: Option<&Value>) -> Option<Vec<&str>> {
    value?.as_array()?.iter().map(Value::as_str).collect()
}

/// Checks the document fetched from `url` (already checked with
/// [`uri::client_document_url`]).
///
/// # Errors
///
/// [`DocumentRefusal`].
pub fn parse_document(url: &str, body: &[u8]) -> Result<ClientDocument, DocumentRefusal> {
    if body.len() > MAX_DOCUMENT_BYTES {
        return Err(DocumentRefusal::TooLarge);
    }
    let value: Value = serde_json::from_slice(body).map_err(|_| DocumentRefusal::NotObject)?;
    let object = value.as_object().ok_or(DocumentRefusal::NotObject)?;
    if object.get("client_id").and_then(Value::as_str) != Some(url) {
        return Err(DocumentRefusal::IdMismatch);
    }
    let name = object
        .get("client_name")
        .and_then(Value::as_str)
        .and_then(sanitize_name)
        .ok_or(DocumentRefusal::Name)?;
    let redirect_uris =
        strings(object.get("redirect_uris")).ok_or(DocumentRefusal::RedirectUris)?;
    if redirect_uris.is_empty()
        || redirect_uris.len() > MAX_REDIRECT_URIS
        || redirect_uris.iter().any(|redirect| {
            redirect.len() > MAX_REDIRECT_BYTES || uri::check_redirect(redirect).is_err()
        })
    {
        return Err(DocumentRefusal::RedirectUris);
    }
    match object.get("token_endpoint_auth_method") {
        None => {}
        Some(method) if method.as_str() == Some("none") => {}
        Some(_) => return Err(DocumentRefusal::AuthMethod),
    }
    // One document serves every server the client talks to, so it may list types we do not
    // have. They are dropped here; the authorize and token endpoints accept only ours.
    let lists = |key: &str, ours: &str| match object.get(key) {
        None => true,
        some => strings(some).is_some_and(|values| values.contains(&ours)),
    };
    if !lists("grant_types", "authorization_code") || !lists("response_types", "code") {
        return Err(DocumentRefusal::Types);
    }
    let client_uri = object
        .get("client_uri")
        .and_then(Value::as_str)
        .and_then(https_link);
    Ok(ClientDocument {
        client_id: url.to_owned(),
        name,
        client_uri,
        redirect_uris: redirect_uris.into_iter().map(str::to_owned).collect(),
    })
}

/// An `https` link in its parsed form (so whitespace the parser drops is never kept), or
/// `None`.
fn https_link(link: &str) -> Option<String> {
    let url = Url::parse(link).ok()?;
    (link.len() <= MAX_REDIRECT_BYTES
        && url.scheme() == "https"
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.to_string())
}

/// Control, format (bidi, zero-width, tags), filler and blank characters that show nothing.
fn is_invisible(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}'
            | '\u{17B5}' | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{2800}' | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF9}'..='\u{FFFB}'
            | '\u{1D173}'..='\u{1D17A}' | '\u{E0000}'..='\u{E0FFF}')
}

/// A self-asserted client name made safe to show: invisible, control and bidirectional
/// characters removed, whitespace collapsed, at most [`MAX_NAME_CHARS`]; `None` when nothing
/// is left.
#[must_use]
pub fn sanitize_name(name: &str) -> Option<String> {
    let cleaned: String = name.chars().filter(|c| !is_invisible(*c)).collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let shown: String = collapsed.chars().take(MAX_NAME_CHARS).collect();
    let shown = shown.trim_end().to_owned();
    (!shown.is_empty()).then_some(shown)
}

/// How long to keep a document, from its `Cache-Control` header: `max-age` clamped to
/// [`MIN_CACHE_SECONDS`]..=[`MAX_CACHE_SECONDS`], the floor when absent, `no-store` or
/// `no-cache`.
#[must_use]
pub fn cache_seconds(cache_control: Option<&str>) -> u64 {
    let Some(header) = cache_control else {
        return MIN_CACHE_SECONDS;
    };
    let directives: Vec<String> = header
        .split(',')
        .map(|part| part.trim().to_ascii_lowercase())
        .collect();
    if directives
        .iter()
        .any(|d| d == "no-store" || d == "no-cache")
    {
        return MIN_CACHE_SECONDS;
    }
    directives
        .iter()
        .find_map(|d| {
            d.strip_prefix("max-age=")?
                .trim_matches('"')
                .parse::<u64>()
                .ok()
        })
        .unwrap_or(MIN_CACHE_SECONDS)
        .clamp(MIN_CACHE_SECONDS, MAX_CACHE_SECONDS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const URL: &str = "https://agent.example.com/oauth/client.json";

    fn doc(extra: Value) -> Vec<u8> {
        let mut base = json!({
            "client_id": URL,
            "client_name": "Agent",
            "redirect_uris": ["https://agent.example.com/cb", "http://127.0.0.1/cb"],
        });
        for (key, value) in extra.as_object().unwrap() {
            base[key] = value.clone();
        }
        serde_json::to_vec(&base).unwrap()
    }

    #[test]
    fn a_good_document() {
        let parsed = parse_document(
            URL,
            &doc(json!({
                "client_uri": "https://agent.example.com",
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"],
                "token_endpoint_auth_method": "none",
            })),
        )
        .unwrap();
        assert_eq!(parsed.name, "Agent");
        assert_eq!(
            parsed.client_uri.as_deref(),
            Some("https://agent.example.com/")
        );
        assert_eq!(parsed.redirect_uris.len(), 2);
        let plain =
            parse_document(URL, &doc(json!({"client_uri": "javascript:alert(1)"}))).unwrap();
        assert_eq!(plain.client_uri, None);
    }

    #[test]
    fn types_not_served_are_ignored_beside_ours() {
        // The document of an agent that also speaks to servers with other grants.
        let parsed = parse_document(
            URL,
            &doc(json!({
                "grant_types": [
                    "authorization_code",
                    "refresh_token",
                    "urn:ietf:params:oauth:grant-type:jwt-bearer",
                ],
                "response_types": ["code"],
                "token_endpoint_auth_method": "none",
            })),
        )
        .unwrap();
        // Nothing of the other types is kept: the same client as without them.
        assert_eq!(parsed, parse_document(URL, &doc(json!({}))).unwrap());
        assert!(parse_document(URL, &doc(json!({"response_types": ["token", "code"]}))).is_ok());
    }

    #[test]
    fn bad_documents() {
        let refused = |extra: Value| parse_document(URL, &doc(extra)).unwrap_err();
        assert_eq!(
            refused(json!({"client_id": format!("{URL}x")})),
            DocumentRefusal::IdMismatch
        );
        assert_eq!(
            refused(json!({"client_name": "\u{202E}\u{200B} "})),
            DocumentRefusal::Name
        );
        assert_eq!(refused(json!({"client_name": 5})), DocumentRefusal::Name);
        assert_eq!(
            refused(json!({"client_name": "\u{3164}\u{2800}\u{E0041}\u{FE0F}"})),
            DocumentRefusal::Name
        );
        assert_eq!(
            refused(json!({"redirect_uris": []})),
            DocumentRefusal::RedirectUris
        );
        assert_eq!(
            refused(json!({"redirect_uris": ["https://10.0.0.1/cb"]})),
            DocumentRefusal::RedirectUris
        );
        assert_eq!(
            refused(json!({"redirect_uris": "https://agent.example.com/cb"})),
            DocumentRefusal::RedirectUris
        );
        assert_eq!(
            refused(json!({"token_endpoint_auth_method": "client_secret_basic"})),
            DocumentRefusal::AuthMethod
        );
        assert_eq!(
            refused(json!({"token_endpoint_auth_method": null})),
            DocumentRefusal::AuthMethod
        );
        for types in [
            json!({"grant_types": ["implicit"]}),
            json!({"grant_types": ["refresh_token"]}),
            json!({"grant_types": ["urn:ietf:params:oauth:grant-type:jwt-bearer"]}),
            json!({"grant_types": []}),
            json!({"grant_types": null}),
            json!({"grant_types": "authorization_code"}),
            json!({"grant_types": ["authorization_code", 5]}),
            json!({"response_types": ["token"]}),
            json!({"response_types": ["code token"]}),
            json!({"response_types": []}),
            json!({"response_types": ["code", null]}),
        ] {
            assert_eq!(refused(types.clone()), DocumentRefusal::Types, "{types}");
        }
        assert_eq!(
            parse_document(URL, b"[]").unwrap_err(),
            DocumentRefusal::NotObject
        );
        assert_eq!(
            parse_document(URL, &vec![b' '; MAX_DOCUMENT_BYTES + 1]).unwrap_err(),
            DocumentRefusal::TooLarge
        );
    }

    #[test]
    fn names_and_cache() {
        assert_eq!(
            sanitize_name("  Claude\u{202E}  Code\n").as_deref(),
            Some("Claude Code")
        );
        assert_eq!(
            sanitize_name(&"я".repeat(150)).unwrap().chars().count(),
            MAX_NAME_CHARS
        );
        assert_eq!(cache_seconds(None), 300);
        assert_eq!(cache_seconds(Some("public, max-age=60")), 300);
        assert_eq!(cache_seconds(Some("max-age=3600")), 3600);
        assert_eq!(cache_seconds(Some("max-age=999999")), 86_400);
        assert_eq!(cache_seconds(Some("no-store, max-age=3600")), 300);
    }
}

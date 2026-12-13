//! URL rules of the MCP authorization profile (D243 item 4): the canonical resource, redirect
//! URIs and client metadata document URLs.

use url::{Host, Url};

/// Host names that never name a public host: reserved or special-use top-level names.
const RESERVED_SUFFIXES: &[&str] = &[
    "localhost",
    "local",
    "internal",
    "test",
    "example",
    "invalid",
    "onion",
    "home.arpa",
    "lan",
    "intranet",
    "corp",
    "home",
    "localdomain",
    "alt",
    "arpa",
];

/// The canonical form of a resource or issuer URL: scheme and host lowercase, the default
/// port dropped, no trailing slash, nothing else normalised; `None` for anything that is not
/// an absolute `https` URL (or `http` when `allow_http`, the development switch) without
/// query, fragment or userinfo.
#[must_use]
pub fn canonical_resource(text: &str, allow_http: bool) -> Option<String> {
    let url = Url::parse(text).ok()?;
    let scheme_ok = url.scheme() == "https" || (allow_http && url.scheme() == "http");
    if !scheme_ok
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.host().is_none()
    {
        return None;
    }
    let mut canonical = url.to_string();
    while canonical.ends_with('/') {
        canonical.pop();
    }
    Some(canonical)
}

/// Whether `presented` names the resource `ours` (both canonicalised the same way).
#[must_use]
pub fn same_resource(ours: &str, presented: &str, allow_http: bool) -> bool {
    canonical_resource(presented, allow_http).is_some_and(|presented| presented == ours)
}

/// A redirect URI that passed the profile's rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    raw: String,
    url: Url,
    loopback: bool,
}

impl Redirect {
    /// The URI as presented (and registered), byte for byte. Answers are built from the
    /// parsed URL ([`Redirect::with_query`]), never from this text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.raw
    }

    /// Whether it is a loopback `http` URI (a program on the actor's computer).
    #[must_use]
    pub fn is_loopback(&self) -> bool {
        self.loopback
    }

    /// Where the answer goes, as the consent page shows it: the host, with the port for a
    /// loopback address (`127.0.0.1:53211`).
    #[must_use]
    pub fn host_display(&self) -> String {
        let host = self.url.host_str().unwrap_or_default();
        match (self.loopback, self.url.port()) {
            (true, Some(port)) => format!("{host}:{port}"),
            _ => host.to_owned(),
        }
    }

    /// The origin (`https://host` or `http://127.0.0.1:port`).
    #[must_use]
    pub fn origin(&self) -> String {
        self.url.origin().ascii_serialization()
    }

    /// The URI with `params` appended to its query, in this order (an authorization answer).
    #[must_use]
    pub fn with_query(&self, params: &[(&str, &str)]) -> String {
        let mut url = self.url.clone();
        {
            let mut pairs = url.query_pairs_mut();
            for (name, value) in params {
                pairs.append_pair(name, value);
            }
        }
        url.to_string()
    }
}

/// Why a redirect URI is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RedirectRefusal {
    /// Not an absolute URL.
    Malformed,
    /// A fragment, userinfo, or a scheme other than `https` and loopback `http`.
    Forbidden,
    /// An `https` URI on an IP literal, a reserved or single-label name, or a port other than
    /// the default.
    NotPublic,
}

fn is_reserved_name(host: &str) -> bool {
    // A trailing dot names the same host under a different string: refused, so allowlists
    // and the shown host never disagree.
    host.ends_with('.')
        || !host.contains('.')
        || RESERVED_SUFFIXES.iter().any(|suffix| {
            host.strip_suffix(suffix)
                .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        })
}

fn is_loopback_host(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip == std::net::Ipv4Addr::LOCALHOST,
        Some(Host::Ipv6(ip)) => ip == std::net::Ipv6Addr::LOCALHOST,
        None => false,
    }
}

/// Checks a redirect URI (D243 item 4): `https` on a public host name with the default port,
/// or `http` on `127.0.0.1`, `[::1]` or `localhost` with any port; never a fragment or
/// userinfo.
///
/// # Errors
///
/// [`RedirectRefusal`] for any other URI.
pub fn check_redirect(text: &str) -> Result<Redirect, RedirectRefusal> {
    // The parser drops whitespace and control characters the stored text would keep.
    if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(RedirectRefusal::Malformed);
    }
    let url = Url::parse(text).map_err(|_| RedirectRefusal::Malformed)?;
    if text.contains('#') || !url.username().is_empty() || url.password().is_some() {
        return Err(RedirectRefusal::Forbidden);
    }
    match url.scheme() {
        "http" if is_loopback_host(&url) => Ok(Redirect {
            raw: text.to_owned(),
            url,
            loopback: true,
        }),
        "https" => match url.host() {
            Some(Host::Domain(name)) if !is_reserved_name(name) && url.port().is_none() => {
                Ok(Redirect {
                    raw: text.to_owned(),
                    url,
                    loopback: false,
                })
            }
            _ => Err(RedirectRefusal::NotPublic),
        },
        _ => Err(RedirectRefusal::Forbidden),
    }
}

/// Whether the presented redirect URI matches a registered one: byte for byte, except that a
/// loopback `http` URI may use any port (RFC 8252 §7.3) with the same host, path and query.
#[must_use]
pub fn redirect_matches(registered: &str, presented: &str) -> bool {
    let (Ok(registered_uri), Ok(presented_uri)) =
        (check_redirect(registered), check_redirect(presented))
    else {
        return false;
    };
    if registered == presented {
        return true;
    }
    let (registered, presented) = (registered_uri, presented_uri);
    registered.loopback
        && presented.loopback
        && registered.url.host() == presented.url.host()
        && registered.url.path() == presented.url.path()
        && registered.url.query() == presented.url.query()
}

/// Checks a client id that is a client metadata document URL (CIMD, D243 item 4): `https`, a
/// host name that is not an IP literal or a reserved name, the default port, a path other than
/// `/`, no query, fragment, userinfo or dot segment.
#[must_use]
pub fn client_document_url(text: &str) -> Option<Url> {
    let url = Url::parse(text).ok()?;
    let ok = url.scheme() == "https"
        && matches!(url.host(), Some(Host::Domain(name)) if !is_reserved_name(name))
        && url.port().is_none()
        && url.path() != "/"
        && url.query().is_none()
        && !text.contains('#')
        && url.username().is_empty()
        && url.password().is_none()
        // Byte for byte with the parsed form: this also refuses dot segments (plain or
        // percent-encoded), which the parser resolves, and anything else it would rewrite.
        && url.as_str() == text;
    ok.then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resources_are_canonical() {
        assert_eq!(
            canonical_resource("HTTPS://App.Example.COM:443/mcp/", false).as_deref(),
            Some("https://app.example.com/mcp")
        );
        assert_eq!(
            canonical_resource("https://a.example.com/", false).as_deref(),
            Some("https://a.example.com")
        );
        assert!(canonical_resource("http://a.example.com/mcp", false).is_none());
        assert!(canonical_resource("http://localhost:8000/mcp", true).is_some());
        assert!(canonical_resource("https://a.example.com/mcp?x=1", false).is_none());
        assert!(canonical_resource("https://a.example.com/mcp#x", false).is_none());
        assert!(same_resource(
            "https://a.example.com/mcp",
            "https://A.example.com/mcp/",
            false
        ));
        assert!(!same_resource(
            "https://a.example.com/mcp",
            "https://a.example.com/MCP",
            false
        ));
    }

    #[test]
    fn redirects_follow_the_profile() {
        let claude = check_redirect("https://claude.ai/api/mcp/auth_callback").unwrap();
        assert!(!claude.is_loopback());
        assert_eq!(claude.host_display(), "claude.ai");
        let local = check_redirect("http://127.0.0.1:53211/callback").unwrap();
        assert!(local.is_loopback());
        assert_eq!(local.host_display(), "127.0.0.1:53211");
        assert!(check_redirect("http://[::1]:9/cb").unwrap().is_loopback());
        assert_eq!(
            check_redirect("http://localhost:3000").unwrap().as_str(),
            "http://localhost:3000"
        );
        assert!(
            check_redirect("http://localhost:9/cb")
                .unwrap()
                .is_loopback()
        );
        for refused in [
            "http://claude.ai/cb",
            "https://claude.ai/cb#frag",
            "https://user@claude.ai/cb",
            "https://10.0.0.1/cb",
            "https://[2606:4700::1]/cb",
            "https://intranet/cb",
            "https://app.local/cb",
            "https://localhost/cb",
            "https://claude.ai:8443/cb",
            "https://claude.ai./cb",
            "https://service.alt/cb",
            "https://x.in-addr.arpa/cb",
            "http://192.168.1.2/cb",
            "javascript:alert(1)",
            "custom.scheme:/cb",
            "not a url",
            " https://claude.ai/cb",
            "https://claude.ai/c\tb",
        ] {
            assert!(check_redirect(refused).is_err(), "{refused}");
        }
        assert_eq!(
            claude.with_query(&[
                ("code", "c d"),
                ("state", "s&t"),
                ("iss", "https://a.example.com")
            ]),
            "https://claude.ai/api/mcp/auth_callback?code=c+d&state=s%26t&iss=https%3A%2F%2Fa.example.com"
        );
    }

    #[test]
    fn loopback_ports_vary_paths_do_not() {
        assert!(redirect_matches(
            "http://127.0.0.1/cb",
            "http://127.0.0.1:5000/cb"
        ));
        assert!(redirect_matches(
            "http://127.0.0.1:1/cb",
            "http://127.0.0.1:5000/cb"
        ));
        assert!(!redirect_matches(
            "http://127.0.0.1/cb",
            "http://localhost:5000/cb"
        ));
        assert!(!redirect_matches(
            "http://127.0.0.1/cb",
            "http://127.0.0.1:5000/cb/"
        ));
        assert!(redirect_matches(
            "https://claude.ai/cb",
            "https://claude.ai/cb"
        ));
        assert!(!redirect_matches(
            "https://claude.ai/cb",
            "https://claude.ai/cb?x=1"
        ));
        assert!(!redirect_matches(
            "https://claude.ai/cb",
            "https://CLAUDE.ai/cb"
        ));
    }

    #[test]
    fn client_document_urls() {
        assert!(client_document_url("https://claude.ai/oauth/mcp-oauth-client-metadata").is_some());
        for refused in [
            "http://claude.ai/meta",
            "https://claude.ai/",
            "https://claude.ai",
            "https://claude.ai/meta?x=1",
            "https://claude.ai/meta#x",
            "https://u@claude.ai/meta",
            "https://1.2.3.4/meta",
            "https://claude.ai/a/../meta",
            "https://claude.ai/a/%2e%2e/meta",
            "https://claude.ai/a/.%2e/meta",
            "https://claude.ai./meta",
            "https://claude.ai:444/meta",
            "https://CLAUDE.ai/meta",
            "https://host.internal/meta",
        ] {
            assert!(client_document_url(refused).is_none(), "{refused}");
        }
    }
}

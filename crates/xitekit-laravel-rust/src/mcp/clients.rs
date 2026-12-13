//! OAuth clients (brief §5.3): stored client ID metadata documents and pre-registered clients.
//! The token and revocation endpoints only look clients up: a client exists once the
//! authorize page fetched its metadata document after sign-in, or an administrator registered
//! it.

use std::net::{IpAddr, SocketAddr};

use laravel::db;
use laravel::http::client;
use laravel::prelude::*;
use laravel::stream::StreamExt;
use laravel::time::Timestamp;
use url::Url;
use xitekit_mcp::oauth::cimd::{
    self, ClientDocument, DocumentRefusal, MAX_DOCUMENT_BYTES, sanitize_name,
};
use xitekit_mcp::oauth::ip::is_global_unicast;
use xitekit_mcp::oauth::uri::check_redirect;
use xitekit_mcp::secret;

use super::McpApp;

/// The most redirect URIs of a pre-registered client.
pub const MAX_REDIRECT_URIS: usize = 10;

/// A stored client, without its secret.
#[derive(Debug, Clone, PartialEq, Eq, db::FromRow)]
#[non_exhaustive]
pub struct Client {
    /// The row id.
    pub id: i64,
    /// The OAuth client id.
    pub client_id: String,
    /// `cimd`, `dcr` or `preregistered`.
    pub kind: String,
    /// The display name (sanitised).
    pub name: String,
    /// An `https` home page, shown as text.
    pub client_uri: Option<String>,
    /// The exact redirect URIs, as a JSON list.
    pub redirect_uris: String,
    /// `none` (public) or `secret` (confidential).
    pub auth_method: String,
    /// When it was disabled; a disabled client's tokens stop working.
    pub disabled_at: Option<Timestamp>,
}

impl Client {
    /// Its redirect URIs; an unreadable stored list reads as none.
    #[must_use]
    pub fn redirect_uris(&self) -> Vec<String> {
        serde_json::from_str(&self.redirect_uris).unwrap_or_default()
    }

    /// Whether it authenticates with a secret.
    #[must_use]
    pub fn is_confidential(&self) -> bool {
        self.auth_method == "secret"
    }
}

/// Why a registration was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refused {
    /// A name that is empty once sanitised.
    BadName,
    /// No redirect URI, more than [`MAX_REDIRECT_URIS`], or one [`check_redirect`] refuses.
    BadRedirect,
}

/// A pre-registered client just created, with the secret of a confidential one: show it once.
#[non_exhaustive]
pub struct Registered {
    /// The client.
    pub client: Client,
    /// A confidential client's secret.
    pub secret: Option<String>,
}

impl std::fmt::Debug for Registered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registered")
            .field("client", &self.client)
            .field("secret", &self.secret.as_ref().map(|_| "…"))
            .finish()
    }
}

fn now() -> Timestamp {
    Timestamp::from(laravel::now())
}

/// The client `client_id`, disabled or not.
///
/// # Errors
///
/// A database error.
pub async fn find(client_id: &str) -> laravel::Result<Option<Client>> {
    db::query!(
        "SELECT id, client_id, kind, name, client_uri, redirect_uris, auth_method, disabled_at \
         FROM xk_mcp_clients WHERE client_id = {client_id}"
    )
    .select_one_as::<Client>()
    .await
}

/// The client with row id `id`.
///
/// # Errors
///
/// A database error.
pub async fn find_by_ref(id: i64) -> laravel::Result<Option<Client>> {
    db::query!(
        "SELECT id, client_id, kind, name, client_uri, redirect_uris, auth_method, disabled_at \
         FROM xk_mcp_clients WHERE id = {id}"
    )
    .select_one_as::<Client>()
    .await
}

/// Whether `presented` is the secret of the confidential client `client`, compared by hash
/// in constant time.
///
/// # Errors
///
/// A database error.
pub async fn secret_matches(client: &Client, presented: &str) -> laravel::Result<bool> {
    let id = client.id;
    let stored: Option<Option<String>> =
        db::query!("SELECT secret_hash FROM xk_mcp_clients WHERE id = {id}")
            .select_one_as::<(Option<String>,)>()
            .await?
            .map(|(hash,)| hash);
    let Some(Some(stored)) = stored else {
        return Ok(false);
    };
    let presented = secret::hash(presented);
    Ok(constant_eq(stored.as_bytes(), presented.as_bytes()))
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Registers a client by hand (brief §5.3, "pre-registered"): an agent that supports neither
/// client ID metadata documents nor registration. A `confidential` client gets a secret,
/// returned once.
///
/// # Errors
///
/// A database error, or an internal error when the system gives no random bytes.
pub async fn register(
    name: &str,
    redirect_uris: &[String],
    confidential: bool,
) -> laravel::Result<Result<Registered, Refused>> {
    let Some(name) = sanitize_name(name).filter(|name| !name.is_empty()) else {
        return Ok(Err(Refused::BadName));
    };
    if redirect_uris.is_empty()
        || redirect_uris.len() > MAX_REDIRECT_URIS
        || redirect_uris.iter().any(|uri| check_redirect(uri).is_err())
    {
        return Ok(Err(Refused::BadRedirect));
    }
    let random =
        || secret::random_text().ok_or_else(|| laravel::Error::msg("no random bytes for a client"));
    let client_id = format!("xkmcp_client_{}", &random()?[..22]);
    let secret = confidential.then(random).transpose()?;
    let secret_hash = secret.as_deref().map(secret::hash);
    let auth_method = if confidential { "secret" } else { "none" };
    let uris = serde_json::to_string(redirect_uris)?;
    let created_at = now();
    db::query!(
        "INSERT INTO xk_mcp_clients (client_id, kind, name, redirect_uris, auth_method, \
         secret_hash, created_at) VALUES ({client_id}, 'preregistered', {name}, {uris}, \
         {auth_method}, {secret_hash}, {created_at})"
    )
    .insert()
    .await?;
    let client = find(&client_id)
        .await?
        .ok_or_else(|| laravel::Error::msg("the MCP client was not stored"))?;
    Ok(Ok(Registered { client, secret }))
}

/// Disables the client `client_id`: its tokens stop working at once, its grants stay for the
/// record. `false` when there is no such enabled client.
///
/// # Errors
///
/// A database error.
pub async fn disable(client_id: &str) -> laravel::Result<bool> {
    let now = now();
    let changed = db::query!(
        "UPDATE xk_mcp_clients SET disabled_at = {now} WHERE client_id = {client_id} \
         AND disabled_at IS NULL"
    )
    .update()
    .await?;
    Ok(changed > 0)
}

/// How long a client metadata document fetch may take, connection and body included.
const FETCH_SECONDS: i64 = 3;

/// Why a client metadata document could not be used (D243 item 4): the authorize page answers
/// an error page, never a redirect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FetchRefusal {
    /// The host did not resolve, or the connection or read failed or timed out.
    Unreachable,
    /// The host resolves to an address that is not public unicast (SSRF guard).
    Address,
    /// An answer other than `200` (redirects are not followed).
    Status,
    /// The document is refused.
    Document(DocumentRefusal),
}

/// The client whose id is the metadata document `url`, fetched and stored when the stored copy
/// is missing or stale (brief §5.3): only after sign-in, on port 443 to an address the
/// resolver gave that is public unicast (every address checked, the connection pinned to the
/// first), no proxy, no redirects, 3 seconds, 16 KB. A stored copy that is still fresh is used
/// as is; a disabled client stays disabled.
///
/// # Errors
///
/// A database error.
pub(super) async fn cimd_client<A: McpApp>(
    app: &A,
    url: &Url,
) -> laravel::Result<Result<Client, FetchRefusal>> {
    let now = now();
    let client_id = url.as_str();
    if let Some(stored) = find(client_id).await?
        && stored.kind == "cimd"
    {
        // A disabled client is refused without fetching it again.
        if stored.disabled_at.is_some() {
            return Ok(Ok(stored));
        }
        let id = stored.id;
        let fresh: Option<(Option<Timestamp>,)> =
            db::query!("SELECT metadata_expires_at FROM xk_mcp_clients WHERE id = {id}")
                .select_one_as()
                .await?;
        if matches!(fresh, Some((Some(expires),)) if expires > now) {
            return Ok(Ok(stored));
        }
    }
    // The whole fetch, body included, within the limit: a streamed request's own timeout
    // only bounds each wait.
    let limit = std::time::Duration::from_secs(FETCH_SECONDS.unsigned_abs());
    let (document, seconds) = match tokio::time::timeout(limit, fetch(app, url)).await {
        Ok(Ok(fetched)) => fetched,
        Ok(Err(refusal)) => return Ok(Err(refusal)),
        Err(_) => return Ok(Err(FetchRefusal::Unreachable)),
    };
    store(&document, now, seconds).await.map(Ok)
}

async fn fetch<A: McpApp>(app: &A, url: &Url) -> Result<(ClientDocument, u64), FetchRefusal> {
    let host = url.host_str().ok_or(FetchRefusal::Unreachable)?.to_owned();
    let addresses = app
        .resolve(&host)
        .await
        .map_err(|_| FetchRefusal::Unreachable)?;
    let Some(&first) = addresses.first() else {
        return Err(FetchRefusal::Unreachable);
    };
    if !addresses.iter().all(|&address| is_global_unicast(address)) {
        return Err(FetchRefusal::Address);
    }
    let pinned = SocketAddr::new(first, 443);
    let response = client::get(url.as_str())
        .accept_json()
        .timeout(FETCH_SECONDS.seconds())
        .configure_transport(move |transport| {
            transport
                .redirect(client::reqwest::redirect::Policy::none())
                .no_proxy()
                .resolve(&host, pinned)
        })
        .stream()
        .await
        .map_err(|_| FetchRefusal::Unreachable)?;
    if response.status().as_u16() != 200 {
        return Err(FetchRefusal::Status);
    }
    let seconds = cimd::cache_seconds(response.header("cache-control"));
    let mut body = Vec::new();
    let mut chunks = response.chunks();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.map_err(|_| FetchRefusal::Unreachable)?;
        if body.len() + chunk.len() > MAX_DOCUMENT_BYTES {
            return Err(FetchRefusal::Document(DocumentRefusal::TooLarge));
        }
        body.extend_from_slice(&chunk);
    }
    let document = cimd::parse_document(url.as_str(), &body).map_err(FetchRefusal::Document)?;
    Ok((document, seconds))
}

/// Stores a fetched document: a new client, or the stored one updated (its grants stay; a
/// redirect URI it dropped stops new authorizations, D243 item 4).
async fn store(document: &ClientDocument, now: Timestamp, seconds: u64) -> laravel::Result<Client> {
    let expires = now + i64::try_from(seconds).unwrap_or(i64::MAX / 2).seconds();
    let uris = serde_json::to_string(&document.redirect_uris)?;
    let (client_id, name, client_uri) = (
        document.client_id.as_str(),
        document.name.as_str(),
        document.client_uri.as_deref(),
    );
    let update = async || {
        db::query!(
            "UPDATE xk_mcp_clients SET name = {name}, client_uri = {client_uri}, \
             redirect_uris = {uris}, metadata_fetched_at = {now}, metadata_expires_at = {expires} \
             WHERE client_id = {client_id} AND kind = 'cimd'"
        )
        .update()
        .await
    };
    if update().await? == 0 {
        let inserted = db::query!(
            "INSERT INTO xk_mcp_clients (client_id, kind, name, client_uri, redirect_uris, \
             auth_method, created_at, metadata_fetched_at, metadata_expires_at) VALUES \
             ({client_id}, 'cimd', {name}, {client_uri}, {uris}, 'none', {now}, {now}, {expires})"
        )
        .insert()
        .await;
        // Two fetches racing: the other one inserted the row.
        if let Err(error) = inserted
            && update().await? == 0
        {
            return Err(error);
        }
    }
    find(client_id)
        .await?
        .filter(|client| client.kind == "cimd")
        .ok_or_else(|| laravel::Error::msg("the MCP client document was not stored"))
}

/// The addresses of `host` from the system resolver (the default of [`McpApp::resolve`]).
pub(super) async fn system_resolve(host: String) -> std::io::Result<Vec<IpAddr>> {
    Ok(tokio::net::lookup_host((host.as_str(), 443))
        .await?
        .map(|address| address.ip())
        .collect())
}

/// Records a use of the client, at most once a minute.
pub(crate) async fn touch(id: i64) -> laravel::Result<()> {
    let now = now();
    let before = now - 60.seconds();
    db::query!(
        "UPDATE xk_mcp_clients SET last_used_at = {now} WHERE id = {id} \
         AND (last_used_at IS NULL OR last_used_at <= {before})"
    )
    .update()
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::constant_eq;

    #[test]
    fn constant_eq_compares_whole_values() {
        assert!(constant_eq(b"abc", b"abc"));
        assert!(!constant_eq(b"abc", b"abd"));
        assert!(!constant_eq(b"abc", b"ab"));
    }
}

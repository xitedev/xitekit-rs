//! OAuth clients (brief §5.3): stored client ID metadata documents and pre-registered clients.
//! The token and revocation endpoints only look clients up: a client exists once the
//! authorize page fetched its metadata document after sign-in, or an administrator registered
//! it.

use laravel::db;
use laravel::prelude::*;
use laravel::time::Timestamp;
use xitekit_mcp::oauth::cimd::sanitize_name;
use xitekit_mcp::oauth::uri::check_redirect;
use xitekit_mcp::secret;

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

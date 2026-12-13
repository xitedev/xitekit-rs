//! Personal MCP tokens (D242, D243 item 3): created, listed, re-levelled and revoked in the
//! profile, presented as `Authorization: Bearer xkmcp_pat_…` on the MCP endpoint. Only the
//! SHA-256 of a secret is stored; the secret leaves only in the answer that created or rotated
//! it.

use laravel::auth::Authenticatable;
use laravel::db;
use laravel::prelude::*;
use laravel::time::Timestamp;
use xitekit_core::auth::{LevelDays, McpLevel, McpLimits};
use xitekit_mcp::secret::{self, Secret, TokenKind};

/// The user a token belongs to: the application's name for its user model and the user's id.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Owner {
    /// The application's name for the user model (`admin`, `user`).
    pub user_type: String,
    /// The user's id, as text.
    pub user_id: String,
}

impl Owner {
    /// The owner `user` of the model named `user_type`.
    pub fn of<U: Authenticatable>(user_type: &str, user: &U) -> Self {
        let user_id = match serde_json::to_value(user.auth_id()) {
            Ok(serde_json::Value::String(id)) => id,
            Ok(other) => other.to_string(),
            Err(_) => String::new(),
        };
        Self {
            user_type: user_type.to_owned(),
            user_id,
        }
    }
}

/// Default lifetimes of a new personal token, in days (D243 item 3): 30, 30 and 7.
#[must_use]
pub fn default_days() -> LevelDays {
    LevelDays::new(30, 30, 7)
}

/// A stored token, without its secret.
#[derive(Debug, Clone, PartialEq, Eq, db::FromRow)]
#[non_exhaustive]
pub struct StoredToken {
    /// The row id.
    pub id: i64,
    /// `personal`, `access` or `refresh`.
    pub kind: String,
    /// The fixed prefix and the first characters of the secret.
    pub prefix: String,
    /// The owner's model name.
    pub user_type: String,
    /// The owner's id.
    pub user_id: String,
    /// The OAuth grant of an access or refresh token.
    pub grant_id: Option<i64>,
    /// The name the owner gave a personal token.
    pub name: Option<String>,
    /// `read`, `write` or `full`.
    pub level: String,
    /// When it was created.
    pub created_at: Timestamp,
    /// When it expires.
    pub expires_at: Timestamp,
    /// When it was last used.
    pub last_used_at: Option<Timestamp>,
    /// The address it was last used from.
    pub last_ip: Option<String>,
}

impl StoredToken {
    /// Its level; an unknown stored value reads as `None` and reaches nothing.
    #[must_use]
    pub fn level(&self) -> Option<McpLevel> {
        McpLevel::ALL
            .into_iter()
            .find(|level| level.as_str() == self.level)
    }

    /// Its owner.
    #[must_use]
    pub fn owner(&self) -> Owner {
        Owner {
            user_type: self.user_type.clone(),
            user_id: self.user_id.clone(),
        }
    }
}

/// A token just created or rotated, with its secret: show the secret once, in this answer only.
#[derive(Debug)]
#[non_exhaustive]
pub struct Issued {
    /// The token.
    pub token: StoredToken,
    /// Its secret.
    pub secret: Secret,
}

/// Why a create or a level change was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refused {
    /// The owner holds the most tokens [`McpLimits::tokens`] allows.
    TooMany,
    /// A name that is blank or longer than 80 characters.
    BadName,
    /// A lifetime of 0 days or longer than the level allows.
    BadDays,
    /// No such live token of this owner.
    NotFound,
}

fn now() -> Timestamp {
    Timestamp::from(laravel::now())
}

fn days(days: u32) -> laravel::time::Span {
    // Hours: jiff refuses calendar days on a timestamp.
    (i64::from(days) * 24).hours()
}

/// The owner's live personal tokens, newest first.
///
/// # Errors
///
/// A database error.
pub async fn list(owner: &Owner) -> laravel::Result<Vec<StoredToken>> {
    let now = now();
    let (user_type, user_id) = (&owner.user_type, &owner.user_id);
    db::query!(
        "SELECT id, kind, prefix, user_type, user_id, grant_id, name, level, created_at, \
         expires_at, last_used_at, last_ip FROM xk_mcp_tokens WHERE kind = 'personal' \
         AND user_type = {user_type} AND user_id = {user_id} AND revoked_at IS NULL \
         AND expires_at > {now} ORDER BY created_at DESC, id DESC"
    )
    .select_as::<StoredToken>()
    .await
}

/// Creates a personal token named `name` at `level` for `days` (default [`default_days`]),
/// within `limits`. The caller re-authenticated the owner first (D242).
///
/// # Errors
///
/// A database error, or an internal error when the system gives no random bytes.
pub async fn create(
    owner: &Owner,
    name: &str,
    level: McpLevel,
    days_wanted: Option<u32>,
    limits: &McpLimits,
) -> laravel::Result<Result<Issued, Refused>> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Ok(Err(Refused::BadName));
    }
    let lifetime =
        days_wanted.unwrap_or_else(|| default_days().of(level).min(limits.max_days.of(level)));
    if lifetime == 0 || lifetime > limits.max_days.of(level) {
        return Ok(Err(Refused::BadDays));
    }
    let secret = new_secret(TokenKind::Personal)?;
    db::transaction(async |_| {
        if list(owner).await?.len() >= limits.tokens as usize {
            return Ok(Err(Refused::TooMany));
        }
        let created_at = now();
        let expires_at = created_at + days(lifetime);
        let (hash, prefix, level_text) = (
            secret.hash(),
            secret.shown_prefix().to_owned(),
            level.as_str(),
        );
        let (user_type, user_id) = (&owner.user_type, &owner.user_id);
        db::query!(
            "INSERT INTO xk_mcp_tokens (kind, token_hash, prefix, user_type, user_id, name, \
             level, created_at, expires_at) VALUES ('personal', {hash}, {prefix}, {user_type}, \
             {user_id}, {name}, {level_text}, {created_at}, {expires_at})"
        )
        .insert()
        .await?;
        let token = db::query!(
            "SELECT id, kind, prefix, user_type, user_id, grant_id, name, level, created_at, \
             expires_at, last_used_at, last_ip FROM xk_mcp_tokens WHERE token_hash = {hash}"
        )
        .select_one_as::<StoredToken>()
        .await?
        .ok_or_else(|| laravel::Error::msg("the MCP token was not stored"))?;
        Ok(Ok(Issued { token, secret }))
    })
    .await
}

/// Changes the level of the owner's live personal token `id`. A raise rotates the secret (the
/// old one dies) and clamps the expiry to the new level's longest life counted from creation;
/// a raise never extends a lifetime (D243 item 3). The caller re-authenticated the owner for
/// a raise.
///
/// # Errors
///
/// A database error.
pub async fn change_level(
    owner: &Owner,
    id: i64,
    level: McpLevel,
    limits: &McpLimits,
) -> laravel::Result<Result<(StoredToken, Option<Secret>), Refused>> {
    let Some(current) = find(owner, id).await? else {
        return Ok(Err(Refused::NotFound));
    };
    let Some(was) = current.level() else {
        return Ok(Err(Refused::NotFound));
    };
    let level_text = level.as_str();
    let user_id = &owner.user_id;
    let user_type = &owner.user_type;
    if level <= was {
        db::query!(
            "UPDATE xk_mcp_tokens SET level = {level_text} WHERE id = {id} AND kind = 'personal' \
             AND user_type = {user_type} AND user_id = {user_id} AND revoked_at IS NULL"
        )
        .update()
        .await?;
        return Ok(find(owner, id)
            .await?
            .map(|token| (token, None))
            .ok_or(Refused::NotFound));
    }
    let ceiling = current.created_at + days(limits.max_days.of(level));
    let expires_at = current.expires_at.min(ceiling);
    let secret = new_secret(TokenKind::Personal)?;
    let (hash, prefix) = (secret.hash(), secret.shown_prefix().to_owned());
    let old_level = &current.level;
    // The old level in the condition: of two concurrent changes, one applies.
    let changed = db::query!(
        "UPDATE xk_mcp_tokens SET level = {level_text}, token_hash = {hash}, prefix = {prefix}, \
         expires_at = {expires_at} WHERE id = {id} AND kind = 'personal' \
         AND user_type = {user_type} AND user_id = {user_id} AND level = {old_level} \
         AND revoked_at IS NULL"
    )
    .update()
    .await?;
    if changed == 0 {
        return Ok(Err(Refused::NotFound));
    }
    Ok(find(owner, id)
        .await?
        .map(|token| (token, Some(secret)))
        .ok_or(Refused::NotFound))
}

/// Revokes the owner's personal token `id`; `false` when there is no such live token.
///
/// # Errors
///
/// A database error.
pub async fn revoke(owner: &Owner, id: i64) -> laravel::Result<bool> {
    let now = now();
    let (user_type, user_id) = (&owner.user_type, &owner.user_id);
    let revoked = db::query!(
        "UPDATE xk_mcp_tokens SET revoked_at = {now} WHERE id = {id} AND kind = 'personal' \
         AND user_type = {user_type} AND user_id = {user_id} AND revoked_at IS NULL"
    )
    .update()
    .await?;
    Ok(revoked > 0)
}

/// Revokes every MCP token of the owner, personal and OAuth: call it on a password change or
/// reset, a reset of the second factor, and when the owner is blocked or deleted (D243 item 7).
/// Returns how many were live.
///
/// # Errors
///
/// A database error.
pub async fn revoke_all(owner: &Owner) -> laravel::Result<u64> {
    let now = now();
    let (user_type, user_id) = (&owner.user_type, &owner.user_id);
    db::query!(
        "UPDATE xk_mcp_tokens SET revoked_at = {now} WHERE user_type = {user_type} \
         AND user_id = {user_id} AND revoked_at IS NULL"
    )
    .update()
    .await
}

/// The live token a presented bearer secret names, or `None`: wrong shape, unknown, revoked or
/// expired. Records the use (address and user agent) at most once a minute.
///
/// # Errors
///
/// A database error.
pub async fn authenticate(
    presented: &str,
    ip: &str,
    user_agent: Option<&str>,
) -> laravel::Result<Option<StoredToken>> {
    let Some(kind) = TokenKind::of(presented) else {
        return Ok(None);
    };
    // Refresh tokens are spent at the token endpoint only, never on the MCP endpoint.
    let kind_text = match kind {
        TokenKind::Personal => "personal",
        TokenKind::Access => "access",
        _ => return Ok(None),
    };
    if !secret::is_shaped(presented, kind) {
        return Ok(None);
    }
    let hash = secret::hash(presented);
    let now = now();
    let token = db::query!(
        "SELECT id, kind, prefix, user_type, user_id, grant_id, name, level, created_at, \
         expires_at, last_used_at, last_ip FROM xk_mcp_tokens WHERE token_hash = {hash} \
         AND kind = {kind_text} AND revoked_at IS NULL AND expires_at > {now}"
    )
    .select_one_as::<StoredToken>()
    .await?;
    let Some(token) = token else {
        return Ok(None);
    };
    let stale = token
        .last_used_at
        .is_none_or(|used| now.as_second() - used.as_second() >= 60);
    if stale {
        let id = token.id;
        let user_agent: Option<String> = user_agent.map(|agent| agent.chars().take(255).collect());
        db::query!(
            "UPDATE xk_mcp_tokens SET last_used_at = {now}, last_ip = {ip}, \
             user_agent = {user_agent} WHERE id = {id}"
        )
        .update()
        .await?;
    }
    Ok(Some(token))
}

async fn find(owner: &Owner, id: i64) -> laravel::Result<Option<StoredToken>> {
    let now = now();
    let (user_type, user_id) = (&owner.user_type, &owner.user_id);
    db::query!(
        "SELECT id, kind, prefix, user_type, user_id, grant_id, name, level, created_at, \
         expires_at, last_used_at, last_ip FROM xk_mcp_tokens WHERE id = {id} \
         AND kind = 'personal' AND user_type = {user_type} AND user_id = {user_id} \
         AND revoked_at IS NULL AND expires_at > {now}"
    )
    .select_one_as::<StoredToken>()
    .await
}

fn new_secret(kind: TokenKind) -> laravel::Result<Secret> {
    Secret::generate(kind).ok_or_else(|| laravel::Error::msg("no random bytes for an MCP token"))
}

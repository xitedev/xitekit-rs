//! Personal MCP tokens (D242, D243 item 3): created, listed, re-levelled and revoked in the
//! profile, presented as `Authorization: Bearer xkmcp_pat_…` on the MCP endpoint. Only the
//! SHA-256 of a secret is stored; the secret leaves only in the answer that created or rotated
//! it.

use laravel::auth::Authenticatable;
use laravel::db;
use laravel::prelude::*;
use laravel::time::Timestamp;
use xitekit_core::auth::{LevelDays, McpLevel, McpLimits, McpMaxLevel};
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
    /// The owner `user` of the model named `user_type`; `None` for an id that is not a
    /// non-empty string or a number of at most 64 bytes, so two users never share an owner.
    pub fn of<U: Authenticatable>(user_type: &str, user: &U) -> Option<Self> {
        let user_id = match serde_json::to_value(user.auth_id()).ok()? {
            serde_json::Value::String(id) => id,
            serde_json::Value::Number(number) => number.to_string(),
            _ => return None,
        };
        // No surrounding spaces or control characters: MySQL's binary collation pads, so
        // "5" and "5 " would name one owner there.
        let fits = |text: &str| {
            !text.is_empty()
                && text.len() <= 64
                && text.trim() == text
                && !text.chars().any(char::is_control)
        };
        (fits(&user_id) && fits(user_type)).then(|| Self {
            user_type: user_type.to_owned(),
            user_id,
        })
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
    /// A lifetime of 0 days or longer than the level allows; for a raise, a token older than
    /// the new level's longest life.
    BadDays,
    /// A level above the owner's cap now.
    AboveCap,
    /// No such live token of this owner.
    NotFound,
    /// The token's level is no longer the one the change was decided on (a concurrent change):
    /// nothing was written.
    Changed,
}

fn now() -> Timestamp {
    Timestamp::from(laravel::now())
}

/// `from` plus `days`; `None` past the end of time (a misconfigured limit).
fn plus_days(from: Timestamp, days: u32) -> Option<Timestamp> {
    // Hours: jiff refuses calendar days on a timestamp.
    from.checked_add((i64::from(days) * 24).hours()).ok()
}

/// A name the owner gave a token: not blank, at most 80 characters, no control or
/// bidirectional formatting characters (they would disguise the name in the list).
fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= 80
        && !name.chars().any(|c| {
            c.is_control()
                || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
        })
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

/// The checks of [`create`] that need no database: the name, the level under `cap` and the
/// lifetime; the lifetime in days when they pass. Run them before re-authenticating, so a
/// request that would be refused never spends a code.
///
/// # Errors
///
/// [`Refused::BadName`], [`Refused::AboveCap`] or [`Refused::BadDays`].
pub fn check_create(
    name: &str,
    level: McpLevel,
    days_wanted: Option<u32>,
    cap: McpMaxLevel,
    limits: &McpLimits,
) -> Result<u32, Refused> {
    if !is_name(name.trim()) {
        return Err(Refused::BadName);
    }
    if !within(cap, level) {
        return Err(Refused::AboveCap);
    }
    let lifetime =
        days_wanted.unwrap_or_else(|| default_days().of(level).min(limits.max_days.of(level)));
    if lifetime == 0 || lifetime > limits.max_days.of(level) {
        return Err(Refused::BadDays);
    }
    Ok(lifetime)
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
    cap: McpMaxLevel,
    limits: &McpLimits,
) -> laravel::Result<Result<Issued, Refused>> {
    let name = name.trim();
    let lifetime = match check_create(name, level, days_wanted, cap, limits) {
        Ok(lifetime) => lifetime,
        Err(refused) => return Ok(Err(refused)),
    };
    let secret = new_secret(TokenKind::Personal)?;
    // Count, then insert: two creates racing in one instant may both pass. Creating needs a
    // re-authenticated session, so the cap is a tidiness limit, not a security bound.
    db::transaction(async |_| {
        if list(owner).await?.len() >= limits.tokens as usize {
            return Ok(Err(Refused::TooMany));
        }
        let created_at = now();
        let Some(expires_at) = plus_days(created_at, lifetime) else {
            return Ok(Err(Refused::BadDays));
        };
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

/// The read-only checks of [`change_level`]: the owner's live token `id` exists, `level` is
/// within `cap`, and a raise leaves it some life; its current level when they pass. Decide on
/// that level (re-authenticate when `level` is above it), then pass it to [`change_level`].
///
/// # Errors
///
/// A database error.
pub async fn check_level(
    owner: &Owner,
    id: i64,
    level: McpLevel,
    cap: McpMaxLevel,
    limits: &McpLimits,
) -> laravel::Result<Result<McpLevel, Refused>> {
    let Some(current) = find(owner, id).await? else {
        return Ok(Err(Refused::NotFound));
    };
    let Some(was) = current.level() else {
        return Ok(Err(Refused::NotFound));
    };
    if !within(cap, level) {
        return Ok(Err(Refused::AboveCap));
    }
    if level > was && raised_expiry(&current, level, limits).is_none() {
        return Ok(Err(Refused::BadDays));
    }
    Ok(Ok(was))
}

/// The expiry of `current` raised to `level`: its own, clamped to the level's longest life
/// from creation; `None` when that is already past.
fn raised_expiry(current: &StoredToken, level: McpLevel, limits: &McpLimits) -> Option<Timestamp> {
    let ceiling = plus_days(current.created_at, limits.max_days.of(level))?;
    let expires_at = current.expires_at.min(ceiling);
    (expires_at > now()).then_some(expires_at)
}

/// Changes the level of the owner's live personal token `id`. A raise rotates the secret (the
/// old one dies) and clamps the expiry to the new level's longest life counted from creation;
/// a raise never extends a lifetime (D243 item 3).
///
/// The token changes only from `expected`, the level the caller decided on (re-authenticating
/// for a raise): when the token holds another level now, or moved since it was read, nothing
/// is written ([`Refused::Changed`]), so a concurrent lowering never turns an unauthenticated
/// "same level" call into a raise.
///
/// # Errors
///
/// A database error.
pub async fn change_level(
    owner: &Owner,
    id: i64,
    expected: McpLevel,
    level: McpLevel,
    cap: McpMaxLevel,
    limits: &McpLimits,
) -> laravel::Result<Result<(StoredToken, Option<Secret>), Refused>> {
    if !within(cap, level) {
        return Ok(Err(Refused::AboveCap));
    }
    let Some(current) = find(owner, id).await? else {
        return Ok(Err(Refused::NotFound));
    };
    let Some(was) = current.level() else {
        return Ok(Err(Refused::NotFound));
    };
    if was != expected {
        return Ok(Err(Refused::Changed));
    }
    let level_text = level.as_str();
    let user_id = &owner.user_id;
    let user_type = &owner.user_type;
    // The old level in every condition: of two concurrent changes one applies, and a stale
    // lowering can never raise a token that was lowered further meanwhile.
    let old_level = &current.level;
    // With the old expiry and prefix too: a token that left and came back to `expected` (an
    // A-B-A of two other changes) moved meanwhile, and a raise must never extend its life.
    let (old_expiry, old_prefix) = (current.expires_at, &current.prefix);
    let now = now();
    if level == was {
        return Ok(Ok((current, None)));
    }
    if level < was {
        let changed = db::query!(
            "UPDATE xk_mcp_tokens SET level = {level_text} WHERE id = {id} AND kind = 'personal' \
             AND user_type = {user_type} AND user_id = {user_id} AND level = {old_level} \
             AND expires_at = {old_expiry} AND prefix = {old_prefix} \
             AND revoked_at IS NULL AND expires_at > {now}"
        )
        .update()
        .await?;
        if changed == 0 {
            return Ok(Err(Refused::Changed));
        }
        return Ok(find(owner, id)
            .await?
            .map(|token| (token, None))
            .ok_or(Refused::NotFound));
    }
    let Some(expires_at) = raised_expiry(&current, level, limits) else {
        // Older than the new level allows: refused before any write, the token keeps working.
        return Ok(Err(Refused::BadDays));
    };
    let secret = new_secret(TokenKind::Personal)?;
    let (hash, prefix) = (secret.hash(), secret.shown_prefix().to_owned());
    let changed = db::query!(
        "UPDATE xk_mcp_tokens SET level = {level_text}, token_hash = {hash}, prefix = {prefix}, \
         expires_at = {expires_at} WHERE id = {id} AND kind = 'personal' \
         AND user_type = {user_type} AND user_id = {user_id} AND level = {old_level} \
         AND expires_at = {old_expiry} AND prefix = {old_prefix} \
         AND revoked_at IS NULL AND expires_at > {now}"
    )
    .update()
    .await?;
    if changed == 0 {
        return Ok(Err(Refused::Changed));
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
/// Every OAuth grant of the owner ends too. Returns how many tokens were live.
///
/// # Errors
///
/// A database error.
pub async fn revoke_all(owner: &Owner) -> laravel::Result<u64> {
    let now = now();
    let (user_type, user_id) = (&owner.user_type, &owner.user_id);
    super::grants::end_all(owner).await?;
    db::query!(
        "UPDATE xk_mcp_tokens SET revoked_at = {now} WHERE user_type = {user_type} \
         AND user_id = {user_id} AND revoked_at IS NULL"
    )
    .update()
    .await
}

/// The live token a presented bearer secret names, or `None`: wrong shape, unknown, revoked or
/// expired. A personal token, or an OAuth access token whose grant is live, whose client is
/// enabled and whose resource is `resource` (our canonical resource, the audience); an access
/// token's level is the lower of its own and its grant's, read live. Refresh tokens are spent
/// at the token endpoint only, never here.
///
/// # Errors
///
/// A database error.
pub async fn authenticate(presented: &str, resource: &str) -> laravel::Result<Option<StoredToken>> {
    let now = now();
    match TokenKind::of(presented) {
        Some(TokenKind::Personal) if secret::is_shaped(presented, TokenKind::Personal) => {
            let hash = secret::hash(presented);
            db::query!(
                "SELECT id, kind, prefix, user_type, user_id, grant_id, name, level, created_at, \
                 expires_at, last_used_at, last_ip FROM xk_mcp_tokens WHERE token_hash = {hash} \
                 AND kind = 'personal' AND revoked_at IS NULL AND expires_at > {now}"
            )
            .select_one_as::<StoredToken>()
            .await
        }
        Some(TokenKind::Access) if secret::is_shaped(presented, TokenKind::Access) => {
            let hash = secret::hash(presented);
            let row = db::query!(
                "SELECT t.id AS id, t.kind AS kind, t.prefix AS prefix, t.user_type AS user_type, \
                 t.user_id AS user_id, t.grant_id AS grant_id, t.name AS name, t.level AS level, \
                 t.created_at AS created_at, t.expires_at AS expires_at, \
                 t.last_used_at AS last_used_at, t.last_ip AS last_ip, g.level AS grant_level \
                 FROM xk_mcp_tokens t JOIN xk_mcp_grants g ON g.id = t.grant_id \
                 JOIN xk_mcp_clients c ON c.id = g.client_ref \
                 WHERE t.token_hash = {hash} AND t.kind = 'access' AND t.revoked_at IS NULL \
                 AND t.expires_at > {now} AND t.resource = {resource} \
                 AND g.revoked_at IS NULL AND g.activated_at IS NOT NULL AND g.expires_at > {now} \
                 AND g.user_type = t.user_type AND g.user_id = t.user_id \
                 AND c.disabled_at IS NULL"
            )
            .select_one_as::<AccessRow>()
            .await?;
            Ok(row.and_then(AccessRow::into_token))
        }
        _ => Ok(None),
    }
}

#[derive(db::FromRow)]
struct AccessRow {
    id: i64,
    kind: String,
    prefix: String,
    user_type: String,
    user_id: String,
    grant_id: Option<i64>,
    name: Option<String>,
    level: String,
    created_at: Timestamp,
    expires_at: Timestamp,
    last_used_at: Option<Timestamp>,
    last_ip: Option<String>,
    grant_level: String,
}

impl AccessRow {
    fn into_token(self) -> Option<StoredToken> {
        let parse = |text: &str| McpLevel::ALL.into_iter().find(|l| l.as_str() == text);
        let level = parse(&self.level)?.min(parse(&self.grant_level)?);
        Some(StoredToken {
            id: self.id,
            kind: self.kind,
            prefix: self.prefix,
            user_type: self.user_type,
            user_id: self.user_id,
            grant_id: self.grant_id,
            name: self.name,
            level: level.as_str().to_owned(),
            created_at: self.created_at,
            expires_at: self.expires_at,
            last_used_at: self.last_used_at,
            last_ip: self.last_ip,
        })
    }
}

/// An OAuth token pair just issued.
pub(crate) struct Pair {
    pub(crate) access: Secret,
    pub(crate) refresh: Secret,
}

/// Issues an access token (1 hour) and a refresh token (until `refresh_expires_at`) of
/// `grant` at `level`.
pub(crate) async fn issue_pair(
    grant: &super::grants::Grant,
    level: McpLevel,
    refresh_expires_at: Timestamp,
) -> laravel::Result<Pair> {
    let access = new_secret(TokenKind::Access)?;
    let refresh = new_secret(TokenKind::Refresh)?;
    let created_at = now();
    let access_expires_at = super::grants::plus_seconds(created_at, super::grants::ACCESS_SECONDS)
        .ok_or_else(|| laravel::Error::msg("the access token expiry overflows"))?;
    let (user_type, user_id, grant_id, resource) =
        (&grant.user_type, &grant.user_id, grant.id, &grant.resource);
    let level_text = level.as_str();
    for (secret, kind, expires_at) in [
        (&access, "access", access_expires_at),
        (
            &refresh,
            "refresh",
            refresh_expires_at.min(grant.expires_at),
        ),
    ] {
        let (hash, prefix) = (secret.hash(), secret.shown_prefix().to_owned());
        db::query!(
            "INSERT INTO xk_mcp_tokens (kind, token_hash, prefix, user_type, user_id, grant_id, \
             resource, level, created_at, expires_at) VALUES ({kind}, {hash}, {prefix}, \
             {user_type}, {user_id}, {grant_id}, {resource}, {level_text}, {created_at}, \
             {expires_at})"
        )
        .insert()
        .await?;
    }
    Ok(Pair { access, refresh })
}

/// Records a use of `token` that was let in (address and user agent), at most once a minute.
///
/// # Errors
///
/// A database error.
pub async fn touch(token: &StoredToken, ip: &str, user_agent: Option<&str>) -> laravel::Result<()> {
    let now = now();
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
        if let Some(grant_id) = token.grant_id {
            super::grants::touch(grant_id).await?;
        }
    }
    Ok(())
}

/// Deletes what no request can reach any more: tokens revoked or expired 30 days ago,
/// idempotency keys older than 24 hours, and OAuth codes, requests and grants past use; and
/// clears the sealed answers of spent refresh tokens past their leeway. Schedule it hourly.
///
/// # Errors
///
/// A database error.
pub async fn prune() -> laravel::Result<u64> {
    let now = now();
    let tokens_before = now - (30 * 24).hours();
    let keys_before = now - 24.hours();
    // Two statements, each on its own index.
    let expired = db::query!("DELETE FROM xk_mcp_tokens WHERE expires_at <= {tokens_before}")
        .delete()
        .await?;
    let revoked = db::query!("DELETE FROM xk_mcp_tokens WHERE revoked_at <= {tokens_before}")
        .delete()
        .await?;
    let tokens = expired + revoked;
    let keys = db::query!("DELETE FROM xk_mcp_idempotency WHERE created_at <= {keys_before}")
        .delete()
        .await?;
    let leeway_over = now - (2 * super::grants::LEEWAY_SECONDS).seconds();
    db::query!(
        "UPDATE xk_mcp_tokens SET successor = NULL WHERE successor IS NOT NULL \
         AND used_at <= {leeway_over}"
    )
    .update()
    .await?;
    let oauth = super::grants::prune(now).await?;
    Ok(tokens + keys + oauth)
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

fn within(cap: McpMaxLevel, level: McpLevel) -> bool {
    cap.level().is_some_and(|cap| level <= cap)
}

fn new_secret(kind: TokenKind) -> laravel::Result<Secret> {
    Secret::generate(kind).ok_or_else(|| laravel::Error::msg("no random bytes for an MCP token"))
}

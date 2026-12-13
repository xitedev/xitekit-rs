//! OAuth grants (brief §5.2, §5.4, §5.5): one consent is one grant, the family of every access
//! and refresh token issued from it. A grant is pending from the consent until its code is
//! first exchanged, then live until it expires (its ceiling) or is revoked. Its level is read
//! live on every call.

use laravel::db;
use laravel::prelude::*;
use laravel::time::Timestamp;
use xitekit_core::auth::LevelDays;
use xitekit_mcp::McpLevel;
use xitekit_mcp::oauth::pkce::is_well_formed_challenge;
use xitekit_mcp::oauth::uri::{canonical_resource, redirect_matches};
use xitekit_mcp::secret;

use super::clients::Client;
use super::tokens::Owner;

/// How long a code may be exchanged.
pub const CODE_SECONDS: i64 = 60;
/// How long an access token lives.
pub const ACCESS_SECONDS: i64 = 60 * 60;
/// How long the refresh token just rotated may be presented again for the same answer.
pub const LEEWAY_SECONDS: i64 = 30;
/// How long a grant may stay pending.
pub const PENDING_SECONDS: i64 = 60 * 60;

/// Grant ceilings by level, in days (brief §4.3): 180, 90 and 30; consent again after.
#[must_use]
pub fn default_ceiling_days() -> LevelDays {
    LevelDays::new(180, 90, 30)
}

/// Refresh token lives by level, in days (brief §4.3): 30, 30 and 7, sliding on each rotation
/// and never past the grant's ceiling.
#[must_use]
pub fn default_refresh_days() -> LevelDays {
    LevelDays::new(30, 30, 7)
}

/// A stored grant.
#[derive(Debug, Clone, PartialEq, Eq, db::FromRow)]
#[non_exhaustive]
pub struct Grant {
    /// The row id: the principal of its tokens.
    pub id: i64,
    /// The owner's model name.
    pub user_type: String,
    /// The owner's id.
    pub user_id: String,
    /// The client's row id.
    pub client_ref: i64,
    /// `read`, `write` or `full`.
    pub level: String,
    /// The canonical resource it is bound to.
    pub resource: String,
    /// When the actor consented.
    pub created_at: Timestamp,
    /// The first code exchange.
    pub activated_at: Option<Timestamp>,
    /// Its ceiling.
    pub expires_at: Timestamp,
    /// When it was revoked.
    pub revoked_at: Option<Timestamp>,
    /// Why: `user`, `client`, `code_replay`, `refresh_reuse`, `all`, `admin`.
    pub revoked_reason: Option<String>,
    /// When one of its tokens was last used.
    pub last_used_at: Option<Timestamp>,
    /// The redirect URI the actor approved.
    pub redirect_uri: Option<String>,
}

impl Grant {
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

    /// Whether its tokens may be used now: activated, not revoked, not past its ceiling.
    #[must_use]
    pub fn is_live(&self, now: Timestamp) -> bool {
        self.activated_at.is_some() && self.revoked_at.is_none() && self.expires_at > now
    }
}

/// An approved consent (brief §5.4 step 4).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Approval<'a> {
    /// The actor.
    pub owner: &'a Owner,
    /// The client.
    pub client: &'a Client,
    /// The level the actor chose, within its cap.
    pub level: McpLevel,
    /// Our canonical resource.
    pub resource: &'a str,
    /// The redirect URI exactly as the authorization request sent it.
    pub redirect_uri: &'a str,
    /// The `S256` code challenge.
    pub code_challenge: &'a str,
    /// The actor's address.
    pub ip: Option<&'a str>,
    /// Grant ceilings by level.
    pub ceiling: LevelDays,
    /// The most live and pending grants the actor may hold.
    pub max_grants: u32,
}

impl<'a> Approval<'a> {
    /// An approval with the default ceilings and at most 20 grants.
    #[must_use]
    pub fn new(
        owner: &'a Owner,
        client: &'a Client,
        level: McpLevel,
        resource: &'a str,
        redirect_uri: &'a str,
        code_challenge: &'a str,
    ) -> Self {
        Self {
            owner,
            client,
            level,
            resource,
            redirect_uri,
            code_challenge,
            ip: None,
            ceiling: default_ceiling_days(),
            max_grants: 20,
        }
    }

    /// The actor's address.
    #[must_use]
    pub fn ip(mut self, ip: &'a str) -> Self {
        self.ip = Some(ip);
        self
    }
}

/// An authorization code just issued: put it in the redirect once, never log it.
#[non_exhaustive]
pub struct Issued {
    /// The pending grant.
    pub grant_id: i64,
    /// The code.
    pub code: String,
}

impl std::fmt::Debug for Issued {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Issued")
            .field("grant_id", &self.grant_id)
            .finish_non_exhaustive()
    }
}

/// Why an approval was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refused {
    /// The actor holds [`Approval::max_grants`] live or pending grants.
    TooMany,
    /// The client is disabled.
    Disabled,
    /// A ceiling of 0 days or past the end of time.
    BadDays,
    /// A redirect URI the client did not register, a malformed code challenge, or a resource
    /// that is not canonical.
    BadRequest,
    /// No such live grant of the owner.
    NotFound,
    /// The grant changed since the caller read it.
    Changed,
}

pub(crate) fn now() -> Timestamp {
    Timestamp::from(laravel::now())
}

pub(crate) fn plus_seconds(from: Timestamp, seconds: i64) -> Option<Timestamp> {
    from.checked_add(seconds.seconds()).ok()
}

pub(crate) fn plus_days(from: Timestamp, days: u32) -> Option<Timestamp> {
    from.checked_add((i64::from(days) * 24).hours()).ok()
}

/// Creates a pending grant and its code (60 seconds, single use, only its hash kept). The
/// caller checked the stored authorization request, the actor's cap and re-authentication.
///
/// # Errors
///
/// A database error, or an internal error when the system gives no random bytes.
pub async fn approve(approval: Approval<'_>) -> laravel::Result<Result<Issued, Refused>> {
    if approval.client.disabled_at.is_some() {
        return Ok(Err(Refused::Disabled));
    }
    let registered = approval
        .client
        .redirect_uris()
        .iter()
        .any(|uri| redirect_matches(uri, approval.redirect_uri));
    if !registered
        || !is_well_formed_challenge(approval.code_challenge)
        || canonical_resource(approval.resource, true).as_deref() != Some(approval.resource)
    {
        return Ok(Err(Refused::BadRequest));
    }
    let created_at = now();
    let days = approval.ceiling.of(approval.level);
    let Some(expires_at) = (days > 0).then(|| plus_days(created_at, days)).flatten() else {
        return Ok(Err(Refused::BadDays));
    };
    let Some(code_expires_at) = plus_seconds(created_at, CODE_SECONDS) else {
        return Ok(Err(Refused::BadDays));
    };
    let code = secret::random_text()
        .ok_or_else(|| laravel::Error::msg("no random bytes for an authorization code"))?;
    let code_hash = secret::hash(&code);
    let Approval {
        owner,
        client,
        level,
        resource,
        redirect_uri,
        code_challenge,
        ip,
        max_grants,
        ..
    } = approval;
    let (user_type, user_id) = (&owner.user_type, &owner.user_id);
    let client_ref = client.id;
    let level_text = level.as_str();
    // Count, then insert: two consents racing in one instant may both pass. Consenting needs
    // a signed-in session, so the cap is a tidiness limit, not a security bound.
    db::transaction(async |_| {
        let held = held(owner, created_at).await?;
        if held >= u64::from(max_grants) {
            return Ok(Err(Refused::TooMany));
        }
        let grant_id = db::table("xk_mcp_grants")
            .insert_get_id(
                db::values! {
                    user_type: user_type.as_str(),
                    user_id: user_id.as_str(),
                    client_ref: client_ref,
                    level: level_text,
                    resource: resource,
                    created_at: created_at,
                    expires_at: expires_at,
                    created_ip: ip,
                    redirect_uri: redirect_uri,
                },
                "id",
            )
            .await?;
        db::query!(
            "INSERT INTO xk_mcp_codes (code_hash, grant_id, redirect_uri, code_challenge, \
             expires_at) VALUES ({code_hash}, {grant_id}, {redirect_uri}, {code_challenge}, \
             {code_expires_at})"
        )
        .insert()
        .await?;
        Ok(Ok(Issued {
            grant_id,
            code: code.clone(),
        }))
    })
    .await
}

/// How many grants of the owner count against the cap: live ones and pending ones young
/// enough to be exchanged.
async fn held(owner: &Owner, now: Timestamp) -> laravel::Result<u64> {
    let (user_type, user_id) = (&owner.user_type, &owner.user_id);
    let pending_since = now - PENDING_SECONDS.seconds();
    let (count,): (i64,) = db::query!(
        "SELECT COUNT(*) FROM xk_mcp_grants WHERE user_type = {user_type} \
         AND user_id = {user_id} AND revoked_at IS NULL AND expires_at > {now} \
         AND (activated_at IS NOT NULL OR created_at > {pending_since})"
    )
    .select_one_as::<(i64,)>()
    .await?
    .unwrap_or((0,));
    Ok(u64::try_from(count).unwrap_or(0))
}

/// The grant `id`, in any state.
///
/// # Errors
///
/// A database error.
pub async fn find(id: i64) -> laravel::Result<Option<Grant>> {
    db::query!(
        "SELECT id, user_type, user_id, client_ref, level, resource, created_at, activated_at, \
         expires_at, revoked_at, revoked_reason, last_used_at, redirect_uri FROM xk_mcp_grants WHERE id = {id}"
    )
    .select_one_as::<Grant>()
    .await
}

/// The owner's live grants (connected apps), newest first.
///
/// # Errors
///
/// A database error.
pub async fn list(owner: &Owner) -> laravel::Result<Vec<Grant>> {
    let now = now();
    let (user_type, user_id) = (&owner.user_type, &owner.user_id);
    db::query!(
        "SELECT id, user_type, user_id, client_ref, level, resource, created_at, activated_at, \
         expires_at, revoked_at, revoked_reason, last_used_at, redirect_uri FROM xk_mcp_grants \
         WHERE user_type = {user_type} AND user_id = {user_id} AND activated_at IS NOT NULL \
         AND revoked_at IS NULL AND expires_at > {now} ORDER BY created_at DESC, id DESC"
    )
    .select_as::<Grant>()
    .await
}

/// The owner's live grant `id`.
///
/// # Errors
///
/// A database error.
pub async fn find_live(owner: &Owner, id: i64) -> laravel::Result<Option<Grant>> {
    Ok(list(owner).await?.into_iter().find(|grant| grant.id == id))
}

/// The expiry of `current` at `level`: its own, clamped on a raise to the level's ceiling
/// counted from consent; never extended.
fn expiry_at(current: &Grant, level: McpLevel, ceiling: LevelDays) -> Result<Timestamp, Refused> {
    let was = current.level().ok_or(Refused::NotFound)?;
    let expires_at = if level > was {
        let days = ceiling.of(level);
        let limit = (days > 0)
            .then(|| plus_days(current.created_at, days))
            .flatten()
            .ok_or(Refused::BadDays)?;
        current.expires_at.min(limit)
    } else {
        current.expires_at
    };
    if expires_at <= now() {
        return Err(Refused::BadDays);
    }
    Ok(expires_at)
}

/// Checks a level change of the owner's live grant `id` without writing: its current level, or
/// why it is refused. Call it before re-authenticating, so a change that cannot pass never
/// spends a code.
///
/// # Errors
///
/// A database error.
pub async fn check_level(
    owner: &Owner,
    id: i64,
    level: McpLevel,
    ceiling: LevelDays,
) -> laravel::Result<Result<McpLevel, Refused>> {
    let Some(current) = find_live(owner, id).await? else {
        return Ok(Err(Refused::NotFound));
    };
    let Some(was) = current.level() else {
        return Ok(Err(Refused::NotFound));
    };
    Ok(expiry_at(&current, level, ceiling).map(|_| was))
}

/// Changes the level of the owner's live grant `id` from `expected` (the level the caller
/// decided on, re-authenticating for a raise) to `level`, so the change applies on the agent's
/// next call. A raise clamps the grant to `ceiling` of the new level counted from consent and
/// its unspent refresh tokens to `refresh` days from now (never extending either), and raises
/// only the tokens that held `expected`; a lowering lowers only the tokens above `level`, so a
/// token the client narrowed stays narrow. The grant row is locked first, as the refresh grant
/// locks it, so the two never interleave.
///
/// # Errors
///
/// A database error.
pub async fn change_level(
    owner: &Owner,
    id: i64,
    expected: McpLevel,
    level: McpLevel,
    ceiling: LevelDays,
    refresh: LevelDays,
) -> laravel::Result<Result<Grant, Refused>> {
    let (user_type, user_id) = (owner.user_type.clone(), owner.user_id.clone());
    let changed = db::transaction(async |tx| {
        if !matches!(tx.driver(), db::Driver::Sqlite) {
            lock(id).await?;
        }
        let Some(current) = find_live(owner, id).await? else {
            return Ok(Err(Refused::NotFound));
        };
        if current.level() != Some(expected) {
            return Ok(Err(Refused::Changed));
        }
        if level == expected {
            return Ok(Ok(()));
        }
        let expires_at = match expiry_at(&current, level, ceiling) {
            Ok(expires_at) => expires_at,
            Err(refused) => return Ok(Err(refused)),
        };
        let (was, was_expires, text, now) =
            (expected.as_str(), current.expires_at, level.as_str(), now());
        let changed = db::query!(
            "UPDATE xk_mcp_grants SET level = {text}, expires_at = {expires_at} WHERE id = {id} \
             AND user_type = {user_type} AND user_id = {user_id} AND level = {was} \
             AND expires_at = {was_expires} AND activated_at IS NOT NULL \
             AND revoked_at IS NULL AND expires_at > {now}"
        )
        .update()
        .await?;
        if changed == 0 {
            return Ok(Err(Refused::Changed));
        }
        if level > expected {
            let idle = plus_days(now, refresh.of(level))
                .unwrap_or(expires_at)
                .min(expires_at);
            db::query!(
                "UPDATE xk_mcp_tokens SET level = {text} WHERE grant_id = {id} \
                 AND level = {was} AND revoked_at IS NULL"
            )
            .update()
            .await?;
            db::query!(
                "UPDATE xk_mcp_tokens SET expires_at = {idle} WHERE grant_id = {id} \
                 AND kind = 'refresh' AND used_at IS NULL AND revoked_at IS NULL \
                 AND expires_at > {idle}"
            )
            .update()
            .await?;
        } else {
            for above in McpLevel::ALL.into_iter().filter(|other| *other > level) {
                let above = above.as_str();
                db::query!(
                    "UPDATE xk_mcp_tokens SET level = {text} WHERE grant_id = {id} \
                     AND level = {above} AND revoked_at IS NULL"
                )
                .update()
                .await?;
            }
        }
        Ok::<_, laravel::Error>(Ok(()))
    })
    .await?;
    if let Err(refused) = changed {
        return Ok(Err(refused));
    }
    Ok(find_live(owner, id).await?.ok_or(Refused::NotFound))
}

/// Locks the grant row `id` until the transaction ends (not on SQLite, which serializes
/// writers).
pub(crate) async fn lock(id: i64) -> laravel::Result<()> {
    db::query!("SELECT id FROM xk_mcp_grants WHERE id = {id} FOR UPDATE")
        .select_as::<(i64,)>()
        .await?;
    Ok(())
}

/// Revokes the owner's live grant `id` and every token of it; `false` when there is no such
/// live grant (the profile lists only live ones).
///
/// # Errors
///
/// A database error.
pub async fn revoke(owner: &Owner, id: i64) -> laravel::Result<bool> {
    if find_live(owner, id).await?.is_none() {
        return Ok(false);
    }
    end(id, "user").await
}

/// Revokes the grant `id` and every token of it for `reason`; `false` when it was already
/// revoked (its tokens are revoked again all the same).
pub(crate) async fn end(id: i64, reason: &str) -> laravel::Result<bool> {
    let now = now();
    db::transaction(async |_| {
        let ended = db::query!(
            "UPDATE xk_mcp_grants SET revoked_at = {now}, revoked_reason = {reason} \
             WHERE id = {id} AND revoked_at IS NULL"
        )
        .update()
        .await?;
        db::query!(
            "UPDATE xk_mcp_tokens SET revoked_at = {now} WHERE grant_id = {id} \
             AND revoked_at IS NULL"
        )
        .update()
        .await?;
        Ok(ended > 0)
    })
    .await
}

/// Revokes every grant of the owner (their tokens are revoked by the caller,
/// [`tokens::revoke_all`](super::tokens::revoke_all)).
pub(crate) async fn end_all(owner: &Owner) -> laravel::Result<u64> {
    let now = now();
    let (user_type, user_id) = (&owner.user_type, &owner.user_id);
    db::query!(
        "UPDATE xk_mcp_grants SET revoked_at = {now}, revoked_reason = 'all' \
         WHERE user_type = {user_type} AND user_id = {user_id} AND revoked_at IS NULL"
    )
    .update()
    .await
}

/// Records a use of the grant, at most once a minute.
pub(crate) async fn touch(id: i64) -> laravel::Result<()> {
    let now = now();
    let before = now - 60.seconds();
    db::query!(
        "UPDATE xk_mcp_grants SET last_used_at = {now} WHERE id = {id} \
         AND (last_used_at IS NULL OR last_used_at <= {before})"
    )
    .update()
    .await?;
    Ok(())
}

/// Deletes what no request can reach any more: codes past their life, pending grants never
/// exchanged, grants revoked or expired 30 days ago, and stored authorization requests past
/// their life. Called by [`tokens::prune`](super::tokens::prune).
pub(crate) async fn prune(now: Timestamp) -> laravel::Result<u64> {
    let day_ago = now - 24.hours();
    let month_ago = now - (30 * 24).hours();
    let pending_before = now - PENDING_SECONDS.seconds();
    let codes = db::query!("DELETE FROM xk_mcp_codes WHERE expires_at <= {day_ago}")
        .delete()
        .await?;
    let pending = db::query!(
        "DELETE FROM xk_mcp_grants WHERE activated_at IS NULL AND created_at <= {pending_before}"
    )
    .delete()
    .await?;
    let expired = db::query!("DELETE FROM xk_mcp_grants WHERE expires_at <= {month_ago}")
        .delete()
        .await?;
    let revoked = db::query!("DELETE FROM xk_mcp_grants WHERE revoked_at <= {month_ago}")
        .delete()
        .await?;
    let requests = db::query!("DELETE FROM xk_mcp_requests WHERE expires_at <= {day_ago}")
        .delete()
        .await?;
    // Clients from metadata documents that never got a grant: any signed-in actor can make
    // one by opening an authorization link, so they do not pile up.
    let clients = db::query!(
        "DELETE FROM xk_mcp_clients WHERE kind = 'cimd' AND created_at <= {day_ago} \
         AND NOT EXISTS (SELECT 1 FROM xk_mcp_grants g WHERE g.client_ref = xk_mcp_clients.id) \
         AND NOT EXISTS (SELECT 1 FROM xk_mcp_requests r WHERE r.client_ref = xk_mcp_clients.id)"
    )
    .delete()
    .await?;
    Ok(codes + pending + expired + revoked + requests + clients)
}

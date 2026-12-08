//! "Load more" of an activity block (D99): the embedded first page and `GET {url}?cursor=`.
//!
//! The cursor is the handler's own keyset value (time and id) of the last entry sent, sealed
//! with AES-256-GCM under a key bound to the actor and the login session, with the record, the
//! block and the URL as associated data: it opens only for the same actor, login session,
//! record and block, and the client never sees the keyset in clear.

use laravel::http::{IntoResponse, Json, Request, Response, StatusCode};
use xitekit_core::{
    ActivityBlock, ActivityEntry, ActivityPage, MAX_ACTIVITY_ENTRIES, is_activity_cursor,
};

use crate::CursorLifetime;
use crate::parent::{login_secret, sealing_key_for};

const CURSOR_DOMAIN: &[u8] = b"xitekit activity cursor v2";
const NO_SECRET: &str = "-";
/// Default entries per page, embedded or loaded.
pub const ACTIVITY_PAGE_SIZE: usize = 20;
/// Most loader calls for one page: entries hidden from the actor are skipped by loading
/// further. Past it the page goes out short (or empty) with a cursor after the last entry
/// scanned, so a history sparse for the actor goes on in the next call instead of ending.
pub const MAX_ACTIVITY_LOADS: usize = 10;

/// One activity block's paging for one actor ([`activity_paging`]): fills the block's first
/// page ([`block`](Self::block)) and answers `GET {url}?cursor=` ([`answer`](Self::answer)).
#[derive(Clone)]
#[must_use]
pub struct ActivityPaging {
    key: [u8; 32],
    can_page: bool,
    aad: Vec<u8>,
    url: String,
    size: usize,
    lifetime: CursorLifetime,
}

impl std::fmt::Debug for ActivityPaging {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActivityPaging")
            .field("url", &self.url)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// The cursor of a `GET {url}?cursor=` call, read by [`activity_page_request`]. Its `Debug`
/// does not show it.
#[derive(Clone, Default)]
#[must_use]
pub struct ActivityCursor(Option<String>);

impl std::fmt::Debug for ActivityCursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ActivityCursor(<redacted>)")
    }
}

/// Paging of activity block `block` of record `record` for `actor` (the authenticated user's
/// id, `"admin:7"` with several guards), loading older entries from `url` (a path under
/// `/_xk/` without query, the same on the page and in the endpoint). Use it on the page
/// ([`ActivityPaging::block`]) and in the endpoint ([`ActivityPaging::answer`]) with the same
/// `record`, `block` and `url`: a cursor opens only for the same actor, login session, record,
/// block and URL.
///
/// Paging needs the per-login secret minted at sign-in by [`crate::signed_in`] or
/// [`crate::revoke_locked_states`]: without it the block carries its first page only and the
/// endpoint answers the end of the list.
///
/// # Errors
///
/// A server error without the session or `APP_KEY`, or when `url` is not a path under `/_xk/`.
pub fn activity_paging(
    request: &Request,
    actor: &str,
    record: &str,
    block: &str,
    url: &str,
) -> laravel::Result<ActivityPaging> {
    if !xitekit_core::is_widget_url(url) {
        return Err(laravel::Error::msg(format!(
            "activity paging: `{}` is not a path under /_xk/ for block `{}`",
            url.escape_debug(),
            block.escape_debug()
        )));
    }
    let secret = login_secret(request, false)?;
    // Without the secret a key is still derived, so a cursor costs one decryption either way.
    let key = sealing_key_for(CURSOR_DOMAIN, actor, secret.as_deref().unwrap_or(NO_SECRET))?;
    let mut aad = Vec::new();
    for part in [record, block, url] {
        aad.extend_from_slice(&u32::try_from(part.len()).unwrap_or(u32::MAX).to_be_bytes());
        aad.extend_from_slice(part.as_bytes());
    }
    Ok(ActivityPaging {
        key,
        can_page: secret.is_some(),
        aad,
        url: url.to_owned(),
        size: ACTIVITY_PAGE_SIZE,
        lifetime: CursorLifetime::default(),
    })
}

/// The `GET {url}?cursor=` call of an activity block (D99), read before anything else:
/// without `X-Xitekit: 1`, or with `X-Inertia` (the call is plain JSON), it is `400`. The
/// cursor is only read here; it is opened by [`ActivityPaging::answer`] after the handler's
/// checks.
///
/// The handler then answers in the spec's order (`docs/security.md` §3, D157): `401`/`419` and
/// `429` from the middleware, a bare `403` when the actor may not view the record's page
/// (before the record, so a record outside the scope answers the same), a bare `404` for the
/// record outside the actor's scope ([`crate::reach_param`]), a bare `404` for a block the
/// actor may not see now and for an unknown block, and only then [`ActivityPaging::answer`]
/// ([`crate::bare_refusal`] for each refusal).
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_core::ActivityEntry;
/// use xitekit_laravel_rust::{activity_page_request, activity_paging};
///
/// async fn history(request: Request) -> laravel::Result<laravel::http::Response> {
///     let cursor = activity_page_request(&request)?;
///     // 403 without the page ability, 404 for a record outside the scope or a hidden block
///     let url = "/_xk/items/12/activity/history";
///     let paging = activity_paging(&request, "7", "12", "history", url)?;
///     paging
///         .answer(&cursor, true, |after: Option<String>, limit: usize| async move {
///             // the actor's entries of item 12 older than `after`, newest first,
///             // at most `limit`, each with its keyset value
///             let _ = (after, limit);
///             Ok(Vec::<(String, ActivityEntry)>::new())
///         })
///         .await
/// }
/// ```
///
/// # Errors
///
/// `400` as above.
pub fn activity_page_request(request: &Request) -> laravel::Result<ActivityCursor> {
    if request.header(crate::XITEKIT_HEADER).map(str::trim) != Some("1")
        || request.header("x-inertia").is_some()
    {
        return Err(laravel::abort_with(400, "Bad Request"));
    }
    Ok(ActivityCursor(
        request
            .uri()
            .query()
            .and_then(xitekit_core::activity_cursor),
    ))
}

impl ActivityPaging {
    /// Entries per page, embedded or loaded, clamped to 1 to [`MAX_ACTIVITY_ENTRIES`]
    /// (default [`ACTIVITY_PAGE_SIZE`]). A page size carries no meaning for the renderer.
    pub fn page_size(mut self, size: usize) -> Self {
        self.size = size.clamp(1, MAX_ACTIVITY_ENTRIES);
        self
    }

    /// How long a cursor this paging seals opens (D161; default
    /// [`DEFAULT_CURSOR_MINUTES`](crate::DEFAULT_CURSOR_MINUTES)): an older one is the end of
    /// the list, like a forged one. Set the same lifetime on the page and in the endpoint.
    pub fn cursor_lifetime(mut self, lifetime: CursorLifetime) -> Self {
        self.lifetime = lifetime;
        self
    }

    /// `block` with its newest entries in place of any it had, and, when older ones exist,
    /// `url` with a sealed cursor after the last of them.
    ///
    /// `load(after, limit)` returns up to `limit` entries of the record older than the keyset
    /// value `after` (`None`: from the newest), newest first by a stable key (time and id),
    /// each with its keyset value (not empty, at most about 340 bytes); an empty answer is the
    /// end. Filter in the query: load only what the actor may see, inside the actor's scope.
    /// An entry still hidden here (`visible_if(false)`, or a `.can(..)` resolved against the
    /// actor with [`ActivityEntry::authorize`]) is skipped and more are loaded in its place, so
    /// a page is cut only after filtering; that backstop costs extra loads (at most
    /// [`MAX_ACTIVITY_LOADS`]), which time could tell apart. A `.can(..)` left unresolved is a
    /// server error. The loader runs even when the block's own gate hides it later; its cursor
    /// then never goes out.
    ///
    /// # Errors
    ///
    /// What `load` returns, or a server error as above, for an empty keyset value or one too
    /// long to seal.
    pub async fn block<F, Fut>(
        &self,
        block: ActivityBlock,
        load: F,
    ) -> laravel::Result<ActivityBlock>
    where
        F: FnMut(Option<String>, usize) -> Fut,
        Fut: Future<Output = laravel::Result<Vec<(String, ActivityEntry)>>>,
    {
        let (entries, next) = self.collect(None, load).await?;
        let mut block = block;
        block.items = entries;
        block.more = None;
        Ok(match self.seal(next)? {
            Some(cursor) => block.older(self.url.clone(), cursor),
            None => block,
        })
    }

    /// The `200` answer of `GET {url}?cursor=` (`activityPage`, D99) with `Cache-Control:
    /// no-store` exactly: the entries after `cursor`, loaded as for [`block`](Self::block), and the
    /// cursor after them. A missing, malformed, too long or expired cursor, or one sealed for
    /// another actor, login session, record or block, is the end of the list (`{items: [],
    /// cursor: null}`), never a 4xx and never another record's entries.
    ///
    /// `block_visible` is whether the actor may see the block now (its gate and the
    /// conditions it is built under on the page): `false` is the bare `404` of an unknown block
    /// ([`crate::bare_refusal`], D99 item 4, D157), before the cursor is looked at. Answer an
    /// unknown block id under the same prefix with the same `bare_refusal(404)`.
    ///
    /// # Errors
    ///
    /// As for [`block`](Self::block).
    pub async fn answer<F, Fut>(
        &self,
        cursor: &ActivityCursor,
        block_visible: bool,
        load: F,
    ) -> laravel::Result<Response>
    where
        F: FnMut(Option<String>, usize) -> Fut,
        Fut: Future<Output = laravel::Result<Vec<(String, ActivityEntry)>>>,
    {
        if !block_visible {
            return Ok(crate::bare_refusal(StatusCode::NOT_FOUND));
        }
        let page = match self.open(cursor) {
            Some(after) => {
                let (entries, next) = self.collect(Some(after), load).await?;
                ActivityPage::new(entries, self.seal(next)?)
            }
            None => ActivityPage::end(),
        };
        let body = serde_json::to_value(&page).map_err(|error| laravel::Error::new(500, error))?;
        // Exactly `no-store`, as `access/detail-activity` pins it.
        Ok(crate::cache_control(
            (StatusCode::OK, Json(body)).into_response(),
            "no-store",
        ))
    }

    fn open(&self, cursor: &ActivityCursor) -> Option<String> {
        let sealed = cursor.0.as_deref().unwrap_or_default();
        self.lifetime
            .open(
                &self.key,
                &self.aad,
                sealed,
                is_activity_cursor(sealed),
                crate::cursor::now(),
            )
            .filter(|_| self.can_page)
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .filter(|after| !after.is_empty())
    }

    fn seal(&self, next: Option<String>) -> laravel::Result<Option<String>> {
        let Some(next) = next.filter(|_| self.can_page) else {
            return Ok(None);
        };
        let sealed =
            CursorLifetime::seal(&self.key, &self.aad, next.as_bytes(), crate::cursor::now())?;
        if !is_activity_cursor(&sealed) {
            return Err(laravel::Error::msg(
                "activity cursor: over 512 characters once sealed; shorten the keyset value",
            ));
        }
        Ok(Some(sealed))
    }

    /// Up to `size` visible entries after `after`, and where the next page starts: after the
    /// last of them when a further visible entry exists, after the last entry scanned when the
    /// load budget ran out first, `None` at the end.
    async fn collect<F, Fut>(
        &self,
        mut after: Option<String>,
        mut load: F,
    ) -> laravel::Result<(Vec<ActivityEntry>, Option<String>)>
    where
        F: FnMut(Option<String>, usize) -> Fut,
        Fut: Future<Output = laravel::Result<Vec<(String, ActivityEntry)>>>,
    {
        let limit = self.size + 1;
        let mut kept: Vec<(String, ActivityEntry)> = Vec::with_capacity(limit);
        let mut exhausted = false;
        for _ in 0..MAX_ACTIVITY_LOADS {
            let batch = load(after.clone(), limit).await?;
            if batch.is_empty() {
                exhausted = true;
                break;
            }
            for (keyset, entry) in batch {
                if keyset.is_empty() {
                    return Err(laravel::Error::msg("activity paging: empty keyset value"));
                }
                if entry
                    .is_sent()
                    .map_err(|error| laravel::Error::msg(format!("activity paging: {error}")))?
                {
                    kept.push((keyset.clone(), entry));
                }
                after = Some(keyset);
                if kept.len() == limit {
                    break;
                }
            }
            if kept.len() == limit {
                break;
            }
        }
        let next = if kept.len() > self.size {
            kept.truncate(self.size);
            kept.last().map(|(keyset, _)| keyset.clone())
        } else if exhausted {
            None
        } else {
            after
        };
        Ok((kept.into_iter().map(|(_, entry)| entry).collect(), next))
    }
}

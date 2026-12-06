//! Server search of the command palette, `GET /_xk/palette?q=&module=&cursor=` (D79).

use laravel::http::{IntoResponse, Json, Request, Response, StatusCode};
use xitekit_core::{PaletteModule, PaletteRequest, PaletteResponse, PaletteSettings};

use crate::parent::{login_secret, open_with, seal_with, sealing_key_for};

const CURSOR_DOMAIN: &[u8] = b"xitekit palette cursor v1";
const NO_SECRET: &str = "-";

/// A palette search the actor may run ([`palette_request`]): the trimmed term and, for the next
/// page of one module, that module and the handler's own cursor, opened from the sealed one.
#[derive(Debug, Clone)]
#[must_use]
pub struct PaletteSearch {
    q: String,
    page: Option<(String, String)>,
    key: [u8; 32],
}

impl PaletteSearch {
    /// The trimmed term (D79 item 2). It may hold personal data: keep it out of logs.
    #[must_use]
    pub fn q(&self) -> &str {
        &self.q
    }

    /// Whether to search `module` in this call, and from where: `Some(None)` for the first
    /// page (every module the actor may use), `Some(Some(cursor))` for the module whose next
    /// page was asked, with the cursor the handler passed to [`next_page`](Self::next_page);
    /// `None` for every other module of a next-page call.
    #[must_use]
    pub fn wants(&self, module: &str) -> Option<Option<&str>> {
        match &self.page {
            None => Some(None),
            Some((asked, cursor)) => (asked == module).then_some(Some(cursor.as_str())),
        }
    }

    /// `module` with a cursor for its next page: `cursor` (the handler's own offset or keyset
    /// value) sealed with AES-256-GCM under a key bound to the actor and this login session,
    /// and with the module id and term as associated data, so it opens only for the same
    /// actor, module and `q` (D79 item 5). The client never sees `cursor` in clear, but scope
    /// the next page again anyway: a cursor never widens what the actor may see.
    ///
    /// # Errors
    ///
    /// A server error when the sealed cursor is over 512 characters (keep `cursor` under about
    /// 350 bytes) or the cursor cannot be sealed.
    pub fn next_page(
        &self,
        module: PaletteModule,
        cursor: impl AsRef<str>,
    ) -> laravel::Result<PaletteModule> {
        let sealed = seal_with(
            &self.key,
            &associated_data(&module.id, &self.q),
            cursor.as_ref().as_bytes(),
        )?;
        if !xitekit_core::is_palette_cursor(&sealed) {
            return Err(laravel::Error::msg(
                "palette cursor: over 512 characters once sealed; shorten the cursor",
            ));
        }
        Ok(module.cursor(sealed))
    }
}

fn associated_data(module: &str, q: &str) -> Vec<u8> {
    let mut aad = Vec::with_capacity(module.len() + q.len() + 8);
    for part in [module.as_bytes(), q.as_bytes()] {
        aad.extend_from_slice(&u32::try_from(part.len()).unwrap_or(u32::MAX).to_be_bytes());
        aad.extend_from_slice(part);
    }
    aad
}

/// The palette search request (D79) in the spec's order:
///
/// 1. without `X-Xitekit: 1`, or with `X-Inertia` (the call is plain JSON), it is `400`;
/// 2. a request outside the contract (no `q`, a term too short for `settings` or over 200
///    code points, a control character, `module` without `cursor` or the reverse) and a cursor
///    that does not open for this `actor`, login session, module and term (expired, forged,
///    issued for another term) are `Ok(None)`: answer [`PaletteResponse::empty`], never a 4xx;
///    so is any call while `settings` turns search off.
///
/// Authorize the palette first (`403` when the actor may not use it) and throttle per actor.
/// `actor` is the authenticated user's id (`"admin:7"` with several guards). Then search only
/// modules the actor may open, inside the actor's scope, matching only values the actor sees
/// unmasked, and answer with [`palette_answer`].
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_core::{PaletteModule, PaletteResponse, PaletteResult, PaletteSettings};
/// use xitekit_laravel_rust::{palette_answer, palette_request};
///
/// async fn palette(request: Request) -> laravel::Result<laravel::http::Response> {
///     // authorize the palette and throttle first
///     let Some(search) = palette_request(&request, "7", &PaletteSettings::search())? else {
///         return palette_answer(&PaletteResponse::empty());
///     };
///     let mut answer = PaletteResponse::empty();
///     if let Some(_cursor) = search.wants("orders") {
///         // search the actor's orders for `search.q()` from `_cursor`
///         let module = PaletteModule::new(
///             "orders",
///             "Orders",
///             [PaletteResult::link("o1", "Order 1", "/orders/1")],
///         );
///         answer = answer.module(search.next_page(module, "20")?);
///     }
///     palette_answer(&answer)
/// }
/// ```
///
/// # Errors
///
/// `400` as above; a server error without the session or `APP_KEY`.
pub fn palette_request(
    request: &Request,
    actor: &str,
    settings: &PaletteSettings,
) -> laravel::Result<Option<PaletteSearch>> {
    if request.header(crate::XITEKIT_HEADER).map(str::trim) != Some("1")
        || request.header("x-inertia").is_some()
    {
        return Err(laravel::abort_with(400, "Bad Request"));
    }
    if !settings.search {
        return Ok(None);
    }
    let Some(parsed) = PaletteRequest::parse(
        request.uri().query().unwrap_or_default(),
        settings.effective_min_length(),
    ) else {
        return Ok(None);
    };
    let secret = login_secret(request, parsed.cursor.is_none())?;
    let key = sealing_key_for(CURSOR_DOMAIN, actor, secret.as_deref().unwrap_or(NO_SECRET))?;
    let page = match (parsed.module, parsed.cursor) {
        (Some(module), Some(sealed)) => {
            let opened = open_with(&key, &associated_data(&module, &parsed.q), &sealed, true)
                .and_then(|bytes| String::from_utf8(bytes).ok());
            match opened {
                Some(cursor) if secret.is_some() => Some((module, cursor)),
                _ => return Ok(None),
            }
        }
        _ => None,
    };
    Ok(Some(PaletteSearch {
        q: parsed.q,
        page,
        key,
    }))
}

/// The `200` answer of a palette search (D79 item 3), bare JSON with
/// `Cache-Control: no-store, private`. Modules without results are left out.
///
/// # Errors
///
/// A `500` when the answer breaks the contract (more than 20 modules or 50 results, repeated
/// ids, a link that is not same-origin; a mistake in the handler; nothing is sent).
pub fn palette_answer(answer: &PaletteResponse) -> laravel::Result<Response> {
    let body = serde_json::to_value(answer).map_err(|error| laravel::Error::new(500, error))?;
    Ok(crate::no_store(
        (StatusCode::OK, Json(body)).into_response(),
    ))
}

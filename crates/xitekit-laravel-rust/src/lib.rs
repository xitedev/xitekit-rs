//! [xitekit](https://github.com/xitedev/xitekit-spec) pages on
//! [laravel-rust](https://github.com/laravel/rust-framework) 0.3.
//!
//! Everything goes through laravel-rust's own Inertia middleware
//! (`inertia::middleware(HandleInertiaRequests)` in the `web` group): pages render with
//! [`laravel::inertia::render`], so shared props, flash data, the `errors` bag, asset versioning
//! and history encryption work as for any other page.
//!
//! - [`render`] turns a [`xitekit_core::Page`] (form, table or dashboard) into an Inertia page
//!   for the `Xitekit` component, props `schema` (+ `data` rows for table pages), and sets
//!   `xk.layout.kind` to `auth` for `auth.*` preset forms (`app` for `profile.*`). `errors` goes
//!   with every answer, partial reloads included (D33).
//! - [`share`] builds the `xk` shared prop for `HandleInertiaRequests::share`.
//! - [`forbidden`], [`not_found`] and [`invalid`] return `laravel::Error`s that the framework's
//!   error handler renders. For JSON requests these are the spec bodies: 403 / 404 `{message}`
//!   and 422 `{message, errors}`. An Inertia visit gets a redirect back with the `errors` bag
//!   for a 422, and the framework's HTML error page for a 403 / 404 (`docs/laravel-rust-gaps.md`,
//!   gaps 1 and 2).
//! - [`FormValues`] is a route middleware that accepts the xitekit save body `{values: {..}}`, so
//!   `Valid<T>` reads the field names directly and reports errors under them.
//! - [`trim_strings`] replaces the global `TrimStrings` so passwords posted inside `values` keep
//!   their whitespace.
//! - [`PageForm`] answers the submits of page forms as spec D20, D22 and D23 require: 303 for
//!   Inertia visits (errors in the next visit, one message per key), 422 or `{redirect}` JSON
//!   (`saveResponse` with [`PageForm::saves`], `buttonResponse` with [`PageForm::command`])
//!   for JSON clients, and only same-origin targets; a throttled submit gets the same 303, or
//!   429 with `Retry-After` and `{message}` (D26, D27).
//! - [`reorder_request`] reads the body of `POST {endpoint}/reorder` (D34) after the `X-Xitekit`
//!   and `sortableRows` checks (D93: with the order column as the default sort); scope, ability and the move stay the application's.
//! - [`selection_request`], [`run_request`], [`run_id`] and [`reveal_request`] read the
//!   selection, bulk run and reveal requests (§8.3.1, §8.16) after the `X-Xitekit` and target
//!   checks; [`Reveal::answer`] writes the audit entry before the value goes out.
//! - [`RequireXitekitHeader`] answers `400` before routing to a plain request under `/_xk/`
//!   without `X-Xitekit: 1` (spec D24); Inertia visits pass.
//!
//! - [`DropHeadProp`] keeps laravel-rust's own `head` prop off xitekit pages, whose props
//!   `page.schema.json` keeps closed (`docs/laravel-rust-gaps.md`, gap 8).
//! - [`local_page_urls`] (with [`page_url`]) encodes the page `url` into a same-origin
//!   `localHref` where it can, and [`CheckPageUrl`] answers `404` instead of a xitekit page
//!   whose `url` still is not one (`docs/laravel-rust-gaps.md`, gap 12).
//! - [`route_params`] and [`current_breadcrumbs`] feed route-bound `xitekit_core::Breadcrumbs` definitions (XIT-155).
//! - [`SecurityHeaders`] (CSP nonce, `no-store`, framing, HSTS) and [`signed_out`] (clear
//!   history after sign-out); [`render`] encrypts pages in the history (XIT-154).
//! - [`WithoutRememberTokens`] lets users without a remember token log out
//!   (`docs/laravel-rust-gaps.md`, gap 14).
//! - `options::ModelOptions` (feature `model-options`): a scoped options source over a table
//!   for `async_select` fields and async filters (XIT-162).
//! - `spatie` (features `spatie-*`): bridges to spatie's Rust packages, such as
//!   `spatie::permission::PermissionSet` (feature `spatie-permission`) and
//!   `spatie::media::MediaField` (feature `spatie-media`), `spatie::translatable`
//!   (feature `spatie-translatable`) and `spatie::tags::TagsField` (feature `spatie-tags`).
//! - `testing` (feature `testing`): `assert_xitekit()` for laravel-rust's test responses, without
//!   a `Xitekit` page file, and `inertia_visit`.
//!
//! `Auth::attempt(login, &password)` does not read the request: the handler passes the values
//! it validated, and a failed attempt is a 422 on the user type's `LOGIN_FIELD` (`email` by
//! default), which matches the `auth.login` preset.
//!
//! ```no_run
//! use laravel::inertia::{self, Props};
//! use laravel::prelude::*;
//! use xitekit_core::{auth, Page, SharedProps};
//!
//! #[laravel::auth::page(login)]
//! pub async fn show_login() -> inertia::Page {
//!     xitekit_laravel_rust::render(Page::form(auth::login()))
//! }
//!
//! pub struct HandleInertiaRequests;
//!
//! impl inertia::Middleware for HandleInertiaRequests {
//!     async fn share(&self, _request: &Request) -> laravel::Result<Props> {
//!         Ok(xitekit_laravel_rust::share(&SharedProps::guest("en")))
//!     }
//! }
//! ```

use laravel::errors::Errors;
use laravel::http::middleware::TrimStrings;
use laravel::http::{
    IntoResponse, Json, Middleware, Next, Redirect, Request, Response, StatusCode,
};
use laravel::inertia::{self, Props};
use laravel::rate_limit::TooManyAttempts;
use laravel::validation::InvalidInput;
use std::sync::Arc;

use serde_json::Value;

mod activity;
mod answer;
mod button;
#[cfg(feature = "change-log")]
pub mod change_log;
pub mod confirm;
mod cursor;
#[cfg(feature = "dev-mcp")]
pub mod dev_mcp;
mod document_head;
mod error_page;
mod export;
mod idle;
mod lang;
mod locked;
#[cfg(feature = "mcp")]
pub mod mcp;
mod media;
pub mod new_browser;
#[cfg(feature = "model-options")]
pub mod options;
mod palette;
mod parent;
pub mod phone;
mod protocol;
mod realtime;
mod remember;
mod scope;
pub mod search;
mod security;
mod session_first;
pub mod sign_ins;
mod signed_media;
pub mod social;
#[cfg(any(
    feature = "spatie-permission",
    feature = "spatie-media",
    feature = "spatie-translatable",
    feature = "spatie-tags",
    feature = "spatie-activitylog"
))]
pub mod spatie;
pub mod two_factor;
#[cfg(feature = "typed")]
pub mod typed;
#[cfg(feature = "model-options")]
mod unique;
mod upload;
#[cfg(feature = "table-views")]
pub mod views;
pub use activity::{
    ACTIVITY_PAGE_SIZE, ActivityCursor, ActivityPaging, MAX_ACTIVITY_LOADS, activity_page_request,
    activity_paging,
};
pub use answer::{
    Answer, CONFLICT_MESSAGE, command_answer, form_answer, save_answer, save_conflict, save_lock,
    secret_save_refusal,
};
pub use button::{Button, button_request, detail_button_request};
pub use cursor::{CLOCK_SKEW_SECONDS, CursorLifetime, DEFAULT_CURSOR_MINUTES, MAX_CURSOR_MINUTES};
pub use document_head::{DocumentHead, NOINDEX};
pub use error_page::ErrorPages;
pub use export::{
    EXPORT_LIMIT, ExportAudit, ExportRequest, export_request, export_request_limited,
};
pub use idle::{
    DEFAULT_CLOCK_TOLERANCE, IDLE_SESSION_KEY, IdleTimeout, MAX_CLOCK_TOLERANCE, Passive,
    session_keep_alive, session_status,
};
pub use lang::XitekitServiceProvider;
pub(crate) use lang::tr;
pub use locked::{
    LOCKED_STATE_GRACE, LOCKED_STATE_MESSAGE, LOCKED_STATE_TTL, LockScope, LockedStateCheck,
    MAX_LOCKED_STATES, MAX_LOCKED_STATES_PER_SCOPE, check_locked_state, issue_locked_state,
    refuse_locked_state, revoke_locked_states,
};
pub use media::{
    INLINE_MEDIA_TYPES, content_disposition, media_answer, media_not_found, media_range_answer,
};
pub use palette::{PaletteSearch, palette_answer, palette_request, palette_request_within};
pub use parent::{
    ChildCallNoStore, ChildRef, MAX_CHILD_DEPTH, PARENT_HEADER, PARENT_REFUSED_MESSAGE,
    ParentCheck, ParentContext, ParentOf, child_saved, issue_parent_handles, refuse_parent_load,
    refuse_parent_save, resolve_parent, resolve_parent_call,
};
pub use phone::NoStore;
pub use protocol::{Reveal, new_run_id, reveal_request, run_id, run_request, selection_request};
pub use realtime::{
    CHANNEL_AUTH_FIELDS, ChannelAuthNoStore, MAX_BOUND_RUNS, MIN_CHANNEL_RUN_ID,
    authorize_notifications_channel, authorize_run_channel, bind_run,
    broadcast_notifications_changed, broadcast_run_progress, is_channel_actor,
    notification_channel, run_is_bound, unbind_run,
};
pub use remember::WithoutRememberTokens;
pub use scope::{
    options_answer, reach, reach_all, reach_param, reach_present, reach_selected, selected,
};
pub use security::{
    DEFAULT_CSP, DEFAULT_HSTS, DEFAULT_PERMISSIONS_POLICY, DEFAULT_STATIC_CACHE_CONTROL,
    DEFAULT_STATIC_PATHS, SecurityHeaders, UNTRUSTED_FILE_CSP, password_changed, signed_in,
    signed_out, untrusted_file,
};
pub use session_first::SessionBeforeCsrf;
pub use signed_media::{
    MAX_MEDIA_REDIRECT_SECONDS, MAX_SIGNED_MEDIA_MINUTES, MediaRedirect, SignedMedia,
    TemporaryOverrides, VerifiedMedia, signed_media_answer, signed_media_range_answer,
};
#[cfg(feature = "model-options")]
pub use unique::ScopedUnique;
pub use upload::{
    MAX_PENDING_UPLOADS, PendingUpload, ResolvedFile, UPLOAD_DIRECTORY, UPLOAD_PARTS_MESSAGE,
    UPLOAD_PENDING_MESSAGE, UPLOAD_REFUSED_MESSAGE, UPLOAD_SIZE_MESSAGE, UPLOAD_TTL,
    UPLOAD_TYPE_MESSAGE, Uploads, prune_uploads,
};

#[cfg(feature = "testing")]
pub mod testing;

pub use xitekit_core;
use xitekit_core::{LocalHref, Page, SharedProps, ValidationError, check_local_href};

/// The matched route's parameters by name, for breadcrumb definitions bound to routes
/// (`xitekit_core::Breadcrumbs`, XIT-155), as PHP's `tabuna/breadcrumbs` resolves them. Empty
/// before routing. The values are as the router matched them: untrusted input, which a
/// definition parses and checks like any other.
///
/// A name that is both a domain and a path parameter keeps the first (the domain's), as
/// `Request::route` does. Use [`RouteParams::segment`](xitekit_core::RouteParams::segment) to
/// put a value into an `href`.
#[must_use]
pub fn route_params(request: &Request) -> xitekit_core::RouteParams {
    let mut params = xitekit_core::RouteParams::new();
    if let Some(route) = request.current_route() {
        for (name, value) in route.params() {
            if params.get(name).is_none() {
                params = params.with(name.clone(), value.clone());
            }
        }
    }
    params
}

/// The trail of the current page by its route, as PHP's `Breadcrumbs::current()`
/// (XIT-155): laravel-rust routes have no names, so the definition is the one named after the
/// matched route's URI pattern (`"/tags/{tag}"`), and it gets [`route_params`]. Empty, as in
/// PHP, before routing or when no definition has that name. The last crumb is unlinked
/// ([`Breadcrumbs::trail`](xitekit_core::Breadcrumbs::trail)).
///
/// # Errors
///
/// As [`Breadcrumbs::generate`](xitekit_core::Breadcrumbs::generate).
pub fn current_breadcrumbs(
    breadcrumbs: &xitekit_core::Breadcrumbs,
    request: &Request,
) -> Result<Vec<xitekit_core::Breadcrumb>, xitekit_core::BreadcrumbError> {
    match request.current_route().map(|route| route.uri()) {
        Some(uri) if breadcrumbs.has(uri) => breadcrumbs.trail(uri, &route_params(request)),
        _ => Ok(Vec::new()),
    }
}

/// Name of the shared prop that carries [`SharedProps`].
pub const SHARED_PROP: &str = "xk";

/// Render a xitekit page with the `Xitekit` Inertia component (D16).
///
/// The page props are `schema` and, for table pages, `data` (the rows); the middleware adds
/// the shared props (`xk`) and `errors`.
///
/// Pages with a required layout ([`Page::layout_kind`]: `auth` for `auth.*` presets (D18),
/// `app` for `profile.*` presets) also get the page prop `xk.layout.kind`. Inertia merges a
/// dotted page prop into the shared prop, so only `kind` changes: `brand`,
/// `showLocaleSwitcher`, `showThemeToggle` and the rest of `xk` (locale, i18n, user) stay as
/// shared. This needs `xk` to be shared as a plain prop ([`share`]); a lazy, deferred, merge
/// or once prop is replaced instead of merged.
///
/// The merge cannot remove keys. The `auth` layout forbids `topbar`, `showNotifications` and
/// `collapsibleSidebar`, so a shared layout with any of them makes an `auth.*` page invalid.
/// Share a layout without them on auth pages, or pass the whole shared props with
/// [`Page::shared`] (which applies [`SharedProps::for_page`]): a page with `xk` sends it as a
/// page prop, which replaces the shared `xk`.
///
/// Serializing an entry gated with `.can(..)` that was not resolved with `authorize`, an unsafe
/// link or number, or a page that breaks a spec rule fails the render with a server error
/// instead of sending it.
///
/// A page's own breadcrumbs and back link ([`Page::chrome`]) are sent the same way, as the page
/// prop `xk.page`, replacing the shared `xk.page` when the page has no `xk` of its own. A page's
/// head fields ([`Page::head`], D125) go out as one page prop each (`xk.head.title`,
/// `xk.head.description`, ..), so the shared head keeps the fields the page leaves unset.
///
/// `errors` is in every response, partial reloads included, `{}` when there are none (D33).
/// The Inertia middleware shares the session's error bag as an always-prop
/// (`inertia-laravel-rust-0.1.1/src/response.rs:213-219`), so a partial reload with
/// `only: ["data"]` gets it too. A page prop of the same name replaces the shared one
/// (`src/props/resolver.rs:72-73`) and would be left out of such a reload, so a bag set with
/// [`Page::errors`] is sent as an always-prop as well. Do not share a prop named `errors`
/// yourself: it replaces the middleware's.
#[track_caller]
pub fn render(page: Page) -> inertia::Page {
    #[cfg(feature = "dev-mcp")]
    dev_mcp::capture(&page.schema);
    let kind = page.layout_kind().filter(|_| page.xk.is_none());
    let chrome = page.chrome.clone().filter(|_| page.xk.is_none());
    // A head that fails to serialize is dropped here only because `Page::problem` checks it
    // too, which fails the render.
    let head = page
        .head
        .as_ref()
        .filter(|_| page.xk.is_none())
        .and_then(|head| serde_json::to_value(head).ok());
    // The bag as sent (without the keys of hidden fields); a page that breaks a rule keeps its
    // bag, so serializing it fails the render as before.
    let errors = page
        .errors
        .as_ref()
        .and_then(|_| page.partial(&["errors"]).ok())
        .map(|partial| partial.errors().clone());
    let mut page = page;
    if errors.is_some() {
        page.errors = None;
    }
    // XIT-154: page props stay in the browser history; encrypt them there (Inertia
    // `encryptHistory`). `.encrypt_history(false)` on the result opts a page out.
    let mut rendered = inertia::render(page.component(), page).encrypt_history(true);
    if let Some(errors) = errors {
        rendered = rendered.with(ERRORS_PROP, inertia::always(errors));
    }
    if let Some(kind) = kind {
        rendered = rendered.with(LAYOUT_KIND_PROP, kind);
    }
    if let Some(chrome) = chrome {
        rendered = rendered.with(PAGE_CHROME_PROP, chrome);
    }
    if let Some(serde_json::Value::Object(fields)) = head {
        for (name, value) in fields {
            rendered = rendered.with(format!("{HEAD_PROP}.{name}"), value);
        }
    }
    rendered
}

/// The prefix of the page props that carry a page's head fields: `xk.head`.
pub const HEAD_PROP: &str = "xk.head";

/// The Inertia error bag of a xitekit page, `{}` when there are no errors, in every response
/// (D23, D33).
pub const ERRORS_PROP: &str = "errors";

/// The page prop that sets the kind of the shared layout: `xk.layout.kind`.
pub const LAYOUT_KIND_PROP: &str = "xk.layout.kind";

/// The page prop that carries a page's breadcrumbs and back link: `xk.page`.
pub const PAGE_CHROME_PROP: &str = "xk.page";

/// Shared props for `HandleInertiaRequests::share`: `{xk: shared}`.
#[must_use]
pub fn share(shared: &SharedProps) -> Props {
    let mut props = Props::new();
    props.insert(SHARED_PROP, shared.clone());
    props
}

/// A 403 error. Rendered as `{"message": ".."}` for JSON requests, as the Inertia error page
/// when the middleware names one, and as the framework's error view otherwise.
pub fn forbidden() -> laravel::Error {
    laravel::abort_with(403, xitekit_core::forbidden().message)
}

/// A bare refusal (D157): `status` with an empty body, no `Content-Type` and `Cache-Control:
/// no-store`, so an answer carries nothing that tells one cause from another. Return it as the
/// answer (`Ok`): an error would be rendered with a `{message}` body. The detail page and its
/// activity calls answer `403` and `404` this way.
pub fn bare_refusal(status: StatusCode) -> Response {
    debug_assert!(status.is_client_error(), "a refusal is a 4xx status");
    cache_control(status.into_response(), "no-store")
}

/// The absolute URL of a link a mail carries (D158): the configured `APP_URL` followed by
/// `local`, a `localHref` (path and query). Never built from the request: a forged `Host` or
/// `X-Forwarded-Host` would point a sign-up or reset link at another site.
///
/// # Errors
///
/// A `500` when `local` is not a `localHref`.
pub fn mail_link(local: &str) -> laravel::Result<String> {
    xitekit_core::check_local_href(local).map_err(|error| laravel::Error::new(500, error))?;
    Ok(format!("{}{local}", laravel::config().app.url))
}

/// The answer of a page opened from a mailed link (D158): its URL carries a grant and its form
/// a token, so it is exactly `Cache-Control: no-store` and `Referrer-Policy: no-referrer`.
pub fn link_page_answer(response: impl IntoResponse) -> Response {
    let mut response = cache_control(response.into_response(), "no-store");
    response.headers_mut().insert(
        laravel::http::header::REFERRER_POLICY,
        laravel::http::HeaderValue::from_static("no-referrer"),
    );
    response
}

/// A 404 error; see [`forbidden`].
pub fn not_found() -> laravel::Error {
    laravel::abort_with(404, xitekit_core::not_found().message)
}

/// A 422 error from a [`ValidationError`].
///
/// The framework renders it: JSON requests get `{message, errors}` with the same dotted keys;
/// Inertia visits are redirected back with the keys in the `errors` prop. laravel-rust writes
/// the first error as `message`, so [`ValidationError::message`] is not sent (see
/// `docs/laravel-rust-gaps.md`).
///
/// `error` must be a valid 422 body ([`ValidationError::problem`]): at least one error, dotted
/// keys. Debug builds panic otherwise.
pub fn invalid(error: &ValidationError) -> laravel::Error {
    debug_assert!(
        error.problem().is_none(),
        "invalid 422 body: {}",
        error.problem().unwrap_or_default()
    );
    let mut input = InvalidInput::new();
    for (key, messages) in &error.errors {
        for message in messages {
            input.add(key.clone(), message.clone());
        }
    }
    input.into()
}

/// The invalid filter values of a table query of a plain-JSON client, rendered `422` with the
/// validation-error body by [`table_query_errors`] (S9, Q7, D48).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct InvalidTableQuery(pub ValidationError);

impl std::fmt::Display for InvalidTableQuery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("invalid table query: ")?;
        let keys: Vec<&str> = self.0.errors.keys().map(String::as_str).collect();
        f.write_str(&keys.join(", "))
    }
}

impl std::error::Error for InvalidTableQuery {}

impl From<xitekit_core::InvalidFilters> for InvalidTableQuery {
    fn from(error: xitekit_core::InvalidFilters) -> Self {
        Self(error.validation_error())
    }
}

/// The client class of a request (D48), read from its headers only, in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Client {
    /// `X-Inertia: true`: a full Inertia visit or a partial reload.
    Inertia,
    /// Otherwise `X-Xitekit: 1` (D24): lazy widgets, actions and every other JSON call.
    Json,
    /// Otherwise: a browser navigation, a bookmark, a link opened in a new tab.
    Document,
}

impl Client {
    /// The class of `request`. "A JSON client" in D20, D22, D26 and D40 is [`Client::Json`].
    #[must_use]
    pub fn of(request: &Request) -> Self {
        if request.header("x-inertia").map(str::trim) == Some("true") {
            Self::Inertia
        } else if request.header(XITEKIT_HEADER).map(str::trim) == Some("1") {
            Self::Json
        } else {
            Self::Document
        }
    }
}

/// The table query of `request` (its raw query string), read against `table` as the actor
/// sees it ([`xitekit_core::TableQuery::parse`]): page, page size, sort, search and typed
/// filter values (a filter's `default` applied when its parameter is missing, D36), with what
/// was dropped in `ignored`. `include=` is read only for a plain-JSON client without any
/// `X-Inertia` header (a visit answers the props of a plain load and a document embeds no
/// related rows, D188–D190), for a table that offers
/// [`includes`](xitekit_core::Table::include) (D120, [`xitekit_core::TableQuery::parse_json`]); answer the applied
/// [`includes`](xitekit_core::TableQuery::includes) with
/// [`TableData::include`](xitekit_core::TableData::include).
///
/// Invalid filter values are answered by client class (D48):
///
/// - a plain-JSON client ([`Client::Json`]) gets a `422` error ([`InvalidTableQuery`]);
///   register [`table_query_errors`] so it is rendered as the validation-error body
///   (`{errors: {"filter.status": [..]}}`);
/// - an Inertia visit (full or partial) or a document request gets the query with each invalid
///   filter dropped and [`TableQuery::invalid`](xitekit_core::TableQuery::invalid) set: render
///   the page as usual and add [`Page::query_errors`](xitekit_core::Page::query_errors), so the
///   messages go to `props.errors` of this response only (stateless, nothing is flashed).
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_core::{Page, Table, TableData};
///
/// async fn items(request: Request) -> laravel::Result<laravel::inertia::Page> {
///     let table = Table::new("items");
///     let query = xitekit_laravel_rust::table_query(&request, &table)?;
///     let rows = Vec::new(); // load query.offset(), query.per_page, query.sort, query.filters
///     let page = Page::table(table, TableData::new(rows, query.meta(0))).query_errors(&query);
///     Ok(xitekit_laravel_rust::render(page))
/// }
/// ```
///
/// # Errors
///
/// `422` ([`InvalidTableQuery`]) for invalid filter values of a plain-JSON client.
pub fn table_query(
    request: &Request,
    table: &xitekit_core::Table,
) -> laravel::Result<xitekit_core::TableQuery> {
    let raw = request.uri().query().unwrap_or_default();
    // D120, D188–D190: only a plain-JSON call reads `include`; a visit or a document gets a plain load.
    // Any `X-Inertia` header counts here, as it does for the framework's Inertia answer.
    let parsed = if Client::of(request) == Client::Json && request.header("x-inertia").is_none() {
        xitekit_core::TableQuery::parse_json(table, raw)
    } else {
        xitekit_core::TableQuery::parse(table, raw)
    };
    match parsed {
        Ok(query) => Ok(query),
        Err(error) if Client::of(request) != Client::Json => Ok(*error.query),
        Err(error) => Err(laravel::Error::new(422, InvalidTableQuery::from(error))),
    }
}

/// [`table_query`] for a lazy dashboard table widget: controls its `features` do not switch on
/// are ignored as `disabled` ([`xitekit_core::TableQuery::parse_widget`]).
///
/// # Errors
///
/// As [`table_query`].
pub fn table_widget_query(
    request: &Request,
    table: &xitekit_core::Table,
    features: Option<&xitekit_core::TableFeatures>,
) -> laravel::Result<xitekit_core::TableQuery> {
    xitekit_core::TableQuery::parse_widget(
        table,
        features,
        request.uri().query().unwrap_or_default(),
    )
    .map_err(|error| laravel::Error::new(422, InvalidTableQuery::from(error)))
}

/// [`table_widget_query`] for a lazy widget with a fixed sort `sort`, such as `-qty`
/// ([`xitekit_core::TableQuery::parse_widget_sorted`]): `query.sort` and `meta.sort` are `sort`
/// whatever the table's default, and a client `sort` is ignored as `disabled`. Do not assign
/// `query.sort` after [`table_widget_query`] instead: that bypasses the key checks and leaves
/// `meta.ignored` out of step. A widget answered here must not set `features.reorder` (D92:
/// reordering needs the table's default order).
///
/// ```no_run
/// use laravel::http::Json;
/// use laravel::prelude::*;
/// use xitekit_core::{Column, Table, TableData, TableWidgetResponse};
///
/// async fn top_items(request: Request) -> laravel::Result<Json<TableWidgetResponse>> {
///     let table = Table::new("top-items").column(Column::text("name")).column(Column::text("qty"));
///     let query = xitekit_laravel_rust::table_widget_query_sorted(&request, &table, None, "-qty")?;
///     let rows = Vec::new(); // load query.per_page rows in query.sort
///     Ok(Json(TableWidgetResponse::new(table, TableData::new(rows, query.meta(0)))))
/// }
/// ```
///
/// # Errors
///
/// As [`table_query`] for invalid filter values; a `500` when `sort` names a key the table may
/// not be sorted by ([`xitekit_core::InvalidSort`]), a mistake in the handler.
pub fn table_widget_query_sorted(
    request: &Request,
    table: &xitekit_core::Table,
    features: Option<&xitekit_core::TableFeatures>,
    sort: &str,
) -> laravel::Result<xitekit_core::TableQuery> {
    use xitekit_core::WidgetQueryError;
    xitekit_core::TableQuery::parse_widget_sorted(
        table,
        features,
        sort,
        request.uri().query().unwrap_or_default(),
    )
    .map_err(|error| match error {
        WidgetQueryError::Filters(error) => {
            laravel::Error::new(422, InvalidTableQuery::from(error))
        }
        WidgetQueryError::Sort(error) => laravel::Error::new(500, error),
        other => laravel::Error::new(500, other),
    })
}

/// The answer of a lazy chart's `GET {url}` (D78): the [`xitekit_core::ChartWidgetResponse`]
/// as bare JSON with `Cache-Control: no-store` (D167: the figures are per actor at a URL every
/// actor shares, so even a private cache could hand one actor's figure to the next one signed
/// in on the same browser). `refresh` is the chart's refresh interval; it no longer sets a
/// `max-age`. To spare the database when several tabs refresh, cache the figures on the
/// server, after the access check, keyed by actor and scope (D110 item 3).
///
/// The handler re-checks the widget's ability and scope on every request, refreshes included,
/// before it computes the figures: a URL on the wire is not a grant (D78 item 8).
///
/// The answer is [passive](Passive): it never moves the idle window of [`IdleTimeout`]
/// (D78 item 7), so an unattended tab that refreshes the chart does not keep its session alive.
///
/// ```no_run
/// use std::time::Duration;
///
/// use laravel::prelude::*;
/// use xitekit_core::{ChartData, ChartKind, ChartWidgetResponse};
///
/// async fn requests_chart(request: Request) -> laravel::Result<laravel::http::Response> {
///     // authorize the actor and scope the query first
///     let data = ChartData::categories(["api", "web"]).values("hits", "Hits", [12, 30]);
///     let answer = ChartWidgetResponse::new(ChartKind::Bar, data); // or ::for_widget(&widget, data)
///     xitekit_laravel_rust::chart_answer(&answer, Duration::from_secs(60))
/// }
/// ```
///
/// # Errors
///
/// A `500` when the answer breaks the contract or does not fit its widget (a mistake in the
/// handler; nothing is sent).
pub fn chart_answer(
    answer: &xitekit_core::ChartWidgetResponse,
    refresh: std::time::Duration,
) -> laravel::Result<Response> {
    live_answer(answer, refresh)
}

/// The answer of a lazy stat's `GET {url}` (D56, D110): the
/// [`xitekit_core::StatWidgetResponse`] as bare JSON, `no-store` as [`chart_answer`] (D167),
/// and [passive](Passive) when it succeeds.
/// A failed refresh (`403`, `429`, `500`) is retried by the renderer and must not count as
/// activity either: list the stat's URL in [`IdleTimeout::passive_paths`]. Passive also with
/// `Duration::ZERO`, so even a first load is no activity. `refresh` no longer changes the
/// answer (always `no-store`, D167); it stays so callers keep passing the stat's interval
/// ([`Widget::refresh_every`](xitekit_core::Widget::refresh_every)).
/// Re-check the widget's ability and scope on every request before computing the
/// figure.
///
/// # Errors
///
/// A `500` when the answer breaks the contract (a mistake in the handler; nothing is sent).
pub fn stat_answer(
    answer: &xitekit_core::StatWidgetResponse,
    refresh: std::time::Duration,
) -> laravel::Result<Response> {
    live_answer(answer, refresh)
}

/// The answer of a lazy list's `GET {url}` (D119): the [`xitekit_core::ListWidgetResponse`]
/// as bare JSON, `no-store` and [passive](Passive) as [`stat_answer`]. Re-check the widget's ability
/// and scope on every request, gate rows with `.can(..)` and call
/// [`authorize`](xitekit_core::ListWidgetResponse::authorize) for the actor first. List a live
/// list's URL in [`IdleTimeout::passive_paths`].
///
/// # Errors
///
/// A `500` when the answer breaks the contract (more than 50 rows sent, an unresolved row gate,
/// a bad value; a mistake in the handler, nothing is sent).
pub fn list_answer(
    answer: &xitekit_core::ListWidgetResponse,
    refresh: std::time::Duration,
) -> laravel::Result<Response> {
    live_answer(answer, refresh)
}

/// The answer of a lazy progress widget's `GET {url}` (D119): the
/// [`xitekit_core::ProgressWidgetResponse`] as bare JSON, `no-store` and [passive](Passive) as
/// [`stat_answer`]. Re-check the widget's ability and scope on every request. List a live bar's
/// URL in [`IdleTimeout::passive_paths`].
///
/// # Errors
///
/// A `500` when the reading breaks the contract (`value` above `max`, `max` not above 0, a
/// negative value; nothing is sent).
pub fn progress_answer(
    answer: &xitekit_core::ProgressWidgetResponse,
    refresh: std::time::Duration,
) -> laravel::Result<Response> {
    live_answer(answer, refresh)
}

fn live_answer(
    answer: &impl serde::Serialize,
    _refresh: std::time::Duration,
) -> laravel::Result<Response> {
    let body = serde_json::to_value(answer).map_err(|error| laravel::Error::new(500, error))?;
    let mut response = (StatusCode::OK, Json(body)).into_response();
    // D167: never a private `max-age`; every refresh reaches the server.
    response.headers_mut().insert(
        laravel::http::header::CACHE_CONTROL,
        laravel::http::HeaderValue::from_static("no-store"),
    );
    idle::mark_passive(&mut response);
    Ok(response)
}

/// The request of an async filter's options, `GET {endpoint}/options/{name}` (§8.14, D25), in
/// the spec's order: without `X-Xitekit: 1` it is `400` (D24; [`RequireXitekitHeader`] usually
/// answers first), and a `name` that is not the options of a filter the actor is sent (unknown,
/// hidden, of a hidden or masked column) is `404`. Then the handler checks its own ability
/// (403) and answers with [`options_answer`] through the option source's
/// [`OptionsScope`](xitekit_core::OptionsScope), the same scope that gives the labels of a
/// stored value ([`selected`]).
///
/// Returns the filter and the bounded request ([`xitekit_core::OptionsRequest::parse`]:
/// `search`, `limit` 1..=100, `cursor`, `values[name]`).
///
/// ```no_run
/// use laravel::prelude::*;
/// use serde_json::Value;
/// use xitekit_core::{OptionsRequest, OptionsResponse, OptionsScope, SelectOption, Table};
///
/// /// The brands of the actor's tenant.
/// struct Brands { tenant: i64 }
///
/// impl OptionsScope for Brands {
///     type Error = laravel::Error;
///     async fn options(&self, query: &OptionsRequest) -> laravel::Result<OptionsResponse> {
///         // WHERE tenant_id = ? AND name LIKE ? LIMIT query.limit()
///         Ok(OptionsResponse::last([]))
///     }
///     async fn labels(&self, values: &[Value]) -> laravel::Result<Vec<SelectOption>> {
///         // WHERE tenant_id = ? AND id IN (values)
///         Ok(vec![])
///     }
/// }
///
/// async fn options(Params(name): Params<String>, request: Request) -> laravel::Result<Json<OptionsResponse>> {
///     let table = Table::new("items"); // the table as the actor sees it, authorized
///     let (_filter, query) = xitekit_laravel_rust::filter_options(&request, &table, &name)?;
///     // check the ability (403), then:
///     xitekit_laravel_rust::options_answer(&Brands { tenant: 1 }, &query).await
/// }
/// ```
///
/// # Errors
///
/// `400` without the header, `404` for an options name the actor is not sent.
pub fn filter_options<'t>(
    request: &Request,
    table: &'t xitekit_core::Table,
    name: &str,
) -> laravel::Result<(&'t xitekit_core::Filter, xitekit_core::OptionsRequest)> {
    if request.header(XITEKIT_HEADER).map(str::trim) != Some("1") {
        return Err(laravel::abort_with(400, "Bad Request"));
    }
    let filter = table.options_filter(name).ok_or_else(not_found)?;
    let query = xitekit_core::OptionsRequest::parse(request.uri().query().unwrap_or_default())
        .without_key();
    Ok((filter, query))
}

/// The request of an `async_select` field's options, `GET {endpoint}/options/{name}` of a form
/// (D25), read as [`filter_options`] reads a filter's: `400` without `X-Xitekit: 1`, `404` for a
/// `name` that is not the options of a field the actor is sent
/// ([`xitekit_core::Form::options_field`]). Answer with [`options_answer`] through the field's
/// [`OptionsScope`](xitekit_core::OptionsScope), the scope that also labels its value
/// ([`selected`]). For a form that cannot edit a record: `key` is ignored (D94 item 5); a form
/// that can edit one reads its options with [`field_options_request`], which reaches a sent
/// `key` through the scope even when no option depends on the record (D102). The values of
/// the fields it depends on (`dependsOn`) come as `values[name]=..`; scope the options by
/// `query.for_field(&form, field, None)` (D150: only the field's own dependencies, a select's
/// value only when it offers it, never an unseen one), and never trust them beyond that
/// (re-check them on save).
///
/// # Errors
///
/// `400` without the header, `404` for an options name the actor is not sent.
pub fn field_options<'f>(
    request: &Request,
    form: &'f xitekit_core::Form,
    name: &str,
) -> laravel::Result<(&'f xitekit_core::Field, xitekit_core::OptionsRequest)> {
    if request.header(XITEKIT_HEADER).map(str::trim) != Some("1") {
        return Err(laravel::abort_with(400, "Bad Request"));
    }
    let field = form.options_field(name).ok_or_else(not_found)?;
    let query = xitekit_core::OptionsRequest::parse(request.uri().query().unwrap_or_default())
        .without_key();
    Ok((field, query))
}

/// The request of an `async_select` field's options of an edit form, `GET
/// {endpoint}/options/{name}?..&key=` (D94), with its record reached through the actor's
/// `scope` before anything else: `400` without `X-Xitekit: 1` (D24), then `404` for a `key`
/// that `scope` does not reach or that is no key (repeated, bracketed, empty, `.`, `..`, too
/// long, with `/` or `\`): never the first page or an empty list. Without `key` the record is
/// `None` (D70 item 4: authorize against the form, never answer `403` or `404` only because
/// `key` is absent).
///
/// Then the handler checks the form's ability (`403`) for the reached record, and only then
/// [`FieldOptions::field`] (`404` for a field the actor is not sent, after the ability so an
/// actor without it cannot enumerate field names). The record may narrow the options (leave out
/// itself or its descendants, use stored values the actor sees unmasked), never widen them:
/// every option still comes from the field's
/// [`OptionsScope`](xitekit_core::OptionsScope); answer with
/// [`OptionsRequest::for_field`](xitekit_core::OptionsRequest::for_field) of the query, so the
/// dependency values are only the field's own, checked as that field's value, a readonly one
/// read from the record and an unseen one never used (D150).
/// A form that cannot edit a record uses [`field_options`], which ignores `key`. In a child
/// form (D73 item 5) check the child form's ability and resolve `X-Xitekit-Parent` with
/// [`resolve_parent_call`] first (`403`, then `404`), then call this for the child record.
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_core::{Form, NoRecords, OptionsResponse};
///
/// async fn options(Params(name): Params<String>, request: Request) -> laravel::Result<Json<OptionsResponse>> {
///     let scope = NoRecords; // the actor's scope of the resource
///     let options = xitekit_laravel_rust::field_options_request(&request, &scope).await?;
///     // check the form's ability for options.record() (403), then:
///     let form = Form::new("product", "/products"); // as built for this actor and record
///     let _field = options.field(&form, &name)?;
///     // answer through the field's OptionsScope, narrowed by options.record()
///     Ok(Json(OptionsResponse::last([])))
/// }
/// ```
///
/// # Errors
///
/// `400` without the header, `404` as above, and the scope's own error.
pub async fn field_options_request<S>(
    request: &Request,
    scope: &S,
) -> laravel::Result<FieldOptions<S::Record>>
where
    S: xitekit_core::Scope,
    S::Error: Into<laravel::Error>,
{
    if request.header(XITEKIT_HEADER).map(str::trim) != Some("1") {
        return Err(laravel::abort_with(400, "Bad Request"));
    }
    let query = xitekit_core::OptionsRequest::parse(request.uri().query().unwrap_or_default());
    if query.key_refused() {
        return Err(not_found());
    }
    let record = match &query.key {
        Some(key) => Some(reach(scope, key).await?),
        None => None,
    };
    Ok(FieldOptions { record, query })
}

/// A field options request whose record the actor's scope reached ([`field_options_request`]).
#[derive(Debug, Clone)]
#[must_use]
pub struct FieldOptions<R> {
    record: Option<xitekit_core::Reached<R>>,
    query: xitekit_core::OptionsRequest,
}

impl<R> FieldOptions<R> {
    /// The record the form edits; `None` for a request without `key`.
    pub fn record(&self) -> Option<&xitekit_core::Reached<R>> {
        self.record.as_ref()
    }

    /// The bounded query (`search`, `limit`, `cursor`, `values[name]`, `key`).
    pub fn query(&self) -> &xitekit_core::OptionsRequest {
        &self.query
    }

    /// The `async_select` field `name` of `form` (built for this actor and record), after the
    /// ability check.
    ///
    /// # Errors
    ///
    /// `404` for a name that is not the options of a field the actor is sent.
    pub fn field<'f>(
        &self,
        form: &'f xitekit_core::Form,
        name: &str,
    ) -> laravel::Result<&'f xitekit_core::Field> {
        form.options_field(name).ok_or_else(not_found)
    }
}

/// The query of a modal form load, `GET {formRef.endpoint}?key=&fill[name]=` (D59,
/// `form.schema.json#/$defs/loadRequest`), with its record reached through the actor's
/// `scope`: `400` without `X-Xitekit: 1` (D24), and `404` for a `key` that is not a
/// `common.schema.json#/$defs/key` or that `scope` does not reach, the same answer for both
/// (an unknown record, never a create). A form that only creates passes
/// [`NoRecords`](xitekit_core::NoRecords), so any `key` is `404`.
///
/// Then check the form's ability (`403`), keep only
/// [`FormLoad::fill_for`] of the fill values, and answer the bare form with [`form_answer`]:
/// `model` exactly when [`FormLoad::record`] is `Some`, password inputs empty. A modal save is
/// the JSON form protocol, so [`save_answer`] answers it `200` (never a `303`) because the
/// client sends no `X-Inertia`.
///
/// Fill values are client input too: a fill of an `async_select` field shows a label only
/// through the field's options scope, never one looked up by the raw value.
///
/// # Errors
///
/// `400` without the header, `404` as above, and the scope's own error.
pub async fn form_load<S>(request: &Request, scope: &S) -> laravel::Result<FormLoad<S::Record>>
where
    S: xitekit_core::Scope,
    S::Error: Into<laravel::Error>,
{
    if request.header(XITEKIT_HEADER).map(str::trim) != Some("1") {
        return Err(laravel::abort_with(400, "Bad Request"));
    }
    let query = request.uri().query().unwrap_or_default();
    let load = xitekit_core::LoadRequest::parse(query);
    let record = match &load.key {
        Some(key) => Some(reach(scope, key).await?),
        None if xitekit_core::LoadRequest::sent_key(query) => return Err(not_found()),
        None => None,
    };
    Ok(FormLoad { record, load })
}

/// A modal form load whose record the actor's scope reached ([`form_load`]).
#[derive(Debug, Clone)]
#[must_use]
pub struct FormLoad<R> {
    record: Option<xitekit_core::Reached<R>>,
    load: xitekit_core::LoadRequest,
}

impl<R> FormLoad<R> {
    /// The record to edit; `None` for a form that creates.
    pub fn record(&self) -> Option<&xitekit_core::Reached<R>> {
        self.record.as_ref()
    }

    /// The record to edit, owned.
    pub fn into_record(self) -> Option<xitekit_core::Reached<R>> {
        self.record
    }

    /// The fill values `form` accepts
    /// ([`LoadRequest::fill_for`](xitekit_core::LoadRequest::fill_for)).
    pub fn fill_for<'r>(
        &'r self,
        form: &xitekit_core::Form,
    ) -> std::collections::BTreeMap<&'r str, &'r xitekit_core::FillValue> {
        self.load.fill_for(form)
    }
}

/// The body of a live validation, `POST {endpoint}/validate` (D70,
/// `form.schema.json#/$defs/validateRequest`), with its record reached through the actor's
/// `scope`: `400` without `X-Xitekit: 1` (D24), `400` `{message}` for a body that is not a
/// validate request, and `404` for a `key` that breaks the key rule or that `scope` does not
/// reach (the same answer as an unknown record, never a `422`). A form that cannot edit a
/// record reads its body with [`validate_create_request`] instead.
///
/// Then check the form's ability (`403`) before any rule runs. Answer
/// [`ValidateResponse::valid`](xitekit_core::ValidateResponse::valid) when
/// [`target`](xitekit_core::ValidateRequest::target) is `None`, else run the field's rules on
/// [`values_for_rules`](xitekit_core::ValidateRequest::values_for_rules) with the reached
/// record's stored values and answer
/// [`validate_answer`] (`422` for errors, as the SEC-1 case pins, D102):
///
/// ```no_run
/// use laravel::prelude::*;
/// use serde_json::Map;
/// use xitekit_core::{Form, NoRecords, ValidationError};
///
/// async fn validate(mut request: Request) -> laravel::Result<Response> {
///     let scope = NoRecords; // the actor's scope of the resource
///     let live = xitekit_laravel_rust::validate_request(&mut request, &scope).await?;
///     let form = Form::new("product", "/products"); // as built for this actor
///     // With live.record(): check the ability (403) and take its stored values; without:
///     // the form's defaults.
///     let stored = Map::new();
///     let Some(field) = live.request().target(&form) else {
///         return xitekit_laravel_rust::validate_answer(&live.request().field, &ValidationError::new());
///     };
///     let values = live.request().values_for_rules(&form, &stored);
///     let errors = ValidationError::new(); // run `field`'s rules on `values`
///     # let _ = (field, values);
///     xitekit_laravel_rust::validate_answer(&field.name, &errors)
/// }
/// ```
///
/// A rule that looks at other records (a uniqueness check) is an oracle: scope it to the
/// actor's tenant, or answer a message that does not say the value exists elsewhere
/// (`docs/security.md`). The body is read from the bytes as sent, so input transforms never
/// change a key.
///
/// # Errors
///
/// `400` without the header or for a malformed body, `404` as above; the framework's `413` for
/// an oversized body; the scope's own error.
pub async fn validate_request<S>(
    request: &mut Request,
    scope: &S,
) -> laravel::Result<LiveValidation<S::Record>>
where
    S: xitekit_core::Scope,
    S::Error: Into<laravel::Error>,
{
    let live = read_validate(
        request,
        xitekit_core::ValidateRequest::read,
        "The validation request is invalid.",
    )
    .await?;
    let record = match &live.key {
        Some(key) => Some(reach(scope, key).await?),
        None => None,
    };
    Ok(LiveValidation { record, live })
}

/// A live validation whose record the actor's scope reached ([`validate_request`]).
#[derive(Debug, Clone)]
#[must_use]
pub struct LiveValidation<R> {
    record: Option<xitekit_core::Reached<R>>,
    live: xitekit_core::ValidateRequest,
}

impl<R> LiveValidation<R> {
    /// The record the form edits; `None` for a form that creates.
    pub fn record(&self) -> Option<&xitekit_core::Reached<R>> {
        self.record.as_ref()
    }

    /// The request; its `key`, when there is one, is the reached record's.
    pub fn request(&self) -> &xitekit_core::ValidateRequest {
        &self.live
    }
}

/// The answer of a live validation (D70, D102): `200` `{errors: {}}` when `errors` holds
/// nothing for `field` (or `field.*`), else `422` with exactly `{errors}` for that field, never
/// a top-level `message` and never another field's verdict. `no-store`.
///
/// ```
/// use xitekit_core::ValidationError;
///
/// let errors = ValidationError::new().error("name", "Name is required.");
/// let response = xitekit_laravel_rust::validate_answer("name", &errors).unwrap();
/// assert_eq!(response.status(), 422);
/// let response = xitekit_laravel_rust::validate_answer("status", &errors).unwrap();
/// assert_eq!(response.status(), 200);
///
/// let mut empty = ValidationError::new();
/// empty.errors.insert("name".into(), vec![String::new()]);
/// let response = xitekit_laravel_rust::validate_answer("name", &empty).unwrap();
/// assert_eq!(response.status(), 200);
/// ```
///
/// Empty messages and empty lists are dropped first, so they never make a `422`.
///
/// # Errors
///
/// `500` for errors that break the `422` body ([`ValidationError::problem`], a key that is
/// no dotted path): the rules are broken, and the body would break the schema.
///
/// [`ValidationError::problem`]: xitekit_core::ValidationError::problem
pub fn validate_answer(
    field: &str,
    errors: &xitekit_core::ValidationError,
) -> laravel::Result<Response> {
    let mut answer = xitekit_core::ValidateResponse::for_field(field, errors);
    for messages in answer.errors.values_mut() {
        messages.retain(|message| !message.is_empty());
    }
    answer.errors.retain(|_, messages| !messages.is_empty());
    if answer.errors.is_empty() {
        return Ok(no_store((StatusCode::OK, Json(answer)).into_response()));
    }
    let mut checked = xitekit_core::ValidationError::new();
    for (key, messages) in &answer.errors {
        for message in messages {
            checked = checked.error(key.clone(), message.clone());
        }
    }
    if checked.problem().is_some() {
        return Err(laravel::abort_with(500, "Server Error"));
    }
    Ok(no_store(
        (StatusCode::UNPROCESSABLE_ENTITY, Json(answer)).into_response(),
    ))
}

/// [`validate_request`] for a form that cannot edit a record (a create-only form, the `auth.*`
/// and profile presets): `key` is ignored whatever it holds and nothing is loaded (D70 item 4),
/// so the answer never depends on it. A form that can edit a record uses [`validate_request`],
/// which reaches a sent `key` through the scope even when no rule looks at the record (D102).
///
/// # Errors
///
/// `400` without the header or for a malformed body; the framework's `413` for an oversized
/// body.
pub async fn validate_create_request(
    request: &mut Request,
) -> laravel::Result<xitekit_core::ValidateRequest> {
    read_validate(
        request,
        xitekit_core::ValidateRequest::read_ignoring_key,
        "The validation request is invalid.",
    )
    .await
}

/// The body of a resolve call, `POST {endpoint}/resolve` (D94,
/// `form.schema.json#/$defs/resolveRequest`), with its record reached through the actor's
/// `scope`, read like [`validate_request`]: `400` without `X-Xitekit: 1` (D24), `400`
/// `{message}` for a body that is not a resolve request, and `404` for a `key` that breaks the
/// key rule or that `scope` does not reach. A form that cannot edit a record reads its body with
/// [`resolve_create_request`] instead.
///
/// Then check the form's ability (`403`) before any rule runs, build the form for this actor and
/// record, resolve [`ResolveRequest::changed_field`](xitekit_core::ResolveRequest::changed_field)
/// over [`values_for_rules`](xitekit_core::ResolveRequest::values_for_rules) (readonly values
/// from the record; values the actor cannot see from nowhere, so rules that need them keep the
/// load's outcome; locked values from the stored state for this record), and answer
/// [`ResolveRequest::answer`](xitekit_core::ResolveRequest::answer) as JSON: it answers nothing
/// for a change the actor cannot write and never moves a dependent with an input the actor
/// cannot see (D103). Never consume
/// an upload token here (D69): all of this is the handler's. In a child form (D73 item 5) check
/// the child form's ability and resolve `X-Xitekit-Parent` with [`resolve_parent_call`] first.
///
/// # Errors
///
/// `400` without the header or for a malformed body, `404` as above; the framework's `413` for
/// an oversized body; the scope's own error.
pub async fn resolve_request<S>(
    request: &mut Request,
    scope: &S,
) -> laravel::Result<FormResolve<S::Record>>
where
    S: xitekit_core::Scope,
    S::Error: Into<laravel::Error>,
{
    let resolve = read_validate(
        request,
        xitekit_core::ResolveRequest::read,
        "The resolve request is invalid.",
    )
    .await?;
    let record = match &resolve.key {
        Some(key) => Some(reach(scope, key).await?),
        None => None,
    };
    Ok(FormResolve { record, resolve })
}

/// A resolve call whose record the actor's scope reached ([`resolve_request`]).
#[derive(Debug, Clone)]
#[must_use]
pub struct FormResolve<R> {
    record: Option<xitekit_core::Reached<R>>,
    resolve: xitekit_core::ResolveRequest,
}

impl<R> FormResolve<R> {
    /// The record the form edits; `None` for a form that creates.
    pub fn record(&self) -> Option<&xitekit_core::Reached<R>> {
        self.record.as_ref()
    }

    /// The request; its `key`, when there is one, is the reached record's.
    pub fn request(&self) -> &xitekit_core::ResolveRequest {
        &self.resolve
    }
}

/// [`resolve_request`] for a form that cannot edit a record (a create-only form, the `auth.*`
/// and profile presets): `key` is ignored whatever it holds and nothing is loaded (D94 item 5).
/// A form that can edit a record uses [`resolve_request`], which reaches a sent `key` through
/// the scope even when nothing resolved depends on the record (D102).
///
/// # Errors
///
/// `400` without the header or for a malformed body; the framework's `413` for an oversized
/// body.
pub async fn resolve_create_request(
    request: &mut Request,
) -> laravel::Result<xitekit_core::ResolveRequest> {
    read_validate(
        request,
        xitekit_core::ResolveRequest::read_ignoring_key,
        "The resolve request is invalid.",
    )
    .await
}

/// The body of `POST {endpoint}/generate/{name}` (D81, `form.schema.json#/$defs/generateRequest`),
/// read like [`validate_request`]:
///
/// 1. without `X-Xitekit: 1` it is `400` (D24); a body that is not a `generateRequest` is `400`
///    `{message}`, a message that never quotes the input; the framework answers `413` for an
///    oversized body;
/// 2. a `key` that breaks the key rule, or that the actor's `scope` does not reach, is `404`,
///    the same answer as an unknown record.
///
/// In a child form (D73) resolve `X-Xitekit-Parent` with [`resolve_parent_call`] first (`404` when
/// refused). Then the handler checks the form's save ability for the reached record (or,
/// without a key, authorizes against the form as D70 item 4 says, never the create ability
/// alone; a form that can only edit answers `404`), builds the form for this actor and record,
/// and answers `404` when
/// [`GenerateRequest::target`](xitekit_core::GenerateRequest::target) is `None` (`{name}` is
/// the field's name). It runs the
/// allowlisted generator over
/// [`values_for_generator`](xitekit_core::GenerateRequest::values_for_generator) (a `422`
/// keyed by the missing input when it lacks one: [`GenerateRequest::input`](xitekit_core::GenerateRequest::input) then
/// [`generate_invalid`], D146), adds a uniqueness suffix over the actor's scope only
/// ([`unique_value`](xitekit_core::unique_value)) and answers [`generate_answer`]. Generated
/// secrets come from a CSPRNG; never log the body or the answer, and throttle per actor.
///
/// # Errors
///
/// `400`, `404` and `413` as above; the scope's own error.
pub async fn generate_request<S>(
    request: &mut Request,
    scope: &S,
) -> laravel::Result<Generation<S::Record>>
where
    S: xitekit_core::Scope,
    S::Error: Into<laravel::Error>,
{
    let generate = read_validate(
        request,
        xitekit_core::GenerateRequest::read,
        "The generate request is invalid.",
    )
    .await?;
    let record = match &generate.key {
        Some(key) => Some(reach(scope, key).await?),
        None => None,
    };
    Ok(Generation { record, generate })
}

/// A generate call whose record the actor's scope reached ([`generate_request`]). Its `Debug`
/// shows the request without values (bodies are never logged, D81), and the record's own
/// `Debug`: do not log it when the record holds secrets.
#[derive(Debug, Clone)]
#[must_use]
pub struct Generation<R> {
    record: Option<xitekit_core::Reached<R>>,
    generate: xitekit_core::GenerateRequest,
}

impl<R> Generation<R> {
    /// The record the form edits; `None` for a form that creates.
    pub fn record(&self) -> Option<&xitekit_core::Reached<R>> {
        self.record.as_ref()
    }

    /// The request; its `key`, when there is one, is the reached record's.
    pub fn request(&self) -> &xitekit_core::GenerateRequest {
        &self.generate
    }
}

/// The `422` answer of a generate call that lacks its input (D146 item 1): exactly
/// `{errors}` under `input` with `Cache-Control: no-store`, from
/// [`GenerateRequest::input`](xitekit_core::GenerateRequest::input).
///
/// # Errors
///
/// A `500` when `errors` holds nothing under `input` or breaks the 422 body rules.
pub fn generate_invalid(
    input: &str,
    errors: &xitekit_core::ValidationError,
) -> laravel::Result<Response> {
    let answer = validate_answer(input, errors)?;
    if answer.status() != StatusCode::UNPROCESSABLE_ENTITY {
        return Err(laravel::abort_with(500, "Server Error"));
    }
    Ok(answer)
}

/// The `200` answer of a generate call (D81 item 3): `{value}` as bare JSON with
/// `Cache-Control: no-store`. `field` is the target
/// [`GenerateRequest::target`](xitekit_core::GenerateRequest::target) returned.
///
/// # Errors
///
/// A `500` (nothing is sent) when the value is longer than the field's `maxLength` or
/// [`MAX_GENERATED_VALUE`](xitekit_core::MAX_GENERATED_VALUE): the generator broke its field.
pub fn generate_answer(
    field: &xitekit_core::Field,
    value: impl Into<String>,
) -> laravel::Result<Response> {
    let answer = xitekit_core::GenerateResponse::for_field(field, value)
        .map_err(|_| laravel::abort_with(500, "Server Error"))?;
    // Exactly `no-store`, as the `access/generate-scope` case pins it.
    Ok(cache_control(
        (StatusCode::OK, Json(answer)).into_response(),
        "no-store",
    ))
}

/// The page `GET /_xk/notifications?page=` asks for (D156,
/// [`xitekit_core::notifications_page`]): `1` without `page`.
///
/// # Errors
///
/// A bare `400` for a `page` that is no decimal from 1 without leading zeros (`0`, `02`, `-1`,
/// `two`, empty) or a repeated one.
pub fn notifications_page(request: &Request) -> laravel::Result<u32> {
    xitekit_core::notifications_page(request.uri().query().unwrap_or_default())
        .ok_or_else(|| laravel::abort_with(400, "Bad Request"))
}

/// The answer of `GET /_xk/notifications` (§8.9, D75, D104): `page` as JSON with
/// `Cache-Control: no-store` (D75 item 4), so no cache keeps one actor's inbox or badges.
///
/// Build `page` from the actor's own notifications only (filter by owner in the query; a read
/// call for another actor's id answers the same `404` as an unknown one, the same bytes and
/// headers, D156), page by page ([`notifications_page`]; send `hasMore`, the `unreadCount` of
/// every own row and the badges on every page), and its badges from
/// counts inside the actor's scope, limited with
/// [`NotificationsPage::for_menu`](xitekit_core::NotificationsPage::for_menu).
///
/// # Errors
///
/// `500` when `page` does not serialize (badges not limited to the menu, a broken entry).
pub fn notifications_answer(page: &xitekit_core::NotificationsPage) -> laravel::Result<Response> {
    let body = serde_json::to_value(page).map_err(|error| {
        laravel::Error::msg(format!(
            "the notifications page does not serialize: {error}"
        ))
    })?;
    let mut response = cache_control((StatusCode::OK, Json(body)).into_response(), "no-store");
    // The poll is not the actor's activity (D244 item 5); a backstop for an app whose
    // IdleTimeout uses another protocol prefix.
    idle::mark_passive(&mut response);
    Ok(response)
}

pub(crate) fn cache_control(mut response: Response, value: &'static str) -> Response {
    response.headers_mut().insert(
        laravel::http::header::CACHE_CONTROL,
        laravel::http::HeaderValue::from_static(value),
    );
    response
}

pub(crate) fn no_store(response: Response) -> Response {
    cache_control(response, "no-store, private")
}

async fn read_validate<T>(
    request: &mut Request,
    read: fn(&[u8]) -> Result<T, xitekit_core::ValidateRefusal>,
    message: &'static str,
) -> laravel::Result<T> {
    if request.header(XITEKIT_HEADER).map(str::trim) != Some("1") {
        return Err(laravel::abort_with(400, "Bad Request"));
    }
    let invalid = || laravel::abort_with(400, message);
    request.load_input().await.map_err(|error| {
        if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
            error
        } else {
            invalid()
        }
    })?;
    let body = request.content().map(AsRef::as_ref).unwrap_or_default();
    match read(body) {
        Ok(live) => Ok(live),
        Err(xitekit_core::ValidateRefusal::UnknownRecord) => Err(not_found()),
        Err(_) => Err(invalid()),
    }
}

/// The body of `POST {endpoint}/reorder` of a table with `sortableRows` (D34,
/// `table.schema.json#/$defs/reorderRequest`), read in the order of D52:
///
/// 1. without `X-Xitekit: 1` it is `400` (D24; [`RequireXitekitHeader`] usually answers first);
/// 2. a body that is not a [`ReorderRequest`](xitekit_core::ReorderRequest) (not JSON, another
///    shape, an unknown `op`, `key` with `keys`, a key that is not a
///    `common.schema.json#/$defs/key`, an `order` with fewer than two, more than
///    [`MAX_REORDER_KEYS`](xitekit_core::MAX_REORDER_KEYS) or repeated keys, `1` and `"1"`
///    included) is `400` `{message}`, a message that never quotes the input;
/// 3. a `table` without `sortableRows: true`, or whose default sort is not its order column
///    ([`Table::order_column`](xitekit_core::Table::order_column), D93), has no reorder target,
///    so it is `404` for every actor.
///
/// 4. every key of [`ReorderRequest::keys`](xitekit_core::ReorderRequest::keys) through the
///    actor's `scope`, in one [`Scope::reach_many`](xitekit_core::Scope::reach_many) call: any
///    key outside it is `404` for the whole call, the same answer as an unknown key.
///
/// Nothing is moved here. The handler then checks the reorder ability (`403`), moves the
/// [`Reorder::rows`], and answers `204` without a body.
///
/// **Pass the table as declared for the resource.** Its `sortableRows` must not depend on the
/// actor's reorder ability, even when the page shows drag handles only to actors who may
/// reorder: an actor without the ability must get the handler's `403` (the `readonly` actor of
/// the spec's `access/reorder-policy`), not this helper's `404` (D52).
///
/// ```no_run
/// use laravel::http::StatusCode;
/// use laravel::prelude::*;
/// use xitekit_core::{NoRecords, Table};
///
/// async fn reorder(mut request: Request) -> laravel::Result<StatusCode> {
///     // As declared for the resource: `sortable_rows_by(..)` whatever the actor may do.
///     let table = Table::new("items").sort("position", ["position"]).sortable_rows_by("position");
///     let scope = NoRecords; // the actor's scope of the resource
///     let reorder = xitekit_laravel_rust::reorder_request(&mut request, &table, &scope).await?;
///     // 1. the reorder ability, else 403;
///     // 2. move reorder.rows() (`up` / `down`: swap with the neighbour; `order`: reassign the order
///     //    values the rows already hold, ascending, in the given order).
///     Ok(StatusCode::NO_CONTENT)
/// }
/// ```
///
/// The body is read from the bytes as sent, not from the request input, so input transforms
/// (the framework's `TrimStrings`) never change a string key: keys are compared exactly as sent
/// (D52).
///
/// # Errors
///
/// `400` without the header or for a body that is not a reorder request, `404` for a table
/// without an order column (D93) or a key outside the scope, the framework's `413` for an
/// oversized body, and the scope's own error.
pub async fn reorder_request<S>(
    request: &mut Request,
    table: &xitekit_core::Table,
    scope: &S,
) -> laravel::Result<Reorder<S::Record>>
where
    S: xitekit_core::Scope,
    S::Error: Into<laravel::Error>,
{
    if request.header(XITEKIT_HEADER).map(str::trim) != Some("1") {
        return Err(laravel::abort_with(400, "Bad Request"));
    }
    let invalid = || laravel::abort_with(400, "The reorder request is invalid.");
    // The framework's 413 (oversized) stays; a body it cannot read as its content type is a
    // body that is not a reorder request.
    request.load_input().await.map_err(|error| {
        if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
            error
        } else {
            invalid()
        }
    })?;
    let reorder: xitekit_core::ReorderRequest = request
        .content()
        .and_then(|bytes| serde_json::from_slice(bytes).ok())
        .ok_or_else(invalid)?;
    if table.order_column().is_none() {
        return Err(not_found());
    }
    let rows = reach_all(scope, reorder.keys()).await?;
    Ok(Reorder { reorder, rows })
}

/// A reorder whose every row the actor's scope reached ([`reorder_request`]).
#[derive(Debug, Clone)]
#[must_use]
pub struct Reorder<R> {
    reorder: xitekit_core::ReorderRequest,
    rows: Vec<xitekit_core::Reached<R>>,
}

impl<R> Reorder<R> {
    /// The move asked for; every key in it is one of [`rows`](Self::rows).
    pub fn request(&self) -> &xitekit_core::ReorderRequest {
        &self.reorder
    }

    /// The rows, in the order of [`ReorderRequest::keys`](xitekit_core::ReorderRequest::keys).
    pub fn rows(&self) -> &[xitekit_core::Reached<R>] {
        &self.rows
    }

    /// The rows, owned.
    pub fn into_rows(self) -> Vec<xitekit_core::Reached<R>> {
        self.rows
    }
}

/// Register the rendering of [`InvalidTableQuery`]: `422` with the validation-error body (spec
/// S9, Q7). [`table_query`] raises it for plain-JSON clients only (D48); the widget queries
/// raise it for every client, since a lazy widget is always a plain-JSON call.
pub fn table_query_errors(errors: &mut Errors) -> &mut Errors {
    errors.render(|error: &InvalidTableQuery, _request, _status| {
        Some((StatusCode::UNPROCESSABLE_ENTITY, Json(error.0.clone())).into_response())
    })
}

/// Register `419` for a missing or stale CSRF token (the spec's security model: session and
/// CSRF answer `401` and `419`, which a renderer hands to the app's session-expiry handling).
///
/// laravel-rust 0.7 answers its `TokenMismatch` with `403` and `X-CSRF-Error: token-mismatch`;
/// a `403` would read as a refused ability. This sets the status of that error type only: the
/// JSON `message` and the header stay, other `403`s are untouched; a later
/// `errors.status::<TokenMismatch>(..)` of the application wins. `PreventRequestForgery::origin_only`
/// still answers a plain `403`.
///
/// D230: it also registers a renderer, so a request with any `X-Inertia` header (such as the
/// sign-out) gets `{message}` instead of the framework's HTML error page, as every refused CSRF
/// step of the spec cases expects; the framework still adds its header. The message is the
/// framework's fixed English text, not for display. Renderers registered later run first, so an
/// application's own `errors.render::<TokenMismatch>` goes after this call to replace it.
pub fn csrf_errors(errors: &mut Errors) -> &mut Errors {
    errors
        .status::<laravel::http::middleware::TokenMismatch>(419)
        .render(
            |error: &laravel::http::middleware::TokenMismatch, request, status| {
                request.headers().contains_key("x-inertia").then(|| {
                    (
                        status,
                        Json(serde_json::json!({ "message": error.to_string() })),
                    )
                        .into_response()
                })
            },
        )
}

/// Input paths of the password inputs in a xitekit save body, never trimmed by [`trim_strings`].
///
/// The spec presets name their password inputs `password`, `password_confirmation` (the
/// confirmation of a `confirmation: true` input) and `current_password`; `currentPassword` is
/// the other spelling the spec's label rules accept. The renderer posts them under `values`.
pub const PASSWORD_VALUES: [&str; 5] = [
    "values.password",
    "values.password_confirmation",
    "values.current_password",
    "values.currentPassword",
    "values.currentPassword_confirmation",
];

/// The pairs of a saved view's `state` (D246): the view endpoints check them as sent, so a
/// value that ends in a NUL byte is refused, not trimmed into another value.
pub const VIEW_STATE_FIELDS: [&str; 1] = ["state.*"];

/// laravel-rust's `TrimStrings`, configured for xitekit forms: passwords posted inside `values`
/// are never trimmed ([`PASSWORD_VALUES`]), nor the fields of a channel authorization
/// ([`CHANNEL_AUTH_FIELDS`], D137), nor the pairs of a saved view ([`VIEW_STATE_FIELDS`]).
///
/// The global `TrimStrings` runs before route middleware and only spares the top-level
/// `password`, `password_confirmation` and `current_password`. A xitekit form posts
/// `{values: {password}}`, so with the default middleware `values.password` is trimmed before
/// [`FormValues`] moves it to the top level, and a password with leading or trailing spaces
/// silently changes. Replace the global middleware with this one:
///
/// ```no_run
/// use laravel::prelude::*;
///
/// Application::configure().with_middleware(|middleware, _| {
///     middleware.replace(xitekit_laravel_rust::trim_strings());
/// });
/// ```
///
/// **Password inputs with other names** (`Field::password("pin")`, `new_password`, ...) are
/// still trimmed by this one: use [`trim_strings_for`] with the application's forms instead.
#[must_use]
pub fn trim_strings() -> TrimStrings {
    trim_strings_except(std::iter::empty::<String>())
}

/// [`trim_strings`] that also leaves the password inputs of `forms` untrimmed, whatever their
/// names ([`Form::password_inputs`](xitekit_core::Form::password_inputs): every
/// `inputType: password` field and the `_confirmation` input of one with `confirmation: true`),
/// posted inside `values` or at the top level. Pass every form of the application that has a
/// password input:
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_core::{Field, Form};
///
/// let pin_form = Form::new("pin", "/_xk/form/pin").field(Field::password("pin").confirmation());
/// Application::configure().with_middleware(move |middleware, _| {
///     middleware.replace(xitekit_laravel_rust::trim_strings_for(&[&pin_form]));
/// });
/// ```
///
/// [`trim_strings`] alone spares only the spec presets' names ([`PASSWORD_VALUES`]), so a
/// `Field::password("pin")` would be trimmed.
pub fn trim_strings_for(forms: &[&xitekit_core::Form]) -> TrimStrings {
    trim_strings_except(
        forms
            .iter()
            .flat_map(|form| form.password_inputs())
            .flat_map(|name| [format!("values.{name}"), name]),
    )
}

/// [`trim_strings`] that also leaves `fields` (dot-notation input paths, such as
/// `values.pin`) untrimmed. [`trim_strings_for`] builds the list from the forms.
pub fn trim_strings_except<I, S>(fields: I) -> TrimStrings
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    TrimStrings::except(
        PASSWORD_VALUES
            .into_iter()
            .chain(CHANNEL_AUTH_FIELDS)
            .chain(VIEW_STATE_FIELDS)
            .map(str::to_owned)
            .chain(fields.into_iter().map(Into::into)),
    )
}

/// Route middleware for the submit endpoint of a page-mode form (every `auth.*` and
/// `profile.*` preset, and any `mode: page` form): submits answer as spec D20 and D22 require.
///
/// A failed submit:
///
/// - An Inertia visit (`X-Inertia`) gets `303 See Other` with `Location` set to the page that
///   shows the form (`page`, never the endpoint and never the `Referer`), and the errors are
///   flashed for the next visit, where they arrive in `props.errors` with one message per key
///   (D23: several messages of a key are joined with a space, and they always go to the
///   default error bag, so `props.errors` is `{key: message}`). No input is flashed, so no
///   password comes back (there is no old-input prop either).
/// - Any other request gets `422` with `validation-error.schema.json` (lists per key).
///
/// A successful submit is a redirect from the handler (`Redirect::to(..)`):
///
/// - An Inertia visit gets it as `303 See Other` (a `301`, `302`, `307` or `308` is changed;
///   D22: an Inertia submit is never answered `302`).
/// - Any other request (a JSON client, which sends `X-Xitekit: 1`) gets `200` with
///   `auth.schema.json#/$defs/response`, `{"redirect": target}`, never a redirect (D22). The
///   cookies of the redirect (session, remember me) are kept.
/// - The target must be same-origin (a `localHref`, or this request's origin followed by
///   one) and not the endpoint itself (unless the form's page is that same path, as for a
///   `POST /login` from `/login`); any other redirect becomes a `500`, so an off-site target
///   never reaches the client.
/// - An empty `200` to an Inertia submit (which the Inertia layer would turn into a `302` to
///   the `Referer`) becomes `303 See Other` to the form's page.
/// - Inertia's `409` redirects (`inertia::location`, a redirect with a fragment) are checked the
///   same way: an `X-Inertia-Location` or `X-Inertia-Redirect` target that fails becomes a `500`.
///
/// **Install it as the outermost middleware of the route that can redirect**, after
/// [`FormValues`] and before guards such as `RedirectIfAuthenticated` and `Authenticate`. It
/// only rewrites the redirects that pass through it: a guard in front of it answers on its own,
/// so a signed-in user submitting a stale login form would get the framework's `302` with an
/// absolute `Location`. Behind it, that redirect is `303 /dashboard` or
/// `{"redirect": "/dashboard"}`, and a guest's redirect to log in is `303 /login`.
///
/// A page form without a preset answers with `form.schema.json#/$defs/saveResponse`, not
/// `{"redirect"}`: name its save status with [`PageForm::saves`], so a redirect from the
/// handler becomes `{"status": .., "redirect": target}` for a JSON client, or return
/// [`save_answer`] (the whole `saveResponse`, with `message` and `model`). A row or global
/// command route whose handler only redirects is built with [`PageForm::command`], so a JSON
/// client gets `buttonResponse` instead; a command that sends toasts returns [`command_answer`].
/// Leave Inertia's
/// `all_errors` off, so `props.errors` keeps one string per key.
///
/// It needs [`page_form_errors`] registered with the error handler, which does the rendering:
///
/// ```no_run
/// use laravel::auth::RedirectIfAuthenticated;
/// use laravel::prelude::*;
/// use xitekit_laravel_rust::{FormValues, PageForm};
///
/// Application::configure()
///     .with_errors(|errors, _| {
///         xitekit_laravel_rust::page_form_errors(errors);
///     })
///     .with_routing(|routing, _| {
///         routing.web(|route| {
///             route
///                 .middleware(FormValues)
///                 .middleware(PageForm::new("/login"))
///                 .middleware(RedirectIfAuthenticated)
///                 .group(|route| {
///                     route.post(xitekit_core::auth::LOGIN, show_login_submit);
///                 });
///         });
///     });
/// # async fn show_login_submit() {}
/// ```
#[derive(Clone)]
pub struct PageForm {
    page: LocalHref,
    resolve: Option<Resolve>,
    throttle: Throttle,
    json: JsonAnswer,
}

/// The body a JSON client gets when the handler behind [`PageForm`] redirects.
#[derive(Clone, Copy, Debug)]
enum JsonAnswer {
    /// `auth.schema.json#/$defs/response`, `{"redirect"}` (auth and profile presets).
    Auth,
    /// `form.schema.json#/$defs/saveResponse`, `{"status", "redirect"}` ([`PageForm::saves`]).
    Save(xitekit_core::SaveStatus),
    /// `command.schema.json#/$defs/buttonResponse`, `{"redirect"}` ([`PageForm::command`]).
    Command,
}

type Resolve = Arc<dyn Fn(&Request) -> Option<String> + Send + Sync>;

/// Where a throttled Inertia submit shows its message: the error key and the text for the
/// number of seconds to wait.
#[derive(Clone)]
struct Throttle {
    field: String,
    message: Arc<dyn Fn(u64) -> String + Send + Sync>,
}

impl Default for Throttle {
    fn default() -> Self {
        Self {
            field: THROTTLE_FIELD.to_owned(),
            message: Arc::new(throttle_message),
        }
    }
}

/// The error key of a throttled Inertia submit unless [`PageForm::on_throttle`] names another:
/// `email`, the field the auth presets log in with (laravel-rust's `Auth::attempt` reports a
/// failed login there too). D27 fixes it for `auth.*` presets only; on `profile.*` and other
/// forms the server picks the key, and a form without an `email` field (such as
/// `profile.password`) should name one of its own fields with [`PageForm::on_throttle`].
pub const THROTTLE_FIELD: &str = "email";

/// The body of a `429` to a JSON client (`common.schema.json#/$defs/errorBody`), laravel-rust's
/// own text for `TooManyAttempts`.
pub const THROTTLE_BODY: &str = "Too Many Attempts.";

/// The default message of a throttled Inertia submit.
#[must_use]
pub fn throttle_message(seconds: u64) -> String {
    xitekit_core::lang::choice(
        seconds,
        "Too many attempts. Please try again in :count second.",
        "Too many attempts. Please try again in :count seconds.",
        &[],
    )
}

impl std::fmt::Debug for PageForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageForm")
            .field("page", &self.page)
            .field("resolve", &self.resolve.is_some())
            .field("throttle_field", &self.throttle.field)
            .field("json", &self.json)
            .finish()
    }
}

impl PageForm {
    /// The form is shown at `page`, a same-origin path such as `/login`.
    ///
    /// # Panics
    ///
    /// When `page` is not a same-origin target (`common.schema.json#/$defs/localHref`). It is
    /// part of the route configuration, so this is a programming error.
    #[track_caller]
    pub fn new(page: impl Into<String>) -> Self {
        let page = page.into();
        if let Err(error) = check_local_href(&page) {
            panic!("PageForm: {error}");
        }
        Self {
            page: LocalHref::new(page),
            resolve: None,
            throttle: Throttle::default(),
            json: JsonAnswer::Auth,
        }
    }

    /// The form has no preset (`mode: page`, a model or a plain form): a redirect from the
    /// handler answers a JSON client with `saveResponse` `{"status": status, "redirect":
    /// target}` instead of the `{"redirect"}` of the auth presets (D22). An Inertia visit still
    /// gets the `303`. Return [`save_answer`] to send a `message` or the saved `model` too.
    ///
    /// ```
    /// use xitekit_core::SaveStatus;
    /// use xitekit_laravel_rust::PageForm;
    ///
    /// let form = PageForm::new("/admin/items/new").saves(SaveStatus::Created);
    /// assert_eq!(form.page(), "/admin/items/new");
    /// ```
    ///
    /// It replaces [`PageForm::command`]'s answer when both are set.
    #[must_use]
    pub fn saves(mut self, status: xitekit_core::SaveStatus) -> Self {
        self.json = JsonAnswer::Save(status);
        self
    }

    /// The route is a row or global command (`POST {endpoint}/buttons/{name}`, §6a) whose
    /// handler only redirects: a JSON client gets `buttonResponse` `{"redirect": target}`
    /// (`command.schema.json#/$defs/buttonResponse`, the body [`command_answer`] sends) instead
    /// of the `{"redirect"}` of the auth presets, and an Inertia visit gets the `303`. `back` is
    /// the page that shows the table; a failed command (a `422`) goes back there like any page
    /// form, and a redirect to the command endpoint itself is refused unless it is `back`.
    ///
    /// The target follows the same rules as every redirect behind `PageForm`: a same-origin
    /// `localHref` (or this origin followed by one), anything else is a `500` for both clients,
    /// never forwarded. Data flashed with the redirect (`Redirect::with`) stays in the session
    /// for a JSON client too, so a handler that sends a toast returns [`command_answer`]
    /// (`notify` in the body, [`Answer::flash`] for a visit) instead.
    ///
    /// ```
    /// use xitekit_laravel_rust::PageForm;
    ///
    /// let archive = PageForm::command("/admin/items");
    /// assert_eq!(archive.page(), "/admin/items");
    /// ```
    ///
    /// # Panics
    ///
    /// When `back` is not a same-origin target.
    #[track_caller]
    pub fn command(back: impl Into<String>) -> Self {
        Self {
            json: JsonAnswer::Command,
            ..Self::new(back)
        }
    }

    /// Where a throttled Inertia submit shows its message (see [`page_form_errors`]): under
    /// `field` (default [`THROTTLE_FIELD`], `email`), with the text `message` builds from the
    /// seconds to wait (default [`throttle_message`]).
    ///
    /// The key follows spec D27:
    ///
    /// - on `auth.*` presets it is `email`, the default; keep it;
    /// - on `profile.*` presets and every other form the server chooses a field path. The
    ///   default `email` is only right when the form shows an `email` field: `profile.password`
    ///   has none, so name a field it does show (`current_password`), or accept that the message
    ///   goes to the form-level alert;
    /// - a key that no rendered field shows (no field of that name, its `<name>_confirmation`
    ///   input or a path below it) is listed in the form's error alert, never dropped. There is
    ///   no reserved form-level key.
    ///
    /// Never put the submitted input in the message: it receives only the seconds to wait. The
    /// answers do not change with the key: `303` back for an Inertia visit, `429` with
    /// `Retry-After` and `{message}` for any other client (D26).
    ///
    /// ```
    /// use xitekit_laravel_rust::PageForm;
    ///
    /// // `auth.login`: the default key, `email`, with the application's own text.
    /// let login = PageForm::new("/login")
    ///     .on_throttle("email", |seconds| format!("Too many attempts. Try again in {seconds} s."));
    /// // `profile.password` has no `email` field: show the message under one it has.
    /// let password = PageForm::new("/profile/password")
    ///     .on_throttle("current_password", xitekit_laravel_rust::throttle_message);
    /// # let _ = (login, password);
    /// ```
    ///
    /// # Panics
    ///
    /// When `field` is not a dotted field path ([`xitekit_core::is_path`]).
    #[track_caller]
    #[must_use]
    pub fn on_throttle(
        mut self,
        field: impl Into<String>,
        message: impl Fn(u64) -> String + Send + Sync + 'static,
    ) -> Self {
        let field = field.into();
        assert!(
            xitekit_core::is_path(&field),
            "PageForm::on_throttle: `{}` is not a field path",
            field.escape_debug()
        );
        self.throttle = Throttle {
            field,
            message: Arc::new(message),
        };
        self
    }

    /// A form whose page depends on the submitted input, such as `/reset-password/{token}`.
    /// `resolve` runs on the failed request (its input is the flattened `values`); build the
    /// path with [`xitekit_core::path_segment`] for each part. When it returns `None` or a
    /// target that is not same-origin, the answer goes to `fallback`.
    ///
    /// # Panics
    ///
    /// When `fallback` is not a same-origin target.
    #[track_caller]
    pub fn resolve(
        fallback: impl Into<String>,
        resolve: impl Fn(&Request) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            resolve: Some(Arc::new(resolve)),
            ..Self::new(fallback)
        }
    }

    /// The page that shows the form (the fallback for [`resolve`](Self::resolve)).
    #[must_use]
    pub fn page(&self) -> &str {
        self.page.as_str()
    }

    fn page_for(&self, request: &Request) -> LocalHref {
        self.resolve
            .as_ref()
            .and_then(|resolve| resolve(request))
            .and_then(|page| LocalHref::parse(page).ok())
            .unwrap_or_else(|| self.page.clone())
    }
}

/// The page a failed submit of the current request goes back to, and where a throttled one
/// shows its message; set by [`PageForm`].
#[derive(Clone)]
pub(crate) struct PageFormPage {
    pub(crate) page: LocalHref,
    throttle: Throttle,
}

impl Middleware for PageForm {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        let page = if self.resolve.is_some() {
            // The resolver reads the input; a body that can't be read falls back to `page`,
            // and the handler reports the body error itself.
            match request.load_input().await {
                Ok(()) => self.page_for(&request),
                Err(_) => self.page.clone(),
            }
        } else {
            self.page.clone()
        };
        request.extensions_mut().insert(PageFormPage {
            page: page.clone(),
            throttle: self.throttle.clone(),
        });
        let submit = Submit {
            // As the Inertia layer reads it: present, whatever the value.
            inertia: request.headers().contains_key("x-inertia"),
            origin: request.origin(),
            endpoint: request.path().to_owned(),
            page,
            json: self.json,
        };
        let response = next.run(request).await;
        Ok(submit.answer(response))
    }
}

/// A submit to a page-form endpoint, for [`Submit::answer`].
struct Submit {
    inertia: bool,
    origin: String,
    endpoint: String,
    page: LocalHref,
    json: JsonAnswer,
}

impl Submit {
    /// D22: a redirect from a page-form endpoint is a `303` for an Inertia visit and
    /// `{"redirect": target}` for any other client. An off-site target is refused, and so is
    /// the endpoint itself unless it is the page that shows the form (a form page that posts
    /// to its own path, `POST /login`, answers a failed submit with that page).
    fn answer(&self, response: Response) -> Response {
        let status = response.status();
        if status == StatusCode::CONFLICT {
            return self.answer_conflict(response);
        }
        // The Inertia layer turns an empty `200` to an Inertia visit into a `302` to the
        // `Referer`, after this middleware ran and unchecked: the submit goes back to the form's
        // page instead, a checked local target.
        if self.inertia
            && status == StatusCode::OK
            && http_body::Body::size_hint(response.body()).exact() == Some(0)
            && !::inertia::axum::is_render(&response)
        {
            return self.back_to_page(response);
        }
        // Inertia treats a `201` with `Location` as a redirect too, and turns one with a
        // fragment into a `409` after this middleware ran: its target is checked here.
        if self.inertia
            && status == StatusCode::CREATED
            && response
                .headers()
                .contains_key(laravel::http::header::LOCATION)
        {
            let location = response.headers().get(laravel::http::header::LOCATION);
            if self.target(location).is_none() {
                let body = serde_json::json!({ "message": "Server Error" });
                return (StatusCode::INTERNAL_SERVER_ERROR, Json(body)).into_response();
            }
            return response;
        }
        if !matches!(status.as_u16(), 301..=303 | 307 | 308) {
            return response;
        }
        let target = self.target(response.headers().get(laravel::http::header::LOCATION));
        answer_page_form(response, self.inertia, target, self.json)
    }

    /// Inertia answers a redirect it cannot follow in place (`inertia::location`, a redirect
    /// with a fragment) with `409` and the target in `X-Inertia-Location` or
    /// `X-Inertia-Redirect`. That target passes the same check as a `Location` (D22), so an
    /// off-site or self target never reaches the client, whichever way the redirect was made.
    fn answer_conflict(&self, response: Response) -> Response {
        let headers = response.headers();
        let targets = [INERTIA_LOCATION, INERTIA_REDIRECT].map(|name| headers.get_all(name));
        if targets.iter().all(|values| values.iter().next().is_none()) {
            return response;
        }
        let checked = targets.iter().all(|values| {
            values
                .iter()
                .all(|value| self.target(Some(value)).is_some())
        });
        if checked {
            return response;
        }
        let body = serde_json::json!({ "message": "Server Error" });
        (StatusCode::INTERNAL_SERVER_ERROR, Json(body)).into_response()
    }

    /// `303 See Other` to the form's page, in place: headers (cookies) and extensions (the
    /// flash) stay, except those that describe a body, ask the client to wait or name another
    /// target.
    fn back_to_page(&self, mut response: Response) -> Response {
        use laravel::http::header::{
            CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, LOCATION, RETRY_AFTER,
        };
        *response.status_mut() = StatusCode::SEE_OTHER;
        let headers = response.headers_mut();
        for name in [CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, RETRY_AFTER] {
            headers.remove(name);
        }
        headers.remove(INERTIA_LOCATION);
        headers.remove(INERTIA_REDIRECT);
        match self.page.as_str().parse() {
            Ok(location) => {
                headers.insert(LOCATION, location);
                response
            }
            Err(_) => {
                let body = serde_json::json!({ "message": "Server Error" });
                (StatusCode::INTERNAL_SERVER_ERROR, Json(body)).into_response()
            }
        }
    }

    /// The local target of a redirect header: same-origin, and not the endpoint itself unless
    /// it is the page that shows the form.
    fn target(&self, value: Option<&laravel::http::HeaderValue>) -> Option<LocalHref> {
        value
            .and_then(|location| location.to_str().ok())
            .and_then(|location| {
                LocalHref::parse(location)
                    .ok()
                    .or_else(|| same_origin_target(location, &self.origin))
            })
            .filter(|target| {
                let path_end = target.find(['?', '#']).unwrap_or(target.len());
                target[..path_end] != self.endpoint || *target == self.page
            })
    }
}

const INERTIA_LOCATION: &str = "x-inertia-location";
const INERTIA_REDIRECT: &str = "x-inertia-redirect";

fn answer_page_form(
    response: Response,
    inertia: bool,
    target: Option<LocalHref>,
    json: JsonAnswer,
) -> Response {
    use laravel::http::header::{CONTENT_LENGTH, CONTENT_TYPE, LOCATION};

    let Some(target) = target else {
        let body = serde_json::json!({ "message": "Server Error" });
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(body)).into_response();
    };
    if inertia {
        let mut response = response;
        *response.status_mut() = StatusCode::SEE_OTHER;
        if let Ok(location) = target.as_str().parse() {
            response.headers_mut().insert(LOCATION, location);
        }
        // On a redirect, `Retry-After` asks the client to wait before following it; the
        // framework adds it to every answer to a throttled request, the 303 back included.
        response
            .headers_mut()
            .remove(laravel::http::header::RETRY_AFTER);
        return response;
    }
    let mut answer = match json {
        JsonAnswer::Save(status) => {
            Json(xitekit_core::SaveResponse::new(status).redirect(target)).into_response()
        }
        JsonAnswer::Command => {
            Json(xitekit_core::CommandResponse::new().redirect(target)).into_response()
        }
        JsonAnswer::Auth => {
            Json(xitekit_core::auth::AuthResponse::redirect(target)).into_response()
        }
    };
    for (name, value) in response.headers() {
        if name != LOCATION && name != CONTENT_TYPE && name != CONTENT_LENGTH {
            answer.headers_mut().append(name.clone(), value.clone());
        }
    }
    answer
}

/// Register the D20 rendering of failed page-form submits with the error handler (see
/// [`PageForm`]). Requests to other routes keep the framework's rendering.
///
/// A submit over a rate limit (laravel-rust's `TooManyAttempts`, from
/// `rate_limit::attempt(..)??` / `check(..)??` in the handler or a `Throttle` middleware behind
/// `PageForm`) is a failed submit too (`docs/laravel-rust-gaps.md`, gap 5):
///
/// - an Inertia visit gets `303 See Other` to the form's page, and the next visit carries the
///   message in `props.errors`, one string under one key (D26, D27): [`THROTTLE_FIELD`]
///   (`email`; see [`PageForm::on_throttle`]), like any other failed submit (D20, D23), without
///   `Retry-After` (which would delay following the redirect);
/// - any other request gets `429 Too Many Requests` with `Retry-After` (seconds) and the
///   framework's `X-RateLimit-*` headers, and the body `{"message": "Too Many Attempts."}`
///   (`common.schema.json#/$defs/errorBody`, D26).
///
/// Nothing of the input is echoed or flashed.
pub fn page_form_errors(errors: &mut Errors) -> &mut Errors {
    errors
        .render(|error: &InvalidInput, request, status| {
            let PageFormPage { page, .. } = request.extension::<PageFormPage>()?;
            Some(render_page_form_error(error, request, status, page))
        })
        .render(|error: &TooManyAttempts, request, _status| {
            let page_form = request.extension::<PageFormPage>()?;
            Some(render_throttled(error, request, page_form))
        })
}

/// A throttled page-form submit: 303 back with the message for an Inertia visit, 429 with
/// `Retry-After` for any other client.
fn render_throttled(
    error: &TooManyAttempts,
    request: &Request,
    page_form: &PageFormPage,
) -> Response {
    let seconds = retry_after_seconds(error);
    if request.headers().contains_key("x-inertia") {
        let throttle = &page_form.throttle;
        let errors = InvalidInput::new()
            .for_form("default")
            .with(throttle.field.as_str(), (throttle.message)(seconds));
        return Redirect::to(page_form.page.as_str())
            .status(StatusCode::SEE_OTHER)
            .with_errors(errors)
            .into_response();
    }
    too_many_attempts(seconds)
}

/// Register the D50 rendering of rate limits on plain-JSON calls (`X-Xitekit: 1`: lazy widgets,
/// options, actions, reorder, selection, reveal, form loads): laravel-rust's `TooManyAttempts`
/// (a `Throttle` middleware or `rate_limit::attempt(..)??` in the handler) becomes
/// `429 Too Many Requests` with `Retry-After` (whole seconds, at least 1) and
/// `{"message": "Too Many Attempts."}` (`common.schema.json#/$defs/errorBody`), whatever the
/// request's `Accept`. Submits behind [`PageForm`] keep [`page_form_errors`]; Inertia visits and
/// document requests keep the framework's answer.
pub fn json_call_errors(errors: &mut Errors) -> &mut Errors {
    errors.render(|error: &TooManyAttempts, request, _status| {
        if Client::of(request) != Client::Json || request.extension::<PageFormPage>().is_some() {
            return None;
        }
        Some(too_many_attempts(retry_after_seconds(error)))
    })
}

/// Whole seconds of a rate limit's wait, rounded up and at least one, as laravel-rust's
/// `Retry-After`.
pub(crate) fn retry_after_seconds(error: &TooManyAttempts) -> u64 {
    let wait = std::time::Duration::from(error.retry_after());
    u64::try_from(wait.as_millis().div_ceil(1_000))
        .unwrap_or(u64::MAX)
        .max(1)
}

pub(crate) fn too_many_attempts(seconds: u64) -> Response {
    let body = xitekit_core::ErrorBody::new(crate::tr(THROTTLE_BODY));
    let mut response = (StatusCode::TOO_MANY_REQUESTS, Json(body)).into_response();
    response
        .headers_mut()
        .insert(laravel::http::header::RETRY_AFTER, seconds.into());
    response
}

fn render_page_form_error(
    error: &InvalidInput,
    request: &Request,
    status: StatusCode,
    page: &LocalHref,
) -> Response {
    if request.headers().contains_key("x-inertia") {
        // 303 for every method, so the browser follows with a GET (D20). Only the errors are
        // flashed: never the input, so no password is echoed. One message per key (D23), in
        // the default bag, so `props.errors` is `{key: message}`.
        let mut joined = InvalidInput::new().for_form("default");
        for (key, messages) in error.errors() {
            joined.add(key.as_str(), xitekit_core::join_messages(messages));
        }
        return Redirect::to(page.as_str())
            .status(StatusCode::SEE_OTHER)
            .with_errors(joined)
            .into_response();
    }
    let status = if status.is_client_error() {
        status
    } else {
        StatusCode::UNPROCESSABLE_ENTITY
    };
    let body = serde_json::json!({ "message": error.to_string(), "errors": error });
    (status, Json(body)).into_response()
}

/// The session key under which laravel-rust's `Authenticate` remembers the page a guest asked
/// for (Laravel's `url.intended`; `laravel-rust-http-0.7.0/src/auth/mod.rs:205`).
pub(crate) const INTENDED: &str = "url.intended";

/// Where to send a user after an auth step: the page they asked for before being sent to log
/// in, or else `fallback`. Use it instead of `Redirect::intended`:
///
/// ```no_run
/// # fn login(request: &laravel::http::Request) -> laravel::http::Redirect {
/// let target = xitekit_laravel_rust::intended_page(request, "/dashboard");
/// laravel::http::Redirect::to(target.as_str())
/// # }
/// ```
///
/// `Redirect::intended` sends back what laravel-rust remembered, `Request::full_url()`: an
/// absolute URL whose origin comes from the `Host` (or forwarded) headers of that earlier
/// request, and whose path is not checked. Redirects after an auth step are same-origin
/// `localHref`s (`common.schema.json#/$defs/localHref`), so this function pulls (reads and
/// forgets) the remembered URL, keeps it only when its origin is this request's origin, and
/// returns the rest when it is a `localHref`. Anything else, and a request without a session,
/// gives `fallback`.
///
/// # Panics
///
/// When `fallback` is not a same-origin target; it is part of the application, so this is a
/// programming error.
#[track_caller]
pub fn intended_page(request: &Request, fallback: &str) -> LocalHref {
    let fallback = match LocalHref::parse(fallback) {
        Ok(fallback) => fallback,
        Err(error) => panic!("intended_page: {error}"),
    };
    request
        .session()
        .ok()
        .and_then(|session| session.pull::<String>(INTENDED))
        .and_then(|url| same_origin_target(&url, &request.origin()))
        .unwrap_or(fallback)
}

/// The `localHref` part of `url` when it is `origin` followed by a same-origin target.
fn same_origin_target(url: &str, origin: &str) -> Option<LocalHref> {
    let rest = url.strip_prefix(origin)?;
    if !rest.starts_with('/') {
        return None;
    }
    LocalHref::parse(rest).ok()
}

/// The header every plain-JSON call under `/_xk/` carries: `X-Xitekit: 1` (spec D24).
pub const XITEKIT_HEADER: &str = "x-xitekit";

/// Plain-JSON calls under `/_xk/` need `X-Xitekit: 1` (spec D24: table data, options,
/// selection, actions, reorder, reveal, form load, resolve, validate, JSON saves, lazy widgets,
/// palette, notifications, uploads): a request without it gets `400` with
/// `{"message": "Bad Request"}`, so a plain navigation or a cross-site link never reaches a
/// handler. Inertia visits (`X-Inertia`, e.g. the submit of a preset form) are let through:
/// they carry a custom header of their own.
///
/// On a guarded path, a call that carries the header ([`Client::Json`]) is a plain-JSON client
/// whatever its `Accept` (D50, D105): when `Accept` does not prefer JSON it is replaced with
/// `application/json` before the handler runs, so the framework answers it as JSON throughout:
/// a refusal the handler raises (`abort_with(403, ..)`) is `{"message": ..}`, an
/// unauthenticated call `401` (not a redirect to the login page), invalid input `422` (not a
/// redirect back), never an HTML error page. (laravel-rust renders the router's own `404` for
/// an unknown URL from the request as sent, so that answer keeps the framework's choice.) Handlers under the prefix see
/// that `Accept`, so content negotiation there always picks JSON. Paths outside the prefix (a
/// page's own table-data call) keep the framework's `Accept` handling: send `Accept:
/// application/json` from such clients, as the renderer does.
///
/// The spec wants that answer *before routing* and before any access check, the same for every
/// actor and every URL, so it reveals nothing. Install it as **global** middleware with the
/// `/_xk/` prefix, so it runs before the router and an unknown URL gets the same `400` as a
/// real one (as route middleware it would only run on URLs that exist, and an unknown one
/// would get `404`, which tells them apart):
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_laravel_rust::RequireXitekitHeader;
///
/// Application::configure().with_middleware(|middleware, _| {
///     middleware.append(RequireXitekitHeader::under("/_xk/"));
/// });
/// ```
///
/// The prefix is compared with the request path as sent, byte for byte, the way laravel-rust's
/// router matches it, so `/_xk/dashboard/...` in any form the router would route is covered.
/// [`RequireXitekitHeader::default`] checks every request it sees, for use as route middleware
/// in front of a single route (put it first, before `Authenticate`).
#[derive(Debug, Clone, Default)]
pub struct RequireXitekitHeader {
    prefix: Option<String>,
}

impl RequireXitekitHeader {
    /// Check every request whose path is `prefix` or lies under it (`/_xk/dashboard/` covers
    /// `/_xk/dashboard` and `/_xk/dashboard/a/widgets/b`), and let others through.
    ///
    /// # Panics
    ///
    /// When `prefix` is not an endpoint path ([`xitekit_core::is_endpoint`], with or without a
    /// trailing `/`); it is part of the configuration, so this is a programming error.
    #[track_caller]
    #[must_use]
    pub fn under(prefix: impl Into<String>) -> Self {
        let prefix = prefix.into();
        let base = prefix.strip_suffix('/').unwrap_or(&prefix);
        assert!(
            xitekit_core::is_endpoint(base),
            "RequireXitekitHeader::under: `{}` is not an endpoint path",
            prefix.escape_debug()
        );
        Self {
            prefix: Some(base.to_owned()),
        }
    }

    /// Whether a request to `path` must carry the header.
    #[must_use]
    pub fn guards(&self, path: &str) -> bool {
        self.prefix.as_deref().is_none_or(|base| {
            path.strip_prefix(base)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
    }
}

impl Middleware for RequireXitekitHeader {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        if !self.guards(request.path()) {
            return Ok(next.run(request).await);
        }
        if request.header("x-inertia").is_none()
            && request.header(XITEKIT_HEADER).map(str::trim) != Some("1")
        {
            let body = serde_json::json!({ "message": "Bad Request" });
            return Ok(cache_control(
                (StatusCode::BAD_REQUEST, Json(body)).into_response(),
                "no-store",
            ));
        }
        if Client::of(&request) == Client::Json && !request.wants_json() {
            request.headers_mut().insert(
                laravel::http::header::ACCEPT,
                laravel::http::HeaderValue::from_static("application/json"),
            );
        }
        Ok(next.run(request).await)
    }
}

/// Drops the `X-Inertia-Error-Bag` request header (D51): a xitekit page never uses a named
/// error bag, and the Inertia middleware would otherwise nest `errors` under the name a client
/// asks for, which `page.schema.json#/$defs/errors` does not allow. Append it in front of the
/// Inertia middleware in the web group.
#[derive(Debug, Clone, Copy, Default)]
pub struct IgnoreErrorBag;

impl Middleware for IgnoreErrorBag {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        if request.header("x-inertia-error-bag").is_none() {
            return Ok(next.run(request).await);
        }
        let mut request = request.into_http();
        request.headers_mut().remove("x-inertia-error-bag");
        Ok(next.run(Request::from_http(request)).await)
    }
}

/// laravel-rust's name for the Inertia prop that carries the document head
/// (`HeadConfig::inertia_prop`, `"head"` unless renamed).
pub const FRAMEWORK_HEAD_PROP: &str = "head";

/// Whether `page` is a page object of `Xitekit` or of the D127 error page `XitekitError`.
fn is_xitekit_component(page: &Value) -> bool {
    matches!(
        page.get("component").and_then(Value::as_str),
        Some(xitekit_core::XITEKIT_COMPONENT | xitekit_core::XITEKIT_ERROR_COMPONENT)
    )
}

/// Middleware that keeps laravel-rust's `head` prop off xitekit pages, so they follow
/// `page.schema.json`, whose `props` are closed (`docs/laravel-rust-gaps.md`, gap 8).
///
/// laravel-rust 0.7 shares the document head (the `<title>` tags) as the lazy Inertia prop
/// `head` on every full visit, and on a partial reload that asks for it. It can be renamed but
/// not switched off. This middleware removes that prop from the page object of every page
/// whose component is `Xitekit` ([`xitekit_core::XITEKIT_COMPONENT`]) or the error page
/// `XitekitError` (D127):
///
/// - in the JSON of an Inertia visit (`X-Inertia: true`), and
/// - in the page data `<script data-page=".." type="application/json">` of the HTML document of
///   a first visit, when it is rendered on the client (no SSR gateway).
///
/// With an SSR gateway configured, laravel-rust hands the page to the gateway before this
/// middleware runs: the SSR renderer receives `head`, and the gateway's body is not the
/// `<script data-page>` form this middleware rewrites, so a server-rendered first visit can
/// still carry `head` (`docs/laravel-rust-gaps.md`, gap 8). Inertia JSON is covered either way.
///
/// The name also leaves `sharedProps`. Nothing else changes: the other props, the other fields
/// of the page, headers, status and cookies stay as they were, and pages of other components
/// keep their `head`. The `<head>` of the HTML document keeps the title: laravel-rust renders
/// it from the head itself, not from the prop. What the prop did on client-side visits (update
/// the title) is the xitekit renderer's job.
///
/// It must see the rendered page, so put it **in front of** the Inertia middleware, in the
/// `web` group:
///
/// ```no_run
/// # struct HandleInertiaRequests;
/// # impl laravel::inertia::Middleware for HandleInertiaRequests {}
/// use laravel::inertia;
/// use laravel::prelude::*;
/// use xitekit_laravel_rust::DropHeadProp;
///
/// Application::configure().with_middleware(|middleware, _| {
///     middleware.web(|web| {
///         web.append(DropHeadProp::default());
///         web.append(inertia::middleware(HandleInertiaRequests));
///     });
/// });
/// ```
///
/// With the head prop renamed (`HeadConfig::inertia_prop`), use [`DropHeadProp::named`]. A
/// compressed body (`Content-Encoding`) is left alone, so keep compression outside it.
#[derive(Debug, Clone)]
pub struct DropHeadProp {
    name: String,
}

impl Default for DropHeadProp {
    fn default() -> Self {
        Self {
            name: FRAMEWORK_HEAD_PROP.to_owned(),
        }
    }
}

impl DropHeadProp {
    /// Drop the head prop under the name it was given with `HeadConfig::inertia_prop`.
    ///
    /// # Panics
    ///
    /// When `name` is empty or one of the page's own props (`schema`, `data`, `xk`, `errors`).
    #[track_caller]
    #[must_use]
    pub fn named(name: impl Into<String>) -> Self {
        let name = name.into();
        assert!(
            !name.is_empty() && !["schema", "data", "xk", "errors"].contains(&name.as_str()),
            "DropHeadProp::named: `{}` is not the framework's head prop",
            name.escape_debug()
        );
        Self { name }
    }

    /// The page object without the head prop, when `page` is a xitekit page that has it.
    fn without_head(&self, page: &mut Value) -> bool {
        if !is_xitekit_component(page) {
            return false;
        }
        let removed = page
            .get_mut("props")
            .and_then(Value::as_object_mut)
            .and_then(|props| props.remove(&self.name))
            .is_some();
        let unlisted = page
            .get_mut("sharedProps")
            .and_then(Value::as_array_mut)
            .is_some_and(|shared| {
                let before = shared.len();
                shared.retain(|key| key.as_str() != Some(self.name.as_str()));
                shared.len() != before
            });
        removed || unlisted
    }

    /// The JSON page of an Inertia visit, rewritten; `None` when it stays as it is.
    #[cfg(test)]
    fn rewrite_json(&self, body: &[u8]) -> Option<Vec<u8>> {
        match edit_json(body, &|page| self.edit(page)) {
            Edited::Changed(body) => Some(body),
            _ => None,
        }
    }

    /// The HTML document of a first visit with its page data rewritten; `None` when it stays as
    /// it is.
    #[cfg(test)]
    fn rewrite_html(&self, body: &[u8]) -> Option<Vec<u8>> {
        match edit_html(body, &|page| self.edit(page)) {
            Edited::Changed(body) => Some(body),
            _ => None,
        }
    }

    fn edit(&self, page: &mut Value) -> Edit {
        if self.without_head(page) {
            Edit::Changed
        } else {
            Edit::Keep
        }
    }
}

impl Middleware for DropHeadProp {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let response = next.run(request).await;
        edit_page(response, |page| self.edit(page)).await
    }
}

/// What a page middleware does with the page object it found in a response.
enum Edit {
    /// Send it as it was.
    Keep,
    /// Send the edited page object.
    Changed,
    /// Answer `404` instead.
    Refuse,
}

/// The outcome of an [`Edit`] on a response body.
enum Edited {
    Keep,
    Changed(Vec<u8>),
    Refuse,
}

/// The JSON page of an Inertia visit, edited.
fn edit_json(body: &[u8], edit: &dyn Fn(&mut Value) -> Edit) -> Edited {
    let Ok(mut page) = serde_json::from_slice::<Value>(body) else {
        return Edited::Keep;
    };
    match edit(&mut page) {
        Edit::Keep => Edited::Keep,
        Edit::Refuse => Edited::Refuse,
        Edit::Changed => serde_json::to_vec(&page).map_or(Edited::Refuse, Edited::Changed),
    }
}

/// The HTML document of a first visit, with its page data `<script data-page=".."
/// type="application/json">` edited in place.
fn edit_html(body: &[u8], edit: &dyn Fn(&mut Value) -> Edit) -> Edited {
    let Some((html, tag_end, end)) = std::str::from_utf8(body)
        .ok()
        .and_then(|html| page_data(html).map(|(tag_end, end)| (html, tag_end, end)))
    else {
        return Edited::Keep;
    };
    let Ok(mut page) = serde_json::from_str::<Value>(&html[tag_end..end]) else {
        return Edited::Keep;
    };
    match edit(&mut page) {
        Edit::Keep => Edited::Keep,
        Edit::Refuse => Edited::Refuse,
        Edit::Changed => {
            let Ok(json) = serde_json::to_string(&page) else {
                return Edited::Refuse;
            };
            let mut rewritten = String::with_capacity(html.len());
            rewritten.push_str(&html[..tag_end]);
            push_html_safe(&mut rewritten, &json);
            rewritten.push_str(&html[end..]);
            Edited::Changed(rewritten.into_bytes())
        }
    }
}

/// Where the page data `<script data-page=".." type="application/json">` of a first visit's
/// HTML document is: the end of its opening tag and the start of `</script>`.
fn page_data(html: &str) -> Option<(usize, usize)> {
    const OPEN: &str = "<script data-page=\"";
    const CLOSE: &str = "</script>";

    let start = html.find(OPEN)?;
    let tag_end = start + html[start..].find('>')? + 1;
    if !html[start..tag_end].contains("type=\"application/json\"") {
        return None;
    }
    let end = tag_end + html[tag_end..].find(CLOSE)?;
    Some((tag_end, end))
}

/// What carries the page object of `headers`' response: the JSON of an Inertia visit, the HTML
/// document of a first visit (which Inertia marks `Vary: X-Inertia`), or nothing. A compressed
/// body counts as nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PageBody {
    Json,
    Html,
}

fn page_body(headers: &laravel::http::HeaderMap) -> Option<PageBody> {
    if headers.contains_key(laravel::http::header::CONTENT_ENCODING) {
        return None;
    }
    inertia_body(headers)
}

/// What carries the page object of `headers`' response, compressed or not.
fn inertia_body(headers: &laravel::http::HeaderMap) -> Option<PageBody> {
    use laravel::http::header::{CONTENT_TYPE, VARY};

    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    if header(XITEKIT_INERTIA_HEADER) == "true"
        && header(CONTENT_TYPE.as_str()).starts_with("application/json")
    {
        return Some(PageBody::Json);
    }
    let html = header(CONTENT_TYPE.as_str()).starts_with("text/html")
        && headers.get_all(VARY).iter().any(|vary| {
            vary.to_str()
                .is_ok_and(|vary| vary.to_ascii_lowercase().contains("x-inertia"))
        });
    html.then_some(PageBody::Html)
}

/// `response` with `edit` applied to its page object: the JSON of an Inertia visit, or the page
/// data of the HTML document of a first visit rendered on the client. Any other response, and a
/// compressed one, passes unchanged. [`Edit::Refuse`] answers `404` ([`not_found`]).
async fn edit_page(
    response: Response,
    edit: impl Fn(&mut Value) -> Edit,
) -> laravel::Result<Response> {
    use laravel::http::header::CONTENT_LENGTH;

    let Some(kind) = page_body(response.headers()) else {
        return Ok(response);
    };
    let json = kind == PageBody::Json;

    let (mut parts, body) = response.into_http().into_parts();
    let Ok(bytes) = laravel::axum::body::to_bytes(body, usize::MAX).await else {
        let body = serde_json::json!({ "message": "Server Error" });
        return Ok((StatusCode::INTERNAL_SERVER_ERROR, Json(body)).into_response());
    };
    let edited = if json {
        edit_json(&bytes, &edit)
    } else {
        edit_html(&bytes, &edit)
    };
    let body = match edited {
        Edited::Refuse => return Err(not_found()),
        Edited::Changed(rewritten) => {
            if parts.headers.contains_key(CONTENT_LENGTH) {
                parts.headers.insert(CONTENT_LENGTH, rewritten.len().into());
            }
            laravel::axum::body::Body::from(rewritten)
        }
        Edited::Keep => laravel::axum::body::Body::from(bytes),
    };
    Ok(Response::from_http(
        laravel::axum::http::Response::from_parts(parts, body),
    ))
}

/// The page `url` for laravel-rust's Inertia middleware: the request's path and query
/// (`url`, what inertia-laravel-rust sends by default) with what `localHref` refuses but
/// percent-encoding can fix encoded ([`xitekit_core::encode_local_href`]).
///
/// `page.schema.json` makes the page `url` a same-origin `localHref`, but the router matches,
/// and inertia-laravel-rust copies, the path and query as sent. Browsers send a backslash in a
/// query raw (`/admin/items?search=C:\x`), and a client can send `[ ] " { } | ^` and the
/// backtick, or non-ASCII bytes, in the path. This encodes them. A path that no encoding makes a
/// `localHref` (a `.` or `..` segment, an empty segment, `%2e` / `%2f` / `%5c`, a backslash)
/// comes back as it is: [`CheckPageUrl`] refuses such a page. Install the resolver with
/// [`local_page_urls`].
#[must_use]
pub fn page_url(url: &str) -> String {
    xitekit_core::encode_local_href(url)
}

/// `config` with [`page_url`] as its page `url` resolver, for
/// `inertia::Middleware::configure` (`docs/laravel-rust-gaps.md`, gap 12):
///
/// ```no_run
/// use laravel::inertia;
///
/// struct HandleInertiaRequests;
///
/// impl inertia::Middleware for HandleInertiaRequests {
///     fn configure(&self, config: inertia::Config) -> inertia::Config {
///         xitekit_laravel_rust::local_page_urls(config)
///     }
/// }
/// ```
///
/// It replaces a resolver set before; to keep one, call [`page_url`] on its result instead.
#[must_use]
pub fn local_page_urls(config: inertia::Config) -> inertia::Config {
    config.resolve_url_using(|request| page_url(request.url()))
}

/// Middleware that answers `404` instead of a xitekit page whose `url` is not a same-origin
/// `localHref` (`common.schema.json#/$defs/localHref`), so no page that breaks
/// `page.schema.json` that way is sent (`docs/laravel-rust-gaps.md`, gap 12).
///
/// [`page_url`] ([`local_page_urls`]) encodes what can be encoded. What remains are request
/// paths that no encoding makes a `localHref`: a `.` or `..` segment, an empty segment, `%2e`,
/// `%2f` or `%5c`, a backslash, or a target longer than 2048 characters. The router may still
/// route them (`/reset-password/{token}` matches `/reset-password/..`), so this middleware
/// checks the final `url` of every page whose component is `Xitekit`
/// ([`xitekit_core::XITEKIT_COMPONENT`]) or `XitekitError` (D127), and answers with
/// [`not_found`] when it fails:
///
/// - in the JSON of an Inertia visit, and
/// - in the page data of the HTML document of a first visit rendered on the client.
///
/// Like [`DropHeadProp`] it does not see a page rendered by an SSR gateway, so with SSR the
/// first visit of such a path still carries its `url`; Inertia JSON is covered either way.
/// Pages of other components pass. Put it in front of the Inertia middleware, in the `web`
/// group:
///
/// ```no_run
/// # struct HandleInertiaRequests;
/// # impl laravel::inertia::Middleware for HandleInertiaRequests {}
/// use laravel::inertia;
/// use laravel::prelude::*;
/// use xitekit_laravel_rust::{CheckPageUrl, DropHeadProp};
///
/// Application::configure().with_middleware(|middleware, _| {
///     middleware.web(|web| {
///         web.append(CheckPageUrl);
///         web.append(DropHeadProp::default());
///         web.append(inertia::middleware(HandleInertiaRequests));
///     });
/// });
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct CheckPageUrl;

impl CheckPageUrl {
    fn edit(page: &mut Value) -> Edit {
        if !is_xitekit_component(page) {
            return Edit::Keep;
        }
        match page.get("url").and_then(Value::as_str) {
            Some(url) if check_local_href(url).is_ok() => Edit::Keep,
            _ => Edit::Refuse,
        }
    }
}

impl Middleware for CheckPageUrl {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let response = next.run(request).await;
        edit_page(response, Self::edit).await
    }
}

/// The response header that marks the JSON page of an Inertia visit.
const XITEKIT_INERTIA_HEADER: &str = "x-inertia";

/// `json` escaped as Inertia escapes page data for a `<script>` element: `/`, `<`, `>`, `&`,
/// U+2028 and U+2029, so no string in it can end the element
/// (`inertia-laravel-rust-0.1.1/src/json.rs`, `html_safe_json`).
fn push_html_safe(out: &mut String, json: &str) {
    for c in json.chars() {
        match c {
            '/' => out.push_str("\\/"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c => out.push(c),
        }
    }
}

/// Route middleware that accepts the xitekit save body (`form.schema.json#/$defs/saveRequest`).
///
/// The renderer posts `{values: {email, password, ..}, updatedAt?, locked?}`. This middleware
/// moves the keys of `values` to the top level before the handler and its extractors read the
/// input, so `Valid<Login>` sees `email` and `password` and its errors use the field names the
/// form declared (spec 422 keys, §5, Q7). A key in `values` replaces a
/// top-level key with the same name. The lock of the save (`updatedAt`, `version`, `locked`)
/// is kept aside under [`SAVE_LOCK_KEY`] first, where [`save_lock`] reads it, so a field of the
/// same name cannot replace it. Bodies without a `values` object pass through unchanged.
///
/// Input transforms run in the order their middleware ran, so the global `TrimStrings` has
/// already trimmed `values.*` by the time this one moves the keys: install [`trim_strings`]
/// instead of the default, or passwords lose their leading and trailing whitespace.
#[derive(Debug, Clone, Copy, Default)]
pub struct FormValues;

impl Middleware for FormValues {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        request.transform_input(flatten_values);
        Ok(next.run(request).await)
    }
}

/// Where [`FormValues`] keeps the lock of a save (`updatedAt`, `version`, `locked`) before it
/// moves the values up, for [`save_lock`].
pub const SAVE_LOCK_KEY: &str = "_xk_lock";

fn flatten_values(input: &mut serde_json::Map<String, Value>) {
    if !matches!(input.get("values"), Some(Value::Object(_))) {
        return;
    }
    let lock: serde_json::Map<String, Value> = ["updatedAt", "version", "locked"]
        .into_iter()
        .filter_map(|key| input.get(key).map(|value| (key.to_owned(), value.clone())))
        .collect();
    input.insert(SAVE_LOCK_KEY.to_owned(), Value::Object(lock));
    if let Some(Value::Object(values)) = input.remove("values") {
        input.extend(values);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn chart_answers_are_never_cached_or_refused() {
        use std::time::Duration;
        use xitekit_core::{ChartData, ChartKind, ChartWidgetResponse};

        let answer = ChartWidgetResponse::new(
            ChartKind::Bar,
            ChartData::categories(["a"]).values("s", "S", [1]),
        );
        // D167: per-actor figures at a shared URL are never cached, whatever the refresh.
        for refresh in [Duration::from_millis(15_500), Duration::ZERO] {
            let answer = chart_answer(&answer, refresh).unwrap();
            assert_eq!(answer.headers()["cache-control"], "no-store");
            assert!(answer.headers().get("vary").is_none());
        }
        let stat = stat_answer(
            &xitekit_core::StatContent::number(3),
            Duration::from_secs(30),
        )
        .unwrap();
        assert_eq!(stat.headers()["cache-control"], "no-store");
        // An answer that does not fit its widget is never sent.
        let pie = ChartWidgetResponse::new(
            ChartKind::Pie,
            ChartData::categories(["a"]).values("s", "S", [-1]),
        );
        assert!(chart_answer(&pie, Duration::from_secs(60)).is_err());
    }

    #[test]
    fn list_and_progress_answers_are_checked_and_never_cached() {
        use std::time::Duration;
        use xitekit_core::{ListItem, ListWidgetResponse, ProgressReading};

        struct Nobody;
        impl xitekit_core::Permissions for Nobody {
            fn allows(&self, _: &str) -> bool {
                false
            }
        }
        let rows = || {
            ListWidgetResponse::new([
                ListItem::new("Order A-1042"),
                ListItem::new("Margin").can("finance.view"),
            ])
        };
        // An unresolved row gate is never sent; a resolved hidden row is absent (D119 item 4).
        assert!(list_answer(&rows(), Duration::ZERO).is_err());
        let list = list_answer(&rows().authorize(&Nobody), Duration::from_secs(30)).unwrap();
        assert_eq!(list.headers()["cache-control"], "no-store");
        let body = serde_json::to_value(rows().authorize(&Nobody)).unwrap();
        assert_eq!(body, json!({"items": [{"label": "Order A-1042"}]}));
        let bar = progress_answer(&ProgressReading::new(3, 5), Duration::ZERO).unwrap();
        assert_eq!(bar.headers()["cache-control"], "no-store");
        assert!(progress_answer(&ProgressReading::new(6, 5), Duration::ZERO).is_err());
    }

    #[test]
    fn values_move_to_the_top_level() {
        let mut input = json!({"values": {"email": "a@example.test", "remember": true}, "locked": {"token": "x"}});
        flatten_values(input.as_object_mut().unwrap());
        assert_eq!(
            input,
            json!({"email": "a@example.test", "remember": true, "locked": {"token": "x"},
                   SAVE_LOCK_KEY: {"locked": {"token": "x"}}})
        );

        let mut shadowed = json!({"values": {"version": "mine"}, "version": "r1"});
        flatten_values(shadowed.as_object_mut().unwrap());
        assert_eq!(
            shadowed,
            json!({"version": "mine", SAVE_LOCK_KEY: {"version": "r1"}})
        );

        let mut plain = json!({"email": "a@example.test", "values": "x"});
        flatten_values(plain.as_object_mut().unwrap());
        assert_eq!(plain, json!({"email": "a@example.test", "values": "x"}));
    }

    #[test]
    fn only_same_origin_local_targets_are_intended() {
        let origin = "https://app.example.test";
        let ok = |url: &str| same_origin_target(url, origin).map(|t| t.as_str().to_owned());
        assert_eq!(
            ok("https://app.example.test/profile?tab=2#a").as_deref(),
            Some("/profile?tab=2#a")
        );
        assert_eq!(ok("https://app.example.test/").as_deref(), Some("/"));
        for hostile in [
            "https://evil.example.test/profile",
            "http://app.example.test/profile",
            "https://app.example.test.evil.test/profile",
            "https://app.example.test@evil.test/profile",
            "https://app.example.test:8443/profile",
            "https://app.example.test//evil.test/x",
            "https://app.example.test/\\evil.test",
            "https://app.example.test/a/%2e%2e/admin",
            "https://app.example.test/a/../admin",
            "https://app.example.test/a%2fb",
            "https://app.example.test/a b",
            "https://app.example.test",
            "/profile",
            "",
        ] {
            assert_eq!(ok(hostile), None, "{hostile}");
        }
    }

    #[test]
    fn the_header_guard_covers_its_prefix_only() {
        let guard = RequireXitekitHeader::under("/_xk/dashboard/");
        for path in [
            "/_xk/dashboard",
            "/_xk/dashboard/",
            "/_xk/dashboard/dashboard/widgets/top-items",
            "/_xk/dashboard/nope",
            "/_xk/dashboard//x",
        ] {
            assert!(guard.guards(path), "{path}");
        }
        for path in ["/_xk/dashboards", "/_xk/table/x", "/dashboard", "/", ""] {
            assert!(!guard.guards(path), "{path}");
        }
        assert!(RequireXitekitHeader::under("/_xk/dashboard").guards("/_xk/dashboard/x"));
        assert!(RequireXitekitHeader::default().guards("/anything"));
        for bad in ["_xk/", "/_xk/../x/", "//evil/", "/a b/", ""] {
            assert!(
                std::panic::catch_unwind(|| RequireXitekitHeader::under(bad)).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn the_head_prop_leaves_xitekit_pages_only() {
        let drop = DropHeadProp::default();
        let page = json!({"component": "Xitekit", "props": {"schema": {}, "head": ["<title>"]},
                          "url": "/x", "version": "", "sharedProps": ["xk", "head"]});
        let rewritten: Value =
            serde_json::from_slice(&drop.rewrite_json(page.to_string().as_bytes()).unwrap())
                .unwrap();
        assert_eq!(rewritten["props"], json!({"schema": {}}));
        assert_eq!(rewritten["sharedProps"], json!(["xk"]));

        // Left alone: another component, no head, not JSON.
        let other = json!({"component": "Other", "props": {"head": []}});
        assert!(drop.rewrite_json(other.to_string().as_bytes()).is_none());
        let bare = json!({"component": "Xitekit", "props": {"schema": {}}});
        assert!(drop.rewrite_json(bare.to_string().as_bytes()).is_none());
        assert!(drop.rewrite_json(b"").is_none());
        assert!(drop.rewrite_json(b"{\"component\":").is_none());

        // A renamed head prop.
        let renamed = json!({"component": "Xitekit", "props": {"meta": [], "head": 1}});
        let rewritten: Value = serde_json::from_slice(
            &DropHeadProp::named("meta")
                .rewrite_json(renamed.to_string().as_bytes())
                .unwrap(),
        )
        .unwrap();
        assert_eq!(rewritten["props"], json!({"head": 1}));
        for bad in ["", "schema", "data", "xk", "errors"] {
            assert!(
                std::panic::catch_unwind(|| DropHeadProp::named(bad)).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn the_page_data_of_a_document_is_rewritten_in_place() {
        let drop = DropHeadProp::default();
        let html = concat!(
            "<html><head><title>t</title></head><body>",
            r#"<script data-page="app" type="application/json">"#,
            r#"{"component":"Xitekit","props":{"schema":{"t":"\u003c\/script\u003e\u0026\u2028"},"head":["\u003ctitle\u003e"]},"url":"\/x","version":""}"#,
            r#"</script><div id="app"></div></body></html>"#
        );
        let rewritten = String::from_utf8(drop.rewrite_html(html.as_bytes()).unwrap()).unwrap();
        assert_eq!(
            rewritten,
            concat!(
                "<html><head><title>t</title></head><body>",
                r#"<script data-page="app" type="application/json">"#,
                r#"{"component":"Xitekit","props":{"schema":{"t":"\u003c\/script\u003e\u0026\u2028"}},"url":"\/x","version":""}"#,
                r#"</script><div id="app"></div></body></html>"#
            )
        );

        // Left alone: no page data, another type, broken JSON, another component.
        for html in [
            "<html><body>plain</body></html>",
            r#"<script data-page="app" type="text/plain">{"component":"Xitekit","props":{"head":[]}}</script>"#,
            r#"<script data-page="app" type="application/json">{"component":"Xitekit","#,
            r#"<script data-page="app" type="application/json">{"component":"Other","props":{"head":[]}}</script>"#,
        ] {
            assert!(drop.rewrite_html(html.as_bytes()).is_none(), "{html}");
        }
        assert!(drop.rewrite_html(&[0xff, 0xfe]).is_none());
    }

    /// Round 5 S1: a xitekit page whose `url` is not a `localHref` is refused, in Inertia JSON
    /// and in a first visit's page data; other components and valid urls pass unchanged.
    #[test]
    fn xitekit_pages_with_a_non_local_url_are_refused() {
        let check = |page: Value| {
            let json = edit_json(page.to_string().as_bytes(), &CheckPageUrl::edit);
            let html = format!(
                r#"<script data-page="app" type="application/json">{}</script>"#,
                page.to_string().replace('/', "\\/")
            );
            let html = edit_html(html.as_bytes(), &CheckPageUrl::edit);
            match (json, html) {
                (Edited::Keep, Edited::Keep) => "keep",
                (Edited::Refuse, Edited::Refuse) => "refuse",
                _ => "differs",
            }
        };
        let page = |component: &str, url: Value| json!({"component": component, "props": {}, "url": url, "version": ""});
        for url in ["/login?x=a%5Cb", "/", "/reset-password/a%5Bb%5D", "/x?{y}"] {
            assert_eq!(check(page("Xitekit", json!(url))), "keep", "{url}");
        }
        for url in [
            json!("/login?x=a\\b"),
            json!("/reset-password/.."),
            json!("/reset-password/%2e%2e"),
            json!("/reset-password/a%2Fb"),
            json!("/reset-password/a\\b"),
            json!("/reset-password/a[b]"),
            json!("//evil.example/x"),
            json!("https://evil.example/x"),
            json!(""),
            json!(7),
            Value::Null,
        ] {
            assert_eq!(check(page("Xitekit", url.clone())), "refuse", "{url}");
            assert_eq!(check(page("Other", url.clone())), "keep", "{url}");
        }
        let mut no_url = page("Xitekit", Value::Null);
        no_url.as_object_mut().unwrap().remove("url");
        assert_eq!(check(no_url), "refuse");
    }

    #[test]
    fn page_url_encodes_what_it_can() {
        assert_eq!(page_url("/items?search=C:\\x"), "/items?search=C:%5Cx");
        assert_eq!(page_url("/reset-password/a[b]"), "/reset-password/a%5Bb%5D");
        assert_eq!(page_url("/reset-password/.."), "/reset-password/..");
        assert_eq!(page_url("/a/b?c=d"), "/a/b?c=d");
    }

    #[test]
    fn shared_props_use_the_xk_key() {
        let props = share(&SharedProps::guest("en"));
        assert_eq!(props.keys().collect::<Vec<_>>(), ["xk"]);
    }
}

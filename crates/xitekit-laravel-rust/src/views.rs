//! D246: saved views, `GET`/`POST {endpoint}/views` and `GET`/`PUT`/`DELETE
//! {endpoint}/views/{id}`.
//!
//! A view is personal: it belongs to one actor, in one tenant, on one table, and every call
//! looks it up by all four with its id. Anything else (an unknown id, a deleted view, a
//! colleague's, another tenant's, the actor's own on another table) is the same bare `404`.
//!
//! [`views_answer`] runs one call: `400` without `X-Xitekit: 1`, a bare `404` when the table
//! declares no `views`, then the store. A save keeps only the pairs the actor may use now
//! ([`Table::reduce_view_state`]) and lists the rest in `meta.ignored`, so a hidden column's
//! name never reaches the store; every answer reduces the stored state again, so pairs an
//! access change made invalid are left out. Writes need the CSRF token: route the endpoints
//! under the application's web middleware, which answers `419` before the handler runs.
//!
//! The store is a [`ViewStore`]: [`DbViews`] on the table [`schema::migrate`] creates, or the
//! application's own.
//!
//! ```no_run
//! use laravel::prelude::*;
//! use xitekit_core::Table;
//! use xitekit_laravel_rust::views::{DbViews, ViewOwner, views_answer};
//!
//! async fn views(mut request: Request, id: Option<String>) -> laravel::Result<Response> {
//!     let table = Table::new("items"); // as authorized for the actor, after its own ability
//!     let owner = ViewOwner::new("App\\Models\\User", "1").tenant("10");
//!     views_answer(&mut request, &table, &owner, &DbViews, id.as_deref()).await
//! }
//! ```

use std::future::Future;

use laravel::db;
use laravel::http::{IntoResponse, Json, Method, Request, Response, StatusCode};
use xitekit_core::{
    Table, TableView, TableViewList, VIEW_NAME_TAKEN_MESSAGE, ValidationError, ViewRefusal,
    ViewSaveRequest, ViewSaveResponse, ViewState, ViewUpdateRequest, is_view_id,
};

use crate::{XITEKIT_HEADER, bare_refusal, cache_control};

/// Who keeps a view: the user (model name and id) and the tenant they work in, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ViewOwner {
    /// The user's model name.
    pub user_type: String,
    /// The user's id.
    pub user_id: String,
    /// The tenant the user works in; `None` for an application without tenants.
    pub tenant: Option<String>,
}

impl ViewOwner {
    /// The user `user_type` / `user_id`, without a tenant.
    #[must_use]
    pub fn new(user_type: impl Into<String>, user_id: impl Into<String>) -> Self {
        Self {
            user_type: user_type.into(),
            user_id: user_id.into(),
            tenant: None,
        }
    }

    /// The tenant the user works in now.
    #[must_use]
    pub fn tenant(mut self, tenant: impl Into<String>) -> Self {
        self.tenant = Some(tenant.into());
        self
    }

    fn tenant_key(&self) -> &str {
        self.tenant.as_deref().unwrap_or_default()
    }
}

/// A view as stored: its state is what the save kept, before any later access change.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct StoredView {
    /// The opaque id (`^[A-Za-z0-9_-]{16,64}$`).
    pub id: String,
    /// The name, trimmed.
    pub name: String,
    /// The owner's default view of the table.
    pub default: bool,
    /// The stored pairs.
    pub state: ViewState,
}

impl StoredView {
    /// A stored view.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        default: bool,
        state: ViewState,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            default,
            state,
        }
    }

    fn answer(&self, table: &Table) -> TableView {
        TableView::reduced(table, &self.id, &self.name, self.default, &self.state)
    }
}

/// Why a store refused a write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ViewConflict {
    /// The owner already keeps a view of this name on the table.
    NameTaken,
    /// The owner already keeps the most views of the table.
    Limit,
}

/// A change to a stored view: a field left `None` keeps its value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ViewChange {
    /// The new name, trimmed.
    pub name: Option<String>,
    /// The new state, already reduced for the actor.
    pub state: Option<ViewState>,
    /// Set or clear the default mark.
    pub default: Option<bool>,
}

/// Where views are kept. Every method takes the owner and the table key, and finds a view only
/// by all of them with its id: a store never answers a view of another owner, tenant or table.
pub trait ViewStore: Send + Sync {
    /// The owner's views of `table`, oldest first.
    fn list(
        &self,
        owner: &ViewOwner,
        table: &str,
    ) -> impl Future<Output = laravel::Result<Vec<StoredView>>> + Send;

    /// The owner's view `id` of `table`, or `None`.
    fn find(
        &self,
        owner: &ViewOwner,
        table: &str,
        id: &str,
    ) -> impl Future<Output = laravel::Result<Option<StoredView>>> + Send;

    /// Stores `view` (its id freshly issued) unless the owner already keeps `max` views of the
    /// table or one of the same name. A default view clears the mark on the previous one.
    fn create(
        &self,
        owner: &ViewOwner,
        table: &str,
        view: &StoredView,
        max: u8,
    ) -> impl Future<Output = laravel::Result<Result<(), ViewConflict>>> + Send;

    /// Applies `change` to the owner's view `id` of `table`: `Ok(None)` when there is none, a
    /// conflict when another of the owner's views has the new name. Setting the default mark
    /// clears it on the previous default view.
    fn update(
        &self,
        owner: &ViewOwner,
        table: &str,
        id: &str,
        change: &ViewChange,
    ) -> impl Future<Output = laravel::Result<Result<Option<StoredView>, ViewConflict>>> + Send;

    /// Deletes the owner's view `id` of `table`; `false` when there is none.
    fn delete(
        &self,
        owner: &ViewOwner,
        table: &str,
        id: &str,
    ) -> impl Future<Output = laravel::Result<bool>> + Send;
}

/// The owner's default view of `table` as `store` keeps it, for
/// [`TableViews::default_state`](xitekit_core::TableViews::default_state).
///
/// # Errors
///
/// The store's error.
pub async fn default_view_state<S: ViewStore>(
    store: &S,
    owner: &ViewOwner,
    table: &str,
) -> laravel::Result<ViewState> {
    Ok(store
        .list(owner, table)
        .await?
        .into_iter()
        .find(|view| view.default)
        .map(|view| view.state)
        .unwrap_or_default())
}

/// A new opaque view id: 128 random bits as 32 hex digits.
///
/// # Errors
///
/// When the operating system gives no random bytes.
pub fn new_view_id() -> laravel::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| laravel::Error::msg("no random bytes"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn no_store(response: Response) -> Response {
    cache_control(response, "no-store")
}

fn json(status: StatusCode, body: impl serde::Serialize) -> Response {
    no_store((status, Json(body)).into_response())
}

fn invalid(error: ValidationError) -> Response {
    json(StatusCode::UNPROCESSABLE_ENTITY, error)
}

fn conflict(conflict: ViewConflict, table: &Table) -> Response {
    let message = match conflict {
        ViewConflict::NameTaken => crate::tr(VIEW_NAME_TAKEN_MESSAGE),
        ViewConflict::Limit => table
            .views
            .as_ref()
            .map(xitekit_core::TableViews::limit_message)
            .unwrap_or_default(),
    };
    invalid(ValidationError::new().error("name", message))
}

fn refusal(refusal: &ViewRefusal) -> Response {
    match refusal.validation_error() {
        Some(error) => invalid(error),
        None => bare_refusal(StatusCode::BAD_REQUEST),
    }
}

/// One call of the views endpoints of `table` (as authorized for the actor, after the table's
/// own ability): `id` is the path's `{id}`, `None` for `{endpoint}/views`.
///
/// # Errors
///
/// The store's error, or a body the request cannot read (`400`, `413`). Every refusal of
/// D246 is an `Ok` answer with `Cache-Control: no-store`: `400` without the header or for a
/// body of the wrong shape, a bare `404` without `views` or for any id the owner does not keep
/// on this table, `405` for another method, `422` for a name, a state or the limit.
pub async fn views_answer<S: ViewStore>(
    request: &mut Request,
    table: &Table,
    owner: &ViewOwner,
    store: &S,
    id: Option<&str>,
) -> laravel::Result<Response> {
    if request.header(XITEKIT_HEADER).map(str::trim) != Some("1") {
        return Ok(bare_refusal(StatusCode::BAD_REQUEST));
    }
    let Some(views) = table.views.as_ref() else {
        return Ok(bare_refusal(StatusCode::NOT_FOUND));
    };
    let method = request.method().clone();
    let Some(id) = id else {
        return match method {
            Method::GET => {
                let items = store.list(owner, &table.id).await?;
                let list =
                    TableViewList::new(items.iter().map(|view| view.answer(table)).collect());
                Ok(json(StatusCode::OK, list))
            }
            Method::POST => {
                let body = match crate::protocol::json_body(request, "Bad Request").await {
                    Ok(body) => body,
                    Err(error) => return Ok(bare_refusal(unreadable(&error))),
                };
                let save = match ViewSaveRequest::read(&body) {
                    Ok(save) => save,
                    Err(error) => return Ok(refusal(&error)),
                };
                let reduced = table.reduce_view_state(&save.state);
                let view = StoredView::new(
                    new_view_id()?,
                    save.name,
                    save.default.unwrap_or(false),
                    reduced.kept,
                );
                match store.create(owner, &table.id, &view, views.limit()).await? {
                    Ok(()) => Ok(json(
                        StatusCode::CREATED,
                        ViewSaveResponse::new(view.answer(table), reduced.ignored),
                    )),
                    Err(error) => Ok(conflict(error, table)),
                }
            }
            _ => Ok(bare_refusal(StatusCode::METHOD_NOT_ALLOWED)),
        };
    };
    if !is_view_id(id) {
        return Ok(bare_refusal(StatusCode::NOT_FOUND));
    }
    match method {
        Method::GET => Ok(match store.find(owner, &table.id, id).await? {
            Some(view) => json(StatusCode::OK, view.answer(table)),
            None => bare_refusal(StatusCode::NOT_FOUND),
        }),
        Method::PUT => {
            // A foreign id is the same 404 whatever the body holds.
            if store.find(owner, &table.id, id).await?.is_none() {
                return Ok(bare_refusal(StatusCode::NOT_FOUND));
            }
            let body = match crate::protocol::json_body(request, "Bad Request").await {
                Ok(body) => body,
                Err(error) => return Ok(bare_refusal(unreadable(&error))),
            };
            let update = match ViewUpdateRequest::read(&body) {
                Ok(update) => update,
                Err(error) => return Ok(refusal(&error)),
            };
            let reduced = update
                .state
                .as_deref()
                .map(|state| table.reduce_view_state(state));
            let change = ViewChange {
                name: update.name,
                state: reduced.as_ref().map(|reduced| reduced.kept.clone()),
                default: update.default,
            };
            match store.update(owner, &table.id, id, &change).await? {
                Ok(Some(view)) => Ok(json(
                    StatusCode::OK,
                    ViewSaveResponse::new(
                        view.answer(table),
                        reduced.map(|reduced| reduced.ignored).unwrap_or_default(),
                    ),
                )),
                Ok(None) => Ok(bare_refusal(StatusCode::NOT_FOUND)),
                Err(error) => Ok(conflict(error, table)),
            }
        }
        Method::DELETE => Ok(if store.delete(owner, &table.id, id).await? {
            bare_refusal_free(StatusCode::NO_CONTENT)
        } else {
            bare_refusal(StatusCode::NOT_FOUND)
        }),
        _ => Ok(bare_refusal(StatusCode::METHOD_NOT_ALLOWED)),
    }
}

fn bare_refusal_free(status: StatusCode) -> Response {
    no_store(status.into_response())
}

/// The views of [`schema::VIEWS`] through laravel-rust's database.
#[derive(Debug, Clone, Copy, Default)]
pub struct DbViews;

#[derive(db::FromRow)]
struct ViewRow {
    view_id: String,
    name: String,
    is_default: bool,
    state: String,
}

impl ViewRow {
    fn stored(self) -> laravel::Result<StoredView> {
        let state: ViewState = serde_json::from_str(&self.state)
            .map_err(|_| laravel::Error::msg("a stored view state is not a list of pairs"))?;
        Ok(StoredView::new(
            self.view_id,
            self.name,
            self.is_default,
            state,
        ))
    }
}

fn state_text(state: &ViewState) -> laravel::Result<String> {
    serde_json::to_string(state).map_err(|error| laravel::Error::new(500, error))
}

/// An oversized body stays the framework's `413`; any other unreadable body is `400`.
fn unreadable(error: &laravel::Error) -> StatusCode {
    if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
        StatusCode::PAYLOAD_TOO_LARGE
    } else {
        StatusCode::BAD_REQUEST
    }
}

async fn rows(owner: &ViewOwner, table: &str) -> laravel::Result<Vec<StoredView>> {
    let (user_type, user_id, tenant) = (&owner.user_type, &owner.user_id, owner.tenant_key());
    db::query!(
        "SELECT view_id, name, is_default, state FROM xitekit_table_views \
         WHERE user_type = {user_type} AND user_id = {user_id} AND tenant = {tenant} \
         AND table_key = {table} ORDER BY id"
    )
    .select_as::<ViewRow>()
    .await?
    .into_iter()
    .map(ViewRow::stored)
    .collect::<laravel::Result<Vec<_>>>()
    .map(one_default)
}

/// Two saves racing in one instant may both leave a default: reads report only the newest row
/// as the default, and the next default write clears the other.
fn one_default(mut views: Vec<StoredView>) -> Vec<StoredView> {
    let mut seen = false;
    for view in views.iter_mut().rev() {
        if view.default {
            view.default = !seen;
            seen = true;
        }
    }
    views
}

/// A write the unique index refused because a racing save took the name answers like a name
/// taken before it; any other failure stands.
async fn name_race<T>(
    written: laravel::Result<Result<T, ViewConflict>>,
    owner: &ViewOwner,
    table: &str,
    id: &str,
    name: &str,
) -> laravel::Result<Result<T, ViewConflict>> {
    match written {
        Err(error) => match rows(owner, table).await {
            Ok(kept)
                if kept
                    .iter()
                    .any(|other| other.id != id && other.name == name) =>
            {
                Ok(Err(ViewConflict::NameTaken))
            }
            _ => Err(error),
        },
        answer => answer,
    }
}

async fn clear_default(owner: &ViewOwner, table: &str) -> laravel::Result<()> {
    let (user_type, user_id, tenant) = (&owner.user_type, &owner.user_id, owner.tenant_key());
    let off = false;
    db::query!(
        "UPDATE xitekit_table_views SET is_default = {off} WHERE user_type = {user_type} \
         AND user_id = {user_id} AND tenant = {tenant} AND table_key = {table}"
    )
    .update()
    .await?;
    Ok(())
}

impl ViewStore for DbViews {
    async fn list(&self, owner: &ViewOwner, table: &str) -> laravel::Result<Vec<StoredView>> {
        rows(owner, table).await
    }

    async fn find(
        &self,
        owner: &ViewOwner,
        table: &str,
        id: &str,
    ) -> laravel::Result<Option<StoredView>> {
        let (user_type, user_id, tenant) = (&owner.user_type, &owner.user_id, owner.tenant_key());
        db::query!(
            "SELECT view_id, name, is_default, state FROM xitekit_table_views \
             WHERE view_id = {id} AND user_type = {user_type} AND user_id = {user_id} \
             AND tenant = {tenant} AND table_key = {table}"
        )
        .select_one_as::<ViewRow>()
        .await?
        .map(ViewRow::stored)
        .transpose()
    }

    async fn create(
        &self,
        owner: &ViewOwner,
        table: &str,
        view: &StoredView,
        max: u8,
    ) -> laravel::Result<Result<(), ViewConflict>> {
        let state = state_text(&view.state)?;
        let written = db::transaction(async |_| {
            // Count, then insert: two saves racing in one instant may both pass the limit, a
            // tidiness bound; the unique index keeps names apart.
            let kept = rows(owner, table).await?;
            if kept.iter().any(|other| other.name == view.name) {
                return Ok(Err(ViewConflict::NameTaken));
            }
            if kept.len() >= usize::from(max) {
                return Ok(Err(ViewConflict::Limit));
            }
            if view.default {
                clear_default(owner, table).await?;
            }
            let (user_type, user_id, tenant) =
                (&owner.user_type, &owner.user_id, owner.tenant_key());
            let (view_id, name, is_default) = (&view.id, &view.name, view.default);
            let now = laravel::now().timestamp();
            db::query!(
                "INSERT INTO xitekit_table_views (view_id, user_type, user_id, tenant, \
                 table_key, name, state, is_default, created_at, updated_at) VALUES \
                 ({view_id}, {user_type}, {user_id}, {tenant}, {table}, {name}, {state}, \
                 {is_default}, {now}, {now})"
            )
            .insert()
            .await?;
            Ok(Ok(()))
        })
        .await;
        name_race(written, owner, table, &view.id, &view.name).await
    }

    async fn update(
        &self,
        owner: &ViewOwner,
        table: &str,
        id: &str,
        change: &ViewChange,
    ) -> laravel::Result<Result<Option<StoredView>, ViewConflict>> {
        let written = db::transaction(async |_| {
            let kept = rows(owner, table).await?;
            let Some(mut view) = kept.iter().find(|view| view.id == id).cloned() else {
                return Ok(Ok(None));
            };
            if let Some(name) = &change.name {
                if kept
                    .iter()
                    .any(|other| other.id != id && &other.name == name)
                {
                    return Ok(Err(ViewConflict::NameTaken));
                }
                view.name.clone_from(name);
            }
            if let Some(state) = &change.state {
                view.state.clone_from(state);
            }
            if let Some(default) = change.default {
                if default {
                    clear_default(owner, table).await?;
                }
                view.default = default;
            }
            let (user_type, user_id, tenant) =
                (&owner.user_type, &owner.user_id, owner.tenant_key());
            let (name, is_default) = (&view.name, view.default);
            let state = state_text(&view.state)?;
            let now = laravel::now().timestamp();
            db::query!(
                "UPDATE xitekit_table_views SET name = {name}, state = {state}, \
                 is_default = {is_default}, updated_at = {now} WHERE view_id = {id} \
                 AND user_type = {user_type} AND user_id = {user_id} AND tenant = {tenant} \
                 AND table_key = {table}"
            )
            .update()
            .await?;
            Ok(Ok(Some(view)))
        })
        .await;
        match &change.name {
            Some(name) => name_race(written, owner, table, id, name).await,
            None => written,
        }
    }

    async fn delete(&self, owner: &ViewOwner, table: &str, id: &str) -> laravel::Result<bool> {
        let (user_type, user_id, tenant) = (&owner.user_type, &owner.user_id, owner.tenant_key());
        let deleted = db::query!(
            "DELETE FROM xitekit_table_views WHERE view_id = {id} AND user_type = {user_type} \
             AND user_id = {user_id} AND tenant = {tenant} AND table_key = {table}"
        )
        .delete()
        .await?;
        Ok(deleted > 0)
    }
}

/// The views table. Call [`migrate`] from a migration of the application:
///
/// ```ignore
/// pub async fn migrate(tx: &mut laravel::db::Transaction<'_>) -> laravel::Result<()> {
///     xitekit_laravel_rust::views::schema::migrate(tx).await
/// }
/// ```
pub mod schema {
    use laravel::db::{Driver, Transaction};

    /// Saved views of tables (D246).
    pub const VIEWS: &str = "xitekit_table_views";

    /// Creates [`VIEWS`].
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
        // Ids, owners and names compare byte for byte on every engine (names are unique
        // "compared exactly"): MySQL's default collation would fold case and accents.
        let binary =
            matches!(tx.driver(), Driver::MySql | Driver::MariaDb).then_some("utf8mb4_bin");
        tx.schema()
            .create(VIEWS, |table| {
                table.comment(
                    "Saved views of xitekit tables (D246), personal to a user in a tenant",
                );
                table.id();
                let view_id = table
                    .string("view_id")
                    .length(64)
                    .unique()
                    .comment("The opaque id the endpoints answer");
                if let Some(collation) = binary {
                    view_id.collation(collation);
                }
                for (name, length) in [("user_type", 200), ("user_id", 100), ("tenant", 100)] {
                    let column = table.string(name).length(length);
                    if let Some(collation) = binary {
                        column.collation(collation);
                    }
                }
                let table_key = table.string("table_key").length(100);
                if let Some(collation) = binary {
                    table_key.collation(collation);
                }
                let name = table
                    .string("name")
                    .length(255)
                    .comment("Trimmed, 1 to 60 code points");
                if let Some(collation) = binary {
                    name.collation(collation);
                }
                table
                    .text("state")
                    .comment("The kept pairs, a JSON list of [key, value], at most 4096 bytes");
                table.boolean("is_default");
                table.timestamp("created_at");
                table.timestamp("updated_at");
                // Named: the conventional names pass MySQL's 64-character identifier limit.
                table
                    .unique(["user_type", "user_id", "tenant", "table_key", "name"])
                    .name("xitekit_table_views_owner_name_unique");
                table
                    .index(["user_type", "user_id", "tenant", "table_key"])
                    .name("xitekit_table_views_owner_index");
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_report_the_newest_default_only() {
        let view = |id: &str, default| StoredView {
            id: id.to_owned(),
            name: id.to_owned(),
            default,
            state: ViewState::default(),
        };
        let read = one_default(vec![view("a", true), view("b", false), view("c", true)]);
        let defaults: Vec<&str> = read
            .iter()
            .filter(|view| view.default)
            .map(|view| view.id.as_str())
            .collect();
        assert_eq!(defaults, ["c"]);
    }
}

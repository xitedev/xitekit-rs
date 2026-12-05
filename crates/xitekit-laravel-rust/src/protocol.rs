//! The table protocol endpoints after the page: selection, bulk action runs and reveal (§3,
//! §6a.5, §8.3.1, §8.16). Each helper does the checks the library can do, in the spec's order,
//! and leaves scope, ability and the work to the handler.

use laravel::http::{Json, Request, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::Value;
use xitekit_core::{
    AuditEntry, Command, Key, RevealRequest, RevealResponse, RevealValue, RunId, RunRequest,
    SelectionRequest, Table,
};

use crate::{XITEKIT_HEADER, not_found};

fn require_header(request: &Request) -> laravel::Result<()> {
    if request.header(XITEKIT_HEADER).map(str::trim) == Some("1") {
        Ok(())
    } else {
        Err(laravel::abort_with(400, "Bad Request"))
    }
}

/// Reads the JSON body as `T`; any other body is `400` with `message` (never the body itself).
async fn body<T: DeserializeOwned>(request: &mut Request, message: &str) -> laravel::Result<T> {
    let body = json_body(request, message).await?;
    serde_json::from_value(body).map_err(|_| laravel::abort_with(400, message.to_owned()))
}

async fn json_body(request: &mut Request, message: &str) -> laravel::Result<Value> {
    let invalid = || laravel::abort_with(400, message.to_owned());
    request.load_input().await?;
    // `json` answers 422 when its input layer cannot hold a value (`1e400`); that is a body of
    // the wrong shape too. Its 400 (not JSON) and 413 (oversized) stay as they are.
    request.json().map_err(|error| {
        if error.status() == StatusCode::UNPROCESSABLE_ENTITY {
            invalid()
        } else {
            error
        }
    })
}

/// The body of `POST {endpoint}/selection` (`selection.schema.json#/$defs/request`), read in
/// the spec's order:
///
/// 1. without `X-Xitekit: 1` it is `400` (D24);
/// 2. a `table` without a selection target (not `selectable` and no bulk action,
///    [`Table::has_selection`]) is `404`;
/// 3. a body that is not a [`SelectionRequest`] is `400` `{message}`.
///
/// The handler then keeps the keys in the actor's scope ([`SelectionRequest::retain`]: keys
/// outside it are dropped, not an error), checks its ability if it has one (`403`), applies the
/// request to the [`xitekit_core::SelectedRows`] it stores for this table id and actor (never
/// keyed by `Referer`), and answers `200` with [`xitekit_core::SelectedRows::selection`].
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_core::{SelectedRows, Selection, Table};
///
/// async fn selection(mut request: Request) -> laravel::Result<Json<Selection>> {
///     let table = Table::new("items").selectable();
///     let mut select = xitekit_laravel_rust::selection_request(&mut request, &table).await?;
///     select.retain(|_key| true); // keep the keys the actor's scope loads
///     let mut rows = SelectedRows::default(); // load it for (table id, actor)
///     rows.apply(&select);
///     // store `rows` again, then count the rows in scope under the current filters
///     Ok(Json(rows.selection(0)))
/// }
/// ```
///
/// # Errors
///
/// `400` without the header or for a body that is not a selection request, `404` for a table
/// without a selection target, and the framework's `413` for an oversized body.
pub async fn selection_request(
    request: &mut Request,
    table: &Table,
) -> laravel::Result<SelectionRequest> {
    require_header(request)?;
    if !table.has_selection() {
        return Err(not_found());
    }
    body(request, "The selection request is invalid.").await
}

/// The bulk action and body of `POST {endpoint}/actions/{key}`
/// (`command.schema.json#/$defs/runRequest`), read in the spec's order:
///
/// 1. without `X-Xitekit: 1` it is `400` (D24);
/// 2. a `key` that is not a bulk action of `table` ([`Table::bulk_action`]) is `404`;
/// 3. a body that is not a [`RunRequest`] (not an object, `fields` missing or not an object) is
///    `400` `{message}`. Other keys of the body, such as forged `keys` or `filter`, are ignored.
///
/// The handler then checks the action's ability (`403`), validates `fields` (`422`), and runs
/// on the selection it stored for this table id and actor, never on keys from the request,
/// re-checking scope and policy for every row (`failed` counts refusals). It answers `200` with
/// [`xitekit_core::RunStarted`].
///
/// **Pass the table as declared for the resource**, with the bulk action whatever the actor may
/// do: an actor without the ability must get the handler's `403` (the `readonly` actor of the
/// spec's `access/locked-selection`), not this helper's `404`.
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_core::{Command, CommandKind, CommandScope, RunId, RunProgress, RunStarted, Table};
///
/// async fn run(Params(key): Params<String>, mut request: Request) -> laravel::Result<Json<RunStarted>> {
///     let table = Table::new("items").command(Command::new("archive", CommandScope::Bulk, CommandKind::Action));
///     let (_action, _run) = xitekit_laravel_rust::run_request(&mut request, &table, &key).await?;
///     // ability (403), fields (422), then the stored selection, row by row
///     let id = RunId::new("run-1").expect("a run id");
///     Ok(Json(RunStarted::finished(id, RunProgress::new(1, 1, 0, true))))
/// }
/// ```
///
/// # Errors
///
/// `400` without the header or for a body that is not a run request, `404` for an unknown
/// action, and the framework's `413` for an oversized body.
pub async fn run_request<'t>(
    request: &mut Request,
    table: &'t Table,
    key: &str,
) -> laravel::Result<(&'t Command, RunRequest)> {
    require_header(request)?;
    let action = table.bulk_action(key).ok_or_else(not_found)?;
    let message = "The run request is invalid.";
    let run = RunRequest::from_body(json_body(request, message).await?)
        .map_err(|_| laravel::abort_with(400, message))?;
    Ok((action, run))
}

/// The run id of `GET {endpoint}/actions/runs/{runId}`: `400` without `X-Xitekit: 1` (D24),
/// `404` for a table without bulk actions or an id that is not a [`RunId`]. The handler then
/// looks the run up for this table id and actor (`404` for a run of anyone else) and answers
/// `200` with [`xitekit_core::RunProgress`].
///
/// # Errors
///
/// `400` without the header, `404` as above.
pub fn run_id(request: &Request, table: &Table, run_id: &str) -> laravel::Result<RunId> {
    require_header(request)?;
    if table.actions.iter().flatten().next().is_none() {
        return Err(not_found());
    }
    RunId::new(run_id).ok_or_else(not_found)
}

/// The body of `POST {endpoint}/reveal` (`reveal.schema.json#/$defs/request`), read in the
/// spec's order:
///
/// 1. without `X-Xitekit: 1` it is `400` (D24);
/// 2. a body that is not a [`RevealRequest`] is `400` `{message}`;
/// 3. a `column` that is not a `revealable` masked column of `table`
///    ([`Table::revealable_column`]) is `404`, like a row outside the actor's scope.
///
/// Nothing is revealed here. The handler loads the row through the actor's scope (`404`),
/// checks the reveal right for the column (`403`), and answers with [`Reveal::answer`], which
/// writes the audit entry first: there is no way to send the value without one.
///
/// **Pass the table as declared for the resource**, with the column `revealable` whatever the
/// actor may do: an actor without the right must get the handler's `403` (the `readonly` actor
/// of the spec's `access/reveal-audit`). Refused calls write no audit entry and send no value.
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_core::{Column, Mask, Phone, RevealResponse, Table};
///
/// async fn reveal(mut request: Request) -> laravel::Result<Json<RevealResponse>> {
///     let table = Table::new("items")
///         .column(Column::text("phone").masked(Mask::phone(4)).revealable());
///     let reveal = xitekit_laravel_rust::reveal_request(&mut request, &table).await?;
///     // load reveal.request().key through the actor's scope (404), check the right (403)
///     let phone = Phone { number: "+380501234567".into(), country: "UA".into() };
///     reveal
///         .answer(1, "items", "2026-12-04T12:00:00Z", phone, async |entry| {
///             // write `entry` to the audit log
///             let _ = entry;
///             Ok::<(), std::io::Error>(())
///         })
///         .await
/// }
/// ```
///
/// # Errors
///
/// `400` without the header or for a body that is not a reveal request, `404` for a column
/// that is not revealable, and the framework's `413` for an oversized body.
pub async fn reveal_request(request: &mut Request, table: &Table) -> laravel::Result<Reveal> {
    require_header(request)?;
    let reveal: RevealRequest = body(request, "The reveal request is invalid.").await?;
    if table.revealable_column(&reveal.column).is_none() {
        return Err(not_found());
    }
    Ok(Reveal(reveal))
}

/// A reveal the library has checked ([`reveal_request`]); the handler checks scope and right,
/// then answers with [`Reveal::answer`].
#[derive(Debug, Clone)]
#[must_use]
pub struct Reveal(RevealRequest);

impl Reveal {
    /// The row key and column asked for.
    pub fn request(&self) -> &RevealRequest {
        &self.0
    }

    /// Check `value`, write the audit entry of this reveal with `audit`, then answer `{value}`.
    ///
    /// The entry is `{action: "reveal", actor, resource, key, column, at}`
    /// (`common.schema.json#/$defs/auditEntry`); `at` is a UTC instant such as
    /// `2026-12-04T12:00:00Z`. When the entry is not valid or `audit` fails, the answer is a
    /// `500` and the value is dropped unsent; a value that cannot be serialized is a `500` before
    /// anything is audited.
    ///
    /// # Errors
    ///
    /// `500` as above.
    pub async fn answer<E>(
        self,
        actor: impl Into<Key>,
        resource: &str,
        at: &str,
        value: impl Into<RevealValue>,
        audit: impl AsyncFnOnce(AuditEntry) -> Result<(), E>,
    ) -> laravel::Result<Json<RevealResponse>> {
        let failed = || laravel::abort_with(500, "Server Error");
        let response = RevealResponse::new(value);
        // Serializing checks the value: one that cannot go out is a server error, found before
        // anything is audited.
        serde_json::to_value(&response).map_err(|_| failed())?;
        let entry = AuditEntry::reveal(actor, resource, &self.0, at).map_err(|_| failed())?;
        audit(entry).await.map_err(|_| failed())?;
        Ok(Json(response))
    }
}

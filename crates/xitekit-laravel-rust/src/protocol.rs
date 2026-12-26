//! The table protocol endpoints after the page: selection, bulk action runs and reveal (§3,
//! §6a.5, §8.3.1, §8.16). Each helper does the checks the library can do, in the spec's order,
//! and leaves scope, ability and the work to the handler.

use laravel::http::{Json, Request, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::Value;
use xitekit_core::{
    AuditEntry, Command, Key, Reached, RevealRequest, RevealResponse, RevealValue, RunId,
    RunRequest, Scope, SelectionRequest, Table,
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

pub(crate) async fn json_body(request: &mut Request, message: &str) -> laravel::Result<Value> {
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
/// 3. a body that is not a [`SelectionRequest`] is `400` `{message}`;
/// 4. the keys through the actor's `scope`, in one
///    [`Scope::reach_many`](xitekit_core::Scope::reach_many) call: keys outside it are dropped
///    silently, never an error, so the answer is the same as for keys that do not exist.
///
/// The handler then checks its ability if it has one (`403`), applies the request to the
/// [`xitekit_core::SelectedRows`] it stores for this table id and actor (never keyed by
/// `Referer`), and answers `200` with [`xitekit_core::SelectedRows::selection`].
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_core::{NoRecords, SelectedRows, Selection, Table};
///
/// async fn selection(mut request: Request) -> laravel::Result<Json<Selection>> {
///     let table = Table::new("items").selectable();
///     let scope = NoRecords; // the actor's scope of the resource
///     let select = xitekit_laravel_rust::selection_request(&mut request, &table, &scope).await?;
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
/// without a selection target, the framework's `413` for an oversized body, and the scope's
/// own error.
pub async fn selection_request<S>(
    request: &mut Request,
    table: &Table,
    scope: &S,
) -> laravel::Result<SelectionRequest>
where
    S: Scope,
    S::Error: Into<laravel::Error>,
{
    require_header(request)?;
    if !table.has_selection() {
        return Err(not_found());
    }
    let mut select: SelectionRequest = body(request, "The selection request is invalid.").await?;
    let reached = crate::reach_present(scope, select.keys()).await?;
    let reached: std::collections::HashSet<&Key> = reached.iter().map(Reached::key).collect();
    select.retain(|key| reached.contains(key));
    Ok(select)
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
/// reaching the stored selection again through the actor's scope with
/// [`reach_selected`](crate::reach_selected) (a row it no longer reaches is gone: left out of
/// the count, never `failed`, which would say the row exists; "select all" takes the rows
/// under the current filters minus the ones taken out) and checking the policy for every
/// row (`failed` counts policy refusals). It answers `200` with [`xitekit_core::RunStarted`].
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
///     let table = Table::new("items").command(Command::new("archive", CommandScope::Bulk, CommandKind::Action).icon("i-lucide-archive"));
///     let (_action, _run) = xitekit_laravel_rust::run_request(&mut request, &table, &key).await?;
///     // ability (403), fields (422), then the stored selection, row by row
///     let id = xitekit_laravel_rust::new_run_id()?;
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

/// A new run id: 128 bits from the operating system's CSPRNG, as 32 lowercase hex characters
/// (`docs/security.md`: a run id is unguessable, at least 128 bits, D132). Bind it to the actor
/// and login session ([`crate::bind_run`]) and never derive a run id from a counter, a time or a
/// row key.
///
/// # Errors
///
/// When the operating system gives no random bytes.
pub fn new_run_id() -> laravel::Result<RunId> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| laravel::Error::msg("no random bytes"))?;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    RunId::new(hex).ok_or_else(|| laravel::Error::msg("run id"))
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
///    ([`Table::revealable_column`]) is `404`;
/// 4. the row through the actor's `scope`: a row outside it is the same `404`.
///
/// Nothing is revealed here. The handler checks the reveal right for the column (`403`), reads
/// the value from [`Reveal::row`], and answers with [`Reveal::answer`], which writes the audit
/// entry first: there is no way to send the value without one.
///
/// **Pass the table as declared for the resource**, with the column `revealable` whatever the
/// actor may do: an actor without the right must get the handler's `403` (the `readonly` actor
/// of the spec's `access/reveal-audit`). Refused calls write no audit entry and send no value.
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_core::{Column, Mask, NoRecords, Phone, RevealResponse, Table};
///
/// async fn reveal(mut request: Request) -> laravel::Result<Json<RevealResponse>> {
///     let table = Table::new("items")
///         .column(Column::text("phone").masked(Mask::phone(4)).revealable());
///     let scope = NoRecords; // the actor's scope of the resource
///     let reveal = xitekit_laravel_rust::reveal_request(&mut request, &table, &scope).await?;
///     // check the right (403), read the value from reveal.row()
///     let phone = Phone { number: "+380501234567".into(), country: Some("UA".into()) };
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
/// that is not revealable or a row outside the scope, the framework's `413` for an oversized
/// body, and the scope's own error.
pub async fn reveal_request<S>(
    request: &mut Request,
    table: &Table,
    scope: &S,
) -> laravel::Result<Reveal<S::Record>>
where
    S: Scope,
    S::Error: Into<laravel::Error>,
{
    require_header(request)?;
    let reveal: RevealRequest = body(request, "The reveal request is invalid.").await?;
    if table.revealable_column(&reveal.column).is_none() {
        return Err(not_found());
    }
    let row = crate::reach(scope, &reveal.key).await?;
    Ok(Reveal {
        request: reveal,
        row,
    })
}

/// A reveal the library has checked, of a row the actor's scope reached ([`reveal_request`]);
/// the handler checks the right, then answers with [`Reveal::answer`].
#[derive(Debug, Clone)]
#[must_use]
pub struct Reveal<R = ()> {
    request: RevealRequest,
    row: Reached<R>,
}

impl<R> Reveal<R> {
    /// The row key and column asked for; the key is [`row`](Self::row)'s.
    pub fn request(&self) -> &RevealRequest {
        &self.request
    }

    /// The row, reached through the actor's scope.
    pub fn row(&self) -> &Reached<R> {
        &self.row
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
        let entry = AuditEntry::reveal(actor, resource, &self.request, at).map_err(|_| failed())?;
        audit(entry).await.map_err(|_| failed())?;
        Ok(Json(response))
    }
}

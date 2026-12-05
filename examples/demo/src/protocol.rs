//! The items table's selection, bulk `publish` run and supplier-phone reveal (§3, §6a.5,
//! §8.3.1, §8.16). Synthetic: nothing is published, and the audit log is kept in memory.
//!
//! Every handler checks the table-level ability first (the viewer may not open the items table
//! at all: 403), then lets the library check the target and the body (404, 400), then does the
//! rest. `RequireXitekitHeader` has already answered 400 to a call without `X-Xitekit: 1`.

use std::sync::Mutex;

use laravel::auth::Authenticated;
use laravel::prelude::*;
use laravel::time::Timestamp;
use xitekit_core::{
    AuditEntry, Key, Phone, RevealResponse, RunId, RunProgress, RunStarted, SelectedRows,
    Selection, ValidationError,
};

use crate::pages::{ITEMS, ItemPolicy, items_table};
use crate::users::User;

/// Session key of the items table's selection: the session belongs to one actor, so this is
/// the selection of (table id, actor), never keyed by `Referer`.
const SELECTION: &str = "xk.selection.admin.items";
/// Session key of the last run's progress.
const LAST_RUN: &str = "xk.run.admin.items";
/// The demo's one run id.
pub const RUN: &str = "demo-run";

/// The reveal audit log (in memory; an application writes it to durable storage).
pub static AUDIT_LOG: Mutex<Vec<AuditEntry>> = Mutex::new(Vec::new());

fn in_scope(key: &Key) -> bool {
    matches!(key, Key::Int(id) if ITEMS.iter().any(|item| item.id == id.get()))
}

/// `POST {endpoint}/selection`: keys that are not items are dropped; the count after `all` is
/// every item (the demo stores no filters with the selection).
pub async fn selection(
    Authenticated(user): Authenticated<User>,
    mut request: Request,
) -> laravel::Result<Json<Selection>> {
    user.authorize(ItemPolicy::manage, ()).await?;
    let table = items_table();
    let mut select = xitekit_laravel_rust::selection_request(&mut request, &table).await?;
    select.retain(in_scope);
    let session = request.session()?;
    let mut rows: SelectedRows = session.get(SELECTION).unwrap_or_default();
    rows.apply(&select);
    session.put(SELECTION, &rows);
    Ok(Json(rows.selection(ITEMS.len() as u64)))
}

/// `POST {endpoint}/actions/{key}`: validates the `note` (422), then "publishes" the stored
/// selection (nothing changes) and answers the finished run.
pub async fn run_action(
    Params(key): Params<String>,
    Authenticated(user): Authenticated<User>,
    mut request: Request,
) -> laravel::Result<Json<RunStarted>> {
    user.authorize(ItemPolicy::manage, ()).await?;
    let table = items_table();
    let (_action, run) = xitekit_laravel_rust::run_request(&mut request, &table, &key).await?;
    let note_ok = run.fields.get("note").is_none_or(|note| {
        note.is_null()
            || note
                .as_str()
                .is_some_and(|text| text.chars().count() <= 200)
    });
    if !note_ok {
        return Err(xitekit_laravel_rust::invalid(
            &ValidationError::new()
                .error("note", "The note must be text of at most 200 characters."),
        ));
    }
    let session = request.session()?;
    let rows: SelectedRows = session.get(SELECTION).unwrap_or_default();
    let chosen = ITEMS
        .iter()
        .filter(|item| rows.is_selected(&Key::from(item.id)))
        .count() as u64;
    let progress = RunProgress::new(chosen, chosen, 0, true);
    session.put(LAST_RUN, progress);
    let id = RunId::new(RUN).expect("a run id");
    Ok(Json(RunStarted::finished(id, progress)))
}

/// `GET {endpoint}/actions/runs/{runId}`: the progress of this actor's last run.
pub async fn run_progress(
    Params(run): Params<String>,
    Authenticated(user): Authenticated<User>,
    request: Request,
) -> laravel::Result<Json<RunProgress>> {
    user.authorize(ItemPolicy::manage, ()).await?;
    let id = xitekit_laravel_rust::run_id(&request, &items_table(), &run)?;
    let progress: Option<RunProgress> = request.session()?.get(LAST_RUN);
    match progress {
        Some(progress) if id.as_str() == RUN => Ok(Json(progress)),
        _ => Err(xitekit_laravel_rust::not_found()),
    }
}

/// `POST {endpoint}/reveal`: the supplier phone of one item, audited.
pub async fn reveal(
    Authenticated(user): Authenticated<User>,
    mut request: Request,
) -> laravel::Result<Json<RevealResponse>> {
    user.authorize(ItemPolicy::manage, ()).await?;
    let reveal = xitekit_laravel_rust::reveal_request(&mut request, &items_table()).await?;
    let Key::Int(id) = &reveal.request().key else {
        return Err(xitekit_laravel_rust::not_found());
    };
    let item = ITEMS
        .iter()
        .find(|item| item.id == id.get())
        .ok_or_else(xitekit_laravel_rust::not_found)?;
    let phone = Phone {
        number: item.supplier.to_owned(),
        country: "US".to_owned(),
    };
    let at = Timestamp::now().strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
    reveal
        .answer(user.id, "admin.items", &at, phone, async |entry| {
            AUDIT_LOG
                .lock()
                .map(|mut log| log.push(entry))
                .map_err(|_| "audit log unavailable")
        })
        .await
}

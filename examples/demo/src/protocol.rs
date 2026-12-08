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

use crate::pages::{ITEMS, ItemPolicy, Items, items_table};
use crate::users::User;

/// Session key of the items table's selection: the session belongs to one actor, so this is
/// the selection of (table id, actor), never keyed by `Referer`.
const SELECTION: &str = "xk.selection.admin.items";
/// Session key prefix of a run's progress, by run id. The demo's runs finish at once, so the
/// progress fits the session; a queued run writes it to the database, by table, actor and run
/// id, never to the session.
const RUN_PROGRESS: &str = "xk.run.admin.items";

fn progress_key(actor: &str, run: &RunId) -> String {
    format!("{RUN_PROGRESS}.{actor}.{}", run.as_str())
}

/// The reveal audit log (in memory; an application writes it to durable storage).
pub static AUDIT_LOG: Mutex<Vec<AuditEntry>> = Mutex::new(Vec::new());

/// `POST {endpoint}/selection`: keys outside the items scope (or that are not items) are
/// dropped; the count after `all` is
/// every item (the demo stores no filters with the selection).
pub async fn selection(
    Authenticated(user): Authenticated<User>,
    mut request: Request,
) -> laravel::Result<Json<Selection>> {
    user.authorize(ItemPolicy::manage, ()).await?;
    let table = items_table();
    let select = xitekit_laravel_rust::selection_request(&mut request, &table, &Items).await?;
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
    // The stored selection, reached through the scope again: a row the actor no longer reaches
    // is gone, never `failed`. "Select all" takes every item (the demo stores no filters).
    let every: Vec<Key> = ITEMS.iter().map(|item| Key::from(item.id)).collect();
    let chosen = xitekit_laravel_rust::reach_selected(&Items, &rows, &every)
        .await?
        .len() as u64;
    let progress = RunProgress::new(chosen, chosen, 0, true);
    // A run id names a poll URL and a channel (D132): 128 bits or more from a CSPRNG, bound to
    // this actor and login session.
    let id = RunId::new(laravel::str::random(32)).expect("a run id");
    let actor = user.id.to_string();
    xitekit_laravel_rust::bind_run(&request, &actor, &id)?;
    session.put(&progress_key(&actor, &id), progress);
    Ok(Json(RunStarted::finished(id, progress)))
}

/// `GET {endpoint}/actions/runs/{runId}` (D132): the progress only for the actor and login
/// session that started the run, exactly `no-store`; an unbound run and an unknown one get the
/// same bare `404`.
pub async fn run_progress(
    Params(run): Params<String>,
    Authenticated(user): Authenticated<User>,
    request: Request,
) -> laravel::Result<Response> {
    user.authorize(ItemPolicy::manage, ()).await?;
    let id = xitekit_laravel_rust::run_id(&request, &items_table(), &run)?;
    let actor = user.id.to_string();
    let session = request.session()?;
    let key = progress_key(&actor, &id);
    let progress = if xitekit_laravel_rust::run_is_bound(&request, &actor, &id)? {
        session.get::<RunProgress>(&key)
    } else {
        // Evicted past `MAX_BOUND_RUNS` or from an older login: drop what it left behind.
        session.forget(&key);
        None
    };
    let Some(progress) = progress else {
        return Err(xitekit_laravel_rust::not_found());
    };
    let mut response = Json(progress).into_response();
    response.headers_mut().insert(
        laravel::http::header::CACHE_CONTROL,
        laravel::http::HeaderValue::from_static("no-store"),
    );
    Ok(response)
}

/// `private-xk.run.{run}` (D132): only for the signed-in actor and login session that bound
/// the run, and only while the actor still holds the table's ability and the run's progress is
/// still there (the application's re-check). Guests get the framework's `403` from
/// `Authenticated`.
pub async fn run_channel(
    Params(run): Params<String>,
    Authenticated(user): Authenticated<User>,
    request: Request,
) -> laravel::Result<bool> {
    let actor = user.id.to_string();
    xitekit_laravel_rust::authorize_run_channel(&request, Some(&actor), &run, async |id| {
        Ok(ItemPolicy::manage(&user)
            && request
                .session()?
                .get::<RunProgress>(&progress_key(&actor, id))
                .is_some())
    })
    .await
}

/// `POST {endpoint}/reveal`: the supplier phone of one item, audited.
pub async fn reveal(
    Authenticated(user): Authenticated<User>,
    mut request: Request,
) -> laravel::Result<Json<RevealResponse>> {
    user.authorize(ItemPolicy::manage, ()).await?;
    let reveal = xitekit_laravel_rust::reveal_request(&mut request, &items_table(), &Items).await?;
    let item = *reveal.row().record();
    let phone = Phone {
        number: item.supplier.to_owned(),
        country: Some("US".to_owned()),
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

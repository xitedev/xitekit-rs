//! Keys from the client, reached through the actor's [`Scope`] (XIT-158, `docs/security.md`).
//!
//! Every helper here and every adapter helper that reads a client key (a modal load, a live
//! validation, a row button, a reveal, a reorder, a selection) answers a key outside the scope
//! exactly as a key that does not exist: [`not_found`](crate::not_found), the shared `404`
//! body. The handler gets a [`Reached`] record, never the raw key.

use laravel::http::Request;
use xitekit_core::{Key, Reached, Scope};

use crate::not_found;

/// The record `key` names, through `scope`; `404` outside it.
///
/// # Errors
///
/// `404` for a key the scope does not reach; the scope's own error.
pub async fn reach<S>(scope: &S, key: &Key) -> laravel::Result<Reached<S::Record>>
where
    S: Scope,
    S::Error: Into<laravel::Error>,
{
    xitekit_core::reach(scope, key)
        .await
        .map_err(Into::into)?
        .ok_or_else(not_found)
}

/// The record a route parameter names (`/items/{id}`: `reach_param(&request, "id", &scope)`),
/// through `scope`, for a detail page, an update, a destroy or a detail button. The value is
/// read as [`Key::from_url`]: a safe integer in canonical decimal, else a string key. A value
/// that breaks the key rule and a record outside the scope are both `404`. A route without a
/// parameter `name` is a server error (a typo would otherwise be a silent `404`).
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_core::{Key, NoRecords};
///
/// async fn show(request: Request) -> laravel::Result<()> {
///     let scope = NoRecords; // the actor's scope of the resource
///     let item = xitekit_laravel_rust::reach_param(&request, "id", &scope).await?;
///     let _ = item.record();
///     Ok(())
/// }
/// ```
///
/// # Errors
///
/// `404` as above; a server error when the route has no parameter `name`; the scope's own
/// error.
pub async fn reach_param<S>(
    request: &Request,
    name: &str,
    scope: &S,
) -> laravel::Result<Reached<S::Record>>
where
    S: Scope,
    S::Error: Into<laravel::Error>,
{
    let value = request
        .current_route()
        .and_then(|route| {
            route
                .params()
                .iter()
                .find(|(param, _)| param == name)
                .map(|(_, value)| value.clone())
        })
        .ok_or_else(|| laravel::Error::msg(format!("the route has no parameter `{name}`")))?;
    let key = Key::from_url(&value).ok_or_else(not_found)?;
    reach(scope, &key).await
}

/// Every record `keys` name, through `scope`, in order; one key outside the scope is `404` for
/// the whole call (a reorder, D52).
///
/// # Errors
///
/// `404` as above; the scope's own error.
pub async fn reach_all<S>(scope: &S, keys: &[Key]) -> laravel::Result<Vec<Reached<S::Record>>>
where
    S: Scope,
    S::Error: Into<laravel::Error>,
{
    xitekit_core::reach_each(scope, keys)
        .await
        .map_err(Into::into)?
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or_else(not_found)
}

/// The records of `keys` the scope reaches, in order; keys outside it are dropped silently,
/// never an error and never counted (a selection, the rows of a bulk run: a run counts a row
/// it can no longer reach as gone, never as `failed`, because a `failed` count would say the
/// row exists).
///
/// # Errors
///
/// The scope's own error.
pub async fn reach_present<S>(scope: &S, keys: &[Key]) -> laravel::Result<Vec<Reached<S::Record>>>
where
    S: Scope,
    S::Error: Into<laravel::Error>,
{
    Ok(xitekit_core::reach_each(scope, keys)
        .await
        .map_err(Into::into)?
        .into_iter()
        .flatten()
        .collect())
}

/// The rows a bulk run acts on: the stored selection of this table id and actor, reached
/// again through `scope` (a row the actor no longer reaches is left out, never `failed`).
/// Never keys from the run request.
///
/// - Keys picked one by one ([`SelectedRows::all`](xitekit_core::SelectedRows::all) is
///   `false`): the stored keys; `candidates` is not read.
/// - "Select all": `candidates` are the keys of every row under the current filters, from the
///   application's query (scoped or not: the scope checks them again); the rows the user took
///   out of the selection are left out.
///
/// # Errors
///
/// The scope's own error.
pub async fn reach_selected<S>(
    scope: &S,
    selection: &xitekit_core::SelectedRows,
    candidates: &[Key],
) -> laravel::Result<Vec<Reached<S::Record>>>
where
    S: Scope,
    S::Error: Into<laravel::Error>,
{
    if selection.all {
        let chosen: Vec<Key> = candidates
            .iter()
            .filter(|key| selection.is_selected(key))
            .cloned()
            .collect();
        reach_present(scope, &chosen).await
    } else {
        reach_present(scope, &selection.keys).await
    }
}

/// The answer of an options request (`filter_options`, `field_options`) through the option
/// source's `scope`: empty items when a dependency value is invalid (D58, never a `422`),
/// otherwise the scope's page cut to the request's `limit`. A page that breaks the options
/// schema (a long cursor, a value that is not a string, safe integer or boolean) is a server
/// error.
///
/// # Errors
///
/// The scope's own error; a server error for a page that may not be sent.
pub async fn options_answer<S>(
    scope: &S,
    query: &xitekit_core::OptionsRequest,
) -> laravel::Result<laravel::http::Json<xitekit_core::OptionsResponse>>
where
    S: xitekit_core::OptionsScope,
    S::Error: Into<laravel::Error>,
{
    let page = xitekit_core::options(scope, query)
        .await
        .map_err(Into::into)?;
    if let Some(problem) = page.problem() {
        return Err(laravel::Error::msg(problem));
    }
    Ok(laravel::http::Json(page))
}

/// The labels of an `async_select` value through the field's options `scope`, for
/// [`Field::selected`](xitekit_core::Field::selected): only values the scope would list get a
/// label, so a stored or filled key of another tenant shows nothing.
///
/// # Errors
///
/// The scope's own error.
pub async fn selected<S>(
    scope: &S,
    value: &serde_json::Value,
) -> laravel::Result<xitekit_core::Selected>
where
    S: xitekit_core::OptionsScope,
    S::Error: Into<laravel::Error>,
{
    xitekit_core::selected(scope, value)
        .await
        .map_err(Into::into)
}

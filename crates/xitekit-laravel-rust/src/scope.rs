//! Keys from the client, reached through the actor's [`Scope`] (XIT-158, `docs/security.md`).
//!
//! Every helper here and every adapter helper that reads a client key (a modal load, a live
//! validation, a row button, a reveal, a reorder, a selection) answers a key outside the scope
//! exactly as a key that does not exist: [`not_found`](crate::not_found), the shared `404`
//! body. The handler gets a [`Reached`] record, never the raw key.

use laravel::http::Request;
use xitekit_core::{Key, Reached, Scope};

use crate::not_found;

fn failed<E: Into<laravel::Error>>(error: Option<E>) -> laravel::Error {
    error.map_or_else(
        || laravel::Error::msg("a scope answered a different number of records than keys"),
        Into::into,
    )
}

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
/// that breaks the key rule, a missing parameter, and a record outside the scope are all
/// `404`.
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
/// `404` as above; the scope's own error.
pub async fn reach_param<S>(
    request: &Request,
    name: &str,
    scope: &S,
) -> laravel::Result<Reached<S::Record>>
where
    S: Scope,
    S::Error: Into<laravel::Error>,
{
    let key = request
        .current_route()
        .and_then(|route| {
            route
                .params()
                .iter()
                .find(|(param, _)| param == name)
                .map(|(_, value)| value.clone())
        })
        .and_then(|value| Key::from_url(&value))
        .ok_or_else(not_found)?;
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
        .map_err(failed)?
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
        .map_err(failed)?
        .into_iter()
        .flatten()
        .collect())
}

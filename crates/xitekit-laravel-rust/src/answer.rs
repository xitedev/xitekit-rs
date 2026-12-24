//! Answers of a save or a command to the client that sent it (gap 11): the spec's JSON body
//! (`form.schema.json#/$defs/saveResponse`, `command.schema.json#/$defs/buttonResponse`) for a
//! JSON client, a `303 See Other` for an Inertia visit.

use laravel::http::{IntoResponse, Json, Redirect, Request, Response, StatusCode};
use serde::Serialize;
use xitekit_core::{CommandResponse, ConflictResponse, LocalHref, SaveResponse};

/// The answer of a save ([`save_answer`]) or a command ([`command_answer`]): a JSON body for a
/// JSON client, a `303 See Other` for an Inertia visit, or a `500` when the answer cannot be
/// sent (an unsafe target, a value that breaks the schema). Return it from the handler.
///
/// An Inertia visit only gets the redirect: flash what the next page should show (a toast)
/// with [`Answer::flash`], which the shared props of that page read back.
#[derive(Debug)]
#[must_use]
pub struct Answer(Kind);

#[derive(Debug)]
enum Kind {
    Json(Response),
    Visit(Redirect),
    Failed,
}

impl Answer {
    /// Whether this answers an Inertia visit with a redirect.
    #[must_use]
    pub fn is_visit(&self) -> bool {
        matches!(self.0, Kind::Visit(_))
    }

    /// Flash `value` under `key` with the redirect of an Inertia visit
    /// (`Redirect::with`, which needs the session). A JSON client's answer is unchanged: it
    /// carries its toasts and message in the body.
    pub fn flash(self, key: impl Into<String>, value: impl Serialize) -> Self {
        match self.0 {
            Kind::Visit(redirect) => Self(Kind::Visit(redirect.with(key, value))),
            other => Self(other),
        }
    }

    /// `response` as it is (`status` is what it answers).
    pub(crate) fn response(status: StatusCode, response: impl IntoResponse) -> Self {
        let mut response = response.into_response();
        *response.status_mut() = status;
        Self(Kind::Json(response))
    }

    pub(crate) fn failed() -> Self {
        Self(Kind::Failed)
    }

    /// A framework error, rendered by the error handler as usual.
    pub(crate) fn from_error(error: laravel::Error) -> Self {
        Self(Kind::Json(error.into_response()))
    }

    pub(crate) fn json(body: &impl Serialize) -> Self {
        // Serializing checks the body (a `redirect` that is not a `localHref`, an unsafe toast
        // link): it fails closed instead of reaching the client.
        match serde_json::to_value(body) {
            Ok(body) => Self(Kind::Json(Json(body).into_response())),
            Err(_) => Self(Kind::Failed),
        }
    }

    pub(crate) fn visit(target: Option<&LocalHref>) -> Self {
        match target.filter(|target| xitekit_core::check_local_href(target.as_str()).is_ok()) {
            Some(target) => Self(Kind::Visit(
                Redirect::to(target.as_str()).status(StatusCode::SEE_OTHER),
            )),
            None => Self(Kind::Failed),
        }
    }
}

/// A framework error (a failed policy check with `?`, a database error) as an answer: `403`
/// and `404` become `{message}` for every client, an Inertia visit included, never an error
/// page (D40); anything else is rendered by the error handler as usual.
impl From<laravel::Error> for Answer {
    fn from(error: laravel::Error) -> Self {
        let status = error.status();
        if matches!(status.as_u16(), 403 | 404) {
            let body = if status == StatusCode::FORBIDDEN {
                xitekit_core::forbidden()
            } else {
                xitekit_core::not_found()
            };
            return Self::response(status, Json(body));
        }
        Self::from_error(error)
    }
}

impl IntoResponse for Answer {
    fn into_response(self) -> Response {
        match self.0 {
            Kind::Json(response) => response,
            Kind::Visit(redirect) => redirect.into_response(),
            Kind::Failed => {
                let body = serde_json::json!({ "message": "Server Error" });
                (StatusCode::INTERNAL_SERVER_ERROR, Json(body)).into_response()
            }
        }
    }
}

/// The refusal of a save that creates a secret (an API key, a signing secret) sent by a client
/// that is not plain JSON (D74, D197): a bare `400` for an Inertia submit (`X-Inertia: true`,
/// with or without `X-Xitekit: 1`) or a document request, `None` for a JSON client. Call it after
/// the session and CSRF checks, before the ability check and before any key or row is made.
///
/// ```no_run
/// use laravel::http::{IntoResponse, Request, Response};
/// use xitekit_laravel_rust::secret_save_refusal;
///
/// async fn store(request: Request) -> laravel::Result<Response> {
///     if let Some(refused) = secret_save_refusal(&request) {
///         return Ok(refused);
///     }
///     // ... the save ability, validation, a fresh key stored as a hash, then save_answer
/// #   unimplemented!()
/// }
/// ```
#[must_use]
pub fn secret_save_refusal(request: &Request) -> Option<Response> {
    (crate::Client::of(request) != crate::Client::Json)
        .then(|| crate::bare_refusal(StatusCode::BAD_REQUEST))
}

fn is_inertia(request: &Request) -> bool {
    crate::Client::of(request) == crate::Client::Inertia
}

/// The answer of a successful save of a page form without a preset (spec §5, D22).
///
/// - A JSON client (`X-Xitekit: 1`) gets `200` with the whole `saveResponse` (`status`,
///   `message`, `model`, `redirect`), never a redirect.
/// - An Inertia visit gets `303 See Other` to `answer.redirect`, or else to the page that shows
///   the form when the route is behind [`crate::PageForm`]; with neither, the answer is a `500`
///   (there is nowhere safe to send it: never the `Referer`).
///
/// A `redirect` that is not a same-origin `localHref` is a `500` for both.
///
/// A [`SaveResponse::secret`](xitekit_core::SaveResponse::secret) goes only to a JSON client
/// (a modal or drawer form), in an answer that is exactly `Cache-Control: no-store` (D135); on
/// an Inertia visit the answer is a server error, never a key the user cannot see. By then the
/// row exists: a save that creates a secret calls [`secret_save_refusal`] first (D197).
///
/// ```no_run
/// use laravel::http::Request;
/// use xitekit_core::{SaveResponse, SaveStatus, SavedModel};
/// use xitekit_laravel_rust::{Answer, save_answer};
///
/// async fn store(request: Request) -> Answer {
///     // ... validate and save, then:
///     save_answer(
///         &request,
///         SaveResponse::new(SaveStatus::Created)
///             .message("Item created.")
///             .model(SavedModel::new(12, "Item 12"))
///             .redirect("/admin/items/12"),
///     )
/// }
/// ```
pub fn save_answer(request: &Request, answer: SaveResponse) -> Answer {
    if is_inertia(request) {
        if answer.secret.is_some() {
            // D74: a created secret is shown only from a JSON answer; on a visit it would be
            // lost, so the save fails instead of creating a key nobody sees.
            return Answer::failed();
        }
        let page = request
            .extension::<crate::PageFormPage>()
            .map(|page_form| &page_form.page);
        return Answer::visit(answer.redirect.as_ref().or(page));
    }
    let secret = answer.secret.is_some();
    match Answer::json(&answer) {
        // D135: the one answer that carries a created secret is never stored.
        Answer(Kind::Json(response)) if secret => {
            Answer(Kind::Json(crate::cache_control(response, "no-store")))
        }
        other => other,
    }
}

/// The answer of an update whose lock does not match the stored record
/// ([`SaveRequest::conflicts`](xitekit_core::SaveRequest::conflicts), Q22, D67).
///
/// - A JSON client (a modal, a drawer, `X-Xitekit: 1`) gets `409` with the
///   `conflictResponse` body: the current `version` or `updatedAt`, never the current values.
/// - An Inertia visit gets the `303` of D20 back to the form's page (the route must be behind
///   [`crate::PageForm`]), with the message in `props.errors` under `key`, a key of the
///   server's choice (D27). The page after the redirect shows the stored values with the
///   current lock, never the submitted values with a fresh one.
///
/// A body that breaks the schema is a `500`.
pub fn save_conflict(request: &Request, conflict: ConflictResponse, key: &str) -> Answer {
    if conflict.problem().is_some() || key.is_empty() {
        return Answer::failed();
    }
    if is_inertia(request) {
        let message = conflict
            .message
            .filter(|message| !message.trim().is_empty())
            .unwrap_or_else(|| crate::tr(CONFLICT_MESSAGE).to_owned());
        return Answer::from_error(crate::invalid(&xitekit_core::validation_error(
            key, message,
        )));
    }
    match serde_json::to_value(&conflict) {
        Ok(body) => Answer::response(StatusCode::CONFLICT, Json(body)),
        Err(_) => Answer::failed(),
    }
}

/// The message of [`save_conflict`] on an Inertia visit when the conflict has none.
pub const CONFLICT_MESSAGE: &str =
    "Someone else changed this record. Reload the page to see the current version.";

/// The lock a save sent (`updatedAt`, `version`, `locked`; D66, D67), read for
/// [`SaveRequest::conflicts`](xitekit_core::SaveRequest::conflicts) and
/// [`check_locked_state`](crate::check_locked_state), behind [`crate::FormValues`] or not:
/// `FormValues` keeps the lock aside before it moves the values up, so a field of the same
/// name cannot replace it. Nothing fails here: a malformed `locked` does not resolve, a
/// malformed `updatedAt` or `version` does not match, and the save is refused for that. The
/// returned `values` are the body's `values` object when there is one, else empty.
///
/// # Errors
///
/// The framework's error for a body it cannot read (not JSON, oversized).
pub async fn save_lock(request: &mut Request) -> laravel::Result<xitekit_core::SaveRequest> {
    request.load_input().await?;
    let body = request.json().unwrap_or(serde_json::Value::Null);
    let lock = body.get(crate::SAVE_LOCK_KEY).unwrap_or(&body);
    let text = |key: &str| {
        lock.get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    };
    let mut save = xitekit_core::SaveRequest::new(
        body.get("values")
            .and_then(serde_json::Value::as_object)
            .cloned()
            .unwrap_or_default(),
    );
    save.updated_at = text("updatedAt");
    save.version = text("version");
    save.locked = lock.get("locked").map(xitekit_core::LockedState::read);
    Ok(save)
}

/// The answer of a row or global command (`POST {endpoint}/buttons/{name}`, §6a).
///
/// - A JSON client gets `200` with the whole `buttonResponse` (`redirect`, `notify`).
/// - An Inertia visit gets `303 See Other` to `answer.redirect`, or else to `back` (the page
///   that shows the table, a same-origin `localHref`); flash its toasts yourself with
///   [`Answer::flash`].
///
/// A target that is not a same-origin `localHref` is a `500` for both.
///
/// ```no_run
/// use laravel::http::Request;
/// use xitekit_core::{CommandResponse, Toast, ToastType};
/// use xitekit_laravel_rust::{Answer, command_answer};
///
/// async fn archive(request: Request) -> Answer {
///     // ... check scope (404) and ability (403), archive, then:
///     let toast = Toast::new("archived", ToastType::Success, "Archived.");
///     command_answer(&request, CommandResponse::new().toast(toast.clone()), "/admin/items")
///         .flash("toast", toast)
/// }
/// ```
pub fn command_answer(request: &Request, answer: CommandResponse, back: &str) -> Answer {
    if is_inertia(request) {
        let back = LocalHref::parse(back).ok();
        return Answer::visit(answer.redirect.as_ref().or(back.as_ref()));
    }
    Answer::json(&answer)
}

/// The answer of a modal form load (D59): `200` with the bare form (`form.schema.json`), never
/// an Inertia page; a `500` when the form cannot be serialized (an unresolved gate, a broken
/// schema rule). Build it after [`crate::form_load`], with the record loaded through the
/// actor's scope and the fill values of
/// [`LoadRequest::fill_for`](xitekit_core::LoadRequest::fill_for) in `values`.
pub fn form_answer(form: &xitekit_core::Form) -> Answer {
    Answer::json(form)
}

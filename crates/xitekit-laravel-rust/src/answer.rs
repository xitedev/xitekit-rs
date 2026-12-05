//! Answers of a save or a command to the client that sent it (gap 11): the spec's JSON body
//! (`form.schema.json#/$defs/saveResponse`, `command.schema.json#/$defs/buttonResponse`) for a
//! JSON client, a `303 See Other` for an Inertia visit.

use laravel::errors::Errors;
use laravel::http::header::RETRY_AFTER;
use laravel::http::{IntoResponse, Json, Redirect, Request, Response, StatusCode};
use laravel::validation::InvalidInput;
use serde::Serialize;
use serde_json::Value;
use xitekit_core::{
    ButtonRequest, ButtonRouteError, ButtonTarget, CommandResponse, ErrorBody, Key, LocalHref,
    SaveResponse, Table, ValidationError,
};

use crate::ClientClass;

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

    fn json(body: &impl Serialize) -> Self {
        // Serializing checks the body (a `redirect` that is not a `localHref`, an unsafe toast
        // link): it fails closed instead of reaching the client.
        match serde_json::to_value(body) {
            Ok(body) => Self(Kind::Json(Json(body).into_response())),
            Err(_) => Self(Kind::Failed),
        }
    }

    fn visit(target: Option<&LocalHref>) -> Self {
        match target.filter(|target| xitekit_core::check_local_href(target.as_str()).is_ok()) {
            Some(target) => Self(Kind::Visit(
                Redirect::to(target.as_str()).status(StatusCode::SEE_OTHER),
            )),
            None => Self(Kind::Failed),
        }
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

fn is_inertia(request: &Request) -> bool {
    request.header("x-inertia").is_some()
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
        let page = request
            .extension::<crate::PageFormPage>()
            .map(|page_form| &page_form.page);
        return Answer::visit(answer.redirect.as_ref().or(page));
    }
    Answer::json(&answer)
}

/// The answer of a successful row or global command (`POST {endpoint}/buttons/{key}`, D39,
/// D40).
///
/// - A JSON client gets `200` with the whole `buttonResponse` (`redirect`, `notify`).
/// - An Inertia visit gets `303 See Other` to `answer.redirect`, or else back to the table page
///   `back` (its path, a same-origin `localHref`): to the body's `return` when that is a
///   `localHref` of the same path (the page with its query), otherwise to `back`'s bare path
///   ([`ButtonRequest::location`]). The `Referer` is never read. Flash the toasts yourself
///   with [`Answer::flash`].
///
/// `return` is read from the body when the handler loaded it ([`button_request`] does).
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
        let landing = loaded_button_request(request).location(back);
        return Answer::visit(answer.redirect.as_ref().or(landing.as_ref()));
    }
    Answer::json(&answer)
}

/// The button body the handler loaded, or an empty one.
fn loaded_button_request(request: &Request) -> ButtonRequest {
    request
        .json::<Value>()
        .ok()
        .and_then(|body| ButtonRequest::from_body(&body).ok())
        .unwrap_or_default()
}

/// A row or global command call (`POST {endpoint}/buttons/{key}`) read by [`button_request`]:
/// the command D39 resolves, and the row key of a row command.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ButtonCall<'t> {
    /// The command that runs.
    pub target: ButtonTarget<'t>,
    /// The row of a row command (load it through the actor's scope: `404` outside it).
    pub row_key: Option<Key>,
}

/// Reads `POST {endpoint}/buttons/{key}` (D39) in the spec's order:
///
/// 1. neither an Inertia visit (`X-Inertia: true`) nor `X-Xitekit: 1`: `400` (D24);
/// 2. a body that is not an object, or a `rowKey` that is not a key: `422` with the key
///    `rowKey`;
/// 3. the command: with `rowKey` the row `action` of `key`, else the global one; without
///    `rowKey` the global one, else `422 rowKey` when only a row command has the key; else
///    `404` ([`Table::button_target`]).
///
/// Every refusal is a [`CommandRefused`] answered by [`command_errors`] as D40 says: a 422
/// to an Inertia visit is a `303` back to the table page with the message under the command
/// key (a JSON client gets it under `rowKey`), and
/// a `404` is plain JSON `{message}` for every client. Pass `back`, the table page's path,
/// and the table as declared for the resource (an actor without the ability gets the
/// handler's `403`, [`command_refusal`]).
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_core::{Command, CommandResponse, Table};
/// use xitekit_laravel_rust::{Answer, ButtonCall, Refusal};
///
/// async fn button(Params(key): Params<String>, mut request: Request) -> laravel::Result<Answer> {
///     let table = Table::new("items").command(Command::row_action("archive", "Archive"));
///     let call = xitekit_laravel_rust::button_request(&mut request, &table, &key, "/items").await?;
///     // load call.row_key through the actor's scope (else Refusal::NotFound), check the
///     // ability (else Refusal::Forbidden), refuse what the user must read:
///     // return Err(xitekit_laravel_rust::command_refusal(&request, &key, Refusal::Invalid("Only drafts.".into()), "/items"));
///     Ok(xitekit_laravel_rust::command_answer(&request, CommandResponse::new(), "/items"))
/// }
/// ```
///
/// # Errors
///
/// `400`, `422` and `404` as above ([`CommandRefused`] for the last two), and the framework's
/// `413` for an oversized body.
pub async fn button_request<'t>(
    request: &mut Request,
    table: &'t Table,
    key: &str,
    back: &str,
) -> laravel::Result<ButtonCall<'t>> {
    if ClientClass::of(request) == ClientClass::Document {
        return Err(laravel::abort_with(400, "Bad Request"));
    }
    // A JSON client reads the 422 under `rowKey`; an Inertia visit gets the message under the
    // command key, the one key D40 puts in `props.errors`.
    let row_key_error = |request: &Request| {
        let error_key = if is_inertia(request) && xitekit_core::is_command_key(key) {
            key
        } else {
            "rowKey"
        };
        command_refusal(
            request,
            error_key,
            Refusal::Invalid("The row is missing or invalid.".into()),
            back,
        )
    };
    request.load_input().await?;
    let body = match request.json::<Value>() {
        Ok(body) => body,
        Err(error) if error.status() == StatusCode::PAYLOAD_TOO_LARGE => return Err(error),
        // An empty body is a global call; anything that is not JSON is a body of the wrong
        // shape.
        Err(_) if request_body_is_empty(request) => Value::Null,
        Err(_) => return Err(row_key_error(request)),
    };
    let call = ButtonRequest::from_body(&body).map_err(|_| row_key_error(request))?;
    let target = match table.button_target(key, call.row_key.is_some()) {
        Ok(target) => target,
        Err(ButtonRouteError::RowKeyRequired) => return Err(row_key_error(request)),
        Err(_) => return Err(command_refusal(request, key, Refusal::NotFound, back)),
    };
    let row_key = match target {
        ButtonTarget::Row(_) => call.row_key,
        _ => None,
    };
    Ok(ButtonCall { target, row_key })
}

fn request_body_is_empty(request: &Request) -> bool {
    request
        .header("content-length")
        .is_none_or(|length| length.trim() == "0")
}

/// Why a row or global command did not run (D40).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refusal {
    /// `422`: a refusal the user must read (a domain rule), with its message.
    Invalid(String),
    /// `409`: a conflict the user must read.
    Conflict(String),
    /// `429`: rate limited, with the message and the wait in whole seconds (`Retry-After`).
    TooManyAttempts {
        /// The message.
        message: String,
        /// Seconds to wait, at least 1.
        retry_after: u64,
    },
    /// `403`: the actor may not run it.
    Forbidden,
    /// `404`: no such command, or a row outside the actor's scope.
    NotFound,
}

/// A refused command call, rendered by [`command_errors`] (D40). Build it with
/// [`command_refusal`].
#[derive(Debug, Clone)]
pub struct CommandRefused {
    key: String,
    refusal: Refusal,
    location: Option<LocalHref>,
}

impl std::fmt::Display for CommandRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "command `{}` refused: {:?}",
            self.key.escape_debug(),
            self.status()
        )
    }
}

impl std::error::Error for CommandRefused {}

impl CommandRefused {
    fn status(&self) -> StatusCode {
        match self.refusal {
            Refusal::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Refusal::Conflict(_) => StatusCode::CONFLICT,
            Refusal::TooManyAttempts { .. } => StatusCode::TOO_MANY_REQUESTS,
            Refusal::Forbidden => StatusCode::FORBIDDEN,
            Refusal::NotFound => StatusCode::NOT_FOUND,
        }
    }

    fn render(&self) -> Response {
        let message = match &self.refusal {
            Refusal::Invalid(message)
            | Refusal::Conflict(message)
            | Refusal::TooManyAttempts { message, .. } => Some(message.as_str()),
            Refusal::Forbidden | Refusal::NotFound => None,
        };
        // An Inertia visit gets a refusal the user must read as a 303 back, with the message
        // under the command key (D40); 403 and 404 stay plain JSON for every client.
        if let (Some(location), Some(message)) = (&self.location, message) {
            let errors = InvalidInput::new()
                .for_form("default")
                .with(self.key.as_str(), message);
            return Redirect::to(location.as_str())
                .status(StatusCode::SEE_OTHER)
                .with_errors(errors)
                .into_response();
        }
        let status = self.status();
        let mut response = match &self.refusal {
            Refusal::Invalid(message) => {
                let body = ValidationError::new().error(self.key.clone(), message.clone());
                (status, Json(body)).into_response()
            }
            Refusal::Conflict(message) | Refusal::TooManyAttempts { message, .. } => {
                (status, Json(ErrorBody::new(message.clone()))).into_response()
            }
            Refusal::Forbidden => (status, Json(xitekit_core::forbidden())).into_response(),
            Refusal::NotFound => (status, Json(xitekit_core::not_found())).into_response(),
        };
        if let Refusal::TooManyAttempts { retry_after, .. } = self.refusal {
            response
                .headers_mut()
                .insert(RETRY_AFTER, retry_after.max(1).into());
        }
        response
    }
}

/// A refused row or global command call (D40), as a `laravel::Error` the handler returns.
/// `key` is the error key: the command key (`mark-paid`) or `rowKey`; `back` is the table
/// page's path.
///
/// - An Inertia visit gets `303` back to the table page (the body's `return` when it is that
///   page, else `back`'s path, [`ButtonRequest::location`]) for a 422, 409 or 429, without
///   `Retry-After`, the message flashed into `props.errors` of the next visit under `key`.
/// - A plain-JSON client gets `422` with `{errors: {key: [message]}}`, `409` with `{message}`
///   or `429` with `Retry-After` and `{message}`.
/// - `403` and `404` are plain JSON `{message}` for every client, never an error page.
///
/// Never put a password, a secret or a submitted value in a message. Register
/// [`command_errors`] so the error renders this way.
pub fn command_refusal(
    request: &Request,
    key: &str,
    refusal: Refusal,
    back: &str,
) -> laravel::Error {
    let location = is_inertia(request)
        .then(|| loaded_button_request(request).location(back))
        .flatten();
    let refused = CommandRefused {
        key: key.to_owned(),
        refusal,
        location,
    };
    let status = refused.status();
    laravel::Error::new(status, refused)
}

/// Register the rendering of [`CommandRefused`] ([`command_refusal`], [`button_request`]).
pub fn command_errors(errors: &mut Errors) -> &mut Errors {
    errors.render(|error: &CommandRefused, _request, _status| Some(error.render()))
}

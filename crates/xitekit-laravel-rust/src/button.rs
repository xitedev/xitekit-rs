//! Row and global `action` calls, `POST {endpoint}/buttons/{key}` (D39), and their answers per
//! client (D40).

use laravel::http::{IntoResponse, Json, Redirect, Request, StatusCode};
use laravel::rate_limit::TooManyAttempts;
use laravel::validation::InvalidInput;
use serde_json::Value;
use xitekit_core::{ButtonCall, ButtonRefusal, Command, CommandResponse, Key, LocalHref, Table};

use crate::{Answer, Client, THROTTLE_BODY};

/// A row or global `action` call that resolved to a command of the table (D39), with the
/// answers D40 gives it. Build it with [`button_request`].
#[derive(Debug)]
pub struct Button<'t> {
    command: &'t Command,
    row_key: Option<Key>,
    location: LocalHref,
    client: Client,
}

impl<'t> Button<'t> {
    /// The command that runs.
    #[must_use]
    pub fn command(&self) -> &'t Command {
        self.command
    }

    /// The row of a row command (load it through the actor scope, 404 outside it); `None` for
    /// a global command.
    #[must_use]
    pub fn row_key(&self) -> Option<&Key> {
        self.row_key.as_ref()
    }

    /// Where the `303` of an Inertia visit lands: the body's `return` when it is a `localHref`
    /// of the table page, else the table page's path (D40). Never the `Referer`.
    #[must_use]
    pub fn location(&self) -> &LocalHref {
        &self.location
    }

    /// Success. A plain-JSON client gets `200` with `buttonResponse`; an Inertia visit gets
    /// `303` to `answer.redirect` (a `localHref`) or else to [`location`](Self::location).
    /// Flash the toasts of an Inertia visit with [`Answer::flash`]. A target that is not a
    /// `localHref` is a `500` for both.
    pub fn answer(&self, answer: CommandResponse) -> Answer {
        if self.client == Client::Inertia {
            return Answer::visit(Some(answer.redirect.as_ref().unwrap_or(&self.location)));
        }
        Answer::json(&answer)
    }

    /// A refusal the user must read (D40), such as a domain rule: a plain-JSON client gets
    /// `422` with the message under the command key (`validation-error.schema.json`); an
    /// Inertia visit gets `303` to [`location`](Self::location) and the message in
    /// `props.errors` of the next visit, under the command key. Never put submitted input in
    /// the message.
    pub fn refuse(&self, message: impl Into<String>) -> Answer {
        let message = message.into();
        if self.client == Client::Inertia {
            return self.back_with(message);
        }
        let body = xitekit_core::validation_error(self.command.key.clone(), message);
        Answer::response(StatusCode::UNPROCESSABLE_ENTITY, Json(body))
    }

    /// A conflict (D40): a plain-JSON client gets `409` with `{message}`; an Inertia visit is
    /// answered as [`refuse`](Self::refuse).
    pub fn conflict(&self, message: impl Into<String>) -> Answer {
        let message = message.into();
        if self.client == Client::Inertia {
            return self.back_with(message);
        }
        Answer::response(
            StatusCode::CONFLICT,
            Json(xitekit_core::ErrorBody::new(message)),
        )
    }

    /// A call over a rate limit (D26, D40, D50): a plain-JSON client gets `429` with
    /// `Retry-After` and `{"message": "Too Many Attempts."}`; an Inertia visit gets `303` to
    /// [`location`](Self::location), without `Retry-After`, and `message(seconds)` under the
    /// command key in the next visit.
    pub fn throttled(&self, error: &TooManyAttempts, message: impl Fn(u64) -> String) -> Answer {
        let wait = std::time::Duration::from(error.retry_after());
        let seconds = u64::try_from(wait.as_millis().div_ceil(1_000))
            .unwrap_or(u64::MAX)
            .max(1);
        if self.client == Client::Inertia {
            return self.back_with(message(seconds));
        }
        let mut response = (
            StatusCode::TOO_MANY_REQUESTS,
            Json(xitekit_core::ErrorBody::new(THROTTLE_BODY)),
        )
            .into_response();
        response
            .headers_mut()
            .insert(laravel::http::header::RETRY_AFTER, seconds.into());
        Answer::response(StatusCode::TOO_MANY_REQUESTS, response)
    }

    /// `403` with `{message}` for every client, an Inertia visit included: never an error page
    /// and never a redirect (D40).
    pub fn forbidden(&self) -> Answer {
        error_body(StatusCode::FORBIDDEN, xitekit_core::forbidden())
    }

    /// `404` with `{message}` for every client (a row outside the actor's scope; D40).
    pub fn not_found(&self) -> Answer {
        error_body(StatusCode::NOT_FOUND, xitekit_core::not_found())
    }

    fn back_with(&self, message: String) -> Answer {
        let errors = InvalidInput::new()
            .for_form("default")
            .with(self.command.key.as_str(), message);
        Answer::response(
            StatusCode::SEE_OTHER,
            Redirect::to(self.location.as_str())
                .status(StatusCode::SEE_OTHER)
                .with_errors(errors),
        )
    }
}

fn error_body(status: StatusCode, body: xitekit_core::ErrorBody) -> Answer {
    Answer::response(status, Json(body))
}

/// The call `POST {endpoint}/buttons/{key}` of a row or global `action` command (D39), read
/// in this order:
///
/// 1. a document request (neither `X-Inertia: true` nor `X-Xitekit: 1`, D48) is `400`;
/// 2. a body that is not a JSON object is `400` `{message}`. Only `rowKey` and `return` are
///    read; any other key is ignored (D39);
/// 3. the command: [`Table::button_call`] (`404` for a key that has no row or global
///    `action` sent to the actor, `422` under `rowKey` when only a row command has the key and
///    the body names no row). A `rowKey` that is not a `common.schema.json#/$defs/key` names
///    no row: `404` for a row command.
///
/// `page` is the table page (a `localHref`, such as `/admin/items`): with the body's `return`
/// it gives the `Location` of an Inertia visit's `303` ([`xitekit_core::landing`]). Widget
/// tables are called as plain JSON and never get a `303`.
///
/// The refusals are answered as D40 says for the client: plain JSON `{message}` (or the 422
/// body for a JSON client), never an error page; a missing `rowKey` on an Inertia visit is the
/// `303` back with the message under the command key.
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_core::{Command, CommandResponse, Table};
/// use xitekit_laravel_rust::{Answer, button_request};
///
/// async fn button(Params(key): Params<String>, mut request: Request) -> Result<Answer, Answer> {
///     let table = Table::new("items").command(Command::row_action("archive", "Archive"));
///     let button = button_request(&mut request, &table, &key, "/admin/items").await?;
///     // load button.row_key() through the actor scope (else `button.not_found()`), check the
///     // ability (else `button.forbidden()`), refuse with `button.refuse(..)`, then:
///     Ok(button.answer(CommandResponse::new()))
/// }
/// ```
///
/// # Errors
///
/// The [`Answer`] to send instead: `400`, `404` or the `rowKey` refusal.
pub async fn button_request<'t>(
    request: &mut Request,
    table: &'t Table,
    key: &str,
    page: &str,
) -> Result<Button<'t>, Answer> {
    let client = Client::of(request);
    let bad = |message: &str| {
        Answer::response(
            StatusCode::BAD_REQUEST,
            Json(xitekit_core::ErrorBody::new(message)),
        )
    };
    if client == Client::Document {
        return Err(bad("Bad Request"));
    }
    let Ok(page) = LocalHref::parse(page) else {
        return Err(Answer::failed());
    };
    let invalid = "The command request is invalid.";
    if let Err(error) = request.load_input().await {
        if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
            return Err(Answer::from_error(error));
        }
        return Err(bad(invalid));
    }
    let body = match request.content() {
        Some(bytes) if !bytes.is_empty() => serde_json::from_slice::<Value>(bytes).ok(),
        _ => Some(Value::Object(serde_json::Map::new())),
    };
    let Some(Value::Object(body)) = body else {
        return Err(bad(invalid));
    };
    let return_to = body.get("return").and_then(Value::as_str);
    let location = xitekit_core::landing(&page, return_to);
    let row_key = body.get("rowKey").map(|value| {
        serde_json::from_value::<Key>(value.clone())
            .ok()
            .filter(|key| key.problem().is_none())
    });
    let not_found = || error_body(StatusCode::NOT_FOUND, xitekit_core::not_found());
    // A `rowKey` that is not a key still says "a row": it is routed as one and names none.
    match table.button_call(key, row_key.is_some()) {
        Ok(ButtonCall::Row(command)) => match row_key.flatten() {
            Some(row_key) => Ok(Button {
                command,
                row_key: Some(row_key),
                location,
                client,
            }),
            None => Err(not_found()),
        },
        Ok(ButtonCall::Global(command)) => Ok(Button {
            command,
            row_key: None,
            location,
            client,
        }),
        Err(ButtonRefusal::RowKeyMissing) => {
            let message = "The row key is required.";
            if client == Client::Inertia {
                let errors = InvalidInput::new().for_form("default").with(key, message);
                return Err(Answer::response(
                    StatusCode::SEE_OTHER,
                    Redirect::to(location.as_str())
                        .status(StatusCode::SEE_OTHER)
                        .with_errors(errors),
                ));
            }
            Err(Answer::response(
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(xitekit_core::validation_error("rowKey", message)),
            ))
        }
        Err(_) => Err(not_found()),
    }
}

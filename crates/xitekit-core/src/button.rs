//! Row and global `action` calls, `POST {endpoint}/buttons/{key}` (D39, D40): the body as a
//! server reads it, which command it runs, and where an Inertia visit lands.

use serde::Serialize;
use serde_json::Value;

use crate::command::{Command, CommandKind};
use crate::common::{Key, LocalHref};
use crate::table::Table;

/// The body of `POST {endpoint}/buttons/{key}` (`command.schema.json#/$defs/buttonRequest`
/// with `rowKey`, `#/$defs/globalButtonRequest` without), read as D39 asks a server to read
/// it: keys other than `rowKey` and `return` are ignored, and a `return` that is not a
/// `localHref` is ignored, never followed (D40).
///
/// ```
/// use serde_json::json;
/// use xitekit_core::ButtonRequest;
///
/// let request = ButtonRequest::from_body(&json!({"rowKey": 7, "return": "/items?page=2", "x": 1})).unwrap();
/// assert_eq!(request.row_key, Some(7.into()));
/// assert_eq!(request.return_to.unwrap().as_str(), "/items?page=2");
///
/// let global = ButtonRequest::from_body(&json!({"return": "https://evil.example/"})).unwrap();
/// assert!(global.row_key.is_none() && global.return_to.is_none());
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ButtonRequest {
    /// The row, for a row command; absent for a global one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row_key: Option<Key>,
    /// The table page URL the client is on (D40), when it is a `localHref`.
    #[serde(rename = "return", skip_serializing_if = "Option::is_none")]
    pub return_to: Option<LocalHref>,
}

/// A body of `POST {endpoint}/buttons/{key}` that is not an object, or whose `rowKey` is not a
/// `common.schema.json#/$defs/key`: answer `422` with the key `rowKey`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct InvalidButtonRequest;

impl std::fmt::Display for InvalidButtonRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the command request is invalid")
    }
}

impl std::error::Error for InvalidButtonRequest {}

impl ButtonRequest {
    /// A global call (`{}`).
    #[must_use]
    pub fn global() -> Self {
        Self::default()
    }

    /// A call for the row `key`.
    #[must_use]
    pub fn row(key: impl Into<Key>) -> Self {
        Self {
            row_key: Some(key.into()),
            return_to: None,
        }
    }

    /// With `return`, the page URL a 303 lands on (D40).
    #[must_use]
    pub fn return_to(mut self, href: impl Into<LocalHref>) -> Self {
        self.return_to = Some(href.into());
        self
    }

    /// Reads a JSON body. `null` (no body) is a global call.
    ///
    /// # Errors
    ///
    /// [`InvalidButtonRequest`] for a body that is not an object or `null`, or a `rowKey` that
    /// is not a key.
    pub fn from_body(body: &Value) -> Result<Self, InvalidButtonRequest> {
        let object = match body {
            Value::Null => return Ok(Self::global()),
            Value::Object(object) => object,
            _ => return Err(InvalidButtonRequest),
        };
        let row_key = match object.get("rowKey") {
            None => None,
            Some(key) => {
                Some(serde_json::from_value::<Key>(key.clone()).map_err(|_| InvalidButtonRequest)?)
            }
        };
        let return_to = object
            .get("return")
            .and_then(Value::as_str)
            .and_then(|href| LocalHref::parse(href).ok());
        Ok(Self { row_key, return_to })
    }

    /// The `Location` of the 303 that answers an Inertia visit of this call (D40): `return`
    /// when its path is the path of `page` (the table page), otherwise `page`'s path without
    /// its query. `None` when `page` is not a `localHref`. A `redirect` the handler asks for wins
    /// over both; [`ButtonRequest`] never reads the `Referer`.
    ///
    /// ```
    /// use xitekit_core::ButtonRequest;
    ///
    /// let back = ButtonRequest::global().return_to("/items?sort=-id&page=2");
    /// assert_eq!(back.location("/items").unwrap().as_str(), "/items?sort=-id&page=2");
    /// let elsewhere = ButtonRequest::global().return_to("/admin/users");
    /// assert_eq!(elsewhere.location("/items?page=3").unwrap().as_str(), "/items");
    /// ```
    #[must_use]
    pub fn location(&self, page: &str) -> Option<LocalHref> {
        let path =
            |href: &str| -> String { href.split(['?', '#']).next().unwrap_or_default().to_owned() };
        let page = LocalHref::parse(page).ok()?;
        let page_path = path(page.as_str());
        match &self.return_to {
            Some(back) if path(back.as_str()) == page_path => Some(back.clone()),
            _ => LocalHref::parse(page_path).ok(),
        }
    }
}

/// The command a `POST {endpoint}/buttons/{key}` runs ([`Table::button_target`], D39).
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum ButtonTarget<'t> {
    /// The row `action` of that key; load the row through the actor's scope (404 outside it).
    Row(&'t Command),
    /// The global `action` of that key; the table scope applies to what it touches.
    Global(&'t Command),
}

impl<'t> ButtonTarget<'t> {
    /// The command.
    #[must_use]
    pub fn command(self) -> &'t Command {
        match self {
            Self::Row(command) | Self::Global(command) => command,
        }
    }
}

/// Why a `POST {endpoint}/buttons/{key}` runs nothing (D39).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ButtonRouteError {
    /// No row or global `action` of that key: `404`.
    NotFound,
    /// Only a row `action` has that key and the body has no `rowKey`: `422` with the key
    /// `rowKey`.
    RowKeyRequired,
}

impl Table {
    /// The row or global `action` that `POST {endpoint}/buttons/{key}` runs for a body with
    /// (`has_row_key`) or without a `rowKey`, in D39's order: with `rowKey`, the row command,
    /// else the global one; without, the global command, else `422 rowKey` if a row command has
    /// the key; else `404`. Only commands the actor is sent count (visible, every permission
    /// resolved and held); call it on the table as declared for the resource, so an actor
    /// without the ability gets the handler's `403`, not a `404`.
    ///
    /// ```
    /// use xitekit_core::{ButtonRouteError, ButtonTarget, Command, CommandKind, CommandScope, Table};
    ///
    /// let table = Table::new("items")
    ///     .command(Command::row_action("archive", "Archive"))
    ///     .command(Command::new("archive", CommandScope::Global, CommandKind::Action))
    ///     .command(Command::row_action("publish", "Publish"));
    /// assert!(matches!(table.button_target("archive", true), Ok(ButtonTarget::Row(_))));
    /// assert!(matches!(table.button_target("archive", false), Ok(ButtonTarget::Global(_))));
    /// assert_eq!(table.button_target("publish", false), Err(ButtonRouteError::RowKeyRequired));
    /// assert_eq!(table.button_target("nope", true), Err(ButtonRouteError::NotFound));
    /// ```
    ///
    /// # Errors
    ///
    /// [`ButtonRouteError`].
    pub fn button_target(
        &self,
        key: &str,
        has_row_key: bool,
    ) -> Result<ButtonTarget<'_>, ButtonRouteError> {
        fn find<'a>(list: Option<&'a Vec<Command>>, key: &str) -> Option<&'a Command> {
            list.into_iter().flatten().find(|command| {
                command.key == key && command.kind == CommandKind::Action && command.is_visible()
            })
        }
        let buttons = self.buttons.as_ref();
        let row = find(buttons.and_then(|b| b.row.as_ref()), key);
        let global = find(buttons.and_then(|b| b.global.as_ref()), key);
        match (has_row_key, row, global) {
            (true, Some(row), _) => Ok(ButtonTarget::Row(row)),
            (_, _, Some(global)) => Ok(ButtonTarget::Global(global)),
            (false, Some(_), None) => Err(ButtonRouteError::RowKeyRequired),
            _ => Err(ButtonRouteError::NotFound),
        }
    }
}

//! Error bodies: 403 / 404 (`common.schema.json#/$defs/errorBody`) and 422
//! (`validation-error.schema.json`).

use std::collections::BTreeMap;

use serde::ser::Error as _;
use serde::{Deserialize, Serialize, Serializer};

/// Body of a 403 or 404: exactly `{message}`. The text is not part of the contract and must
/// not carry data the actor may not see.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct ErrorBody {
    /// Message.
    pub message: String,
}

impl ErrorBody {
    /// A body with `message`.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// The fixed 403 body.
#[must_use]
pub fn forbidden() -> ErrorBody {
    ErrorBody::new(crate::lang::text("This action is unauthorized.", &[]))
}

/// The fixed 404 body.
#[must_use]
pub fn not_found() -> ErrorBody {
    ErrorBody::new(crate::lang::text("Not Found", &[]))
}

/// Body of a 422: `{message?, errors}` with dotted keys (`name`, `name.uk`, `items.0.qty`,
/// `filter.status`) and at least one message per key.
///
/// A body that breaks these rules (no errors, a key in bracket notation, an empty list or
/// message) fails to serialize and to deserialize ([`problem`](Self::problem)).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(
    rename_all = "camelCase",
    deny_unknown_fields,
    try_from = "ValidationErrorWire"
)]
#[non_exhaustive]
pub struct ValidationError {
    /// Summary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Messages by dotted path.
    pub errors: BTreeMap<String, Vec<String>>,
}

impl ValidationError {
    /// No errors yet. A 422 needs at least one; see [`is_empty`](Self::is_empty).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a message for a dotted key such as `email` or `items.0.qty`.
    #[must_use]
    pub fn error(mut self, key: impl Into<String>, message: impl Into<String>) -> Self {
        self.errors
            .entry(key.into())
            .or_default()
            .push(message.into());
        self
    }

    /// Set the summary message.
    #[must_use]
    pub fn message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// Whether there are no errors.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.errors.is_empty()
    }

    /// What makes this body invalid, if anything: no errors, a key that is not a dotted path
    /// (`items[0]`), a key without messages, or an empty message or summary.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if self.errors.is_empty() {
            return Some("a 422 body needs at least one error".into());
        }
        if self.message.as_deref() == Some("") {
            return Some("the 422 message is empty".into());
        }
        self.errors.iter().find_map(|(key, messages)| {
            if !is_error_key(key) {
                Some(format!("error key `{key}` is not a dotted path"))
            } else if messages.is_empty() || messages.iter().any(String::is_empty) {
                Some(format!("error key `{key}` needs non-empty messages"))
            } else {
                None
            }
        })
    }
}

impl ValidationError {
    /// The same errors as the `props.errors` of a page visit (D23): one message string per
    /// key, several messages joined with a single space. The 422 body keeps the lists.
    ///
    /// ```
    /// use xitekit_core::ValidationError;
    ///
    /// let error = ValidationError::new()
    ///     .error("password", "The password is too short.")
    ///     .error("password", "The password needs a digit.");
    /// assert_eq!(
    ///     error.page_errors()["password"],
    ///     "The password is too short. The password needs a digit."
    /// );
    /// ```
    #[must_use]
    pub fn page_errors(&self) -> crate::PageErrors {
        self.errors
            .iter()
            .map(|(key, messages)| (key.clone(), join_messages(messages)))
            .collect()
    }
}

/// The messages of one key as one `props.errors` message (D23): the non-empty messages joined
/// with a single space.
#[must_use]
pub fn join_messages<S: AsRef<str>>(messages: &[S]) -> String {
    messages
        .iter()
        .map(AsRef::as_ref)
        .filter(|message| !message.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ValidationErrorWire {
    #[serde(default)]
    message: Option<String>,
    errors: BTreeMap<String, Vec<String>>,
}

impl TryFrom<ValidationErrorWire> for ValidationError {
    type Error = String;

    fn try_from(wire: ValidationErrorWire) -> Result<Self, String> {
        let error = Self {
            message: wire.message,
            errors: wire.errors,
        };
        error.problem().map_or(Ok(error), Err)
    }
}

impl Serialize for ValidationError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Out<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            message: Option<&'a String>,
            errors: &'a BTreeMap<String, Vec<String>>,
        }
        if let Some(problem) = self.problem() {
            return Err(S::Error::custom(problem));
        }
        Out {
            message: self.message.as_ref(),
            errors: &self.errors,
        }
        .serialize(serializer)
    }
}

/// A 422 body with one error for `key`, with `message` also as the summary.
pub fn validation_error(key: impl Into<String>, message: impl Into<String>) -> ValidationError {
    let message = message.into();
    ValidationError::new()
        .message(message.clone())
        .error(key, message)
}

/// An error bag key: the dotted paths of `validation-error.schema.json` (`email`, `name.uk`,
/// `items.0.qty`), never brackets. The first segment may also hold `-` after its first
/// character, so a command key such as `mark-paid` can carry a message (D40).
pub(crate) fn is_error_key(key: &str) -> bool {
    let first = |part: &str| {
        part.bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    let identifier = |part: &str| {
        part.bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    };
    let index = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let locale = |part: &str| {
        let (language, region) = part.split_once('-').unwrap_or((part, ""));
        (2..=3).contains(&language.len())
            && language.bytes().all(|b| b.is_ascii_lowercase())
            && (region.is_empty()
                || (region.len() == 2 && region.bytes().all(|b| b.is_ascii_uppercase())))
            && (part.contains('-') == !region.is_empty())
    };
    let mut parts = key.split('.');
    parts.next().is_some_and(first)
        && parts.all(|part| identifier(part) || index(part) || locale(part))
}

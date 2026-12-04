//! Error bodies: 403 / 404 (`common.schema.json#/$defs/errorBody`) and 422
//! (`validation-error.schema.json`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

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
    ErrorBody::new("This action is unauthorized.")
}

/// The fixed 404 body.
#[must_use]
pub fn not_found() -> ErrorBody {
    ErrorBody::new("Not Found")
}

/// Body of a 422: `{message?, errors}` with dotted keys (`name`, `name.uk`, `items.0.qty`,
/// `filter.status`) and at least one message per key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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
}

/// A 422 body with one error for `key`, with `message` also as the summary.
pub fn validation_error(key: impl Into<String>, message: impl Into<String>) -> ValidationError {
    let message = message.into();
    ValidationError::new()
        .message(message.clone())
        .error(key, message)
}

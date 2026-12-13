//! The error of a tool call: a stable code an agent can branch on, a message, and the field
//! errors or blockers of an action. An internal error never shows its cause.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The stable codes of [`ToolError`] (D243 item 9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ToolErrorCode {
    /// Not permitted, or an unknown tool (one answer for both).
    Forbidden,
    /// No such record within the actor's reach.
    NotFound,
    /// Arguments that do not match.
    Invalid,
    /// A changed record, a reused idempotency key, a running call.
    Conflict,
    /// The action's own rules refuse it now.
    Blocked,
    /// Too many calls; retry after `retry_after` seconds.
    RateLimited,
    /// An apply of a destructive tool without `confirm`, `reason` or `confirm_token`.
    ConfirmRequired,
    /// A confirm token that is forged, for another call, expired or used.
    ConfirmInvalid,
    /// A service outside the application failed.
    UpstreamError,
    /// Anything else; the cause goes only to the log.
    Internal,
}

/// The error of a tool call, as the agent sees it. Deserializes too, so a store can replay a
/// settled error ([`Settle::Failed`](crate::tool::Settle::Failed)).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ToolError {
    /// The stable code.
    pub code: ToolErrorCode,
    /// A message for the agent, never a secret or an internal cause.
    pub message: String,
    /// Field errors, by argument path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field_errors: Option<Map<String, Value>>,
    /// The action's blockers (a dry run's or an apply's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blockers: Option<Value>,
    /// Seconds to wait, on `rate_limited`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after: Option<u64>,
}

impl ToolError {
    /// An error with `code` and `message`.
    pub fn new(code: ToolErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            field_errors: None,
            blockers: None,
            retry_after: None,
        }
    }

    /// An unknown tool, or one the actor's permissions leave out: one answer for both.
    #[must_use]
    pub fn unknown_tool() -> Self {
        Self::new(
            ToolErrorCode::Forbidden,
            "Unknown tool, or not available to this token.",
        )
    }

    /// Arguments that do not match, under `field`.
    pub fn invalid(field: impl Into<String>, message: impl Into<String>) -> Self {
        let mut fields = Map::new();
        fields.insert(
            field.into(),
            Value::Array(vec![Value::String(message.into())]),
        );
        Self {
            field_errors: Some(fields),
            ..Self::new(ToolErrorCode::Invalid, "The arguments are invalid.")
        }
    }

    /// Too many calls.
    #[must_use]
    pub fn rate_limited(retry_after: u64) -> Self {
        Self {
            retry_after: Some(retry_after),
            ..Self::new(
                ToolErrorCode::RateLimited,
                "Too many tool calls; retry later.",
            )
        }
    }

    /// An internal error: the message says nothing of the cause.
    #[must_use]
    pub fn internal() -> Self {
        Self::new(ToolErrorCode::Internal, "Internal error.")
    }

    /// The error as JSON.
    #[must_use]
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or_else(|_| serde_json::json!({ "code": "internal" }))
    }
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ToolError {}

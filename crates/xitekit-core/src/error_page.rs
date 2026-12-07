//! Props of the `XitekitError` Inertia page (D127, `page.schema.json#/$defs/errorProps`).
//!
//! An HTTP error answered to a page `GET` (an Inertia visit or a full page load) is the page
//! [`XITEKIT_ERROR_COMPONENT`](crate::XITEKIT_ERROR_COMPONENT) with [`ErrorProps`]. Plain-JSON
//! calls keep their `errorBody` answers (D24, D26, D50), refused Inertia commands are JSON (D40),
//! failed submits redirect back (D20, D26) and a version mismatch is `X-Inertia-Location` (D30).

use serde::{Deserialize, Serialize};

use crate::common::MAX_PLAIN_TEXT;
use crate::page::{PageErrors, errors_problem};
use crate::shared::SharedProps;

/// Longest `retryAfter`, in seconds (one day).
pub const MAX_RETRY_AFTER: u64 = 86_400;
/// Longest `reference`, in characters.
pub const MAX_REFERENCE: usize = 64;

/// Props of an HTTP error page (D127): `{status, message, retryAfter?, reference?, xk?, errors?}`.
///
/// `message` is plain text for the visitor: on a `5xx` a generic text ([`ErrorProps::generic`]),
/// never exception, query, provider or trace text. `retryAfter` only on `429` and `503`, and
/// whenever the answer carries `Retry-After`. `reference` is an opaque support id (a request or
/// incident id). Serializing and reading check every rule.
///
/// ```
/// use xitekit_core::ErrorProps;
///
/// let props = ErrorProps::generic(429).retry_after(30).reference("req-42");
/// let json = serde_json::to_value(&props).unwrap();
/// assert_eq!(json["retryAfter"], 30);
/// assert!(serde_json::to_value(ErrorProps::generic(404).retry_after(30)).is_err());
/// assert!(serde_json::to_value(ErrorProps::generic(500).reference("at Kernel.php:42")).is_err());
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
// `remote = "Self"`: the derives become inherent functions wrapped by the checked impls below.
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct ErrorProps {
    /// The answer's HTTP status, 400 to 599.
    pub status: u16,
    /// Server-localized plain text, not empty.
    pub message: String,
    /// Whole seconds to wait, 1 to [`MAX_RETRY_AFTER`], on `429` and `503` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after: Option<u64>,
    /// Opaque support id, `^[A-Za-z0-9][A-Za-z0-9._:-]{0,63}$`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// Shared props, when the adapter builds them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xk: Option<SharedProps>,
    /// The Inertia error bag, when the adapter builds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub errors: Option<PageErrors>,
}

impl ErrorProps {
    /// Props with `status` and `message`.
    #[must_use]
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            retry_after: None,
            reference: None,
            xk: None,
            errors: None,
        }
    }

    /// Props with the generic English text of `status` ([`generic_error_message`]).
    #[must_use]
    pub fn generic(status: u16) -> Self {
        Self::new(status, generic_error_message(status))
    }

    /// The wait in whole seconds, from the answer's `Retry-After`.
    #[must_use]
    pub fn retry_after(mut self, seconds: u64) -> Self {
        self.retry_after = Some(seconds);
        self
    }

    /// The support id the visitor can quote.
    #[must_use]
    pub fn reference(mut self, reference: impl Into<String>) -> Self {
        self.reference = Some(reference.into());
        self
    }

    /// Shared props, for an adapter that builds the whole page.
    #[must_use]
    pub fn shared(mut self, xk: SharedProps) -> Self {
        self.xk = Some(xk);
        self
    }

    /// Why these props break `page.schema.json#/$defs/errorProps`, if they do.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if !(400..=599).contains(&self.status) {
            return Some(format!(
                "error page status {} is not 400 to 599",
                self.status
            ));
        }
        if self.message.is_empty() || self.message.chars().count() > MAX_PLAIN_TEXT {
            return Some("error page message is empty or too long".into());
        }
        if let Some(seconds) = self.retry_after {
            if !(1..=MAX_RETRY_AFTER).contains(&seconds) {
                return Some(format!(
                    "retryAfter {seconds} is not 1 to {MAX_RETRY_AFTER}"
                ));
            }
            if !matches!(self.status, 429 | 503) {
                return Some(format!("retryAfter on a {} error page", self.status));
            }
        }
        if let Some(reference) = &self.reference
            && !is_error_reference(reference)
        {
            return Some("error page reference is not an opaque support id".into());
        }
        self.errors.as_ref().and_then(errors_problem)
    }
}

impl Serialize for ErrorProps {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        ErrorProps::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for ErrorProps {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let props = ErrorProps::deserialize(deserializer)?;
        match props.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(props),
        }
    }
}

/// Whether `reference` is an opaque support id (D127): `^[A-Za-z0-9][A-Za-z0-9._:-]{0,63}$`,
/// so no space, slash or backslash of a path or trace line passes.
#[must_use]
pub fn is_error_reference(reference: &str) -> bool {
    let bytes = reference.as_bytes();
    bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        && bytes.len() <= MAX_REFERENCE
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

/// The generic English text of an error status: never anything about the failure itself.
/// `5xx` statuses other than `503` read "Server Error".
#[must_use]
pub fn generic_error_message(status: u16) -> &'static str {
    match status {
        400 => "Bad Request",
        401 => "Unauthenticated.",
        403 => "This action is unauthorized.",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        419 => "Page Expired",
        422 => "Unprocessable Content",
        423 => "Locked",
        429 => "Too Many Attempts.",
        503 => "Service Unavailable",
        500..=599 => "Server Error",
        _ => "Error",
    }
}

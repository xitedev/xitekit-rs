//! D127 error pages: the `XitekitError` Inertia page for HTTP errors answered to page `GET`s.

use std::sync::Arc;

use laravel::errors::Errors;
use laravel::http::header::{CONTENT_LENGTH, CONTENT_TYPE, RETRY_AFTER};
use laravel::http::{IntoResponse, Request, Response};
use xitekit_core::{ErrorProps, MAX_RETRY_AFTER, XITEKIT_ERROR_COMPONENT};

use crate::Client;

type Message = dyn Fn(u16, &Request) -> Option<String> + Send + Sync;
type Reference = dyn Fn(&Request) -> Option<String> + Send + Sync;

/// The D127 error pages: every HTTP error (400 to 599) the error handler answers to a page `GET`
/// (an Inertia visit or a full page load, `GET` or `HEAD`) becomes the Inertia page
/// `XitekitError` with [`ErrorProps`]: `status`, a plain-text `message`, `retryAfter` on `429`
/// and `503` whenever the answer carries `Retry-After`, and an optional `reference`. The shared
/// props (`xk`) come from the Inertia middleware as on any page.
///
/// - **Message.** [`xitekit_core::generic_error_message`] unless [`ErrorPages::message`] gives
///   one (for example the localized text of the status). It is never the error's own text, so
///   no exception, query or trace text reaches the page, debug builds included. A `5xx` message
///   must stay generic.
/// - **Reference.** [`ErrorPages::reference`] (such as the request id the logs carry); a value
///   that is no opaque support id (`^[A-Za-z0-9][A-Za-z0-9._:-]{0,63}$`) is left out.
/// - **Retry wait.** A `Retry-After` in seconds or as an HTTP-date, rounded up and capped at a
///   day; an unreadable one sends no `retryAfter`.
/// - **Left alone:** plain-JSON calls (`X-Xitekit: 1`: their `errorBody`, D24, D26, D50), any
///   request that expects JSON, other methods (refused commands, D40; failed submits are a
///   `303`, D20), redirects and version answers (D30), and requests the Inertia middleware
///   does not handle: errors raised before it, a `405`, and an unknown URL unless the web
///   routes end with `route.fallback(async || Err::<(), _>(xitekit_laravel_rust::not_found()))`
///   (laravel-rust's own fallback runs outside the route middleware).
/// - **Replaced:** every other error answer of a page `GET`, an application's own error page
///   from `errors.render` included.
///
/// Take `reference` from an id the server generates (a request id set by your own middleware or
/// a trusted proxy), not from a client header taken as is.
///
/// Register it last in `with_errors`, after the renderers whose answers it adapts:
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_laravel_rust::ErrorPages;
///
/// Application::configure().with_errors(|errors, _| {
///     xitekit_laravel_rust::json_call_errors(errors);
///     ErrorPages::new()
///         .reference(|request| request.header("x-request-id").map(str::to_owned))
///         .register(errors);
/// });
/// ```
#[derive(Clone, Default)]
#[must_use]
pub struct ErrorPages {
    message: Option<Arc<Message>>,
    reference: Option<Arc<Reference>>,
}

impl std::fmt::Debug for ErrorPages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ErrorPages")
            .field("message", &self.message.is_some())
            .field("reference", &self.reference.is_some())
            .finish()
    }
}

impl ErrorPages {
    /// Error pages with the generic English messages and no reference.
    pub fn new() -> Self {
        Self::default()
    }

    /// The message of a status (`None`: the generic one). Server-localized plain text that says
    /// nothing about the failure; on a `5xx` a generic text.
    pub fn message(
        mut self,
        message: impl Fn(u16, &Request) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.message = Some(Arc::new(message));
        self
    }

    /// The support id of a request, such as its request id.
    pub fn reference(
        mut self,
        reference: impl Fn(&Request) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.reference = Some(Arc::new(reference));
        self
    }

    /// Register the pages with the error handler.
    pub fn register(self, errors: &mut Errors) -> &mut Errors {
        errors.respond(move |response, _error, request| self.answer(response, request))
    }

    /// The props of the error page for `response`, or `None` when it stays as it is.
    fn props(&self, response: &Response, request: &Request) -> Option<ErrorProps> {
        let status = response.status().as_u16();
        let page_get = matches!(request.method().as_str(), "GET" | "HEAD")
            && Client::of(request) != Client::Json
            && !(Client::of(request) == Client::Document && request.expects_json());
        // The D30 version answer carries `X-Inertia-Location` (the Inertia layer sends it, but
        // stay clear of it anyway).
        if !page_get
            || !(400..=599).contains(&status)
            || response.headers().contains_key("x-inertia-location")
        {
            return None;
        }
        let message = self
            .message
            .as_ref()
            .and_then(|message| message(status, request))
            .filter(|message| {
                !message.is_empty() && message.chars().count() <= xitekit_core::MAX_PLAIN_TEXT
            })
            .unwrap_or_else(|| xitekit_core::generic_error_message(status).to_owned());
        let mut props = ErrorProps::new(status, message);
        if matches!(status, 429 | 503)
            && let Some(seconds) = response
                .headers()
                .get(RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| {
                    retry_after_seconds(value, laravel::now().timestamp().as_millisecond())
                })
        {
            props = props.retry_after(seconds);
        }
        if let Some(reference) = self
            .reference
            .as_ref()
            .and_then(|reference| reference(request))
            .filter(|reference| xitekit_core::is_error_reference(reference))
        {
            props = props.reference(reference);
        }
        Some(props)
    }

    fn answer(&self, response: Response, request: &Request) -> Response {
        let Some(inertia) = request.inertia() else {
            return response;
        };
        let Some(props) = self.props(&response, request) else {
            return response;
        };
        if props.problem().is_some() {
            // Unreachable: every prop above is checked. Never fall back to the framework's
            // answer, which in debug builds holds the error's text.
            return (response.status(), xitekit_core::generic_error_message(500)).into_response();
        }
        let status = response.status();
        let mut page = (status, inertia.render(XITEKIT_ERROR_COMPONENT, props)).into_response();
        for (name, value) in response.headers() {
            if name != CONTENT_TYPE && name != CONTENT_LENGTH && !page.headers().contains_key(name)
            {
                page.headers_mut().append(name.clone(), value.clone());
            }
        }
        page
    }
}

/// Whole seconds of a `Retry-After` value (seconds, or an HTTP-date rounded up), from 1 to
/// [`MAX_RETRY_AFTER`]; `now` in milliseconds since the epoch.
fn retry_after_seconds(value: &str, now: i64) -> Option<u64> {
    let value = value.trim();
    let seconds = match value.parse::<u64>() {
        Ok(seconds) => seconds,
        Err(_) => {
            let at = laravel::time::fmt::rfc2822::parse(value).ok()?.timestamp();
            let wait = at.as_millisecond() - now;
            u64::try_from(wait.max(0)).ok()?.div_ceil(1_000)
        }
    };
    Some(seconds.clamp(1, MAX_RETRY_AFTER))
}

#[cfg(test)]
mod tests {
    use super::retry_after_seconds;

    #[test]
    fn retry_after_reads_seconds_and_dates_and_clamps() {
        let now = 784_111_777_000; // Sun, 06 Nov 1994 08:49:37 GMT
        assert_eq!(retry_after_seconds("30", now), Some(30));
        assert_eq!(retry_after_seconds(" 0 ", now), Some(1));
        assert_eq!(retry_after_seconds("999999", now), Some(86_400));
        assert_eq!(retry_after_seconds("soon", now), None);
        assert_eq!(
            retry_after_seconds("Sun, 06 Nov 1994 08:50:07 GMT", now - 400),
            Some(31)
        );
        assert_eq!(
            retry_after_seconds("Sun, 06 Nov 1994 08:49:37 GMT", now + 5),
            Some(1)
        );
    }
}

//! Serving stored files (D130): one checked endpoint outside `/_xk/` answers a media only when
//! the session is valid, its record is inside the actor's scope and the actor may see the field
//! or block that shows it, on every `GET` and `HEAD`. An unknown id, a record outside the scope
//! and a missing ability are the same bare `404` ([`media_not_found`]), so ids are no oracle.
//! [`media_answer`] then sends the bytes with the headers that keep a file from running or
//! rendering as a page of the app.

use laravel::http::header::{HeaderMap, HeaderName, HeaderValue};
use laravel::http::{IntoResponse, Response};

/// The types served inline (raster images); every other type is an attachment (D130 item 2).
pub const INLINE_MEDIA_TYPES: [&str; 5] = [
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/avif",
];

/// The `200` of a media request (D130 item 2): `bytes` as stored, `Content-Type` exactly `mime`
/// (the type detected at upload, never the client's), `X-Content-Type-Options: nosniff`,
/// `Content-Security-Policy: sandbox; default-src 'none'`, `Cross-Origin-Resource-Policy:
/// same-origin`, `Cache-Control: no-store`, and for anything but [`INLINE_MEDIA_TYPES`]
/// `Content-Disposition: attachment` with `name` as [`content_disposition`] writes it.
///
/// It checks nothing itself: the handler decides access first, and answers every failure
/// after that decision too (an unparsable id, a file missing on the disk, a storage error)
/// with `Ok(media_not_found())`, never `?`, whose `500` page would tell "exists and in
/// reach" apart. Keep the route out of every CORS layer (the framework's covers `api/*` by
/// default and would add `Access-Control-Allow-Origin`), out of
/// `SecurityHeaders::static_paths` and away from ETag or `304` layers. `X-Frame-Options`
/// comes from the application's `SecurityHeaders`.
///
/// ```
/// let answer = xitekit_laravel_rust::media_answer(b"<svg/>".to_vec(), "image/svg+xml", "logo.svg")
///     .unwrap();
/// assert_eq!(answer.headers()["content-disposition"], "attachment; filename=\"logo.svg\"");
/// assert_eq!(answer.headers()["cache-control"], "no-store");
/// ```
///
/// # Errors
///
/// A server error when `mime` is not a lowercase `type/subtype` (D69 stores no other): a
/// broken record, reachable only by an actor who may see it.
pub fn media_answer(bytes: Vec<u8>, mime: &str, name: &str) -> laravel::Result<Response> {
    // The type as D69 stores it: a lowercase `type/subtype`, no parameters.
    let content_type = HeaderValue::from_str(mime)
        .ok()
        .filter(|_| xitekit_core::is_upload_mime(mime))
        .ok_or_else(|| {
            laravel::Error::msg("media_answer: the stored type is not a lowercase type/subtype")
        })?;
    let mut response = bytes.into_response();
    let headers: &mut HeaderMap = response.headers_mut();
    headers.insert(laravel::http::header::CONTENT_TYPE, content_type);
    crate::untrusted_file(headers);
    headers.insert(
        HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        laravel::http::header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    let inline = INLINE_MEDIA_TYPES.contains(&mime);
    if !inline {
        let disposition = HeaderValue::from_str(&content_disposition(name))
            .map_err(|_| laravel::Error::msg("media_answer: unreachable disposition"))?;
        headers.insert(laravel::http::header::CONTENT_DISPOSITION, disposition);
    }
    Ok(response)
}

/// The refusal of a media request (D130 item 1): a bare `404` with an empty body, the same for
/// an unknown id, a record outside the actor's scope and a missing ability. Return it as the
/// answer (`Ok`), not as an error: a media request carries no `X-Xitekit` and accepts `*/*`,
/// so an error would become the application's HTML error page, which differs from one app
/// state to the next. `no-store` and `nosniff` as on the `200`.
pub fn media_not_found() -> Response {
    let mut response = laravel::http::StatusCode::NOT_FOUND.into_response();
    let headers = response.headers_mut();
    headers.insert(
        laravel::http::header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("same-origin"),
    );
    response
}

/// `attachment; filename="<name>"` for a stored base name (D130 item 2): control characters
/// dropped, `"` and `\` replaced by `_`, non-ASCII characters replaced by `_` in `filename` and
/// carried only in an added `filename*=UTF-8''<percent-encoded>`. Nothing from the name ends
/// the header value or adds a parameter. Bidirectional and invisible format characters
/// (which could disguise an extension) are dropped with the controls, the name is cut to 255
/// characters, and an empty name becomes `file`.
///
/// ```
/// use xitekit_laravel_rust::content_disposition;
///
/// assert_eq!(content_disposition("a\"b\\c.txt"), "attachment; filename=\"a_b_c.txt\"");
/// assert_eq!(
///     content_disposition("звіт.pdf"),
///     "attachment; filename=\"____.pdf\"; filename*=UTF-8''%D0%B7%D0%B2%D1%96%D1%82.pdf"
/// );
/// ```
#[must_use]
pub fn content_disposition(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|c| !c.is_control() && !is_format(*c))
        .take(255)
        .collect();
    let cleaned = if cleaned.is_empty() {
        "file".to_owned()
    } else {
        cleaned
    };
    let ascii: String = cleaned
        .chars()
        .map(|c| match c {
            '"' | '\\' => '_',
            c if c.is_ascii() => c,
            _ => '_',
        })
        .collect();
    if cleaned.is_ascii() {
        return format!("attachment; filename=\"{ascii}\"");
    }
    let encoded: String = cleaned
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect();
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

/// Zero-width and bidirectional formatting characters.
fn is_format(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raster_images_are_inline_and_everything_else_an_attachment() {
        for mime in INLINE_MEDIA_TYPES {
            let answer = media_answer(vec![1, 2], mime, "a.png").expect("an answer");
            assert!(
                answer.headers().get("content-disposition").is_none(),
                "{mime}"
            );
        }
        for mime in [
            "image/svg+xml",
            "text/html",
            "text/plain",
            "application/pdf",
        ] {
            let answer = media_answer(vec![1, 2], mime, "x").expect("an answer");
            assert_eq!(
                answer.headers()["content-disposition"],
                "attachment; filename=\"x\"",
                "{mime}"
            );
        }
    }

    #[test]
    fn every_answer_carries_the_untrusted_file_headers() {
        let answer = media_answer(vec![1], "text/html", "notes.html").expect("an answer");
        let headers = answer.headers();
        assert_eq!(headers["content-type"], "text/html");
        assert_eq!(headers["x-content-type-options"], "nosniff");
        assert_eq!(
            headers["content-security-policy"],
            "sandbox; default-src 'none'"
        );
        assert_eq!(headers["cross-origin-resource-policy"], "same-origin");
        assert_eq!(headers["cache-control"], "no-store");
        assert!(headers.get("access-control-allow-origin").is_none());
    }

    #[test]
    fn a_refusal_is_a_bare_404() {
        let refused = media_not_found();
        assert_eq!(refused.status(), laravel::http::StatusCode::NOT_FOUND);
        assert_eq!(refused.headers()["cache-control"], "no-store");
        assert!(refused.headers().get("content-type").is_none());
        assert_eq!(refused.headers()["x-content-type-options"], "nosniff");
        assert_eq!(
            refused.headers()["cross-origin-resource-policy"],
            "same-origin"
        );
    }

    #[test]
    fn a_type_that_is_no_media_type_is_refused() {
        for mime in [
            "",
            "text",
            "text/html; charset=utf-8",
            "text/html\r\nx: y",
            "a/b,c/d",
            "a/b/c",
            "text/<x>",
            "image/png ",
            "IMAGE/PNG",
        ] {
            assert!(media_answer(Vec::new(), mime, "x").is_err(), "{mime:?}");
        }
    }

    #[test]
    fn a_name_never_breaks_out_of_the_header() {
        assert_eq!(
            content_disposition("a\r\n\"; filename=evil.html"),
            "attachment; filename=\"a_; filename=evil.html\""
        );
        assert_eq!(
            content_disposition("\u{7}"),
            "attachment; filename=\"file\""
        );
        let value = content_disposition("é\"\\\u{1}.txt");
        assert_eq!(
            value,
            "attachment; filename=\"___.txt\"; filename*=UTF-8''%C3%A9%22%5C.txt"
        );
        assert!(HeaderValue::from_str(&value).is_ok());
        assert_eq!(
            content_disposition("a\u{202E}gpj.exe"),
            "attachment; filename=\"agpj.exe\""
        );
        let long = content_disposition(&"x".repeat(1000));
        assert_eq!(long.len(), "attachment; filename=\"\"".len() + 255);
    }
}

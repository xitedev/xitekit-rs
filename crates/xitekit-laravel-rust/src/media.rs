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

/// [`media_answer`] for a `GET` that may carry a `Range` header (D214): one satisfiable range
/// `bytes=<start>-<end>` (both included, `start` inside the file; an `end` past the file ends
/// at its last byte, D218), an open-ended `bytes=<start>-` as media players send (`start` to the
/// last byte) or a suffix `bytes=-<n>` (the last `n` bytes, the whole file when `n` is larger,
/// D220) answers `206 Partial Content` with that part and `Content-Range:
/// bytes <start>-<end>/<size>` (`<end>` being the last byte served), with the same headers as
/// the whole file. Any other value (several ranges, a zero-byte suffix, reversed, a `start`
/// past the file) is ignored and the whole file answers `200`, which `Range` permits. Pass
/// `range` only on a `GET` (never on `HEAD`), and `None` when the request carries `If-Range`: no validator is sent, so such a request gets the whole file (RFC 9110
/// §13.1.5). Call it only after the access decision: a refusal stays [`media_not_found`], with
/// no `Content-Range` and never a `416`, so it never tells the file's size.
///
/// ```
/// let part = xitekit_laravel_rust::media_range_answer(
///     b"0123456789".to_vec(),
///     "text/plain",
///     "a.txt",
///     Some("bytes=2-4"),
/// )
/// .unwrap();
/// assert_eq!(part.status(), 206);
/// assert_eq!(part.headers()["content-range"], "bytes 2-4/10");
/// let whole =
///     xitekit_laravel_rust::media_range_answer(b"0123".to_vec(), "text/plain", "a.txt", Some("bytes=0-1,3-3"))
///         .unwrap();
/// assert_eq!(whole.status(), 200);
/// ```
///
/// # Errors
///
/// As [`media_answer`].
pub fn media_range_answer(
    bytes: Vec<u8>,
    mime: &str,
    name: &str,
    range: Option<&str>,
) -> laravel::Result<Response> {
    let Some((start, end)) = range.and_then(|range| single_range(range, bytes.len())) else {
        return media_answer(bytes, mime, name);
    };
    let size = bytes.len();
    let mut part = bytes;
    part.truncate(end + 1);
    part.drain(..start);
    let mut response = media_answer(part, mime, name)?;
    *response.status_mut() = laravel::http::StatusCode::PARTIAL_CONTENT;
    let content_range = HeaderValue::from_str(&format!("bytes {start}-{end}/{size}"))
        .map_err(|_| laravel::Error::msg("media_range_answer: unreachable Content-Range"))?;
    response
        .headers_mut()
        .insert(laravel::http::header::CONTENT_RANGE, content_range);
    Ok(response)
}

/// One range of ASCII digits inside a file of `size` bytes: `bytes=<start>-<end>`, an
/// open-ended `bytes=<start>-` or a suffix `bytes=-<n>` (D220).
fn single_range(range: &str, size: usize) -> Option<(usize, usize)> {
    let (start, end) = range.strip_prefix("bytes=")?.split_once('-')?;
    let digits = |text: &str| {
        (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()))
            .then(|| text.parse::<usize>().ok())
            .flatten()
    };
    if start.is_empty() {
        let suffix = digits(end)?;
        return (suffix > 0 && size > 0).then(|| (size.saturating_sub(suffix), size - 1));
    }
    let start = digits(start)?;
    if end.is_empty() {
        return (start < size).then(|| (start, size - 1));
    }
    let end = digits(end)?;
    // D218: an end past the file ends the part at its last byte (RFC 9110 §14.1.2).
    (start <= end && start < size).then(|| (start, end.min(size - 1)))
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
    use super::single_range;

    #[test]
    fn only_one_range_inside_the_file_is_served() {
        assert_eq!(single_range("bytes=2-4", 10), Some((2, 4)));
        assert_eq!(single_range("bytes=0-9", 10), Some((0, 9)));
        assert_eq!(single_range("bytes=00-03", 10), Some((0, 3)));
        assert_eq!(single_range("bytes=0-10", 10), Some((0, 9)));
        assert_eq!(single_range("bytes=7-200", 10), Some((7, 9)));
        assert_eq!(single_range("bytes=10-20", 10), None);
        assert_eq!(single_range("bytes=5-", 10), Some((5, 9)));
        assert_eq!(single_range("bytes=-3", 10), Some((7, 9)));
        assert_eq!(single_range("bytes=-100", 10), Some((0, 9)));
        assert_eq!(single_range("bytes=10-", 10), None);
        assert_eq!(single_range("bytes=-0", 10), None);
        assert_eq!(single_range("bytes=-5", 0), None);
        for ignored in [
            "bytes=+1-3",
            "bytes= 1-3",
            "bytes=1-3 ",
            "Bytes=1-3",
            "bytes=0-3,5-6",
            "bytes=0-3-5",
            "bytes=-",
            "bytes=-+5",
            "bytes=5 -",
            "bytes=4-2",
            "bytes=0-99999999999999999999999",
            "items=0-3",
            "",
        ] {
            assert_eq!(single_range(ignored, 10), None, "{ignored}");
        }
        assert_eq!(single_range("bytes=0-0", 0), None);
    }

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

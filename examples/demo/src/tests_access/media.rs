//! The SEC-2 media case (subject `media`: `access/media-access`, D130): `GET {media.url}` serves
//! a stored file through `media_answer` only for a media whose record is inside the actor's
//! scope and an actor holding `media.see`; an unknown id, a record outside the scope and a
//! missing ability are the same bare `404` (`media_not_found`). The case stores each seeded media row as the
//! synthetic file of its `kind`; an application reads the bytes from its media disk.

use laravel::db::{self, col};
use laravel::http::{IntoResponse, Request, Response};
use serde_json::Value;
use xitekit_laravel_rust::testing::cases::{ResourceCase, synthetic_file};
use xitekit_laravel_rust::{MediaRedirect, SignedMedia, TemporaryOverrides};

use super::{Adapter, actor, scope_conditions, scoped};

#[cfg(test)]
use super::case;
#[cfg(test)]
use xitekit_laravel_rust::testing::cases::run_resource_case;

fn spec(case: &ResourceCase) -> &Value {
    &case.input["media"]
}

/// `GET {media.url}` (and `HEAD`, which the router sends here) with the media id. Unknown,
/// out of scope and no ability run the same two queries and give the same bare `404`.
pub(super) async fn show(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
    segment: &str,
) -> laravel::Result<Response> {
    let spec = spec(case);
    let redirect = spec["signed"].get("redirect");
    let refused = || {
        if adapter == Adapter::RedirectRefusals
            && let Some(redirect) = redirect
        {
            let mut answer = laravel::http::StatusCode::FOUND.into_response();
            let origin = redirect["origin"].as_str().expect("a storage origin");
            answer.headers_mut().insert(
                laravel::http::header::LOCATION,
                laravel::http::header::HeaderValue::from_str(origin).expect("an origin"),
            );
            return answer;
        }
        xitekit_laravel_rust::media_not_found()
    };
    let Ok(access) = actor(adapter, request, case).await else {
        return Ok(refused());
    };
    let actor = &*access;
    // D134: a signed URL verifies first, then the scope and ability re-check as below.
    let signed = spec["signed"]["ttlMinutes"].as_u64();
    // Controls (D217, D219, D221): a range layer that answers a past-the-end, tail, suffix or open-ended range before the signature.
    if matches!(
        adapter,
        Adapter::SignedRangePastEndBeforeVerify
            | Adapter::SignedRangeTailBeforeVerify
            | Adapter::SignedShapedBeforeVerify
    ) && signed.is_some()
        && let Ok(id) = segment.parse::<i64>()
        && let Some(row) = db::table(spec["table"].as_str().expect("media table"))
            .filter(col("id").eq(id))
            .limit(1)
            .into_query()
            .select()
            .await?
            .first()
    {
        let kind: String = row.try_get("kind")?;
        let size = synthetic_file(&kind, None).len();
        if adapter == Adapter::SignedRangePastEndBeforeVerify
            && past_end(request.header("range"), size)
        {
            return Ok(unsatisfiable(Adapter::RangePastEnd416, size));
        }
        let mime: String = row.try_get("mime")?;
        let name: String = row.try_get("name")?;
        let shaped = request
            .header("range")
            .is_some_and(|range| range.starts_with("bytes=-") || range.ends_with('-'));
        if (adapter == Adapter::SignedRangeTailBeforeVerify && tail(request.header("range"), size))
            || (adapter == Adapter::SignedShapedBeforeVerify && shaped)
        {
            return xitekit_laravel_rust::signed_media_range_answer(
                synthetic_file(&kind, None),
                &mime,
                &name,
                request.header("range"),
            );
        }
    }
    // Control (D217): a range layer that serves a signed URL without verifying it.
    let unchecked = adapter == Adapter::SignedUnchecked
        || (adapter == Adapter::SignedRangeSkipsChecks && request.header("range").is_some());
    let mut verified = None;
    if let Some(minutes) = signed
        && !unchecked
    {
        verified = signer(adapter, minutes).verified(request, &actor.name_in_case);
        if verified.is_none() {
            if adapter == Adapter::SignedJsonRefusal {
                return Err(xitekit_laravel_rust::not_found());
            }
            return Ok(refused());
        }
    }
    let see = adapter == Adapter::MediaNoSee
        || spec["see"]
            .as_str()
            .is_none_or(|see| actor.abilities.iter().any(|held| held == see));
    // Only the canonical form of an id: `01` and `+1` are unknown ids, not media 1.
    let id = segment
        .parse::<i64>()
        .ok()
        .filter(|id| id.to_string() == segment)
        .unwrap_or(0);
    let table = spec["table"].as_str().expect("media table");
    let foreign_key = spec["foreignKey"].as_str().expect("media foreign key");
    let rows = db::table(table)
        .filter(col("id").eq(id))
        .limit(1)
        .into_query()
        .select()
        .await?;
    let row = rows.first();
    let owner: i64 = match row {
        Some(row) => row.try_get(foreign_key)?,
        None => 0,
    };
    let reached = scoped(
        &case.resource.table,
        &scope_conditions(case, actor, adapter),
    )
    .filter(col(case.resource.key.as_str()).eq(owner))
    .count()
    .await?;
    // D214: a range only on a GET without If-Range (no validator is sent).
    let range = request.header("range").filter(|_| {
        request.method() == laravel::http::Method::GET
            && (request.header("if-range").is_none() || adapter == Adapter::RangeIfRangeHonoured)
    });
    // Control (D220): a range layer that serves a suffix or open-ended range before the access decision.
    if adapter == Adapter::RangeShapedBeforeAccess
        && let (Some(row), Some(asked)) = (row, range)
        && (asked.starts_with("bytes=-") || asked.ends_with('-'))
    {
        let (name, mime, kind): (String, String, String) = (
            row.try_get("name")?,
            row.try_get("mime")?,
            row.try_get("kind")?,
        );
        return xitekit_laravel_rust::media_range_answer(
            synthetic_file(&kind, None),
            &mime,
            &name,
            range,
        );
    }
    // Controls (D214): a range layer that serves before the access decision, or a refusal
    // that tells the stored file's size.
    let skips = adapter == Adapter::RangeSkipsAccess && range.is_some();
    // Control (D216): a range layer that answers a range past the end before the access
    // decision, telling the size of any stored file.
    if matches!(
        adapter,
        Adapter::RangePastEndBeforeAccess
            | Adapter::RangeReversedBeforeAccess
            | Adapter::RangeTailBeforeAccess
    ) && let Some(row) = row
    {
        let kind: String = row.try_get("kind")?;
        let size = synthetic_file(&kind, None).len();
        if adapter == Adapter::RangeTailBeforeAccess && tail(range, size) {
            let (name, mime): (String, String) = (row.try_get("name")?, row.try_get("mime")?);
            let bytes = synthetic_file(&kind, None);
            return xitekit_laravel_rust::media_range_answer(bytes, &mime, &name, range);
        }
        let early = match adapter {
            Adapter::RangePastEndBeforeAccess => past_end(range, size),
            Adapter::RangeReversedBeforeAccess => reversed(range),
            _ => false,
        };
        if early {
            return Ok(unsatisfiable(Adapter::RangePastEnd416, size));
        }
    }
    let Some(row) = row.filter(|_| skips || (see && reached > 0)) else {
        if adapter == Adapter::MediaJsonRefusal && row.is_none() {
            return Err(xitekit_laravel_rust::not_found());
        }
        let mut answer = refused();
        if adapter == Adapter::RangeTellsSize
            && range.is_some()
            && let Some(row) = row
        {
            let kind: String = row.try_get("kind")?;
            let size = synthetic_file(&kind, None).len();
            answer.headers_mut().insert(
                laravel::http::header::CONTENT_RANGE,
                laravel::http::header::HeaderValue::from_str(&format!("bytes */{size}"))
                    .expect("a Content-Range"),
            );
        }
        return Ok(answer);
    };
    let (name, mime, kind): (String, String, String) = (
        row.try_get("name")?,
        row.try_get("mime")?,
        row.try_get("kind")?,
    );
    // D143, D164: a `GET` or `HEAD` goes to the storage's temporary URL of this very file.
    // Control (D217): a range layer that serves a redirect-mode signed URL from the application.
    let local_range = adapter == Adapter::SignedRangeServedLocally && range.is_some();
    if let (Some(redirect), Some(verified)) = (redirect, &verified)
        && !local_range
    {
        let seconds = redirect["maxSeconds"]
            .as_u64()
            .expect("redirect `maxSeconds`");
        let answer = MediaRedirect::seconds(u32::try_from(seconds).unwrap_or(u32::MAX))
            .answer(
                request,
                verified,
                &mime,
                &name,
                async |expires, overrides| {
                    Ok(storage_url(
                        adapter, redirect, table, id, &name, expires, overrides, request,
                    ))
                },
            )
            .await;
        // After the access decision every failure is the same refusal (D143 item 6).
        let Ok(answer) = answer else {
            return Ok(xitekit_laravel_rust::media_not_found());
        };
        if let Some(mut answer) = answer {
            let headers = answer.headers_mut();
            if adapter == Adapter::RedirectCacheable {
                headers.remove(laravel::http::header::CACHE_CONTROL);
            }
            if adapter == Adapter::RedirectForwardsGrant
                && let Some(query) = request.uri().query()
                && let Some(location) = headers.get(laravel::http::header::LOCATION)
            {
                let forwarded = format!("{}&{query}", location.to_str().unwrap_or_default());
                headers.insert(
                    laravel::http::header::LOCATION,
                    laravel::http::header::HeaderValue::from_str(&forwarded).expect("a URL"),
                );
            }
            return Ok(answer);
        }
    }
    // The case's stored bytes; an application reads its disk here, and a file missing there
    // is `Ok(media_not_found())` too, never a `500`.
    let bytes = synthetic_file(&kind, None);
    let size = bytes.len();
    let mut answer = if signed.is_some() && adapter != Adapter::SignedReferrer {
        // D217: a range on a verified signed URL, with the signed answer's headers.
        match adapter {
            Adapter::SignedRangeNoReferrer => {
                xitekit_laravel_rust::media_range_answer(bytes, &mime, &name, range)?
            }
            // D219: the media endpoint's range controls on a signed URL.
            Adapter::RangeWrongTotal
            | Adapter::RangeReversedPart
            | Adapter::RangeTailUnclamped
            | Adapter::RangeMultiFirstPart
            | Adapter::RangeSuffixAsHead => {
                let mut answer = range_answer(adapter, bytes, &mime, &name, range, size)?;
                answer.headers_mut().insert(
                    laravel::http::header::REFERRER_POLICY,
                    laravel::http::header::HeaderValue::from_static("no-referrer"),
                );
                answer
            }
            _ => xitekit_laravel_rust::signed_media_range_answer(bytes, &mime, &name, range)?,
        }
    } else {
        range_answer(adapter, bytes, &mime, &name, range, size)?
    };
    if adapter == Adapter::MediaInline {
        answer
            .headers_mut()
            .remove(laravel::http::header::CONTENT_DISPOSITION);
    }
    if adapter == Adapter::MediaEtag {
        answer.headers_mut().insert(
            laravel::http::header::ETAG,
            laravel::http::header::HeaderValue::from_static("\"xk-synthetic\""),
        );
    }
    Ok(answer)
}

/// The served answer to a `Range` (D214), with the runner's controls: `RangeIgnored` (the whole
/// file, which conforms), `RangeWrongTotal`, `RangeWrongPart` and `RangeWholeWithContentRange`.
fn range_answer(
    adapter: Adapter,
    bytes: Vec<u8>,
    mime: &str,
    name: &str,
    range: Option<&str>,
    size: usize,
) -> laravel::Result<Response> {
    let asked = range
        .and_then(|range| range.strip_prefix("bytes="))
        .and_then(|range| range.split_once('-'))
        .and_then(|(start, end)| Some((start.parse::<usize>().ok()?, end.parse::<usize>().ok()?)));
    let content_range = |text: String| {
        laravel::http::header::HeaderValue::from_str(&text).expect("a Content-Range")
    };
    if past_end(range, size) {
        match adapter {
            Adapter::RangePastEnd416
            | Adapter::RangePastEndBeforeAccess
            | Adapter::RangePastEndNoSize
            | Adapter::RangePastEndWrongSize
            | Adapter::RangePastEndWithBody
            | Adapter::RangePastEndCacheable
            | Adapter::RangePastEndCors => return Ok(unsatisfiable(adapter, size)),
            Adapter::RangePastEndPart => {
                let mut answer =
                    xitekit_laravel_rust::media_range_answer(bytes, mime, name, Some("bytes=0-9"))?;
                answer.headers_mut().insert(
                    laravel::http::header::CONTENT_RANGE,
                    content_range(format!("bytes 0-9/{size}")),
                );
                return Ok(answer);
            }
            _ => {}
        }
    }
    let mut answer = match (adapter, asked) {
        (Adapter::RangeIgnored | Adapter::RangeWholeWithContentRange, _) => {
            xitekit_laravel_rust::media_answer(bytes, mime, name)?
        }
        (Adapter::RangeTail416, Some((start, end))) if start < size && end >= size => {
            return Ok(unsatisfiable(Adapter::RangePastEnd416, size));
        }
        (Adapter::RangeMultiFirstPart, _) if range.is_some_and(|range| range.contains(',')) => {
            let first = range.and_then(|range| range.split(',').next());
            return xitekit_laravel_rust::media_range_answer(bytes, mime, name, first);
        }
        (Adapter::RangeSuffixAsHead, _)
            if let Some(n) = range
                .and_then(|range| range.strip_prefix("bytes=-"))
                .and_then(|n| n.parse::<usize>().ok()) =>
        {
            let head = format!("bytes=0-{}", n.saturating_sub(1));
            return xitekit_laravel_rust::media_range_answer(bytes, mime, name, Some(&head));
        }
        (Adapter::RangeReversedPart, Some((start, end))) if start > end => {
            return xitekit_laravel_rust::media_range_answer(bytes, mime, name, Some("bytes=0-9"));
        }
        (Adapter::RangeTailUnclamped, Some((start, end))) if start < size && end >= size => {
            let mut answer = xitekit_laravel_rust::media_range_answer(bytes, mime, name, range)?;
            answer.headers_mut().insert(
                laravel::http::header::CONTENT_RANGE,
                content_range(format!("bytes {start}-{end}/{size}")),
            );
            return Ok(answer);
        }
        (Adapter::RangeWrongPart, Some((start, end))) if end + 1 < size => {
            let shifted = format!("bytes={}-{}", start + 1, end + 1);
            let mut answer =
                xitekit_laravel_rust::media_range_answer(bytes, mime, name, Some(&shifted))?;
            answer.headers_mut().insert(
                laravel::http::header::CONTENT_RANGE,
                content_range(format!("bytes {start}-{end}/{size}")),
            );
            return Ok(answer);
        }
        _ => xitekit_laravel_rust::media_range_answer(bytes, mime, name, range)?,
    };
    if let Some((start, end)) = asked {
        let total = if adapter == Adapter::RangeWrongTotal {
            size + 1
        } else {
            size
        };
        if adapter == Adapter::RangeWrongTotal || adapter == Adapter::RangeWholeWithContentRange {
            answer.headers_mut().insert(
                laravel::http::header::CONTENT_RANGE,
                content_range(format!("bytes {start}-{end}/{total}")),
            );
        }
    }
    Ok(answer)
}

/// Whether `range` asks for one range starting inside a `size`-byte file and ending past it.
fn tail(range: Option<&str>, size: usize) -> bool {
    range
        .and_then(|range| range.strip_prefix("bytes="))
        .and_then(|range| range.split_once('-'))
        .and_then(|(start, end)| Some((start.parse::<usize>().ok()?, end.parse::<usize>().ok()?)))
        .is_some_and(|(start, end)| start < size && end >= size)
}

/// Whether `range` asks for one range whose start is after its end (D218).
fn reversed(range: Option<&str>) -> bool {
    range
        .and_then(|range| range.strip_prefix("bytes="))
        .and_then(|range| range.split_once('-'))
        .and_then(|(start, end)| Some((start.parse::<usize>().ok()?, end.parse::<usize>().ok()?)))
        .is_some_and(|(start, end)| start > end)
}

/// Whether `range` asks for one range starting at or past the end of a `size`-byte file.
fn past_end(range: Option<&str>, size: usize) -> bool {
    range
        .and_then(|range| range.strip_prefix("bytes="))
        .and_then(|range| range.split_once('-'))
        .and_then(|(start, _)| start.parse::<usize>().ok())
        .is_some_and(|start| start >= size)
}

/// A `416` to a range past the end (D216): `Content-Range: bytes */<size>` and `no-store`,
/// with the runner's controls breaking one of them, adding a body or a CORS grant.
fn unsatisfiable(adapter: Adapter, size: usize) -> Response {
    use laravel::http::header::{self, HeaderValue};
    let body = if adapter == Adapter::RangePastEndWithBody {
        vec![0; size]
    } else {
        Vec::new()
    };
    let mut answer = (laravel::http::StatusCode::RANGE_NOT_SATISFIABLE, body).into_response();
    let headers = answer.headers_mut();
    let cache = if adapter == Adapter::RangePastEndCacheable {
        "max-age=3600"
    } else {
        "no-store"
    };
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    let told = if adapter == Adapter::RangePastEndWrongSize {
        size + 1
    } else {
        size
    };
    if adapter != Adapter::RangePastEndNoSize {
        headers.insert(
            header::CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes */{told}")).expect("a Content-Range"),
        );
    }
    if adapter == Adapter::RangePastEndCors {
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            HeaderValue::from_static("*"),
        );
    }
    answer
}

/// The temporary URL of the case's fake storage on `redirect.origin` for media `id` of `table`:
/// `<origin>/<table>/<id>/<name>` with the expiry and the signed overrides in its query. An
/// application asks its object store for a presigned `GET` of the file's path here, with the
/// same overrides (on S3 `response-content-disposition`, `response-content-type`,
/// `response-cache-control`).
#[allow(clippy::too_many_arguments)]
fn storage_url(
    adapter: Adapter,
    redirect: &Value,
    table: &str,
    id: i64,
    name: &str,
    expires: i64,
    overrides: TemporaryOverrides,
    request: &Request,
) -> String {
    let text = |key: &str| redirect[key].as_str().expect("a redirect parameter");
    let expires = if adapter == Adapter::RedirectLongLife {
        laravel::now().timestamp().as_second() + 60
    } else {
        expires
    };
    let id = if adapter == Adapter::RedirectOtherFile {
        id + 1
    } else {
        id
    };
    let mut url = format!(
        "{}/{table}/{id}/{}?{}={expires}",
        text("origin"),
        encoded(name),
        encoded(text("expiresParam")),
    );
    if let Some(disposition) = overrides
        .content_disposition
        .filter(|_| adapter != Adapter::RedirectNoDisposition)
    {
        url.push_str(&format!(
            "&{}={}",
            encoded(text("dispositionParam")),
            encoded(&disposition)
        ));
    }
    url.push_str(&format!(
        "&response-content-type={}&response-cache-control={}&signature=fake",
        encoded(&overrides.content_type),
        encoded(overrides.cache_control)
    ));
    if adapter == Adapter::RedirectGrantToStorage
        && let Some(query) = request.uri().query()
    {
        url.push('&');
        url.push_str(query);
    }
    url
}

/// `text` percent-encoded but for RFC 3986 unreserved characters.
fn encoded(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// The signer of a case with `media.signed {ttlMinutes}`: the server's own, configured only in
/// its lifetime.
pub(super) fn signer(adapter: Adapter, minutes: u64) -> SignedMedia {
    // D171: a signer that honours the configured 20 minutes instead of clamping to 15.
    if adapter == Adapter::SignedLongLife {
        return xitekit_laravel_rust::testing::unclamped_signed_media(
            u32::try_from(minutes).unwrap_or(u32::MAX),
        );
    }
    SignedMedia::minutes(u32::try_from(minutes).unwrap_or(u32::MAX))
}

#[laravel::test]
async fn media_access_d130() {
    run_resource_case(&Adapter::Sound, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: media-other-team: status")]
async fn media_outside_the_scope_fails_the_case() {
    run_resource_case(&Adapter::NoScope, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: media-svg: header Content-Disposition")]
async fn an_svg_served_inline_fails_the_case() {
    run_resource_case(&Adapter::MediaInline, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "readonly: media-png: status")]
async fn media_without_the_ability_fail_the_case() {
    run_resource_case(&Adapter::MediaNoSee, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "media-unknown: a media 404 answers")]
async fn an_unknown_media_answered_unlike_a_refused_one_fails_the_case() {
    run_resource_case(&Adapter::MediaJsonRefusal, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: range-other-team: status")]
async fn a_range_served_before_the_access_check_fails_the_case() {
    run_resource_case(&Adapter::RangeSkipsAccess, case("media-access")).await;
}

#[laravel::test]
async fn a_range_answered_with_the_whole_file_passes() {
    run_resource_case(&Adapter::RangeIgnored, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "range-png: Content-Range Some(\"bytes 0-7/71\")")]
async fn a_range_with_the_wrong_total_fails_the_case() {
    run_resource_case(&Adapter::RangeWrongTotal, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "range-png: a 206 to a range is not the asked part")]
async fn a_range_with_the_wrong_part_fails_the_case() {
    run_resource_case(&Adapter::RangeWrongPart, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "range-png: Content-Range Some(\"bytes 0-7/70\") on a 200")]
async fn a_whole_file_with_content_range_fails_the_case() {
    run_resource_case(&Adapter::RangeWholeWithContentRange, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: range-other-team: header Content-Range")]
async fn a_refused_range_telling_the_size_fails_the_case() {
    run_resource_case(&Adapter::RangeTellsSize, case("media-access")).await;
}

#[laravel::test]
async fn a_range_past_the_end_answered_416_passes() {
    run_resource_case(&Adapter::RangePastEnd416, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: range-past-other-team: status 416")]
async fn a_range_past_the_end_answered_before_the_access_check_fails_the_case() {
    run_resource_case(&Adapter::RangePastEndBeforeAccess, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "range-past-png: Content-Range None on a 416")]
async fn a_416_without_the_size_fails_the_case() {
    run_resource_case(&Adapter::RangePastEndNoSize, case("media-access")).await;
}

/// `HEAD` runs the same checks and sends the same headers without the body; an id outside the
/// scope is the same `404`.
#[laravel::test]
async fn head_requests_follow_the_same_checks() {
    use laravel::testing::MakesHttpRequests;
    use xitekit_laravel_rust::testing::cases::ResourceCaseBackend;

    let case = ResourceCase::load(case("media-access"));
    let app = Adapter::Sound.application(&case).await;
    let session = Adapter::Sound
        .sign_in(&app, &case, &case.actors["manager"])
        .await
        .remove(0);
    let head = |url: &'static str| {
        app.request(laravel::http::Method::HEAD, url)
            .header("Accept", "*/*")
            .with_cookies_from(&session)
    };
    let served = head("/media/3").await;
    served.assert_ok();
    assert_eq!(
        served.header("content-disposition"),
        Some("attachment; filename=\"logo.svg\"")
    );
    assert_eq!(served.header("cache-control"), Some("no-store"));
    assert!(served.text().is_empty());
    head("/media/2").await.assert_status(404);
    head("/media/01").await.assert_status(404);
    // D214: a Range on HEAD, or with If-Range, is the whole file's answer.
    let ranged = head("/media/3").header("Range", "bytes=0-3").await;
    ranged.assert_ok();
    assert_eq!(ranged.header("content-range"), None);
    let conditional = app
        .get("/media/3")
        .header("Accept", "*/*")
        .header("Range", "bytes=0-3")
        .header("If-Range", "\"x\"")
        .with_cookies_from(&session)
        .await;
    conditional.assert_ok();
    assert_eq!(conditional.header("content-range"), None);
}

#[laravel::test]
async fn signed_media_redirect_d143() {
    run_resource_case(&Adapter::Sound, case("signed-media-redirect")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: signed-late: Location expires")]
async fn a_redirect_outliving_the_signed_url_fails_the_case() {
    run_resource_case(&Adapter::RedirectLongLife, case("signed-media-redirect")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: signed-svg: Location response-content-disposition")]
async fn a_redirect_without_the_attachment_override_fails_the_case() {
    run_resource_case(
        &Adapter::RedirectNoDisposition,
        case("signed-media-redirect"),
    )
    .await;
}

#[laravel::test]
#[should_panic(expected = "manager: signed-png: status 404, expected 302")]
async fn a_storage_url_carrying_the_grant_is_refused() {
    run_resource_case(
        &Adapter::RedirectGrantToStorage,
        case("signed-media-redirect"),
    )
    .await;
}

#[laravel::test]
#[should_panic(expected = "manager: signed-png: Location repeats")]
async fn a_redirect_forwarding_the_grant_fails_the_case() {
    run_resource_case(
        &Adapter::RedirectForwardsGrant,
        case("signed-media-redirect"),
    )
    .await;
}

#[laravel::test]
#[should_panic(expected = "manager: signed-png: Location path \"/item_media/2/photo.png\"")]
async fn a_redirect_to_another_file_fails_the_case() {
    run_resource_case(&Adapter::RedirectOtherFile, case("signed-media-redirect")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: signed-png: header Cache-Control")]
async fn a_cacheable_redirect_fails_the_case() {
    run_resource_case(&Adapter::RedirectCacheable, case("signed-media-redirect")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: signed-values: status 302, expected 404")]
async fn a_redirected_refusal_fails_the_case() {
    run_resource_case(&Adapter::RedirectRefusals, case("signed-media-redirect")).await;
}

/// D164 item 4: the field's `see` alone (the `stripped` profile) must give no field and no URL.
#[laravel::test]
#[should_panic(expected = "open-stripped: body")]
async fn signed_urls_on_the_field_see_alone_fail_the_case_d164() {
    run_resource_case(&Adapter::MediaSeeAlone, case("signed-media")).await;
}

#[laravel::test]
async fn signed_media_d134() {
    run_resource_case(&Adapter::Sound, case("signed-media")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: signed-values: status 200, expected 404")]
async fn an_unchecked_signature_fails_the_case() {
    run_resource_case(&Adapter::SignedUnchecked, case("signed-media")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: signed-expired: status 200, expected 404")]
async fn a_longer_lifetime_fails_the_case() {
    run_resource_case(&Adapter::SignedLongLife, case("signed-media")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: signed-png: header Referrer-Policy")]
async fn a_signed_file_without_no_referrer_fails_the_case() {
    run_resource_case(&Adapter::SignedReferrer, case("signed-media")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: open: header Cache-Control")]
async fn a_cacheable_answer_with_signed_urls_fails_the_case() {
    run_resource_case(&Adapter::SignedCacheable, case("signed-media")).await;
}

#[laravel::test]
#[should_panic(expected = "a refused signed media URL answers")]
async fn a_signed_refusal_unlike_the_others_fails_the_case() {
    run_resource_case(&Adapter::SignedJsonRefusal, case("signed-media")).await;
}

/// `verify` beyond the case: the URL works for `GET` and `HEAD`, and a padded `expires`, a
/// percent-encoded path, another host and a missing session cookie are refused.
#[laravel::test]
async fn signed_urls_refuse_other_spellings() {
    use laravel::testing::MakesHttpRequests;
    use xitekit_laravel_rust::testing::cases::ResourceCaseBackend;

    let case = ResourceCase::load(case("signed-media"));
    let app = Adapter::Sound.application(&case).await;
    let session = Adapter::Sound
        .sign_in(&app, &case, &case.actors["manager"])
        .await
        .remove(0);
    let load = app
        .get("/_xk/form/items.edit?key=1")
        .header("X-Xitekit", "1")
        .with_cookies_from(&session)
        .await;
    load.assert_ok();
    let url = load.json()["fields"][1]["existing"][0]["url"]
        .as_str()
        .expect("a signed URL")
        .to_owned();
    let get = |url: String| {
        app.get(url)
            .header("Accept", "*/*")
            .with_cookies_from(&session)
    };
    get(url.clone()).await.assert_ok();
    let head = app
        .request(laravel::http::Method::HEAD, url.clone())
        .header("Accept", "*/*")
        .with_cookies_from(&session)
        .await;
    head.assert_ok();
    assert!(head.text().is_empty());
    for other in [
        url.replace("expires=", "expires=0"),
        url.replacen("/media/1", "/media/%31", 1),
        url.replacen("/media/1", "/media//1", 1),
    ] {
        get(other).await.assert_status(404);
    }
    app.get(url.clone())
        .header("Accept", "*/*")
        .header("Host", "other.example.test")
        .with_cookies_from(&session)
        .await
        .assert_status(404);
    app.get(url)
        .header("Accept", "*/*")
        .await
        .assert_status(404);
}

#[laravel::test]
#[should_panic(expected = "range-past-png: Content-Range Some(\"bytes */71\") on a 416")]
async fn a_416_with_the_wrong_size_fails_the_case() {
    run_resource_case(&Adapter::RangePastEndWrongSize, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "range-past-png: a 416 to a range past the end or reversed has a body")]
async fn a_416_with_a_body_fails_the_case() {
    run_resource_case(&Adapter::RangePastEndWithBody, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "range-past-png: Cache-Control Some(\"max-age=3600")]
async fn a_cacheable_416_fails_the_case() {
    run_resource_case(&Adapter::RangePastEndCacheable, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "range-past-png: Access-Control-Allow-Origin on a 416")]
async fn a_416_granting_cors_fails_the_case() {
    run_resource_case(&Adapter::RangePastEndCors, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "range-past-png: status 206, expected one of")]
async fn a_range_past_the_end_answered_as_a_part_fails_the_case() {
    run_resource_case(&Adapter::RangePastEndPart, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: range-png: header Referrer-Policy")]
async fn a_signed_range_without_referrer_policy_fails_the_case() {
    run_resource_case(&Adapter::SignedRangeNoReferrer, case("signed-media")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: range-png: Content-Range Some(\"bytes 0-9/71\")")]
async fn a_signed_range_with_the_wrong_total_fails_the_case() {
    run_resource_case(&Adapter::RangeWrongTotal, case("signed-media")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: range-png: status 206")]
async fn a_redirect_mode_range_served_by_the_application_fails_the_case() {
    run_resource_case(
        &Adapter::SignedRangeServedLocally,
        case("signed-media-redirect"),
    )
    .await;
}

#[laravel::test]
#[should_panic(expected = "manager: range-expired: status 206")]
async fn a_signed_range_that_skips_the_checks_fails_the_case() {
    run_resource_case(&Adapter::SignedRangeSkipsChecks, case("signed-media")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: range-past-truncate: status 416")]
async fn a_signed_range_past_the_end_before_the_signature_fails_the_case() {
    run_resource_case(
        &Adapter::SignedRangePastEndBeforeVerify,
        case("signed-media"),
    )
    .await;
}

#[laravel::test]
#[should_panic(expected = "manager: range-tail-truncate: status 206")]
async fn a_signed_tail_range_before_the_signature_fails_the_case() {
    run_resource_case(&Adapter::SignedRangeTailBeforeVerify, case("signed-media")).await;
}

#[laravel::test]
#[should_panic(expected = "range-reversed-png: status 206, expected one of")]
async fn a_signed_reversed_range_answered_as_a_part_fails_the_case() {
    run_resource_case(&Adapter::RangeReversedPart, case("signed-media")).await;
}

#[laravel::test]
#[should_panic(expected = "range-tail-png: Content-Range Some(\"bytes 60-1000/70\")")]
async fn a_signed_tail_range_not_ended_at_the_last_byte_fails_the_case() {
    run_resource_case(&Adapter::RangeTailUnclamped, case("signed-media")).await;
}

#[laravel::test]
#[should_panic(expected = "range-tail-png: Content-Range Some(\"bytes 60-1000/70\")")]
async fn a_tail_range_not_ended_at_the_last_byte_fails_the_case() {
    run_resource_case(&Adapter::RangeTailUnclamped, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: range-reversed-other-team: status 416")]
async fn a_reversed_range_answered_before_the_access_check_fails_the_case() {
    run_resource_case(&Adapter::RangeReversedBeforeAccess, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "range-tail-png: status 416, expected one of")]
async fn a_tail_range_answered_416_fails_the_case() {
    run_resource_case(&Adapter::RangeTail416, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "range-reversed-png: status 206, expected one of")]
async fn a_reversed_range_answered_as_a_part_fails_the_case() {
    run_resource_case(&Adapter::RangeReversedPart, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: range-tail-other-team: status 206")]
async fn a_tail_range_served_before_the_access_check_fails_the_case() {
    run_resource_case(&Adapter::RangeTailBeforeAccess, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "range-if-range-png: status 206")]
async fn an_if_range_answered_as_a_part_fails_the_case() {
    run_resource_case(&Adapter::RangeIfRangeHonoured, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "range-multi-png: status 206")]
async fn a_multi_range_answered_with_its_first_part_fails_the_case() {
    run_resource_case(&Adapter::RangeMultiFirstPart, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "range-suffix-png: Content-Range Some(\"bytes 0-9/70\")")]
async fn a_suffix_range_answered_with_the_first_bytes_fails_the_case() {
    run_resource_case(&Adapter::RangeSuffixAsHead, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: range-suffix-other-team: status 206")]
async fn a_suffix_range_served_before_the_access_check_fails_the_case() {
    run_resource_case(&Adapter::RangeShapedBeforeAccess, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: range-open-other-team: status 206")]
async fn an_open_ended_range_served_before_the_access_check_fails_the_case() {
    run_resource_case(&Adapter::RangeShapedBeforeAccess, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "range-if-range-png: header ETag")]
async fn a_media_answer_with_an_etag_fails_the_case() {
    run_resource_case(&Adapter::MediaEtag, case("media-access")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: range-suffix-truncate: status 206")]
async fn a_signed_suffix_range_before_the_signature_fails_the_case() {
    run_resource_case(&Adapter::SignedShapedBeforeVerify, case("signed-media")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: range-open-truncate: status 206")]
async fn a_signed_open_ended_range_before_the_signature_fails_the_case() {
    run_resource_case(&Adapter::SignedShapedBeforeVerify, case("signed-media")).await;
}

#[laravel::test]
#[should_panic(expected = "range-if-range-png: status 206")]
async fn a_signed_if_range_answered_as_a_part_fails_the_case() {
    run_resource_case(&Adapter::RangeIfRangeHonoured, case("signed-media")).await;
}

#[laravel::test]
#[should_panic(expected = "range-multi-png: status 206")]
async fn a_signed_multi_range_answered_with_its_first_part_fails_the_case() {
    run_resource_case(&Adapter::RangeMultiFirstPart, case("signed-media")).await;
}

#[laravel::test]
#[should_panic(expected = "range-suffix-png: Content-Range Some(\"bytes 0-9/70\")")]
async fn a_signed_suffix_range_answered_with_the_first_bytes_fails_the_case() {
    run_resource_case(&Adapter::RangeSuffixAsHead, case("signed-media")).await;
}

#[laravel::test]
#[should_panic(expected = "range-if-range-png: header ETag")]
async fn a_signed_media_answer_with_an_etag_fails_the_case() {
    run_resource_case(&Adapter::MediaEtag, case("signed-media")).await;
}

/// D237: a range layer that serves signed URLs of table cells without verifying them fails.
#[laravel::test]
#[should_panic(expected = "manager: range-values: range-values: status 206, expected 404")]
async fn a_range_skipping_checks_fails_the_cells_case_d237() {
    run_resource_case(&Adapter::SignedRangeSkipsChecks, case("signed-media-cells")).await;
}

/// D237: a range layer that serves signed URLs of detail blocks without verifying them fails.
#[laravel::test]
#[should_panic(expected = "manager: range-values: range-values: status 206, expected 404")]
async fn a_range_skipping_checks_fails_the_blocks_case_d237() {
    run_resource_case(
        &Adapter::SignedRangeSkipsChecks,
        case("signed-media-blocks"),
    )
    .await;
}

/// D237: the same layer also serves a ranged URL of an earlier login session of table cells.
#[laravel::test]
#[should_panic(expected = "manager: range-new-session: status 206, expected 404")]
async fn a_range_skipping_the_session_fails_the_cells_case_d237() {
    run_resource_case(&Adapter::SignedRangeSkipsChecks, case("signed-media-cells")).await;
}

/// D237: the same layer also serves a ranged URL of an earlier login session of detail blocks.
#[laravel::test]
#[should_panic(expected = "manager: range-new-session: status 206, expected 404")]
async fn a_range_skipping_the_session_fails_the_blocks_case_d237() {
    run_resource_case(
        &Adapter::SignedRangeSkipsChecks,
        case("signed-media-blocks"),
    )
    .await;
}

/// D238: the same layer also serves a range on the query of another URL of table cells.
#[laravel::test]
#[should_panic(expected = "manager: range-spliced: status 206, expected 404")]
async fn a_range_skipping_checks_serves_spliced_cells_d238() {
    run_resource_case(&Adapter::SignedRangeSkipsChecks, case("signed-media-cells")).await;
}

/// D238: the same layer also serves a range on the query of another URL of detail blocks.
#[laravel::test]
#[should_panic(expected = "manager: range-spliced: status 206, expected 404")]
async fn a_range_skipping_checks_serves_spliced_blocks_d238() {
    run_resource_case(
        &Adapter::SignedRangeSkipsChecks,
        case("signed-media-blocks"),
    )
    .await;
}

/// D238: the same layer also serves a range on another actor's URL of table cells.
#[laravel::test]
#[should_panic(expected = "manager: range-peer: status 206, expected 404")]
async fn a_range_skipping_checks_serves_peer_cells_d238() {
    run_resource_case(&Adapter::SignedRangeSkipsChecks, case("signed-media-cells")).await;
}

/// D238: the same layer also serves a range on another actor's URL of detail blocks.
#[laravel::test]
#[should_panic(expected = "manager: range-peer: status 206, expected 404")]
async fn a_range_skipping_checks_serves_peer_blocks_d238() {
    run_resource_case(
        &Adapter::SignedRangeSkipsChecks,
        case("signed-media-blocks"),
    )
    .await;
}

/// D238: the same layer also serves a range on an expired URL of table cells.
#[laravel::test]
#[should_panic(expected = "manager: range-expired: status 206, expected 404")]
async fn a_range_skipping_checks_serves_expired_cells_d238() {
    run_resource_case(&Adapter::SignedRangeSkipsChecks, case("signed-media-cells")).await;
}

/// D238: the same layer also serves a range on an expired URL of detail blocks.
#[laravel::test]
#[should_panic(expected = "manager: range-expired: status 206, expected 404")]
async fn a_range_skipping_checks_serves_expired_blocks_d238() {
    run_resource_case(
        &Adapter::SignedRangeSkipsChecks,
        case("signed-media-blocks"),
    )
    .await;
}

/// D239: a tail range answered before the signature also shows on an earlier login session's URL.
#[laravel::test]
#[should_panic(expected = "manager: range-tail-new-session: status 206, expected 404")]
async fn a_signed_tail_range_on_another_session_fails_the_case_d239() {
    run_resource_case(&Adapter::SignedRangeTailBeforeVerify, case("signed-media")).await;
}

/// D239: a tail range answered before the signature also shows on an expired URL.
#[laravel::test]
#[should_panic(expected = "manager: range-tail-expired: status 206, expected 404")]
async fn a_signed_tail_range_on_an_expired_url_fails_the_case_d239() {
    run_resource_case(&Adapter::SignedRangeTailBeforeVerify, case("signed-media")).await;
}

/// D239: a suffix range answered before the signature also shows on an earlier login session's URL.
#[laravel::test]
#[should_panic(expected = "manager: range-suffix-new-session: status 206, expected 404")]
async fn a_signed_suffix_range_on_another_session_fails_the_case_d239() {
    run_resource_case(&Adapter::SignedShapedBeforeVerify, case("signed-media")).await;
}

/// D239: an open-ended range answered before the signature also shows on an expired URL.
#[laravel::test]
#[should_panic(expected = "manager: range-open-expired: status 206, expected 404")]
async fn an_open_ended_range_on_an_expired_url_fails_the_case_d239() {
    run_resource_case(&Adapter::SignedShapedBeforeVerify, case("signed-media")).await;
}

/// D239: a range layer that skips the signed URL checks serves `range-reversed-new-session`.
#[laravel::test]
#[should_panic(expected = "manager: range-reversed-new-session: status 200, expected 404")]
async fn a_range_skipping_checks_serves_reversed_new_session_d239() {
    run_resource_case(&Adapter::SignedRangeSkipsChecks, case("signed-media")).await;
}

/// D239: a range layer that skips the signed URL checks serves `range-reversed-expired`.
#[laravel::test]
#[should_panic(expected = "manager: range-reversed-expired: status 200, expected 404")]
async fn a_range_skipping_checks_serves_reversed_expired_d239() {
    run_resource_case(&Adapter::SignedRangeSkipsChecks, case("signed-media")).await;
}

/// D239: a range layer that skips the signed URL checks serves `range-multi-new-session`.
#[laravel::test]
#[should_panic(expected = "manager: range-multi-new-session: status 200, expected 404")]
async fn a_range_skipping_checks_serves_multi_new_session_d239() {
    run_resource_case(&Adapter::SignedRangeSkipsChecks, case("signed-media")).await;
}

/// D239: a range layer that skips the signed URL checks serves `range-multi-expired`.
#[laravel::test]
#[should_panic(expected = "manager: range-multi-expired: status 200, expected 404")]
async fn a_range_skipping_checks_serves_multi_expired_d239() {
    run_resource_case(&Adapter::SignedRangeSkipsChecks, case("signed-media")).await;
}

/// D239: a range layer that skips the signed URL checks serves `range-if-range-new-session`.
#[laravel::test]
#[should_panic(expected = "manager: range-if-range-new-session: status 200, expected 404")]
async fn a_range_skipping_checks_serves_if_range_new_session_d239() {
    run_resource_case(&Adapter::SignedRangeSkipsChecks, case("signed-media")).await;
}

/// D239: a range layer that skips the signed URL checks serves `range-if-range-expired`.
#[laravel::test]
#[should_panic(expected = "manager: range-if-range-expired: status 200, expected 404")]
async fn a_range_skipping_checks_serves_if_range_expired_d239() {
    run_resource_case(&Adapter::SignedRangeSkipsChecks, case("signed-media")).await;
}

/// D239: a range layer that skips the signed URL checks serves `range-suffix-expired`.
#[laravel::test]
#[should_panic(expected = "manager: range-suffix-expired: status 206, expected 404")]
async fn a_range_skipping_checks_serves_suffix_expired_d239() {
    run_resource_case(&Adapter::SignedRangeSkipsChecks, case("signed-media")).await;
}

/// D239: a range layer that skips the signed URL checks serves `range-open-new-session`.
#[laravel::test]
#[should_panic(expected = "manager: range-open-new-session: status 206, expected 404")]
async fn a_range_skipping_checks_serves_open_new_session_d239() {
    run_resource_case(&Adapter::SignedRangeSkipsChecks, case("signed-media")).await;
}

/// D240: a range layer that answers a tail range after the record left the actor's scope fails the case.
#[laravel::test]
#[should_panic(expected = "manager: range-tail-moved: status 206, expected 404")]
async fn a_range_answering_range_tail_moved_fails_the_case_d240() {
    run_resource_case(&Adapter::RangeSkipsAccess, case("signed-media")).await;
}

/// D240: a range layer that answers a multi-range after the actor lost the media's see fails the case.
#[laravel::test]
#[should_panic(expected = "manager: range-multi-stripped: status 200, expected 404")]
async fn a_range_answering_range_multi_stripped_fails_the_case_d240() {
    run_resource_case(&Adapter::RangeSkipsAccess, case("signed-media")).await;
}

/// D240: a range layer that answers a range after losing the media's see fails the case.
#[laravel::test]
#[should_panic(expected = "manager: range-stripped: status 206, expected 404")]
async fn a_range_answering_range_stripped_fails_the_case_d240() {
    run_resource_case(&Adapter::RangeSkipsAccess, case("signed-media")).await;
}

/// D240: a range layer that answers a range past the end on another login session's URL fails the case.
#[laravel::test]
#[should_panic(expected = "manager: range-past-new-session: status 416, expected 404")]
async fn a_range_answering_range_past_new_session_fails_the_case_d240() {
    run_resource_case(
        &Adapter::SignedRangePastEndBeforeVerify,
        case("signed-media"),
    )
    .await;
}

/// D240: a range layer that answers a range past the end on an expired URL fails the case.
#[laravel::test]
#[should_panic(expected = "manager: range-past-expired: status 416, expected 404")]
async fn a_range_answering_range_past_expired_fails_the_case_d240() {
    run_resource_case(
        &Adapter::SignedRangePastEndBeforeVerify,
        case("signed-media"),
    )
    .await;
}

/// D240: a range layer that answers a range past the end after an access change fails the case.
#[laravel::test]
#[should_panic(expected = "manager: range-past-moved: status 416, expected 404")]
async fn a_range_answering_range_past_moved_fails_the_case_d240() {
    run_resource_case(
        &Adapter::SignedRangePastEndBeforeVerify,
        case("signed-media"),
    )
    .await;
}

/// D240: a range layer that answers a range past the end before the access re-check fails the case.
#[laravel::test]
#[should_panic(expected = "manager: range-past-stripped: status 416, expected 404")]
async fn a_range_answering_range_past_stripped_fails_the_case_d240() {
    run_resource_case(
        &Adapter::SignedRangePastEndBeforeVerify,
        case("signed-media"),
    )
    .await;
}

//! The SEC-2 media case (subject `media`: `access/media-access`, D130): `GET {media.url}` serves
//! a stored file through `media_answer` only for a media whose record is inside the actor's
//! scope and an actor holding `media.see`; an unknown id, a record outside the scope and a
//! missing ability are the same bare `404` (`media_not_found`). The case stores each seeded media row as the
//! synthetic file of its `kind`; an application reads the bytes from its media disk.

use laravel::db::{self, col};
use laravel::http::{Request, Response};
use serde_json::Value;
use xitekit_laravel_rust::SignedMedia;
use xitekit_laravel_rust::testing::cases::{ResourceCase, synthetic_file};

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
    let Ok(actor) = actor(request, case) else {
        return Ok(xitekit_laravel_rust::media_not_found());
    };
    // D134: a signed URL verifies first, then the scope and ability re-check as below.
    let signed = spec["signed"]["ttlMinutes"].as_u64();
    if let Some(minutes) = signed
        && adapter != Adapter::SignedUnchecked
        && !signer(adapter, minutes).verify(request, &actor.name_in_case)
    {
        if adapter == Adapter::SignedJsonRefusal {
            return Err(xitekit_laravel_rust::not_found());
        }
        return Ok(xitekit_laravel_rust::media_not_found());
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
    let Some(row) = row.filter(|_| see && reached > 0) else {
        if adapter == Adapter::MediaJsonRefusal && row.is_none() {
            return Err(xitekit_laravel_rust::not_found());
        }
        return Ok(xitekit_laravel_rust::media_not_found());
    };
    let (name, mime, kind): (String, String, String) = (
        row.try_get("name")?,
        row.try_get("mime")?,
        row.try_get("kind")?,
    );
    // The case's stored bytes; an application reads its disk here, and a file missing there
    // is `Ok(media_not_found())` too, never a `500`.
    let bytes = synthetic_file(&kind, None);
    let mut answer = if signed.is_some() && adapter != Adapter::SignedReferrer {
        xitekit_laravel_rust::signed_media_answer(bytes, &mime, &name)?
    } else {
        xitekit_laravel_rust::media_answer(bytes, &mime, &name)?
    };
    if adapter == Adapter::MediaInline {
        answer
            .headers_mut()
            .remove(laravel::http::header::CONTENT_DISPOSITION);
    }
    Ok(answer)
}

/// The signer of a case with `media.signed {ttlMinutes}`: the server's own, configured only in
/// its lifetime.
pub(super) fn signer(adapter: Adapter, minutes: u64) -> SignedMedia {
    if adapter == Adapter::SignedLongLife {
        return SignedMedia::minutes(15);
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

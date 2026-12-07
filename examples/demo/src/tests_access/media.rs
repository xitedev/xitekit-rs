//! The SEC-2 media case (subject `media`: `access/media-access`, D130): `GET {media.url}` serves
//! a stored file through `media_answer` only for a media whose record is inside the actor's
//! scope and an actor holding `media.see`; an unknown id, a record outside the scope and a
//! missing ability are the same bare `404` (`media_not_found`). The case stores each seeded media row as the
//! synthetic file of its `kind`; an application reads the bytes from its media disk.

use laravel::db::{self, col};
use laravel::http::{Request, Response};
use serde_json::Value;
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
    let actor = actor(request, case)?;
    let spec = spec(case);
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
    let mut answer = xitekit_laravel_rust::media_answer(synthetic_file(&kind, None), &mime, &name)?;
    if adapter == Adapter::MediaInline {
        answer
            .headers_mut()
            .remove(laravel::http::header::CONTENT_DISPOSITION);
    }
    Ok(answer)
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

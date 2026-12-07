//! D69 uploads: the upload call, the token store bound to actor, login session, form and field,
//! the reading of a sent value and the single-use consume.

use laravel::Application;
use laravel::http::client::Attachment;
use laravel::http::{Json, Request, Response};
use laravel::routing::{Params, Router};
use laravel::testing::{MakesHttpRequests, TestRequest, TestResponse};
use serde_json::{Value, json};
use xitekit_core::{Field, Form, Media, UploadResponse};
use xitekit_laravel_rust::{
    MAX_PENDING_UPLOADS, ResolvedFile, UPLOAD_DIRECTORY, UPLOAD_PARTS_MESSAGE,
    UPLOAD_PENDING_MESSAGE, UPLOAD_REFUSED_MESSAGE, UPLOAD_SIZE_MESSAGE, UPLOAD_TYPE_MESSAGE,
    Uploads, revoke_locked_states,
};

/// The form as the actor of `X-Actor` sees it; `X-Form` renames it.
fn form(request: &Request) -> Form {
    let id = request.header("X-Form").unwrap_or("item").to_owned();
    Form::new(id, "/_xk/form/item")
        .field(Field::text("title"))
        .field(Field::file("manual", ["application/pdf", ".csv"]).max_size(64 * 1024))
        .field(Field::file("cover", ["image/*"]).existing([Media::new(3, "/media/3.png")]))
        .field(
            Field::media_gallery("photos", "photos")
                .existing([Media::new(7, "/media/7.png"), Media::new(8, "/media/8.png")])
                .max_files(3),
        )
        .field(Field::file("locked", ["image/*"]).readonly_unless(false))
        .field(Field::file("secret", ["image/*"]).can("admin.secret"))
        .field(Field::file("scan", ["image/*"]).required())
}

fn uploads(request: &Request) -> Uploads {
    let uploads = Uploads::new(request.header("X-Actor").unwrap_or_default());
    if request.header("X-Guests").is_some() {
        uploads.allow_guests()
    } else {
        uploads
    }
}

fn routes(route: &mut Router) {
    route.post(
        "/_xk/form/item/upload/{name}",
        async |Params(name): Params<String>, request: Request| -> laravel::Result<Response> {
            let may_save = request.header("X-Cannot-Save").is_none();
            uploads(&request)
                .receive(&request, &form(&request), &name, may_save)
                .await
        },
    );
    route.post(
        "/save/{name}",
        async |Params(name): Params<String>, request: Request| -> laravel::Result<Json<Value>> {
            let body: Value = request.json()?;
            let values = body["values"].as_object().cloned().unwrap_or_default();
            let uploads = uploads(&request);
            let files = uploads
                .sent(&request, &form(&request), &name, &values)
                .await
                .map_err(|error| xitekit_laravel_rust::invalid(&error))?;
            let Some(files) = files else {
                return Ok(Json(json!({"untouched": true})));
            };
            if request.header("X-Dry").is_none() {
                uploads.consume(&request, &files).await?;
            }
            let items: Vec<Value> = files
                .iter()
                .map(|file| match file {
                    ResolvedFile::Kept(id) => json!({"kept": id}),
                    ResolvedFile::New(upload) => json!({
                        "new": upload.key(),
                        "name": upload.name(),
                        "mime": upload.mime(),
                        "size": upload.size(),
                        "path": upload.path(),
                    }),
                })
                .collect();
            Ok(Json(json!({"items": items})))
        },
    );
    route.post(
        "/session",
        async |request: Request| -> laravel::Result<Json<Value>> {
            request.session()?.put("seen", true);
            Ok(Json(json!({})))
        },
    );
    route.post(
        "/revoke",
        async |request: Request| -> laravel::Result<Json<Value>> {
            revoke_locked_states(&request)?;
            Ok(Json(json!({})))
        },
    );
}

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_errors(|errors, _| {
            xitekit_laravel_rust::json_call_errors(errors);
        })
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create()
}

/// The signature and header chunk of a PNG, enough to detect the type.
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x02\0\0\0";

fn png(name: &str) -> Attachment {
    Attachment::fake_image(name, 4, 4)
}

fn json_call(request: TestRequest) -> TestRequest {
    request
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
}

async fn upload(
    app: &Application,
    actor: &str,
    name: &str,
    file: Attachment,
    from: Option<&TestResponse>,
) -> TestResponse {
    let mut request = json_call(app.post(format!("/_xk/form/item/upload/{name}")))
        .header("X-Actor", actor)
        .attach("file", file);
    if let Some(from) = from {
        request = request.with_cookies_from(from);
    }
    request.await
}

async fn save(
    app: &Application,
    actor: &str,
    name: &str,
    value: Value,
    from: &TestResponse,
) -> TestResponse {
    json_call(app.post(format!("/save/{name}")))
        .header("X-Actor", actor)
        .header("Content-Type", "application/json")
        .body(json!({"values": {name: value}}).to_string())
        .with_cookies_from(from)
        .await
}

fn token_of(response: &TestResponse) -> String {
    response.json()["token"]
        .as_str()
        .expect("a token")
        .to_owned()
}

fn refused(response: &TestResponse, key: &str, message: &str) {
    response.assert_status(422).assert_exact_json(json!({
        "message": message,
        "errors": {key: [message]},
    }));
}

#[laravel::test(app = app)]
async fn an_upload_answers_a_token_and_never_a_path(app: Application) {
    let disk = laravel::storage::fake("local").expect("a fake disk");
    let answer = upload(&app, "7", "photos", png("../.Cat.png"), None).await;
    answer.assert_status(201);
    // D128: the token is a credential of the login session, never cached.
    assert_eq!(answer.header("cache-control"), Some("no-store"));
    let body = answer.json();
    let response: UploadResponse = serde_json::from_value(body.clone()).expect("upload schema");
    assert_eq!(response.name.as_deref(), Some("Cat.png"));
    assert_eq!(response.mime.as_deref(), Some("image/png"));
    assert!(response.size.is_some_and(|size| size > 0));
    let token = token_of(&answer);
    assert!(xitekit_core::is_upload_token(&token) && token.len() >= 60);
    assert_eq!(
        body.as_object().map(|object| object.len()),
        Some(4),
        "token, name, mime, size: no url"
    );
    let stored: Vec<String> = {
        use laravel::stream::TryStreamExt;
        disk.files(UPLOAD_DIRECTORY)
            .try_collect()
            .await
            .expect("listed")
    };
    assert_eq!(stored.len(), 1);
    assert!(
        !stored[0].contains("Cat"),
        "the client's name is not a path"
    );

    let other = upload(&app, "7", "photos", png("b.png"), Some(&answer)).await;
    assert_ne!(token_of(&other), token);
}

#[laravel::test(app = app)]
async fn the_field_and_actor_are_checked_before_the_file(app: Application) {
    laravel::storage::fake("local").expect("a fake disk");
    upload(&app, "7", "missing", png("a.png"), None)
        .await
        .assert_status(404);
    upload(&app, "7", "title", png("a.png"), None)
        .await
        .assert_status(404);
    upload(&app, "7", "locked", png("a.png"), None)
        .await
        .assert_status(403);
    upload(&app, "", "photos", png("a.png"), None)
        .await
        .assert_status(403);
    json_call(app.post("/_xk/form/item/upload/photos"))
        .header("X-Guests", "1")
        .attach("file", png("a.png"))
        .await
        .assert_status(201);
}

/// D128: an unknown or hidden field is `404` before the save ability's `403`, whoever asks,
/// and a refused upload stores nothing.
#[laravel::test(app = app)]
async fn the_field_comes_before_the_save_ability(app: Application) {
    let disk = laravel::storage::fake("local").expect("a fake disk");
    for (name, status) in [
        ("missing", 404),
        ("secret", 404),
        ("photos", 403),
        ("locked", 403),
    ] {
        json_call(app.post(format!("/_xk/form/item/upload/{name}")))
            .header("X-Actor", "7")
            .header("X-Cannot-Save", "1")
            .attach("file", png("a.png"))
            .await
            .assert_status(status);
    }
    let stored: Vec<String> = {
        use laravel::stream::TryStreamExt;
        disk.files(UPLOAD_DIRECTORY)
            .try_collect()
            .await
            .expect("listed")
    };
    assert!(stored.is_empty(), "nothing stored for a refused upload");
}

#[laravel::test(app = app)]
async fn a_body_that_is_not_one_file_part_is_refused_under_the_field(app: Application) {
    laravel::storage::fake("local").expect("a fake disk");
    let url = "/_xk/form/item/upload/photos";
    let requests = [
        json_call(app.post(url)).form([("file", "text")]),
        json_call(app.post(url)).attach("other", png("a.png")),
        json_call(app.post(url))
            .attach("file", png("a.png"))
            .attach("file", png("b.png")),
        json_call(app.post(url))
            .attach("file", png("a.png"))
            .form([("note", "x")]),
        json_call(app.post(url)).attach("file[]", png("a.png")),
    ];
    for request in requests {
        refused(
            &request.header("X-Actor", "7").await,
            "photos",
            UPLOAD_PARTS_MESSAGE,
        );
    }
}

#[laravel::test(app = app)]
async fn accept_and_max_size_check_the_content(app: Application) {
    laravel::storage::fake("local").expect("a fake disk");
    // A PNG named `.pdf` is still a PNG.
    let disguised = Attachment::from_data(PNG_SIGNATURE.to_vec(), "manual.pdf");
    refused(
        &upload(&app, "7", "manual", disguised, None).await,
        "manual",
        UPLOAD_TYPE_MESSAGE,
    );
    // Text has no signature: an extension entry decides.
    let csv = Attachment::from_data(b"sku,qty\nA-1,2\n".to_vec(), "Stock.CSV");
    let answer = upload(&app, "7", "manual", csv, None).await;
    answer.assert_status(201);
    assert!(answer.json().get("mime").is_none());
    let pdf = Attachment::from_data(b"%PDF-1.4\n%synthetic\n".to_vec(), "m.bin");
    let answer = upload(&app, "7", "manual", pdf, None).await;
    answer.assert_status(201);
    assert_eq!(answer.json()["mime"], "application/pdf");
    refused(
        &upload(&app, "7", "manual", Attachment::fake("big.csv", 65), None).await,
        "manual",
        UPLOAD_SIZE_MESSAGE,
    );
    upload(&app, "7", "cover", png("c.png"), None)
        .await
        .assert_status(201);
}

#[laravel::test(app = app)]
async fn a_token_resolves_only_in_its_login_session_form_and_field(app: Application) {
    laravel::storage::fake("local").expect("a fake disk");
    let answer = upload(&app, "7", "photos", png("a.png"), None).await;
    let token = token_of(&answer);
    let value = json!([{"id": 8}, {"token": token}]);

    let dry = json_call(app.post("/save/photos"))
        .header("X-Actor", "7")
        .header("X-Dry", "1")
        .header("Content-Type", "application/json")
        .body(json!({"values": {"photos": value}}).to_string())
        .with_cookies_from(&answer)
        .await;
    dry.assert_ok();
    let items = &dry.json()["items"];
    assert_eq!(items[0], json!({"kept": 8}));
    assert_eq!(items[1]["new"], "photos.1");
    assert_eq!(items[1]["name"], "a.png");

    // Another actor in the same session, another session, another field, another form.
    refused(
        &save(&app, "8", "photos", value.clone(), &answer).await,
        "photos.1",
        UPLOAD_REFUSED_MESSAGE,
    );
    let fresh = upload(&app, "7", "cover", png("x.png"), None).await;
    refused(
        &save(&app, "7", "photos", value.clone(), &fresh).await,
        "photos.1",
        UPLOAD_REFUSED_MESSAGE,
    );
    refused(
        &save(&app, "7", "cover", json!({"token": token}), &answer).await,
        "cover",
        UPLOAD_REFUSED_MESSAGE,
    );
    let other_form = json_call(app.post("/save/photos"))
        .header("X-Actor", "7")
        .header("X-Form", "other")
        .header("Content-Type", "application/json")
        .body(json!({"values": {"photos": value}}).to_string())
        .with_cookies_from(&answer)
        .await;
    refused(&other_form, "photos.1", UPLOAD_REFUSED_MESSAGE);

    // Still unused: the right save takes it.
    let saved = save(&app, "7", "photos", value, &answer).await;
    saved.assert_ok();
}

#[laravel::test(app = app)]
async fn every_unresolvable_token_gets_the_same_refusal(app: Application) {
    laravel::storage::fake("local").expect("a fake disk");
    let answer = upload(&app, "7", "photos", png("a.png"), None).await;
    let token = token_of(&answer);
    let (id, _) = token.split_once('.').expect("id.secret");
    let forged = format!("{id}.{}", "A".repeat(43));
    let value = json!([
        {"token": "short"},
        {"token": "no-dot-but-long-enough-token"},
        {"token": forged},
    ]);
    let response = save(&app, "7", "photos", value, &answer).await;
    response.assert_status(422);
    let errors = response.json()["errors"].clone();
    // D128: the `en` text of the catalog key `form.validation.upload_invalid`.
    assert_eq!(
        UPLOAD_REFUSED_MESSAGE,
        "The uploaded file is no longer available. Upload it again."
    );
    // A token that is no string and one past 256 characters are unresolvable tokens too.
    let odd = json!([{"token": 5}, {"token": "a".repeat(257)}]);
    let odd = save(&app, "7", "photos", odd, &answer).await;
    odd.assert_status(422);
    for index in 0..2 {
        assert_eq!(
            odd.json()["errors"][format!("photos.{index}")],
            json!([UPLOAD_REFUSED_MESSAGE])
        );
    }
    for index in 0..3 {
        assert_eq!(
            errors[format!("photos.{index}")],
            json!([UPLOAD_REFUSED_MESSAGE])
        );
    }
    let text = response.text();
    assert!(!text.contains(id), "a 422 never echoes a token");
    refused(
        &save(&app, "7", "cover", json!({"token": 5}), &answer).await,
        "cover",
        UPLOAD_REFUSED_MESSAGE,
    );
}

#[laravel::test(app = app)]
async fn a_token_is_consumed_once_and_a_failed_save_consumes_nothing(app: Application) {
    laravel::storage::fake("local").expect("a fake disk");
    let first = upload(&app, "7", "photos", png("a.png"), None).await;
    let second = upload(&app, "7", "photos", png("b.png"), Some(&first)).await;
    let (one, two) = (token_of(&first), token_of(&second));

    save(&app, "7", "photos", json!([{"token": one}]), &second)
        .await
        .assert_ok();
    refused(
        &save(&app, "7", "photos", json!([{"token": one}]), &second).await,
        "photos.0",
        UPLOAD_REFUSED_MESSAGE,
    );
    // A save naming a used token fails as a whole and leaves the other one usable.
    refused(
        &save(
            &app,
            "7",
            "photos",
            json!([{"token": two}, {"token": one}]),
            &second,
        )
        .await,
        "photos.1",
        UPLOAD_REFUSED_MESSAGE,
    );
    save(&app, "7", "photos", json!([{"token": two}]), &second)
        .await
        .assert_ok();
}

#[laravel::test(app = app)]
async fn revoking_the_login_session_ends_its_uploads(app: Application) {
    laravel::storage::fake("local").expect("a fake disk");
    let answer = upload(&app, "7", "photos", png("a.png"), None).await;
    let token = token_of(&answer);
    let revoked = json_call(app.post("/revoke"))
        .with_cookies_from(&answer)
        .await;
    revoked.assert_ok();
    refused(
        &save(&app, "7", "photos", json!([{"token": token}]), &revoked).await,
        "photos.0",
        UPLOAD_REFUSED_MESSAGE,
    );
}

#[laravel::test(app = app)]
async fn the_value_shape_is_checked_before_tokens(app: Application) {
    laravel::storage::fake("local").expect("a fake disk");
    let answer = upload(&app, "7", "photos", png("a.png"), None).await;
    let shape = |value: Value| save(&app, "7", "photos", value, &answer);
    refused(
        &shape(Value::Null).await,
        "photos",
        xitekit_core::FILE_VALUE_MESSAGE,
    );
    refused(
        &shape(json!({"id": 7})).await,
        "photos",
        xitekit_core::FILE_VALUE_MESSAGE,
    );
    refused(
        &shape(json!([{"id": 7}, {"id": "7"}])).await,
        "photos",
        xitekit_core::REPEATED_FILE_MESSAGE,
    );
    refused(
        &shape(json!([{"id": 9}])).await,
        "photos.0",
        xitekit_core::FILE_ITEM_MESSAGE,
    );
    refused(
        &shape(json!([{"id": 7, "token": "x"}])).await,
        "photos.0",
        xitekit_core::FILE_ITEM_MESSAGE,
    );
    refused(
        &shape(json!([{"id": 7}, {"id": 8}, {"token": "a"}, {"token": "b"}])).await,
        "photos",
        xitekit_core::TOO_MANY_FILES_MESSAGE,
    );
    let response = shape(json!([{"id": "8"}, {"id": 7}])).await;
    response.assert_ok();
    assert_eq!(response.json()["items"], json!([{"kept": 8}, {"kept": 7}]));
    // A single file: `null` detaches, a list is refused, a readonly field is untouched.
    save(&app, "7", "cover", Value::Null, &answer)
        .await
        .assert_ok()
        .assert_exact_json(json!({"items": []}));
    refused(
        &save(&app, "7", "cover", json!([{"id": 3}]), &answer).await,
        "cover",
        xitekit_core::FILE_VALUE_MESSAGE,
    );
    save(&app, "7", "locked", json!({"id": 1}), &answer)
        .await
        .assert_ok()
        .assert_exact_json(json!({"untouched": true}));
}

#[laravel::test(app = app)]
async fn pending_uploads_are_capped_per_field(app: Application) {
    laravel::storage::fake("local").expect("a fake disk");
    let mut last = upload(&app, "7", "photos", png("a.png"), None).await;
    for _ in 1..MAX_PENDING_UPLOADS {
        last = upload(&app, "7", "photos", png("a.png"), Some(&last)).await;
        last.assert_status(201);
    }
    let over = upload(&app, "7", "photos", png("a.png"), Some(&last)).await;
    refused(&over, "photos", UPLOAD_PENDING_MESSAGE);
    upload(&app, "7", "cover", png("a.png"), Some(&last))
        .await
        .assert_status(201);
    // Saving one frees a place.
    let token = token_of(&last);
    save(&app, "7", "photos", json!([{"token": token}]), &last)
        .await
        .assert_ok();
    upload(&app, "7", "photos", png("a.png"), Some(&last))
        .await
        .assert_status(201);
}

#[laravel::test(app = app)]
async fn pruning_keeps_fresh_uploads(app: Application) {
    let disk = laravel::storage::fake("local").expect("a fake disk");
    assert_eq!(
        xitekit_laravel_rust::prune_uploads(None)
            .await
            .expect("pruned"),
        0
    );
    upload(&app, "7", "photos", png("a.png"), None)
        .await
        .assert_status(201);
    assert_eq!(
        xitekit_laravel_rust::prune_uploads(None)
            .await
            .expect("pruned"),
        0
    );
    let left: Vec<String> = {
        use laravel::stream::TryStreamExt;
        disk.files(UPLOAD_DIRECTORY)
            .try_collect()
            .await
            .expect("listed")
    };
    assert_eq!(left.len(), 1);
}

#[laravel::test(app = app)]
async fn a_field_the_actor_is_not_sent_takes_no_upload_and_no_value(app: Application) {
    laravel::storage::fake("local").expect("a fake disk");
    let answer = upload(&app, "7", "secret", png("a.png"), None).await;
    answer.assert_status(404);
    save(&app, "7", "secret", json!({"token": "x"}), &answer)
        .await
        .assert_ok()
        .assert_exact_json(json!({"untouched": true}));
}

#[laravel::test(app = app)]
async fn concurrent_first_uploads_share_one_login_session(app: Application) {
    laravel::storage::fake("local").expect("a fake disk");
    let started = json_call(app.post("/session")).await;
    started.assert_ok();
    let (one, two) = tokio::join!(
        upload(&app, "7", "photos", png("a.png"), Some(&started)),
        upload(&app, "7", "photos", png("b.png"), Some(&started)),
    );
    let value = json!([{"token": token_of(&one)}, {"token": token_of(&two)}]);
    save(&app, "7", "photos", value, &two).await.assert_ok();
}

#[laravel::test(app = app)]
async fn concurrent_saves_attach_a_token_once(app: Application) {
    laravel::storage::fake("local").expect("a fake disk");
    let answer = upload(&app, "7", "photos", png("a.png"), None).await;
    let value = json!([{"token": token_of(&answer)}]);
    let (one, two) = tokio::join!(
        save(&app, "7", "photos", value.clone(), &answer),
        save(&app, "7", "photos", value, &answer),
    );
    let mut statuses = [one.status().as_u16(), two.status().as_u16()];
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 422]);
}

#[laravel::test(app = app)]
async fn expired_oversized_and_guest_tokens_get_the_same_refusal(app: Application) {
    use laravel::time::ToSpan;

    laravel::storage::fake("local").expect("a fake disk");
    let answer = upload(&app, "7", "photos", png("a.png"), None).await;
    for token in ["x".repeat(4096), "bad token/with.illegal chars!".to_owned()] {
        refused(
            &save(&app, "7", "photos", json!([{"token": token}]), &answer).await,
            "photos.0",
            UPLOAD_REFUSED_MESSAGE,
        );
    }

    let guest = json_call(app.post("/_xk/form/item/upload/photos"))
        .header("X-Guests", "1")
        .attach("file", png("g.png"))
        .with_cookies_from(&answer)
        .await;
    guest.assert_status(201);
    refused(
        &save(
            &app,
            "7",
            "photos",
            json!([{"token": token_of(&guest)}]),
            &guest,
        )
        .await,
        "photos.0",
        UPLOAD_REFUSED_MESSAGE,
    );

    let fresh = upload(&app, "7", "photos", png("b.png"), None).await;
    app.travel((xitekit_laravel_rust::UPLOAD_TTL + 60).seconds());
    refused(
        &save(
            &app,
            "7",
            "photos",
            json!([{"token": token_of(&fresh)}]),
            &fresh,
        )
        .await,
        "photos.0",
        UPLOAD_REFUSED_MESSAGE,
    );
    assert!(
        xitekit_laravel_rust::prune_uploads(None)
            .await
            .expect("pruned")
            >= 1
    );
}

#[laravel::test(app = app)]
async fn a_required_upload_field_needs_a_file(app: Application) {
    laravel::storage::fake("local").expect("a fake disk");
    let answer = upload(&app, "7", "scan", png("a.png"), None).await;
    refused(
        &save(&app, "7", "scan", Value::Null, &answer).await,
        "scan",
        xitekit_core::FILE_REQUIRED_MESSAGE,
    );
    save(
        &app,
        "7",
        "scan",
        json!({"token": token_of(&answer)}),
        &answer,
    )
    .await
    .assert_ok();
}

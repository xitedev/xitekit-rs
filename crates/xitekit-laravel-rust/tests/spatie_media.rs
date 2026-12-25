//! `spatie::media::MediaField`: D69 uploads saved into spatie-laravel-medialibrary collections,
//! on SQLite with fake disks.

use laravel::Application;
use laravel::container::Inject;
use laravel::http::client::Attachment;
use laravel::http::{Json, Request, Response};
use laravel::routing::{Params, Router};
use laravel::storage::FakeDisk;
use laravel::testing::{MakesConsoleRequests, MakesHttpRequests, TestRequest, TestResponse};
use serde_json::{Value, json};
use std::future::Future;

use spatie_medialibrary::{Collection, MediaLibrary, ModelRef, ResolvedDisk, service_provider};
use tempfile::TempDir;
use xitekit_core::{Field, Form};
use xitekit_laravel_rust::spatie::media::{MEDIA_COUNT_MESSAGE, MediaField, TEMPORARY_URL_TTL};
use xitekit_laravel_rust::{UPLOAD_DIRECTORY, UPLOAD_SIZE_MESSAGE, UPLOAD_TYPE_MESSAGE, Uploads};

const OWNER: &str = "App\\Models\\Article";

fn owner() -> ModelRef {
    ModelRef::new(OWNER, 1)
}

/// A fixture scope that reaches the one owner it holds for any key: these tests are about
/// media, not scoping. An application reaches the record through the actor's scope, keyed
/// and filtered in the query.
struct Owner<'a>(&'a ModelRef);

impl<'a> xitekit_core::Scope for Owner<'a> {
    type Record = &'a ModelRef;
    type Error = laravel::Error;

    async fn reach(&self, _key: &xitekit_core::Key) -> laravel::Result<Option<&'a ModelRef>> {
        Ok(Some(self.0))
    }
}

fn field<'a>(library: &'a MediaLibrary, owner: &'a ModelRef, name: &'a str) -> MediaField<'a> {
    let (scope, key) = (Owner(owner), xitekit_core::Key::from(1));
    let reach = xitekit_core::reach(&scope, &key);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    let std::task::Poll::Ready(Ok(Some(owner))) = std::pin::pin!(reach).poll(&mut context) else {
        unreachable!("the test scope answers at once")
    };
    MediaField::new(library, owner, name)
}

async fn form(library: &MediaLibrary) -> laravel::Result<Form> {
    let owner = owner();
    Ok(Form::new("article", "/_xk/form/article")
        .field(
            Field::media_gallery("photos", "photos")
                .existing(field(library, &owner, "photos").existing().await?),
        )
        .field(
            Field::file("cover", ["image/*"])
                .existing(field(library, &owner, "cover").existing().await?),
        )
        .field(
            Field::media_gallery("pair", "pair")
                .existing(field(library, &owner, "pair").existing().await?),
        )
        .field(
            Field::file("docs", ["application/pdf", "image/png"])
                .multiple()
                .existing(field(library, &owner, "docs").existing().await?),
        ))
}

fn routes(route: &mut Router) {
    route.post(
        "/_xk/form/article/upload/{name}",
        async |Params(name): Params<String>,
               library: Inject<MediaLibrary>,
               request: Request|
               -> laravel::Result<Response> {
            Uploads::new("7")
                .receive(&request, &form(&library).await?, &name, true)
                .await
        },
    );
    route.post(
        "/save/{name}",
        async |Params(name): Params<String>,
               library: Inject<MediaLibrary>,
               request: Request|
               -> laravel::Result<Json<Value>> {
            let body: Value = request.json()?;
            let values = body["values"].as_object().cloned().unwrap_or_default();
            let uploads = Uploads::new("7");
            let form = form(&library).await?;
            let Some(files) = uploads
                .sent(&request, &form, &name, &values)
                .await
                .map_err(|error| xitekit_laravel_rust::invalid(&error))?
            else {
                return Ok(Json(json!({"untouched": true})));
            };
            let owner = owner();
            let media = field(&library, &owner, &name);
            if !body["unchecked"].as_bool().unwrap_or(false) {
                media.check(&files).await?;
            }
            uploads.consume(&request, &files).await?;
            let fail = body["fail"].as_bool().unwrap_or(false);
            let saved = if body["bare"].as_bool().unwrap_or(false) {
                media.save(&files).await?
            } else {
                laravel::db::transaction(async |_| {
                    let saved = media.save(&files).await?;
                    if fail {
                        return Err(laravel::Error::msg("the owner's write failed"));
                    }
                    Ok(saved)
                })
                .await?
            };
            let items: Vec<Value> = saved
                .iter()
                .map(|media| json!({"id": media.id, "file_name": media.file_name}))
                .collect();
            Ok(Json(json!({"items": items})))
        },
    );
}

fn library() -> MediaLibrary {
    let mut library = MediaLibrary::new();
    library.config.disk = "public".into();
    library
        .register_collection(
            OWNER,
            Collection::new("photos").accepts_mime_types(["image/png"]),
        )
        .register_collection(
            OWNER,
            Collection::new("docs").accepts_mime_types(["image/png"]),
        )
        .register_collection(OWNER, Collection::new("cover").single_file())
        .register_collection(
            OWNER,
            Collection::new("pair").only_keep_latest(std::num::NonZeroUsize::new(2).unwrap()),
        );
    library
}

struct Setup {
    _directory: TempDir,
    app: Application,
    uploads: FakeDisk,
    _media: FakeDisk,
}

async fn setup() -> Setup {
    setup_with(library()).await
}

async fn setup_with(library: MediaLibrary) -> Setup {
    let directory = TempDir::new().unwrap();
    let url = format!(
        "sqlite://{}?mode=rwc",
        directory.path().join("app.sqlite").display()
    );
    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DB_CONNECTION", "sqlite")
        .with_env("DATABASE_URL", url)
        .with_providers(|providers| {
            providers.add(service_provider());
        })
        .with_services(move |services| {
            services.instance(library);
        })
        .with_errors(|errors, _| {
            xitekit_laravel_rust::json_call_errors(errors);
        })
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create();
    app.command("migrate --no-interaction")
        .await
        .assert_successful();
    let (uploads, media) = app
        .scope(async || {
            (
                laravel::storage::fake("local").unwrap(),
                laravel::storage::fake("public").unwrap(),
            )
        })
        .await;
    Setup {
        _directory: directory,
        app,
        uploads,
        _media: media,
    }
}

fn json_call(request: TestRequest) -> TestRequest {
    request
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
}

async fn upload(
    app: &Application,
    name: &str,
    file: Attachment,
    from: Option<&TestResponse>,
) -> TestResponse {
    let mut request =
        json_call(app.post(format!("/_xk/form/article/upload/{name}"))).attach("file", file);
    if let Some(from) = from {
        request = request.with_cookies_from(from);
    }
    let response = request.await;
    response.assert_status(201);
    response
}

fn token(response: &TestResponse) -> String {
    response.json()["token"]
        .as_str()
        .expect("a token")
        .to_owned()
}

async fn save(app: &Application, name: &str, value: Value, from: &TestResponse) -> TestResponse {
    json_call(app.post(format!("/save/{name}")))
        .header("Content-Type", "application/json")
        .body(json!({"values": {name: value}}).to_string())
        .with_cookies_from(from)
        .await
}

async fn temporary_files(app: &Application, disk: &FakeDisk) -> usize {
    use laravel::stream::TryStreamExt;
    app.scope(async || {
        if !disk.directory_exists(UPLOAD_DIRECTORY).await.unwrap() {
            return 0;
        }
        let files: Vec<String> = disk.files(UPLOAD_DIRECTORY).try_collect().await.unwrap();
        files.len()
    })
    .await
}

fn ids(response: &TestResponse) -> Vec<i64> {
    response.json()["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_i64().expect("an id"))
        .collect()
}

#[laravel::test]
async fn uploads_are_attached_in_order_then_kept_removed_and_reordered() {
    let setup = setup().await;
    let (app, uploads) = (&setup.app, &setup.uploads);
    let first = upload(
        app,
        "photos",
        Attachment::fake_image("Sunset.png", 4, 4),
        None,
    )
    .await;
    let second = upload(
        app,
        "photos",
        Attachment::fake_image("Beach.png", 4, 4),
        Some(&first),
    )
    .await;
    assert_eq!(temporary_files(app, uploads).await, 2);

    let saved = save(
        app,
        "photos",
        json!([{"token": token(&first)}, {"token": token(&second)}]),
        &second,
    )
    .await;
    saved.assert_ok();
    let [sunset, beach] = ids(&saved)[..] else {
        panic!("two media")
    };
    let body = saved.json();
    let names: Vec<&str> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["file_name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["Sunset.png", "Beach.png"],
        "the client's cleaned names"
    );
    assert_eq!(
        temporary_files(app, uploads).await,
        0,
        "moved out after commit"
    );

    let third = upload(
        app,
        "photos",
        Attachment::fake_image("Forest.png", 4, 4),
        Some(&saved),
    )
    .await;
    let saved = save(
        app,
        "photos",
        json!([{"token": token(&third)}, {"id": beach}]),
        &third,
    )
    .await;
    saved.assert_ok();
    let order = ids(&saved);
    assert_eq!(order.len(), 2);
    assert_eq!(order[1], beach, "the user's order");
    assert!(
        !order.contains(&sunset),
        "an id the value no longer lists is detached"
    );

    app.scope(async || {
        let library = laravel::resolve::<MediaLibrary>().await?;
        let owner = owner();
        let stored = library.get_media(&owner, "photos").await?;
        let mut by_order = stored.clone();
        by_order.sort_by_key(|media| media.order_column);
        assert_eq!(
            by_order.iter().map(|media| media.id).collect::<Vec<_>>(),
            order
        );
        for media in &stored {
            assert!(media_exists(&media.original_path, &media.disk).await);
        }
        let existing = field(&library, &owner, "photos").existing().await?;
        let existing = serde_json::to_value(&existing)?;
        assert_eq!(existing[0]["id"], json!(order[0]));
        assert_eq!(existing[0]["name"], "Forest.png");
        assert_eq!(existing[0]["mime"], "image/png");
        assert!(
            existing[0]["url"]
                .as_str()
                .is_some_and(|url| !url.is_empty())
        );
        Ok::<_, laravel::Error>(())
    })
    .await
    .unwrap();
}

async fn media_exists(path: &str, disk: &str) -> bool {
    laravel::storage::disk(disk)
        .unwrap()
        .exists(path)
        .await
        .unwrap()
}

#[laravel::test]
async fn a_file_the_collection_refuses_is_a_422_before_the_upload_is_consumed() {
    let setup = setup().await;
    let app = setup.app.clone();
    let pdf = Attachment::from_data(b"%PDF-1.4\n%synthetic\n".to_vec(), "Manual.pdf");
    let first = upload(&app, "docs", pdf, None).await;
    assert_eq!(first.json()["mime"], "application/pdf");

    let value = json!([{"token": token(&first)}]);
    for _ in 0..2 {
        save(&app, "docs", value.clone(), &first)
            .await
            .assert_status(422)
            .assert_exact_json(json!({
                "message": UPLOAD_TYPE_MESSAGE,
                "errors": {"docs.0": [UPLOAD_TYPE_MESSAGE]},
            }));
    }

    app.scope(async || {
        let library = laravel::resolve::<MediaLibrary>().await?;
        assert!(library.get_media(&owner(), "docs").await?.is_empty());
        Ok::<_, laravel::Error>(())
    })
    .await
    .unwrap();
}

#[laravel::test]
async fn temporary_urls_are_signed() {
    let setup = setup().await;
    let app = setup.app.clone();
    let first = upload(
        &app,
        "photos",
        Attachment::fake_image("Private.png", 4, 4),
        None,
    )
    .await;
    save(&app, "photos", json!([{"token": token(&first)}]), &first)
        .await
        .assert_ok();
    app.scope(async || {
        let library = laravel::resolve::<MediaLibrary>().await?;
        let owner = owner();
        let public = field(&library, &owner, "photos").existing().await?;
        let signed = field(&library, &owner, "photos")
            .temporary_urls(TEMPORARY_URL_TTL)
            .existing()
            .await?;
        assert_ne!(public[0].url, signed[0].url);
        let url = serde_json::to_value(&signed[0])?["url"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(url.contains("signature="), "{url}");
        Ok::<_, laravel::Error>(())
    })
    .await
    .unwrap();
}

#[laravel::test]
async fn an_untouched_value_leaves_the_collection_alone() {
    let setup = setup().await;
    let app = setup.app.clone();
    let first = upload(
        &app,
        "photos",
        Attachment::fake_image("Keep.png", 4, 4),
        None,
    )
    .await;
    save(&app, "photos", json!([{"token": token(&first)}]), &first)
        .await
        .assert_ok();
    json_call(app.post("/save/photos"))
        .header("Content-Type", "application/json")
        .body(json!({"values": {}}).to_string())
        .with_cookies_from(&first)
        .await
        .assert_ok()
        .assert_exact_json(json!({"untouched": true}));
    app.scope(async || {
        let library = laravel::resolve::<MediaLibrary>().await?;
        assert_eq!(library.get_media(&owner(), "photos").await?.len(), 1);
        Ok::<_, laravel::Error>(())
    })
    .await
    .unwrap();
}

async fn stored(app: &Application, owner: ModelRef, collection: &str) -> Vec<(i64, String)> {
    app.scope(async || {
        let library = laravel::resolve::<MediaLibrary>().await?;
        let mut media = library.get_media(&owner, collection).await?;
        media.sort_by_key(|media| media.order_column);
        Ok::<_, laravel::Error>(
            media
                .into_iter()
                .map(|media| (media.id, media.file_name))
                .collect(),
        )
    })
    .await
    .unwrap()
}

fn png(name: &str) -> Attachment {
    Attachment::fake_image(name, 4, 4)
}

#[laravel::test]
async fn a_single_file_collection_swaps_its_file() {
    let setup = setup().await;
    let app = &setup.app;
    let first = upload(app, "cover", png("Old.png"), None).await;
    save(app, "cover", json!({"token": token(&first)}), &first)
        .await
        .assert_ok();
    let second = upload(app, "cover", png("New.png"), Some(&first)).await;
    save(app, "cover", json!({"token": token(&second)}), &second)
        .await
        .assert_ok();
    let names: Vec<String> = stored(app, owner(), "cover")
        .await
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    assert_eq!(names, ["New.png"]);
}

#[laravel::test]
async fn keep_latest_never_drops_a_kept_file_and_refuses_too_many() {
    let setup = setup().await;
    let app = &setup.app;
    let a = upload(app, "pair", png("A.png"), None).await;
    let b = upload(app, "pair", png("B.png"), Some(&a)).await;
    save(
        app,
        "pair",
        json!([{"token": token(&a)}, {"token": token(&b)}]),
        &b,
    )
    .await
    .assert_ok();
    let [(a_id, _), (_, _)] = stored(app, owner(), "pair").await[..] else {
        panic!("two media")
    };

    // The user keeps A, drops B and adds C: the collection holds A and C, not C alone.
    let c = upload(app, "pair", png("C.png"), Some(&b)).await;
    save(app, "pair", json!([{"id": a_id}, {"token": token(&c)}]), &c)
        .await
        .assert_ok();
    let names: Vec<String> = stored(app, owner(), "pair")
        .await
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    assert_eq!(names, ["A.png", "C.png"]);

    let stored_now = stored(app, owner(), "pair").await;
    let d = upload(app, "pair", png("D.png"), Some(&c)).await;
    save(
        app,
        "pair",
        json!([{"id": stored_now[0].0}, {"id": stored_now[1].0}, {"token": token(&d)}]),
        &d,
    )
    .await
    .assert_status(422)
    .assert_exact_json(json!({
        "message": MEDIA_COUNT_MESSAGE,
        "errors": {"pair.2": [MEDIA_COUNT_MESSAGE]},
    }));
    assert_eq!(stored(app, owner(), "pair").await, stored_now);
}

#[laravel::test]
async fn a_save_touches_only_its_owner_and_collection() {
    let setup = setup().await;
    let app = &setup.app;
    app.scope(async || {
        let library = laravel::resolve::<MediaLibrary>().await?;
        library
            .add_media_from_bytes(&ModelRef::new(OWNER, 2), "Other.png", png_bytes())
            .to_media_collection("photos", None)
            .await?;
        library
            .add_media_from_bytes(&owner(), "Doc.png", png_bytes())
            .to_media_collection("docs", None)
            .await?;
        Ok::<_, laravel::Error>(())
    })
    .await
    .unwrap();
    let first = upload(app, "photos", png("Mine.png"), None).await;
    save(app, "photos", json!([{"token": token(&first)}]), &first)
        .await
        .assert_ok();
    save(app, "photos", json!([]), &first).await.assert_ok();

    assert!(stored(app, owner(), "photos").await.is_empty());
    assert_eq!(
        stored(app, ModelRef::new(OWNER, 2), "photos").await.len(),
        1
    );
    assert_eq!(stored(app, owner(), "docs").await.len(), 1);

    // An id of another owner is not in this field's `existing`.
    let other = stored(app, ModelRef::new(OWNER, 2), "photos").await[0].0;
    save(app, "photos", json!([{"id": other}]), &first)
        .await
        .assert_status(422);
    assert_eq!(
        stored(app, ModelRef::new(OWNER, 2), "photos").await.len(),
        1
    );
}

fn png_bytes() -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(2, 2)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

#[laravel::test]
async fn the_librarys_size_limit_and_extension_rules_apply_before_consume() {
    let mut library = library();
    library.config.max_file_size = 64;
    let setup = setup_with(library).await;
    let app = &setup.app;
    let big = upload(app, "photos", png("Big.png"), None).await;
    for _ in 0..2 {
        save(app, "photos", json!([{"token": token(&big)}]), &big)
            .await
            .assert_status(422)
            .assert_exact_json(json!({
                "message": UPLOAD_SIZE_MESSAGE,
                "errors": {"photos.0": [UPLOAD_SIZE_MESSAGE]},
            }));
    }

    let mut library = self::library();
    library.config.allowed_extensions = Some(vec!["jpg".into()]);
    let setup = setup_with(library).await;
    let app = &setup.app;
    let png_file = upload(app, "photos", png("Photo.png"), None).await;
    save(
        app,
        "photos",
        json!([{"token": token(&png_file)}]),
        &png_file,
    )
    .await
    .assert_status(422)
    .assert_exact_json(json!({
        "message": UPLOAD_TYPE_MESSAGE,
        "errors": {"photos.0": [UPLOAD_TYPE_MESSAGE]},
    }));
}

#[laravel::test]
async fn thumbnails_fall_back_to_the_original_only_for_images() {
    let setup = setup().await;
    let app = &setup.app;
    let first = upload(app, "photos", png("Pic.png"), None).await;
    save(app, "photos", json!([{"token": token(&first)}]), &first)
        .await
        .assert_ok();
    app.scope(async || {
        let library = laravel::resolve::<MediaLibrary>().await?;
        let owner = owner();
        let items = field(&library, &owner, "photos")
            .thumbnail("thumb")
            .existing()
            .await?;
        assert_eq!(items[0].thumbnail.as_ref(), Some(&items[0].url));
        let pdf = library
            .add_media_from_bytes(&owner, "Doc.pdf", b"%PDF-1.4\n%synthetic\n".to_vec())
            .to_media_collection("files", None)
            .await?;
        assert_eq!(pdf.mime_type, "application/pdf");
        let items = field(&library, &owner, "files")
            .thumbnail("thumb")
            .existing()
            .await?;
        assert_eq!(items[0].thumbnail, None);
        Ok::<_, laravel::Error>(())
    })
    .await
    .unwrap();
}

/// The ids, file paths and existence of the files of `collection`, by id.
async fn files_of(app: &Application, collection: &str) -> Vec<(i64, String, bool)> {
    app.scope(async || {
        let library = laravel::resolve::<MediaLibrary>().await?;
        let mut files = Vec::new();
        for media in library.get_media(&owner(), collection).await? {
            let exists = media_exists(&media.original_path, &media.disk).await;
            files.push((media.id, media.original_path, exists));
        }
        files.sort_unstable();
        Ok::<_, laravel::Error>(files)
    })
    .await
    .unwrap()
}

#[laravel::test]
async fn a_save_that_fails_after_detaching_keeps_the_detached_files() {
    let setup = setup().await;
    let app = &setup.app;
    let first = upload(app, "docs", png("One.png"), None).await;
    let second = upload(app, "docs", png("Two.png"), Some(&first)).await;
    let saved = save(
        app,
        "docs",
        json!([{"token": token(&first)}, {"token": token(&second)}]),
        &second,
    )
    .await;
    saved.assert_ok();
    let [one, two] = ids(&saved)[..] else {
        panic!("two media")
    };
    let before = files_of(app, "docs").await;
    assert!(before.iter().all(|(_, _, exists)| *exists));

    // The library refuses the PDF only after `one` is detached: the save fails and rolls back.
    let pdf = Attachment::from_data(b"%PDF-1.4\n%synthetic\n".to_vec(), "Manual.pdf");
    let third = upload(app, "docs", pdf, Some(&saved)).await;
    json_call(app.post("/save/docs"))
        .header("Content-Type", "application/json")
        .body(
            json!({
                "values": {"docs": [{"id": two}, {"token": token(&third)}]},
                "unchecked": true,
            })
            .to_string(),
        )
        .with_cookies_from(&third)
        .await
        .assert_status(422)
        .assert_exact_json(json!({
            "message": UPLOAD_TYPE_MESSAGE,
            "errors": {"docs.1": [UPLOAD_TYPE_MESSAGE]},
        }));

    assert_eq!(
        files_of(app, "docs").await,
        before,
        "rows and files of {one} and {two}"
    );
}

#[laravel::test]
async fn a_rolled_back_save_keeps_the_files_keep_latest_trims() {
    let setup = setup().await;
    let app = &setup.app;
    let first = upload(app, "pair", png("One.png"), None).await;
    let second = upload(app, "pair", png("Two.png"), Some(&first)).await;
    let saved = save(
        app,
        "pair",
        json!([{"token": token(&first)}, {"token": token(&second)}]),
        &second,
    )
    .await;
    saved.assert_ok();
    let [one, two] = ids(&saved)[..] else {
        panic!("two media")
    };
    let before = files_of(app, "pair").await;

    // Three files in a collection that keeps two: attaching the third trims the oldest.
    let third = upload(app, "pair", png("Three.png"), Some(&saved)).await;
    json_call(app.post("/save/pair"))
        .header("Content-Type", "application/json")
        .body(
            json!({
                "values": {"pair": [{"id": one}, {"id": two}, {"token": token(&third)}]},
                "unchecked": true,
                "fail": true,
            })
            .to_string(),
        )
        .with_cookies_from(&third)
        .await
        .assert_status(500);

    assert_eq!(files_of(app, "pair").await, before);
}

#[laravel::test]
async fn a_save_outside_a_transaction_is_still_all_or_nothing() {
    let setup = setup().await;
    let app = &setup.app;
    let first = upload(app, "docs", png("One.png"), None).await;
    let second = upload(app, "docs", png("Two.png"), Some(&first)).await;
    let saved = save(
        app,
        "docs",
        json!([{"token": token(&first)}, {"token": token(&second)}]),
        &second,
    )
    .await;
    saved.assert_ok();
    let [_, two] = ids(&saved)[..] else {
        panic!("two media")
    };
    let before = files_of(app, "docs").await;
    let pdf = Attachment::from_data(b"%PDF-1.4\n%synthetic\n".to_vec(), "Manual.pdf");
    let third = upload(app, "docs", pdf, Some(&saved)).await;
    json_call(app.post("/save/docs"))
        .header("Content-Type", "application/json")
        .body(
            json!({
                "values": {"docs": [{"id": two}, {"token": token(&third)}]},
                "unchecked": true,
                "bare": true,
            })
            .to_string(),
        )
        .with_cookies_from(&third)
        .await
        .assert_status(422)
        .assert_exact_json(json!({
            "message": UPLOAD_TYPE_MESSAGE,
            "errors": {"docs.1": [UPLOAD_TYPE_MESSAGE]},
        }));

    assert_eq!(files_of(app, "docs").await, before);

    // The same save outside a transaction, with an accepted file, commits and cleans up.
    let fourth = upload(app, "docs", png("Three.png"), Some(&third)).await;
    let committed = json_call(app.post("/save/docs"))
        .header("Content-Type", "application/json")
        .body(
            json!({
                "values": {"docs": [{"token": token(&fourth)}, {"id": two}]},
                "bare": true,
            })
            .to_string(),
        )
        .with_cookies_from(&fourth)
        .await;
    committed.assert_ok();
    let order = ids(&committed);
    assert_eq!(order.len(), 2);
    assert_eq!(order[1], two, "the user's order");
    let after = files_of(app, "docs").await;
    assert!(after.iter().all(|(_, _, exists)| *exists));
    let (one_id, one_path, _) = before.iter().find(|(id, _, _)| *id != two).unwrap();
    assert!(after.iter().all(|(id, _, _)| id != one_id));
    let gone = app
        .scope(async || !media_exists(one_path, "public").await)
        .await;
    assert!(gone, "detached file removed");
}

#[laravel::test]
async fn a_save_that_rolls_back_keeps_the_files_of_the_media_it_detached() {
    let setup = setup().await;
    let app = &setup.app;
    let first = upload(app, "photos", png("Sunset.png"), None).await;
    let second = upload(app, "photos", png("Beach.png"), Some(&first)).await;
    let saved = save(
        app,
        "photos",
        json!([{"token": token(&first)}, {"token": token(&second)}]),
        &second,
    )
    .await;
    saved.assert_ok();
    let [sunset, beach] = ids(&saved)[..] else {
        panic!("two media")
    };

    json_call(app.post("/save/photos"))
        .header("Content-Type", "application/json")
        .body(json!({"values": {"photos": [{"id": beach}]}, "fail": true}).to_string())
        .with_cookies_from(&saved)
        .await
        .assert_status(500);

    let sunset_path = app
        .scope(async || {
            let library = laravel::resolve::<MediaLibrary>().await?;
            Ok::<_, laravel::Error>(library.find(sunset).await?.original_path)
        })
        .await
        .unwrap();
    app.scope(async || {
        let library = laravel::resolve::<MediaLibrary>().await?;
        let stored = library.get_media(&owner(), "photos").await?;
        let mut kept: Vec<i64> = stored.iter().map(|media| media.id).collect();
        kept.sort_unstable();
        assert_eq!(kept, [sunset, beach], "the rows come back");
        for media in &stored {
            assert!(
                media_exists(&media.original_path, &media.disk).await,
                "{} keeps its file",
                media.file_name
            );
        }
        Ok::<_, laravel::Error>(())
    })
    .await
    .unwrap();

    let saved = save(app, "photos", json!([{"id": beach}]), &saved).await;
    saved.assert_ok();
    assert_eq!(ids(&saved), [beach]);
    app.scope(async || {
        let library = laravel::resolve::<MediaLibrary>().await?;
        assert_eq!(library.get_media(&owner(), "photos").await?.len(), 1);
        assert!(
            !media_exists(&sunset_path, "public").await,
            "a committed save removes the detached file"
        );
        Ok::<_, laravel::Error>(())
    })
    .await
    .unwrap();
}

type BoxFuture<'a, T> = std::pin::Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Seller disks of an application: the library's disk `media` is written to the seller's own
/// place (here a folder of one storage) under a name the row keeps. Every other name, the
/// disk of the temporary uploads among them, is a disk of the configuration.
struct SellerDisks {
    current: std::sync::Arc<std::sync::Mutex<&'static str>>,
}

impl spatie_medialibrary::DiskProvider for SellerDisks {
    fn pin<'a>(&'a self, name: &'a str) -> BoxFuture<'a, spatie_medialibrary::Result<String>> {
        let pinned = match name {
            "media" => (*self.current.lock().unwrap()).to_owned(),
            other => other.to_owned(),
        };
        Box::pin(async move { Ok(pinned) })
    }

    fn resolve<'a>(
        &'a self,
        name: &'a str,
    ) -> BoxFuture<'a, spatie_medialibrary::Result<ResolvedDisk>> {
        Box::pin(async move {
            Ok(if name.starts_with("seller-") {
                ResolvedDisk::with_prefix(laravel::storage::disk("public")?, name)
            } else {
                ResolvedDisk::new(laravel::storage::disk(name)?)
            })
        })
    }
}

#[laravel::test]
async fn a_disk_provider_keeps_each_sellers_files_on_its_own_disk() {
    let current = std::sync::Arc::new(std::sync::Mutex::new("seller-7"));
    let mut library = library();
    library.config.disk = "media".into();
    library.disk_provider(SellerDisks {
        current: current.clone(),
    });
    let setup = setup_with(library).await;
    let (app, uploads) = (&setup.app, &setup.uploads);

    let first = upload(app, "photos", png("Sunset.png"), None).await;
    let saved = save(app, "photos", json!([{"token": token(&first)}]), &first).await;
    saved.assert_ok();
    let sunset = ids(&saved)[0];
    assert_eq!(temporary_files(app, uploads).await, 0, "the upload is gone");

    // The disk changes for new files only: the first file stays readable where it is.
    *current.lock().unwrap() = "seller-7-b";
    let second = upload(app, "photos", png("Beach.png"), Some(&saved)).await;
    let saved = save(
        app,
        "photos",
        json!([{"id": sunset}, {"token": token(&second)}]),
        &second,
    )
    .await;
    saved.assert_ok();
    let beach = ids(&saved)[1];

    let (sunset_path, beach_path) = app
        .scope(async || {
            let library = laravel::resolve::<MediaLibrary>().await?;
            let (sunset, beach) = (library.find(sunset).await?, library.find(beach).await?);
            assert_eq!(
                (sunset.disk.as_str(), beach.disk.as_str()),
                ("seller-7", "seller-7-b")
            );
            Ok::<_, laravel::Error>((sunset.original_path, beach.original_path))
        })
        .await
        .unwrap();
    app.scope(async || {
        let library = laravel::resolve::<MediaLibrary>().await?;
        assert!(media_exists(&format!("seller-7/{sunset_path}"), "public").await);
        assert!(media_exists(&format!("seller-7-b/{beach_path}"), "public").await);
        let owner = owner();
        let shown = field(&library, &owner, "photos").existing().await?;
        let shown = serde_json::to_string(&shown).unwrap();
        assert!(
            shown.contains(&format!("/seller-7/{sunset_path}")),
            "{shown}"
        );
        assert!(
            shown.contains(&format!("/seller-7-b/{beach_path}")),
            "{shown}"
        );
        Ok::<_, laravel::Error>(())
    })
    .await
    .unwrap();

    // Detaching removes the file from the disk it was written to.
    save(app, "photos", json!([{"id": beach}]), &saved)
        .await
        .assert_ok();
    app.scope(async || {
        assert!(!media_exists(&format!("seller-7/{sunset_path}"), "public").await);
        assert!(media_exists(&format!("seller-7-b/{beach_path}"), "public").await);
    })
    .await;
}

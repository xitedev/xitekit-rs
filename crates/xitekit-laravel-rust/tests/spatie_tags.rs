//! `spatie::tags` against spatie-laravel-tags, on SQLite.

use laravel::Application;
use laravel::testing::MakesConsoleRequests;
use serde_json::{Map, Value, json};
use spatie_tags::{Tag, Taggable, Tags};
use tempfile::TempDir;
use xitekit_core::Field;
use xitekit_laravel_rust::spatie::tags::TagsField;

laravel::db::migrations!(fn migrations = "tests/spatie_tags_migrations");

const POST: &str = "App\\Models\\Post";

async fn run(body: impl AsyncFnOnce() -> laravel::Result<()>) {
    let directory = TempDir::new().unwrap();
    let url = format!(
        "sqlite://{}?mode=rwc",
        directory.path().join("app.sqlite").display()
    );
    let app = Application::configure()
        .for_testing(directory.path())
        .with_env("DB_CONNECTION", "sqlite")
        .with_env("DATABASE_URL", url)
        .with_migrations(migrations())
        .create();
    app.command("migrate --no-interaction")
        .await
        .assert_successful();
    app.scope(body).await.unwrap();
}

fn values(value: Value) -> Map<String, Value> {
    json!({ "topics": value }).as_object().unwrap().clone()
}

async fn names(taggable: &Taggable<'_>, tag_type: Option<&str>) -> laravel::Result<Vec<Value>> {
    Ok(taggable
        .tags_with_type(tag_type)
        .get()
        .await?
        .into_iter()
        .map(|tag: Tag| tag.name.0)
        .collect())
}

#[laravel::test]
async fn shows_the_namespace_names_in_the_locale_and_suggests_existing_tags() {
    run(async || {
        let en = Tags::new("en")?;
        let rust = en
            .create(json!({"en": "Rust", "uk": "Раст"}), Some("topics"))
            .await?;
        let web = en.create(json!({"en": "Web"}), Some("topics")).await?;
        let dutch = en.create(json!({"nl": "Alleen"}), Some("topics")).await?;
        let other = en.create(json!({"en": "Sale"}), None).await?;
        en.create(json!({"en": "Unused"}), Some("topics")).await?;
        let post = Taggable::new(POST, 1);
        post.attach(&[rust.id, web.id, dutch.id, other.id]).await?;

        let topics = TagsField::new(&en).of_type("topics");
        assert_eq!(topics.value(&post).await?, json!(["Rust", "Web"]));
        assert_eq!(topics.suggestions(10).await?, ["Rust", "Web", "Unused"]);
        assert_eq!(topics.suggestions(1).await?, ["Rust"]);
        assert_eq!(TagsField::new(&en).value(&post).await?, json!(["Sale"]));

        let uk = Tags::new("uk")?;
        assert_eq!(
            TagsField::new(&uk).of_type("topics").value(&post).await?,
            json!(["Раст"])
        );
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn a_save_replaces_the_namespace_and_keeps_what_the_form_did_not_show() {
    run(async || {
        let en = Tags::new("en")?;
        let rust = en
            .create(json!({"en": "Rust tips"}), Some("topics"))
            .await?;
        let old = en.create(json!({"en": "Old"}), Some("topics")).await?;
        let dutch = en.create(json!({"nl": "Alleen"}), Some("topics")).await?;
        let other = en.create(json!({"en": "Sale"}), None).await?;
        let post = Taggable::new(POST, 1);
        post.attach(&[rust.id, old.id, dutch.id, other.id]).await?;

        let topics = TagsField::new(&en).of_type("topics");
        topics
            .save(
                &Field::tags("topics"),
                &values(json!([" rust-tips ", "New", "", "New"])),
                &post,
            )
            .await?;

        assert_eq!(
            names(&post, Some("topics")).await?,
            [
                json!({"en": "Rust tips"}),
                json!({"nl": "Alleen"}),
                json!({"en": "New"})
            ]
        );
        assert_eq!(names(&post, None).await?, [json!({"en": "Sale"})]);
        assert!(en.find("Old", Some("topics")).await?.is_some());
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn a_refused_value_writes_nothing() {
    run(async || {
        let en = Tags::new("en")?;
        let rust = en.create(json!({"en": "Rust"}), Some("topics")).await?;
        let post = Taggable::new(POST, 1);
        post.attach(&[rust.id]).await?;
        let topics = TagsField::new(&en).of_type("topics");

        let closed = Field::tags("topics")
            .suggestions(["Rust"])
            .only_suggestions();
        let error = topics
            .save(&closed, &values(json!(["Rust", "Go"])), &post)
            .await
            .unwrap_err();
        assert_eq!(error.status(), 422);
        let error = topics
            .save(&Field::tags("topics"), &values(json!("Rust")), &post)
            .await
            .unwrap_err();
        assert_eq!(error.status(), 422);

        assert_eq!(names(&post, Some("topics")).await?, [json!({"en": "Rust"})]);
        assert!(en.find("Go", Some("topics")).await?.is_none());
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn absent_readonly_or_hidden_fields_leave_the_tags() {
    run(async || {
        let en = Tags::new("en")?;
        let rust = en.create(json!({"en": "Rust"}), Some("topics")).await?;
        let post = Taggable::new(POST, 1);
        post.attach(&[rust.id]).await?;
        let topics = TagsField::new(&en).of_type("topics");
        let field = Field::tags("topics");

        topics.save(&field, &Map::new(), &post).await?;
        for gated in [
            field.clone().readonly_unless(false),
            field.clone().disabled_unless(false),
            field.clone().visible_if(false),
            field.clone().can("posts.tag"),
        ] {
            topics.save(&gated, &values(json!([])), &post).await?;
        }
        assert_eq!(names(&post, Some("topics")).await?, [json!({"en": "Rust"})]);

        topics.save(&field, &values(Value::Null), &post).await?;
        assert!(names(&post, Some("topics")).await?.is_empty());
        Ok(())
    })
    .await;
}

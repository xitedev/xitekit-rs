//! `spatie::tags` against spatie-laravel-tags, on SQLite.

use laravel::Application;
use laravel::testing::MakesConsoleRequests;
use serde_json::{Map, Value, json};
use spatie_tags::{Tag, Taggable, Tags};
use tempfile::TempDir;
use xitekit_core::Field;
use xitekit_laravel_rust::spatie::tags::{TagScope, TagsField};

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
        assert!(topics.suggestions(TagScope::None, 10).await?.is_empty());
        assert_eq!(
            topics.suggestions(TagScope::Namespace, 10).await?,
            ["Rust", "Web", "Unused"]
        );
        assert_eq!(topics.suggestions(TagScope::Namespace, 1).await?, ["Rust"]);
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

#[laravel::test]
async fn saving_the_shown_value_changes_nothing() {
    run(async || {
        let en = Tags::new("en")?;
        let mut ids = Vec::new();
        for name in ["Rust tips", "rust-tips", "Dup", "Dup", " Padded ", "Web"] {
            ids.push(en.create(json!({ "en": name }), Some("topics")).await?.id);
        }
        let post = Taggable::new(POST, 1);
        post.attach(&ids).await?;
        let before = names(&post, Some("topics")).await?;

        let topics = TagsField::new(&en).of_type("topics");
        let shown = topics.value(&post).await?;
        assert_eq!(shown, json!(["Rust tips", "rust-tips", "Dup", "Web"]));
        topics
            .save(&Field::tags("topics"), &values(shown), &post)
            .await?;
        assert_eq!(names(&post, Some("topics")).await?, before);

        topics
            .save(&Field::tags("topics"), &values(json!(["Dup"])), &post)
            .await?;
        assert_eq!(
            names(&post, Some("topics")).await?,
            [
                json!({"en": "Dup"}),
                json!({"en": "Dup"}),
                json!({"en": " Padded "})
            ]
        );
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn a_closed_field_accepts_attached_names_beyond_the_suggestions() {
    run(async || {
        let en = Tags::new("en")?;
        let rust = en.create(json!({"en": "Rust"}), Some("topics")).await?;
        let web = en.create(json!({"en": "Web"}), Some("topics")).await?;
        en.create(json!({"en": "Go"}), Some("topics")).await?;
        let post = Taggable::new(POST, 1);
        post.attach(&[web.id]).await?;
        let topics = TagsField::new(&en).of_type("topics");

        let suggestions = topics.suggestions(TagScope::Namespace, 1).await?;
        assert_eq!(suggestions, ["Rust"]);
        let closed = Field::tags("topics")
            .suggestions(suggestions)
            .only_suggestions();
        topics
            .save(&closed, &values(json!(["Web", "Rust"])), &post)
            .await?;
        let attached: Vec<i64> = post
            .tags_with_type(Some("topics"))
            .get()
            .await?
            .iter()
            .map(|tag: &Tag| tag.id)
            .collect();
        assert_eq!(attached, [rust.id, web.id]);
        assert!(
            topics
                .save(&closed, &values(json!(["Go"])), &post)
                .await
                .is_err()
        );
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn the_untyped_namespace_leaves_typed_tags_alone() {
    run(async || {
        let en = Tags::new("en")?;
        let typed = en.create(json!({"en": "Rust"}), Some("topics")).await?;
        let post = Taggable::new(POST, 1);
        post.attach(&[typed.id]).await?;

        TagsField::new(&en)
            .save(&Field::tags("topics"), &values(json!(["Rust"])), &post)
            .await?;
        assert_eq!(names(&post, Some("topics")).await?, [json!({"en": "Rust"})]);
        assert_eq!(names(&post, None).await?, [json!({"en": "Rust"})]);
        assert_ne!(en.find("Rust", None).await?.unwrap().id, typed.id);
        Ok(())
    })
    .await;
}

/// The posts of one team: post 1 is team 1's, post 2 team 2's.
struct TeamPosts {
    team: i64,
}

impl xitekit_core::Scope for TeamPosts {
    type Record = Taggable<'static>;
    type Error = laravel::Error;

    async fn reach(&self, key: &xitekit_core::Key) -> laravel::Result<Option<Taggable<'static>>> {
        Ok(match key {
            xitekit_core::Key::Int(id) if id.get() == self.team => {
                Some(Taggable::new(POST, id.get()))
            }
            _ => None,
        })
    }
}

#[laravel::test]
async fn suggestions_offer_only_what_the_scope_lets_the_actor_see() {
    run(async || {
        let en = Tags::new("en")?;
        let rust = en.create(json!({"en": "Rust"}), Some("topics")).await?;
        let secret = en
            .create(json!({"en": "Bravo secret client"}), Some("topics"))
            .await?;
        Taggable::new(POST, 1).attach(&[rust.id]).await?;
        Taggable::new(POST, 2).attach(&[secret.id]).await?;
        let topics = TagsField::new(&en).of_type("topics");

        // Team 1 asks for its own post and for team 2's: only its own is reached.
        let scope = TeamPosts { team: 1 };
        let keys = [xitekit_core::Key::from(1), xitekit_core::Key::from(2)];
        let mine = xitekit_laravel_rust::reach_present(&scope, &keys).await?;
        assert_eq!(mine.len(), 1);
        let offered = topics.suggestions(TagScope::AttachedTo(&mine), 10).await?;
        assert_eq!(offered, ["Rust"]);
        assert!(
            topics
                .suggestions(TagScope::default(), 10)
                .await?
                .is_empty()
        );
        Ok(())
    })
    .await;
}

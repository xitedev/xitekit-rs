//! `spatie::translatable` against spatie-laravel-translatable, on SQLite.

use laravel::Application;
use laravel::db::Json;
use laravel::event;
use laravel::model::model;
use laravel::testing::MakesConsoleRequests;
use serde_json::{Value, json};
use spatie_translatable::{
    Error, HasTranslations, Translatable, TranslationHasBeenSetEvent, Translations,
};
use tempfile::TempDir;
use xitekit_core::{Field, SentTranslations, sent_translations};
use xitekit_laravel_rust::spatie::translatable::{apply_translations, translation_value};

laravel::db::migrations!(fn migrations = "tests/spatie_translatable_migrations");

/// A row with one translatable column.
#[model]
pub struct NewsItem {
    /// Primary key.
    pub id: i64,
    /// Translations keyed by locale.
    pub name: Json<Value>,
}

impl HasTranslations for NewsItem {
    const TRANSLATABLE: &'static [&'static str] = &["name"];

    fn translation_attribute(&self, column: &str) -> Option<&Value> {
        (column == "name").then_some(&self.name.0)
    }

    fn translation_attribute_mut(
        &mut self,
        column: &str,
    ) -> spatie_translatable::Result<&mut Value> {
        match column {
            "name" => Ok(&mut self.name.0),
            _ => Err(Error::UnknownColumn(column.into())),
        }
    }
}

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

fn field() -> Field {
    Field::text("name").translatable(["en", "uk"])
}

fn sent(value: Value) -> SentTranslations {
    let values = json!({ "name": value });
    sent_translations(&field(), values.as_object().unwrap()).unwrap()
}

#[laravel::test]
async fn shows_only_the_fields_locales_without_fallback() {
    run(async || {
        let mut item = NewsItem::create()
            .name(Json(json!({"en": "Hello", "de": "Hallo", "uk": 5})))
            .await?;
        let settings = Translatable::default();
        let translations = Translations::new(&mut item, &settings);
        assert_eq!(
            translation_value(&translations, "name", &["en", "uk"])?,
            json!({"en": "Hello"})
        );
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn a_save_sets_removes_and_keeps_locales() {
    run(async || {
        let mut item = NewsItem::create()
            .name(Json(json!({"en": "Hello", "uk": "Привіт", "de": "Hallo"})))
            .await?;
        let settings = Translatable::default();
        let mut draft = item.clone();
        apply_translations(
            &mut Translations::new(&mut draft, &settings),
            "name",
            &sent(json!({"en": "Hi", "uk": null})),
        )
        .await?;
        item.update().name(draft.name).await?;

        let mut stored = NewsItem::find_or_fail(item.id).await?;
        assert_eq!(stored.name.0, json!({"en": "Hi", "de": "Hallo"}));

        apply_translations(
            &mut Translations::new(&mut stored, &settings),
            "name",
            &sent(json!({"en": ""})),
        )
        .await?;
        assert_eq!(stored.name.0, json!({"de": "Hallo"}));

        let before = stored.name.0.clone();
        apply_translations(
            &mut Translations::new(&mut stored, &settings),
            "name",
            &SentTranslations::Untouched,
        )
        .await?;
        assert_eq!(stored.name.0, before);
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn null_clears_every_locale_of_the_field() {
    run(async || {
        let mut item = NewsItem::create()
            .name(Json(json!({"en": "Hello", "uk": "Привіт", "de": "Hallo"})))
            .await?;
        let settings = Translatable::default();
        apply_translations(
            &mut Translations::new(&mut item, &settings),
            "name",
            &sent(Value::Null),
        )
        .await?;
        assert_eq!(item.name.0, json!({"de": "Hallo"}));
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn removals_run_first_so_events_carry_the_true_old_value() {
    run(async || {
        let mut item = NewsItem::create()
            .name(Json(json!({"en": "Hello", "uk": "Привіт"})))
            .await?;
        let events = event::fake().only::<TranslationHasBeenSetEvent>();
        let settings = Translatable::default();
        apply_translations(
            &mut Translations::new(&mut item, &settings),
            "name",
            &sent(json!({"en": "Hi", "uk": null})),
        )
        .await?;
        assert_eq!(item.name.0, json!({"en": "Hi"}));
        events
            .assert_dispatched_where::<TranslationHasBeenSetEvent>(|event| {
                event.locale == "en"
                    && event.old_value == json!("Hello")
                    && event.new_value == json!("Hi")
            })
            .assert_not_dispatched_where::<TranslationHasBeenSetEvent>(|event| {
                event.new_value == json!("Hi") && event.old_value != json!("Hello")
            });
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn an_attribute_that_is_not_translatable_is_an_error() {
    run(async || {
        let mut item = NewsItem::create().name(Json(json!({}))).await?;
        let settings = Translatable::default();
        let translations = Translations::new(&mut item, &settings);
        assert!(translation_value(&translations, "body", &["en"]).is_err());
        Ok(())
    })
    .await;
}

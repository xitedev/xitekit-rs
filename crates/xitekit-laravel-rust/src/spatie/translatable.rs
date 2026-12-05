//! Translatable fields (`Field::translatable`) backed by [`spatie_translatable`]: the JSON
//! `{locale: text}` columns of the PHP package, read and written through spatie's
//! [`Translations`].
//!
//! Show a value with [`translation_value`]; on save, read it with
//! [`xitekit_core::sent_translations`] (one `422` with the other values) and write it with
//! [`apply_translations`] before saving the model:
//!
//! ```no_run
//! # async fn save<M: spatie_translatable::HasTranslations>(
//! #     item: &mut M,
//! #     settings: &spatie_translatable::Translatable,
//! #     form: &xitekit_core::Form,
//! #     values: &serde_json::Map<String, serde_json::Value>,
//! # ) -> laravel::Result<()> {
//! use spatie_translatable::Translations;
//! use xitekit_core::sent_translations;
//! use xitekit_laravel_rust::spatie::translatable::apply_translations;
//!
//! let field = form.fields.iter().find(|field| field.name == "title").unwrap();
//! let sent = sent_translations(field, values).map_err(|error| xitekit_laravel_rust::invalid(&error))?;
//! apply_translations(&mut Translations::new(item, settings), "title", &sent).await?;
//! // Then save the model's JSON column as usual.
//! # Ok(()) }
//! ```
//!
//! The spatie crate turns on laravel-rust's `database` feature without a driver, so the
//! application enables one of laravel-rust's `database-*` features.

use serde_json::{Map, Value};
use spatie_translatable::{HasTranslations, Translations};
use xitekit_core::SentTranslations;

/// The stored translations of `key` in `locales`, as a translatable field's value
/// (`{locale: text}`), without fallbacks: a locale without a translation is left out, so the
/// form shows it empty. Non-text entries are left out too, so a save that sends that locale
/// empty removes them.
///
/// # Errors
///
/// Spatie's error for an attribute the model does not declare translatable, or a malformed map.
pub fn translation_value<M: HasTranslations>(
    translations: &Translations<'_, M>,
    key: &str,
    locales: &[&str],
) -> spatie_translatable::Result<Value> {
    let stored = translations.get_translations(key, Some(locales))?;
    Ok(Value::Object(
        stored
            .into_iter()
            .filter(|(_, text)| text.is_string())
            .collect::<Map<String, Value>>(),
    ))
}

/// Write a read value into the model: each locale sent as `null` or empty text loses its
/// translation (`forget_translation`, only when one is stored), then each locale with text gets
/// it (`set_translation`); locales the value leaves out keep theirs.
/// [`SentTranslations::Untouched`] writes nothing. Save the model afterwards.
///
/// Empty text is a removal even when spatie's `allow_empty_string_for_translation` is on.
/// Removals run first because spatie's `forget_translation` rewrites the remaining locales
/// (with their events, as in PHP); setting afterwards gives each set's event the true old value.
///
/// # Errors
///
/// Spatie's errors (an attribute the model does not declare translatable, a failing listener).
pub async fn apply_translations<M: HasTranslations>(
    translations: &mut Translations<'_, M>,
    key: &str,
    sent: &SentTranslations,
) -> spatie_translatable::Result<()> {
    let SentTranslations::Locales(locales) = sent else {
        return Ok(());
    };
    for (locale, _) in locales
        .iter()
        .filter(|(_, text)| is_removal(text.as_deref()))
    {
        if translations.has_translation(key, Some(locale))? {
            translations.forget_translation(key, locale).await?;
        }
    }
    for (locale, text) in locales {
        if let Some(text) = text.as_deref().filter(|text| !text.is_empty()) {
            translations.set_translation(key, locale, text).await?;
        }
    }
    Ok(())
}

fn is_removal(text: Option<&str>) -> bool {
    text.is_none_or(str::is_empty)
}

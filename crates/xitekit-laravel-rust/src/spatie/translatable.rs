//! Translatable fields (`Field::translatable`, D71) backed by [`spatie_translatable`]: the JSON
//! `{locale: value}` columns of the PHP package, read and written through spatie's
//! [`Translations`]. Every type D71 translates works: text, lists (`tags`, `text_list`),
//! `key_value` objects and option values are stored as the locale's JSON value.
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
use xitekit_core::{Field, SentTranslations, is_empty_translation, translations_value};

/// The stored translations of `key` as `field`'s value (D71): every locale the field lists, with
/// its stored translation when that is a valid value of the field type, else the type's empty
/// value. No fallback locale is applied, so an untranslated locale shows empty and a save does
/// not copy the fallback into it. A stored entry that is not a valid value shows empty, so a
/// save that sends it empty removes it.
///
/// # Errors
///
/// Spatie's error for an attribute the model does not declare translatable, or a malformed map.
pub fn translation_value<M: HasTranslations>(
    translations: &Translations<'_, M>,
    key: &str,
    field: &Field,
) -> spatie_translatable::Result<Value> {
    let stored: Map<String, Value> = translations
        .get_translations(key, None)?
        .into_iter()
        .collect();
    Ok(translations_value(field, &stored))
}

/// Write a read value into the model: each locale sent empty (`""`, `[]`, `{}` or `null`) loses
/// its translation (`forget_translation`, only when one is stored), then each other locale gets
/// its value (`set_translation`); locales the value leaves out keep theirs.
/// [`SentTranslations::Untouched`] writes nothing. Save the model afterwards.
///
/// An empty value is a removal even when spatie's `allow_empty_string_for_translation` is on.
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
        .filter(|(_, value)| is_empty_translation(value))
    {
        if translations.has_translation(key, Some(locale))? {
            translations.forget_translation(key, locale).await?;
        }
    }
    for (locale, value) in locales {
        if !is_empty_translation(value) {
            translations
                .set_translation(key, locale, value.clone())
                .await?;
        }
    }
    Ok(())
}

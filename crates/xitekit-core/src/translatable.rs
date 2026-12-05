//! The saved value of a translatable field (`field.translatable`): `{locale: text}`, errors under
//! `name.locale` (`validation-error.schema.json`).

use std::collections::BTreeMap;

use crate::{Field, ValidationError};

/// The value is not an object of translations.
pub const TRANSLATIONS_VALUE_MESSAGE: &str = "The value must be an object of translations.";
/// The value names a locale the field does not list.
pub const TRANSLATIONS_LOCALE_MESSAGE: &str = "The value names a locale this field does not have.";
/// A translation is not text.
pub const TRANSLATION_TEXT_MESSAGE: &str = "The translation must be text.";
/// A translation holds control characters other than tab and line breaks.
pub const TRANSLATION_CONTROL_MESSAGE: &str = "Must not hold control characters.";

/// What a translatable field's saved value asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SentTranslations {
    /// Leave the stored translations as they are: the field is absent from the values, not
    /// translatable, or `readonly`, `disabled` or not sent to the actor.
    ///
    /// The reader checks shape only: `required`, trimming and length limits are the
    /// application's rules, applied to the text before it is stored.
    Untouched,
    /// The locales the value names, each with its text; `None` (a `null`) or an empty text
    /// removes that locale's translation. Locales the value leaves out keep theirs; `null` for
    /// the whole value names every locale of the field with `None`.
    Locales(BTreeMap<String, Option<String>>),
}

/// Read the value of the translatable `field` from saved `values`.
///
/// # Errors
///
/// A `422` under `name` for a value that is not an object (or `null`) or that names a locale the
/// field does not list, and under `name.locale` for a translation that is neither text nor
/// `null` or holds control characters other than tab and line breaks.
///
/// ```
/// use serde_json::json;
/// use xitekit_core::{Field, SentTranslations, sent_translations};
///
/// let field = Field::text("title").translatable(["en", "uk"]);
/// let values = json!({"title": {"en": "Hello", "uk": null}});
/// let SentTranslations::Locales(sent) =
///     sent_translations(&field, values.as_object().unwrap()).unwrap()
/// else {
///     unreachable!()
/// };
/// assert_eq!(sent["en"].as_deref(), Some("Hello"));
/// assert_eq!(sent["uk"], None);
/// ```
pub fn sent_translations(
    field: &Field,
    values: &serde_json::Map<String, serde_json::Value>,
) -> Result<SentTranslations, ValidationError> {
    let name = field.name.as_str();
    let (Some(sent), Some(Some(locales))) = (values.get(name), field.translatable.as_ref()) else {
        return Ok(SentTranslations::Untouched);
    };
    if field.readonly == Some(true)
        || field.disabled == Some(true)
        || !field.is_visible()
        || field.visible == Some(false)
    {
        return Ok(SentTranslations::Untouched);
    }
    let object = match sent {
        serde_json::Value::Null => {
            return Ok(SentTranslations::Locales(
                locales
                    .iter()
                    .map(|locale| (locale.clone(), None))
                    .collect(),
            ));
        }
        serde_json::Value::Object(object) => object,
        _ => return Err(crate::validation_error(name, TRANSLATIONS_VALUE_MESSAGE)),
    };
    if object.keys().any(|locale| !locales.contains(locale)) {
        return Err(crate::validation_error(name, TRANSLATIONS_LOCALE_MESSAGE));
    }
    let mut error = ValidationError::new();
    let mut sent = BTreeMap::new();
    for (locale, text) in object {
        match text {
            serde_json::Value::Null => {
                sent.insert(locale.clone(), None);
            }
            serde_json::Value::String(text) if has_control(text) => {
                error = error.error(format!("{name}.{locale}"), TRANSLATION_CONTROL_MESSAGE);
            }
            serde_json::Value::String(text) => {
                sent.insert(locale.clone(), Some(text.clone()));
            }
            _ => error = error.error(format!("{name}.{locale}"), TRANSLATION_TEXT_MESSAGE),
        }
    }
    if error.is_empty() {
        Ok(SentTranslations::Locales(sent))
    } else {
        Err(error.message(TRANSLATION_TEXT_MESSAGE))
    }
}

fn has_control(text: &str) -> bool {
    text.chars()
        .any(|character| character.is_control() && !matches!(character, '\t' | '\n' | '\r'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(field: &Field, value: serde_json::Value) -> Result<SentTranslations, ValidationError> {
        let values = json!({ "title": value });
        sent_translations(field, values.as_object().unwrap())
    }

    fn errors(error: ValidationError) -> serde_json::Value {
        serde_json::to_value(error).unwrap()["errors"].clone()
    }

    #[test]
    fn reads_listed_locales_and_leaves_the_others_out() {
        let field = Field::text("title").translatable(["en", "uk"]);
        let SentTranslations::Locales(sent) = read(&field, json!({"uk": "Привіт"})).unwrap()
        else {
            panic!("locales")
        };
        assert_eq!(sent.len(), 1);
        assert_eq!(sent["uk"].as_deref(), Some("Привіт"));
        let SentTranslations::Locales(sent) = read(&field, json!(null)).unwrap() else {
            panic!("locales")
        };
        assert_eq!(sent.keys().collect::<Vec<_>>(), ["en", "uk"]);
        assert!(sent.values().all(Option::is_none));
    }

    #[test]
    fn refuses_shapes_unknown_locales_and_control_characters() {
        let field = Field::text("title").translatable(["en", "uk"]);
        assert_eq!(
            errors(read(&field, json!("Hello")).unwrap_err()),
            json!({"title": [TRANSLATIONS_VALUE_MESSAGE]})
        );
        assert_eq!(
            errors(read(&field, json!({"de": "Hallo"})).unwrap_err()),
            json!({"title": [TRANSLATIONS_LOCALE_MESSAGE]})
        );
        assert_eq!(
            errors(read(&field, json!({"en": 5, "uk": "a\u{0}b"})).unwrap_err()),
            json!({"title.en": [TRANSLATION_TEXT_MESSAGE], "title.uk": [TRANSLATION_CONTROL_MESSAGE]})
        );
        assert!(matches!(
            read(&field, json!({"en": "line\nbreak\tand tab"})),
            Ok(SentTranslations::Locales(_))
        ));
    }

    #[test]
    fn untouched_when_absent_readonly_or_not_translatable() {
        let values = serde_json::Map::new();
        let field = Field::text("title").translatable(["en"]);
        assert_eq!(
            sent_translations(&field, &values).unwrap(),
            SentTranslations::Untouched
        );
        assert_eq!(
            read(&field.clone().readonly_unless(false), json!({"en": "x"})).unwrap(),
            SentTranslations::Untouched
        );
        assert_eq!(
            read(&Field::text("title"), json!({"en": "x"})).unwrap(),
            SentTranslations::Untouched
        );
    }

    #[test]
    fn untouched_when_disabled_hidden_or_not_allowed() {
        let field = Field::text("title").translatable(["en"]);
        let sent = json!({"en": "x"});
        let mut invisible = field.clone();
        invisible.visible = Some(false);
        for gated in [
            field.clone().disabled_unless(false),
            field.clone().visible_if(false),
            field.clone().can("posts.translate"),
            invisible,
        ] {
            assert_eq!(
                read(&gated, sent.clone()).unwrap(),
                SentTranslations::Untouched
            );
        }
    }

    #[test]
    fn keeps_empty_text_and_reads_an_empty_object() {
        let field = Field::text("title").translatable(["en", "uk"]);
        let SentTranslations::Locales(sent) = read(&field, json!({"en": ""})).unwrap() else {
            panic!("locales")
        };
        assert_eq!(sent["en"].as_deref(), Some(""));
        assert_eq!(
            read(&field, json!({})).unwrap(),
            SentTranslations::Locales(BTreeMap::new())
        );
    }
}

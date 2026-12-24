//! Translatable values (`field.translatable`, D71): `{locale: value}`, each locale holding a value
//! of the field type itself; errors under `name.locale` (`name.locale.index` for list items).

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::field::{FieldType, InputType};
use crate::{Field, ValidationError};

/// The value is not an object of translations.
pub const TRANSLATIONS_VALUE_MESSAGE: &str = "The value must be an object of translations.";
/// A translation of a text type is not text.
pub const TRANSLATION_TEXT_MESSAGE: &str = "The translation must be text.";
/// A translation holds control characters other than tab and line breaks.
pub const TRANSLATION_CONTROL_MESSAGE: &str = "Must not hold control characters.";
/// A `key_value` translation is not an object of texts.
pub const TRANSLATION_PAIRS_MESSAGE: &str = "The translation must be an object of texts.";
/// An option translation is not one of the field's options (or not a list of them).
pub const TRANSLATION_OPTION_MESSAGE: &str = "Is not one of the options.";

/// What a translatable field's saved value asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SentTranslations {
    /// Leave the stored translations as they are: the field is absent from the values, not
    /// translatable, of a type D71 does not translate, or `readonly`, `disabled`, `masked` or
    /// not sent to the actor.
    Untouched,
    /// The listed locales the value names, each with its cleaned value of the field type.
    /// An empty one (`""`, `[]`, `{}` or `null`, see [`is_empty_translation`]) removes that
    /// locale's translation. Listed locales the value leaves out keep theirs, and locales the
    /// field does not list are ignored (D71).
    ///
    /// Reading checks the type's shape and D60 per locale; `required` is the application's
    /// rule, per locale.
    Locales(BTreeMap<String, Value>),
}

/// Whether a translation is the empty value of its type: `""`, `[]`, `{}` or `null`.
#[must_use]
pub fn is_empty_translation(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(pairs) => pairs.is_empty(),
        Value::Bool(_) | Value::Number(_) => false,
    }
}

/// Whether D71 defines translatable values for `field`'s type: `text` (not a password, hidden
/// or number input, no `confirmation`), `textarea`, `rich_text`, `markdown`, `tags`,
/// `text_list`, `select`, `radio`, `checkbox` and `key_value`.
#[must_use]
pub fn translates(field: &Field) -> bool {
    match field.field_type {
        FieldType::Text => {
            !matches!(
                field.input_type,
                Some(InputType::Password | InputType::Hidden | InputType::Number)
            ) && field.confirmation != Some(true)
        }
        FieldType::Textarea
        | FieldType::RichText
        | FieldType::Markdown
        | FieldType::Tags
        | FieldType::TextList
        | FieldType::Select
        | FieldType::Radio
        | FieldType::Checkbox
        | FieldType::KeyValue => true,
        _ => false,
    }
}

/// Read the value of the translatable `field` from saved `values` (D71).
///
/// # Errors
///
/// A `422` under `name` for a value that is not an object. Per locale, under `name.locale`: a
/// text type's translation that is not text (or `null`) or holds control characters other than
/// tab and line breaks, a `key_value` translation that is not an object of texts, an option
/// value that is not one of `options`; for `tags` and `text_list`, D60 per locale with items
/// under `name.locale.index`.
///
/// ```
/// use serde_json::json;
/// use xitekit_core::{Field, SentTranslations, sent_translations};
///
/// let field = Field::tags("keywords").translatable(["en", "uk"]);
/// let values = json!({"keywords": {"en": [" a ", "a", "b"], "uk": [], "de": ["x"]}});
/// let SentTranslations::Locales(sent) =
///     sent_translations(&field, values.as_object().unwrap()).unwrap()
/// else {
///     unreachable!()
/// };
/// assert_eq!(sent["en"], json!(["a", "b"]));
/// assert_eq!(sent["uk"], json!([]));
/// assert!(!sent.contains_key("de"));
/// ```
pub fn sent_translations(
    field: &Field,
    values: &Map<String, Value>,
) -> Result<SentTranslations, ValidationError> {
    let name = field.name.as_str();
    let (Some(sent), Some(Some(locales))) = (values.get(name), field.translatable.as_ref()) else {
        return Ok(SentTranslations::Untouched);
    };
    if field.readonly == Some(true)
        || field.disabled == Some(true)
        || field.masked == Some(true)
        || !field.is_visible()
        || field.visible == Some(false)
        || !translates(field)
    {
        return Ok(SentTranslations::Untouched);
    }
    let Value::Object(object) = sent else {
        return Err(crate::validation_error(
            name,
            crate::lang::text(TRANSLATIONS_VALUE_MESSAGE, &[]),
        ));
    };
    let mut error = ValidationError::new();
    let mut sent = BTreeMap::new();
    for (locale, value) in object.iter().filter(|(locale, _)| locales.contains(locale)) {
        match translation(field, locale, value) {
            Ok(value) => {
                sent.insert(locale.clone(), value);
            }
            Err(locale_error) => {
                for (key, messages) in locale_error.errors {
                    for message in messages {
                        error = error.error(key.clone(), message);
                    }
                }
            }
        }
    }
    if error.is_empty() {
        Ok(SentTranslations::Locales(sent))
    } else {
        let message = error
            .errors
            .values()
            .flatten()
            .next()
            .cloned()
            .unwrap_or_default();
        Err(error.message(message))
    }
}

/// The value to send for the translatable `field` (D71): every listed locale, with its
/// `stored` translation when it has the field type's shape (text; a list, keeping its text
/// items; an object, keeping its text pairs; an option value, or a list of them), else the
/// type's empty value (`""`, `[]`, `{}`, `null`). Only the shape is checked, not the save's
/// rules, so a stored value a rule would now refuse (a removed option, a label outside
/// `suggestions`) is shown as stored instead of blanked and lost on the next save. Locales
/// `stored` has that the field does not list are left out. Not for a `masked` field, which
/// carries its mask string (`Form::problem` refuses an object there).
///
/// ```
/// use serde_json::json;
/// use xitekit_core::{Field, translations_value};
///
/// let field = Field::text("title").translatable(["en", "uk"]);
/// let stored = json!({"en": "Hello", "de": "Hallo"});
/// assert_eq!(
///     translations_value(&field, stored.as_object().unwrap()),
///     json!({"en": "Hello", "uk": ""})
/// );
/// ```
#[must_use]
pub fn translations_value(field: &Field, stored: &Map<String, Value>) -> Value {
    let locales = match &field.translatable {
        Some(Some(locales)) => locales.as_slice(),
        _ => &[],
    };
    Value::Object(
        locales
            .iter()
            .map(|locale| {
                let value = stored
                    .get(locale)
                    .and_then(|value| shown(field, value))
                    .unwrap_or_else(|| field.empty_value());
                (locale.clone(), value)
            })
            .collect(),
    )
}

/// A stored locale value in the field type's shape, for showing.
fn shown(field: &Field, value: &Value) -> Option<Value> {
    let texts = |items: &[Value]| {
        Value::Array(
            items
                .iter()
                .filter(|item| item.is_string())
                .cloned()
                .collect(),
        )
    };
    match (field.field_type, value) {
        (FieldType::Tags | FieldType::TextList, Value::Array(items)) => Some(texts(items)),
        (FieldType::KeyValue, Value::Object(pairs)) => Some(Value::Object(
            pairs
                .iter()
                .filter(|(_, text)| text.is_string())
                .map(|(key, text)| (key.clone(), text.clone()))
                .collect(),
        )),
        (FieldType::Select | FieldType::Radio | FieldType::Checkbox, _) => {
            let list = field.empty_value().is_array();
            match value {
                Value::Array(items) if list => Some(Value::Array(
                    items
                        .iter()
                        .filter(|item| is_scalar(item))
                        .cloned()
                        .collect(),
                )),
                item if !list && is_scalar(item) => Some(item.clone()),
                _ => None,
            }
        }
        (
            FieldType::Text | FieldType::Textarea | FieldType::RichText | FieldType::Markdown,
            Value::String(_),
        ) => Some(value.clone()),
        _ => None,
    }
}

fn is_scalar(value: &Value) -> bool {
    matches!(value, Value::String(_) | Value::Number(_) | Value::Bool(_))
}

/// One locale's value, cleaned for the field type.
fn translation(field: &Field, locale: &str, value: &Value) -> Result<Value, ValidationError> {
    let key = format!("{}.{locale}", field.name);
    let refuse = |message: &str| {
        Err(crate::validation_error(
            key.clone(),
            crate::lang::text(message, &[]),
        ))
    };
    match field.field_type {
        FieldType::Tags | FieldType::TextList => {
            let mut per_locale = field.clone();
            per_locale.name.clone_from(&key);
            let items = per_locale.string_list(Some(value))?;
            Ok(Value::Array(items.into_iter().map(Value::String).collect()))
        }
        FieldType::KeyValue => match value {
            Value::Null => Ok(Value::Object(Map::new())),
            Value::Object(pairs)
                if pairs.iter().all(|(pair_key, pair_value)| {
                    !has_control(pair_key)
                        && pair_value.as_str().is_some_and(|text| !has_control(text))
                }) =>
            {
                Ok(value.clone())
            }
            _ => refuse(TRANSLATION_PAIRS_MESSAGE),
        },
        FieldType::Select | FieldType::Radio | FieldType::Checkbox => {
            let list = field.empty_value().is_array();
            let offered = |item: &Value| {
                field
                    .options
                    .iter()
                    .flatten()
                    .any(|option| option.value == *item)
            };
            match value {
                Value::Null if list => Ok(Value::Array(vec![])),
                Value::Null => Ok(Value::Null),
                Value::Array(items) if list && items.iter().all(offered) => Ok(value.clone()),
                item if !list && offered(item) => Ok(value.clone()),
                _ => refuse(TRANSLATION_OPTION_MESSAGE),
            }
        }
        _ => match value {
            Value::Null => Ok(Value::String(String::new())),
            Value::String(text) if has_control(text) => refuse(TRANSLATION_CONTROL_MESSAGE),
            Value::String(_) => Ok(value.clone()),
            _ => refuse(TRANSLATION_TEXT_MESSAGE),
        },
    }
}

fn has_control(text: &str) -> bool {
    text.chars()
        .any(|character| character.is_control() && !matches!(character, '\t' | '\n' | '\r'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SelectOption;
    use serde_json::json;

    fn read(field: &Field, value: Value) -> Result<SentTranslations, ValidationError> {
        let values = json!({ field.name.clone(): value });
        sent_translations(field, values.as_object().unwrap())
    }

    fn locales(field: &Field, value: Value) -> BTreeMap<String, Value> {
        match read(field, value).unwrap() {
            SentTranslations::Locales(locales) => locales,
            SentTranslations::Untouched => panic!("untouched"),
        }
    }

    fn errors(error: ValidationError) -> Value {
        serde_json::to_value(error).unwrap()["errors"].clone()
    }

    #[test]
    fn reads_listed_locales_and_ignores_the_others() {
        let field = Field::text("title").translatable(["en", "uk"]);
        let sent = locales(&field, json!({"uk": "Привіт", "de": "Hallo", "en": null}));
        assert_eq!(sent.len(), 2);
        assert_eq!(sent["uk"], json!("Привіт"));
        assert_eq!(sent["en"], json!(""));
        assert!(is_empty_translation(&sent["en"]));
        assert_eq!(locales(&field, json!({})), BTreeMap::new());
    }

    #[test]
    fn refuses_non_objects_and_bad_text() {
        let field = Field::text("title").translatable(["en", "uk"]);
        for value in [json!("Hello"), json!(null), json!(["Hello"])] {
            assert_eq!(
                errors(read(&field, value).unwrap_err()),
                json!({"title": [TRANSLATIONS_VALUE_MESSAGE]})
            );
        }
        assert_eq!(
            errors(read(&field, json!({"en": 5, "uk": "a\u{0}b"})).unwrap_err()),
            json!({"title.en": [TRANSLATION_TEXT_MESSAGE], "title.uk": [TRANSLATION_CONTROL_MESSAGE]})
        );
        assert_eq!(
            locales(&field, json!({"en": "line\nbreak\tand tab"}))["en"],
            json!("line\nbreak\tand tab")
        );
    }

    #[test]
    fn cleans_lists_per_locale_with_item_errors() {
        let field = Field::text_list("steps").translatable(["en", "uk"]);
        assert_eq!(
            locales(&field, json!({"en": [" a ", "", "a"], "uk": null}))["en"],
            json!(["a", "a"])
        );
        let tags = Field::tags("keywords")
            .suggestions(["a"])
            .only_suggestions()
            .translatable(["en", "uk"]);
        assert_eq!(
            errors(read(&tags, json!({"en": ["a"], "uk": ["a", "b", "c"]})).unwrap_err()),
            json!({"keywords.uk.1": ["Is not one of the offered labels."], "keywords.uk.2": ["Is not one of the offered labels."]})
        );
        assert_eq!(
            errors(read(&tags, json!({"en": "a"})).unwrap_err()),
            json!({"keywords.en": ["Must be a list of texts."]})
        );
    }

    #[test]
    fn checks_pairs_and_options_per_locale() {
        let pairs = Field::key_value("specs").translatable(["en"]);
        assert_eq!(
            locales(&pairs, json!({"en": {"Colour": "Red"}}))["en"],
            json!({"Colour": "Red"})
        );
        assert_eq!(
            errors(read(&pairs, json!({"en": {"Colour": 1}})).unwrap_err()),
            json!({"specs.en": [TRANSLATION_PAIRS_MESSAGE]})
        );
        let options = [SelectOption::new("red", "Red"), SelectOption::new(2, "Two")];
        let select = Field::select("colour", options.clone()).translatable(["en", "uk"]);
        assert_eq!(
            locales(&select, json!({"en": "red", "uk": null}))["uk"],
            Value::Null
        );
        assert_eq!(
            errors(read(&select, json!({"en": "2"})).unwrap_err()),
            json!({"colour.en": [TRANSLATION_OPTION_MESSAGE]})
        );
        let group = Field::checkbox_group("colours", options).translatable(["en"]);
        assert_eq!(
            locales(&group, json!({"en": [2, "red"]}))["en"],
            json!([2, "red"])
        );
        assert_eq!(locales(&group, json!({"en": null}))["en"], json!([]));
        assert!(read(&group, json!({"en": "red"})).is_err());
    }

    #[test]
    fn untouched_when_absent_gated_or_not_a_translated_type() {
        let field = Field::text("title").translatable(["en"]);
        assert_eq!(
            sent_translations(&field, &Map::new()).unwrap(),
            SentTranslations::Untouched
        );
        let mut invisible = field.clone();
        invisible.visible = Some(false);
        for gated in [
            field.clone().readonly_unless(false),
            field.clone().disabled_unless(false),
            field.clone().visible_if(false),
            field.can("posts.translate"),
            invisible,
            Field::text("title"),
            Field::boolean("title").translatable(["en"]),
            Field::password("title").translatable(["en"]),
            Field::text("title")
                .masked(crate::Mask::phone(4))
                .translatable(["en"]),
        ] {
            assert_eq!(
                read(&gated, json!({"en": "x"})).unwrap(),
                SentTranslations::Untouched
            );
        }
    }

    #[test]
    fn the_shown_value_has_every_listed_locale() {
        let field = Field::tags("keywords")
            .suggestions(["a"])
            .only_suggestions()
            .translatable(["en", "uk", "de"]);
        let stored = json!({"en": ["a", "legacy", 5], "uk": "not a list", "fr": ["x"]});
        assert_eq!(
            translations_value(&field, stored.as_object().unwrap()),
            json!({"en": ["a", "legacy"], "uk": [], "de": []})
        );
        let select = Field::select("colour", [SelectOption::new("red", "Red")])
            .translatable(["en", "uk", "de"]);
        let stored = json!({"en": "removed", "uk": ["red"]});
        assert_eq!(
            translations_value(&select, stored.as_object().unwrap()),
            json!({"en": "removed", "uk": null, "de": null})
        );
        let pairs = Field::key_value("specs").translatable(["en", "uk"]);
        let stored = json!({"en": {"a": "1", "b": 2}, "uk": "x"});
        assert_eq!(
            translations_value(&pairs, stored.as_object().unwrap()),
            json!({"en": {"a": "1"}, "uk": {}})
        );
        let text = Field::text("title").translatable(["en"]);
        let stored = json!({"en": "a\u{1}b"});
        assert_eq!(
            translations_value(&text, stored.as_object().unwrap()),
            json!({"en": "a\u{1}b"})
        );
    }
}

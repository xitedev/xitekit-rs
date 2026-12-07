//! Live validation of one field, `POST {endpoint}/validate` (D70,
//! `form.schema.json#/$defs/validateRequest` and `validateResponse`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::common::{Key, is_name};
use crate::{Field, Form, ValidationError};

/// Why a body is not a live validation to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ValidateRefusal {
    /// Not a `validateRequest` (not JSON, another shape, `field` not a name): `400`.
    Malformed,
    /// A `key` that breaks `common.schema.json#/$defs/key` (an object, `null`, `..`, an unsafe
    /// integer): the same `404` as an unknown record, never a `422` that names it (D70).
    UnknownRecord,
}

/// The body of a live validation (D70): the form's values, the field to validate, and the
/// record the form edits.
///
/// Answer in this order: `400` without `X-Xitekit` (D24); session, CSRF and the throttle; then,
/// with a [`key`](Self::key), load the record through the actor's scope (`404` outside it or for
/// an unknown key) and check the form's ability (`403`) before any rule runs. A form that
/// cannot edit a record ignores `key` and loads nothing. Validate only
/// [`target`](Self::target), against [`values_for_rules`](Self::values_for_rules), and answer
/// [`ValidateResponse::for_field`].
///
/// ```
/// use xitekit_core::{Key, ValidateRefusal, ValidateRequest};
///
/// let request = ValidateRequest::read(br#"{"values": {"sku": "A-1"}, "field": "sku", "key": 12}"#)
///     .unwrap();
/// assert_eq!(request.key, Some(Key::from(12)));
/// assert_eq!(
///     ValidateRequest::read(br#"{"values": {}, "field": "sku", "key": ".."}"#),
///     Err(ValidateRefusal::UnknownRecord)
/// );
/// assert_eq!(
///     ValidateRequest::read(br#"{"values": {}, "field": "a b"}"#),
///     Err(ValidateRefusal::Malformed)
/// );
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
// `remote = "Self"`: the derives become inherent functions wrapped by the checked impls below.
#[serde(remote = "Self", deny_unknown_fields)]
#[non_exhaustive]
pub struct ValidateRequest {
    /// The form's values as the client holds them.
    pub values: Map<String, Value>,
    /// The field to validate.
    pub field: String,
    /// The form's `model.key`; `None` for a form that creates (`null` is not a key).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "some_key"
    )]
    pub key: Option<Key>,
}

impl ValidateRequest {
    /// A live validation of `field` without a record.
    #[must_use]
    pub fn new(values: Map<String, Value>, field: impl Into<String>) -> Self {
        Self {
            values,
            field: field.into(),
            key: None,
        }
    }

    /// Reads a body as sent. A body that is not a `validateRequest` is
    /// [`ValidateRefusal::Malformed`]; one that is, but for a `key` that breaks the key rule,
    /// is [`ValidateRefusal::UnknownRecord`].
    ///
    /// # Errors
    ///
    /// The [`ValidateRefusal`] to answer.
    pub fn read(body: &[u8]) -> Result<Self, ValidateRefusal> {
        let Ok(Value::Object(mut object)) = serde_json::from_slice::<Value>(body) else {
            return Err(ValidateRefusal::Malformed);
        };
        let key = object.remove("key");
        let mut request: Self = serde_json::from_value(Value::Object(object))
            .map_err(|_| ValidateRefusal::Malformed)?;
        if let Some(key) = key {
            request.key =
                Some(serde_json::from_value(key).map_err(|_| ValidateRefusal::UnknownRecord)?);
        }
        Ok(request)
    }

    /// Reads a body for a form that cannot edit a record (a create-only form, the `auth.*` and
    /// profile presets): `key` is ignored whatever it holds, so it is never a `404` (D70 item 4).
    ///
    /// # Errors
    ///
    /// [`ValidateRefusal::Malformed`] for a body that is not a `validateRequest`.
    pub fn read_ignoring_key(body: &[u8]) -> Result<Self, ValidateRefusal> {
        let Ok(Value::Object(mut object)) = serde_json::from_slice::<Value>(body) else {
            return Err(ValidateRefusal::Malformed);
        };
        object.remove("key");
        serde_json::from_value(Value::Object(object)).map_err(|_| ValidateRefusal::Malformed)
    }

    /// The field to validate, when the save of the record by this actor would write it: a field
    /// of `form` that is sent, not `visible: false`, not `readonly`, `disabled` or `masked`
    /// (a disabled field is not saved either, §6a.6). `None` means answer
    /// [`ValidateResponse::valid`] and run no rule (D70).
    ///
    /// `form` is the form as built for this actor and the loaded record (authorized, with its
    /// `visible_if` conditions resolved as the save resolves them).
    #[must_use]
    pub fn target<'f>(&self, form: &'f Form) -> Option<&'f Field> {
        form.fields
            .iter()
            .find(|field| field.name == self.field)
            .filter(|field| writes(field))
    }

    /// The values the rules see, as the save would write them: the sent value of each field
    /// the save writes (the stored one when it is not sent), and the `stored` value of every
    /// other field of `form`, so validation is never an oracle for a value the actor cannot
    /// see (§6a.6). A translatable field merges per locale (D71): its listed locales as sent,
    /// the others as stored. Names that are no field of `form` are dropped, except the
    /// `_confirmation` input of a written field with `confirmation`.
    ///
    /// `stored` holds the record's raw values (not mask strings), or the form's defaults
    /// without a record. Locked values (D66) that are no field of `form` are not kept: add them
    /// from the stored locked state.
    #[must_use]
    pub fn values_for_rules(&self, form: &Form, stored: &Map<String, Value>) -> Map<String, Value> {
        values_as_saved(&self.values, form, stored)
    }

    /// Why this body breaks `validateRequest`, if it does.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        (!is_name(&self.field)).then(|| "validate `field` is not a name".to_owned())
    }
}

/// The sent values as the save would write them (see [`ValidateRequest::values_for_rules`]).
pub(crate) fn values_as_saved(
    sent_values: &Map<String, Value>,
    form: &Form,
    stored: &Map<String, Value>,
) -> Map<String, Value> {
    {
        let mut values = Map::new();
        for field in &form.fields {
            let sent = sent_values.get(&field.name).filter(|_| writes(field));
            let value = match (sent, stored.get(&field.name), &field.translatable) {
                (Some(Value::Object(sent)), stored, Some(Some(locales))) => {
                    let mut merged = match stored {
                        Some(Value::Object(stored)) => stored.clone(),
                        _ => Map::new(),
                    };
                    for (locale, value) in
                        sent.iter().filter(|(locale, _)| locales.contains(locale))
                    {
                        merged.insert(locale.clone(), value.clone());
                    }
                    Some(Value::Object(merged))
                }
                (Some(sent), stored, _) if field.is_nested() => {
                    Some(crate::nested::saved_value(field, sent, stored))
                }
                (Some(sent), _, _) => Some(sent.clone()),
                (None, stored, _) => stored.cloned(),
            };
            if let Some(value) = value {
                values.insert(field.name.clone(), value);
            }
            let confirmation = format!("{}_confirmation", field.name);
            if writes(field)
                && field.confirmation == Some(true)
                && let Some(value) = sent_values.get(&confirmation)
            {
                values.insert(confirmation, value.clone());
            }
        }
        values
    }
}

fn some_key<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Key>, D::Error> {
    Key::deserialize(deserializer).map(Some)
}

pub(crate) fn writes(field: &Field) -> bool {
    field.is_visible()
        && field.visible != Some(false)
        && field.readonly != Some(true)
        && field.disabled != Some(true)
        && field.masked != Some(true)
        && crate::nested::editable_as_sent(field)
}

impl Serialize for ValidateRequest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        ValidateRequest::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for ValidateRequest {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let request = ValidateRequest::deserialize(deserializer)?;
        match request.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(request),
        }
    }
}

/// The `200` answer of a live validation: the field's errors, empty when it is valid.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ValidateResponse {
    /// Messages by dotted path; empty when the field is valid.
    pub errors: BTreeMap<String, Vec<String>>,
}

impl ValidateResponse {
    /// The field is valid (`{errors: {}}`).
    #[must_use]
    pub fn valid() -> Self {
        Self::default()
    }

    /// [`for_field`](Self::for_field) for a group or repeater `field` (D121): a key below a
    /// child the save does not write (not sent to the actor, readonly, disabled, `visible:
    /// false`) is left out too, so the answer never tells about a child the actor cannot see or
    /// change, whatever the application's rules checked on its stored value.
    #[must_use]
    pub fn for_target(field: &Field, error: &ValidationError) -> Self {
        let mut answer = Self::for_field(&field.name, error);
        answer.errors.retain(|key, _| {
            let mut current = field;
            let Some(rest) = key.strip_prefix(&format!("{}.", field.name)) else {
                return true;
            };
            for segment in rest.split('.') {
                if current.field_type == crate::FieldType::Repeater
                    && !segment.is_empty()
                    && segment.bytes().all(|b| b.is_ascii_digit())
                {
                    continue;
                }
                let Some(child) = current
                    .children()
                    .iter()
                    .find(|child| child.name == segment)
                else {
                    return current.children().is_empty();
                };
                if !writes(child) {
                    return false;
                }
                current = child;
            }
            true
        });
        answer
    }

    /// The errors of `error` that belong to `field` (D27): under `field` or `field.*`, so a
    /// cross-field rule never reports another field's verdict. For a group or repeater use
    /// [`for_target`](Self::for_target).
    #[must_use]
    pub fn for_field(field: &str, error: &ValidationError) -> Self {
        let nested = format!("{field}.");
        Self {
            errors: error
                .errors
                .iter()
                .filter(|(key, _)| *key == field || key.starts_with(&nested))
                .map(|(key, messages)| (key.clone(), messages.clone()))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mask;
    use serde_json::json;

    fn form() -> Form {
        Form::new("product", "/products")
            .field(Field::text("sku"))
            .field(Field::text("price").readonly_unless(false))
            .field(Field::text("cost").visible_if(false))
            .field(Field::text("phone").masked(Mask::phone(4)))
            .field(Field::password("secret").confirmation())
    }

    #[test]
    fn reads_the_spec_shapes() {
        for (body, read) in [
            (json!({"values": {}, "field": "sku"}), Ok(None)),
            (
                json!({"values": {}, "field": "sku", "key": "a-1"}),
                Ok(Some(Key::from("a-1".to_owned()))),
            ),
            (
                json!({"values": {}, "field": "sku", "key": {"id": 1}}),
                Err(ValidateRefusal::UnknownRecord),
            ),
            (
                json!({"values": {}, "field": "sku", "key": null}),
                Err(ValidateRefusal::UnknownRecord),
            ),
            (
                json!({"values": {}, "field": "sku", "key": ""}),
                Err(ValidateRefusal::UnknownRecord),
            ),
            (
                json!({"values": {}, "field": "sku", "key": 9_007_199_254_740_992_u64}),
                Err(ValidateRefusal::UnknownRecord),
            ),
            (
                json!({"values": {}, "field": "sku", "extra": 1}),
                Err(ValidateRefusal::Malformed),
            ),
            (
                json!({"values": [], "field": "sku"}),
                Err(ValidateRefusal::Malformed),
            ),
            (json!({"values": {}}), Err(ValidateRefusal::Malformed)),
            (
                json!({"field": "sku", "key": ".."}),
                Err(ValidateRefusal::Malformed),
            ),
        ] {
            let bytes = serde_json::to_vec(&body).unwrap();
            assert_eq!(ValidateRequest::read(&bytes).map(|r| r.key), read, "{body}");
        }
        assert_eq!(
            ValidateRequest::read(b"not json"),
            Err(ValidateRefusal::Malformed)
        );
    }

    #[test]
    fn validates_only_what_the_save_writes() {
        let form = form();
        let request = |field: &str| ValidateRequest::new(Map::new(), field);
        assert!(request("sku").target(&form).is_some());
        let gated = Form::new("product", "/products")
            .field(Field::text("a").disabled_unless(false))
            .field(Field::text("b").can("products.price"));
        assert!(request("a").target(&gated).is_none());
        assert!(request("b").target(&gated).is_none());
        assert!(request("secret").target(&form).is_some());
        for skipped in ["price", "cost", "phone", "unknown"] {
            assert!(request(skipped).target(&form).is_none(), "{skipped}");
        }
    }

    #[test]
    fn rules_see_stored_values_for_fields_the_save_ignores() {
        let sent = json!({
            "sku": "A-2", "price": "1", "cost": "0", "phone": "+380", "secret": "x",
            "secret_confirmation": "x", "sku_confirmation": "y", "other": 1
        });
        let stored = json!({"sku": "A-1", "price": "9", "phone": "+1555"});
        let request = ValidateRequest::new(sent.as_object().unwrap().clone(), "sku");
        assert_eq!(
            Value::Object(request.values_for_rules(&form(), stored.as_object().unwrap())),
            json!({"sku": "A-2", "price": "9", "phone": "+1555", "secret": "x", "secret_confirmation": "x"})
        );
        let unsent = ValidateRequest::new(Map::new(), "sku");
        assert_eq!(
            unsent.values_for_rules(&form(), stored.as_object().unwrap())["sku"],
            json!("A-1")
        );
    }

    #[test]
    fn translatable_values_merge_per_locale() {
        let form =
            Form::new("post", "/posts").field(Field::text("title").translatable(["en", "uk"]));
        let sent = json!({"title": {"en": "New", "de": "Neu"}});
        let stored = json!({"title": {"en": "Old", "uk": "Старе", "fr": "Vieux"}});
        let request = ValidateRequest::new(sent.as_object().unwrap().clone(), "title");
        assert_eq!(
            request.values_for_rules(&form, stored.as_object().unwrap())["title"],
            json!({"en": "New", "uk": "Старе", "fr": "Vieux"})
        );
    }

    #[test]
    fn create_only_forms_ignore_any_key() {
        let body = br#"{"values": {}, "field": "sku", "key": ".."}"#;
        assert_eq!(ValidateRequest::read_ignoring_key(body).unwrap().key, None);
        assert_eq!(
            ValidateRequest::read_ignoring_key(br#"{"field": "sku"}"#),
            Err(ValidateRefusal::Malformed)
        );
    }

    #[test]
    fn answers_only_the_fields_errors() {
        let error = ValidationError::new()
            .error("sku", "Taken.")
            .error("sku.en", "Too long.")
            .error("skus", "Other.")
            .error("price", "Other.");
        assert_eq!(
            serde_json::to_value(ValidateResponse::for_field("sku", &error)).unwrap(),
            json!({"errors": {"sku": ["Taken."], "sku.en": ["Too long."]}})
        );
        assert_eq!(
            serde_json::to_value(ValidateResponse::valid()).unwrap(),
            json!({"errors": {}})
        );
    }
}

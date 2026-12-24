//! Server value generators, `POST {endpoint}/generate/{name}` (D81,
//! `form.schema.json#/$defs/generateRequest` and `generateResponse`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::ValidationError;
use crate::common::Key;
use crate::validate::{ValidateRefusal, values_as_saved, writes};
use crate::{Field, FieldType, Form, InputType};

/// Most characters of a generated value (`generateResponse.value`).
pub const MAX_GENERATED_VALUE: usize = 10_000;

/// The body of a generate call (D81): the form's values (without passwords, masked, sensitive,
/// hidden and locked values) and the record the form edits.
///
/// Answer in this order: `400` without `X-Xitekit` (D24); session, CSRF and the throttle; with a
/// [`key`](Self::key), load the record through the actor's scope (`404` outside it) and check
/// the form's save ability (`403`), as the save would; a form that can only edit answers `404`
/// without a `key`. Then [`target`](Self::target) (`404` when `None`), run the allowlisted
/// generator named by the field over [`values_for_generator`](Self::values_for_generator) and
/// answer [`GenerateResponse`] (`no-store`), or `422` keyed by the input the generator lacks.
/// Generated secrets come from a CSPRNG; bodies and answers are never logged.
///
/// ```
/// use xitekit_core::{Field, Form, GenerateRequest};
///
/// let form = Form::new("items", "/_xk/form/items")
///     .field(Field::text("title"))
///     .field(Field::text("slug").generator("slug"));
/// let request = GenerateRequest::read(br#"{"values": {"title": "Alpha"}}"#).unwrap();
/// assert_eq!(request.target(&form, "slug").unwrap().name, "slug");
/// assert!(request.target(&form, "title").is_none());
/// ```
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct GenerateRequest {
    /// The form's values as the client holds them.
    pub values: Map<String, Value>,
    /// The form's `model.key`; `None` for a form that creates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<Key>,
}

impl GenerateRequest {
    /// Reads a body as sent: one that is not a `generateRequest` is
    /// [`ValidateRefusal::Malformed`] (`400`), one with a `key` that breaks the key rule is
    /// [`ValidateRefusal::UnknownRecord`] (`404`).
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

    /// The field `name` names, when this actor's save of the record would write it and it has
    /// a generator: a sent `text` field with `generator`, not `visible: false`, `readonly`,
    /// `disabled`, `masked` or a hidden input, on a form that is not an `auth.*` preset (guest
    /// forms never generate, D81 item 1). `None` is a `404`, like an unknown generator (D81
    /// item 4). A `sensitive` field may be a target: its value is only left out of `values`.
    ///
    /// `form` is the form as built for this actor and the loaded record (authorized, its
    /// `visible_if` conditions resolved as the save resolves them).
    #[must_use]
    pub fn target<'f>(&self, form: &'f Form, name: &str) -> Option<&'f Field> {
        let guest_form = form.is_auth_preset();
        if guest_form {
            return None;
        }
        form.fields
            .iter()
            .find(|field| field.name == name)
            .filter(|field| {
                writes(field)
                    && field.field_type == FieldType::Text
                    && field.generator.is_some()
                    && field.input_type != Some(InputType::Hidden)
            })
    }

    /// The values the generator sees: sent values for fields the save writes, stored values
    /// for the fields the actor sees unmasked but cannot change (readonly, disabled), and
    /// nothing for a masked, `sensitive`, password, hidden or not visible field, sent or
    /// stored. Generated text goes back to the actor in clear, so it is built only from what
    /// the actor already sees; a generator that needs a value left out answers `422` under
    /// that input's key. Add locked values (D66) from the stored state.
    #[must_use]
    pub fn values_for_generator(
        &self,
        form: &Form,
        stored: &Map<String, Value>,
    ) -> Map<String, Value> {
        let mut values = values_as_saved(&self.values, form, stored);
        for field in &form.fields {
            if !seen_in_clear(field) {
                values.remove(&field.name);
                values.remove(&format!("{}_confirmation", field.name));
            }
        }
        values
    }

    /// The text of the generator's input `from` (D146 item 1), only from a field of `form`
    /// the actor sees in clear: the sent value when this actor's save writes `from`, else the
    /// one in `values` (as [`values_for_generator`](Self::values_for_generator) returned them,
    /// the stored value of a readonly input). A D66-locked input is built readonly and its
    /// stored value added to `values`, so a sent value never stands in for it. A missing,
    /// `null`, non-text or whitespace-only input, or one the actor does not see in clear
    /// (masked, `sensitive`, password, hidden, not visible, not on the form) is a `422` under
    /// `from` with the catalogued `form.validation.required` message, `"{label} is required."`
    /// in English, `label` being the field's label on this form. Call it only after the scope,
    /// ability and [`target`](Self::target) checks.
    ///
    /// ```
    /// use serde_json::json;
    /// use xitekit_core::{Field, Form, GenerateRequest};
    ///
    /// let form = Form::new("items", "/_xk/form/items")
    ///     .field(Field::text("name").label("Name"))
    ///     .field(Field::text("code").generator("slug"));
    /// let request = GenerateRequest::read(br#"{"values": {"name": "  "}}"#).unwrap();
    /// let stored = json!({"name": "Alpha"}).as_object().unwrap().clone();
    /// let values = request.values_for_generator(&form, &stored);
    /// let errors = request.input(&form, &values, "name").unwrap_err();
    /// assert_eq!(errors.errors["name"], ["Name is required."]);
    /// ```
    ///
    /// # Errors
    ///
    /// The `422` body to answer.
    pub fn input<'v>(
        &'v self,
        form: &Form,
        values: &'v Map<String, Value>,
        from: &str,
    ) -> Result<&'v str, ValidationError> {
        let field = form.fields.iter().find(|field| field.name == from);
        let value = match field {
            Some(field) if seen_in_clear(field) && writes(field) => self.values.get(from),
            Some(field) if seen_in_clear(field) => values.get(from),
            _ => None,
        };
        match value {
            Some(Value::String(text)) if !text.trim().is_empty() => Ok(text),
            _ => {
                let label = field
                    .and_then(|field| field.label.clone())
                    .unwrap_or_else(|| from.to_owned());
                Err(ValidationError::new().error(
                    from,
                    crate::lang::text(":label is required.", &[("label", &label)]),
                ))
            }
        }
    }
}

/// A uniqueness suffix (D81 item 4, D146 item 2): `base` when no value in `taken` equals it,
/// else the first free `<base>-2`, `<base>-3` and so on.
///
/// `taken` holds the values of the field's column on rows **inside the actor's scope**, the
/// edited record left out: a row the actor cannot see never moves the suffix, so the answer
/// tells nothing about it (narrow the query to values starting with `base`). A save under a
/// uniqueness rule must count the same rows, or the offered value is refused there. Values
/// are compared exactly: normalise `base` and `taken` as the column's unique index compares
/// them. The suffix may push the value past the field's `maxLength` (then
/// [`GenerateResponse::for_field`] refuses it): shorten `base` first where that can happen.
///
/// ```
/// use xitekit_core::unique_value;
///
/// assert_eq!(unique_value("alpha", ["beta"]), "alpha");
/// assert_eq!(unique_value("alpha", ["alpha", "alpha-2", "alpha-4"]), "alpha-3");
/// ```
#[must_use]
pub fn unique_value<T: AsRef<str>>(base: &str, taken: impl IntoIterator<Item = T>) -> String {
    let taken: std::collections::HashSet<String> = taken
        .into_iter()
        .map(|value| value.as_ref().to_owned())
        .collect();
    if !taken.contains(base) {
        return base.to_owned();
    }
    (2_u64..)
        .map(|suffix| format!("{base}-{suffix}"))
        .find(|value| !taken.contains(value))
        .expect("a free suffix")
}

/// Whether the actor sees `field`'s value in clear on this form.
fn seen_in_clear(field: &Field) -> bool {
    field.is_visible()
        && field.visible != Some(false)
        && field.masked != Some(true)
        && field.sensitive != Some(true)
        && !matches!(
            field.input_type,
            Some(InputType::Hidden | InputType::Password)
        )
}

/// The `200` answer of a generate call (D81): the generated value, plain text.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, try_from = "GenerateWire")]
#[non_exhaustive]
pub struct GenerateResponse {
    /// The generated value.
    pub value: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GenerateWire {
    value: String,
}

impl TryFrom<GenerateWire> for GenerateResponse {
    type Error = String;

    fn try_from(wire: GenerateWire) -> Result<Self, String> {
        Self::checked(wire.value, None)
    }
}

impl GenerateResponse {
    /// The answer for `field`: refused when `value` is longer than the field's `maxLength`
    /// (the renderer would drop it) or than [`MAX_GENERATED_VALUE`].
    ///
    /// # Errors
    ///
    /// The reason, for a `500`: the generator broke its field's contract.
    pub fn for_field(field: &Field, value: impl Into<String>) -> Result<Self, String> {
        Self::checked(value.into(), field.max_length)
    }

    fn checked(value: String, max_length: Option<u32>) -> Result<Self, String> {
        let length = value.chars().count();
        let limit = max_length.map_or(MAX_GENERATED_VALUE, |max| {
            usize::try_from(max)
                .unwrap_or(usize::MAX)
                .min(MAX_GENERATED_VALUE)
        });
        if length > limit {
            return Err(format!(
                "generated value has {length} characters, at most {limit} (D81)"
            ));
        }
        Ok(Self { value })
    }
}

/// Bodies are never logged (D81): `Debug` names only the sent fields and the key.
impl std::fmt::Debug for GenerateRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GenerateRequest")
            .field("values", &self.values.keys().collect::<Vec<_>>())
            .field("key", &self.key)
            .finish()
    }
}

/// A generated value may be a password: `Debug` never shows it.
impl std::fmt::Debug for GenerateResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GenerateResponse")
            .field("value", &"<redacted>")
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn form() -> Form {
        let mut secret = Field::text("secret");
        secret.sensitive = Some(true);
        Form::new("items", "/_xk/form/items")
            .field(Field::text("name").label("Name"))
            .field(Field::text("locked").readonly_unless(false))
            .field(secret)
            .field(Field::text("code").generator("slug"))
    }

    fn input(sent: Value, from: &str) -> Result<String, ValidationError> {
        let request = GenerateRequest::read(json!({ "values": sent }).to_string().as_bytes())
            .expect("a generate request");
        let stored = json!({"name": "Stored", "locked": "Kept", "secret": "s3cret"});
        let values = request.values_for_generator(&form(), stored.as_object().expect("stored"));
        request.input(&form(), &values, from).map(str::to_owned)
    }

    #[test]
    fn a_written_input_is_the_sent_one_and_never_the_stored_one() {
        assert_eq!(input(json!({"name": "Sent"}), "name").unwrap(), "Sent");
        for sent in [
            json!({}),
            json!({"name": null}),
            json!({"name": " \t"}),
            json!({"name": 3}),
        ] {
            let errors = input(sent, "name").unwrap_err();
            assert_eq!(errors.errors["name"], ["Name is required."]);
        }
    }

    #[test]
    fn a_readonly_input_is_the_stored_one() {
        assert_eq!(
            input(json!({"locked": "Forged"}), "locked").unwrap(),
            "Kept"
        );
    }

    #[test]
    fn an_input_not_seen_in_clear_is_never_read() {
        let errors = input(json!({"secret": "sent"}), "secret").unwrap_err();
        assert_eq!(errors.errors["secret"], ["secret is required."]);
        assert!(input(json!({"other": "x"}), "other").is_err());
    }

    #[test]
    fn unique_values_skip_taken_suffixes() {
        assert_eq!(unique_value("a", Vec::<String>::new()), "a");
        assert_eq!(unique_value("a", ["a", "a-2", "a-3"]), "a-4");
        assert_eq!(unique_value("a", ["a-2"]), "a");
    }
}

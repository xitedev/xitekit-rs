//! Dependent fields of a form, `POST {endpoint}/resolve` (`form.schema.json#/$defs/resolveRequest`
//! and `resolveResponse`), with the record of an edit form (D94).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::common::{Key, is_name};
use crate::field::InputType;
use crate::{Field, Form, ValidateRefusal};

/// The body of a resolve call (D94): the form's values, the field that changed, and the record
/// the form edits.
///
/// Answer in the order of D70 item 2: `400` without `X-Xitekit` (D24); session, CSRF and the
/// throttle; then, with a [`key`](Self::key), load the record through the actor's scope (`404`
/// outside it or for an unknown or malformed key) and check the form's ability (`403`) before
/// any rule runs. A form that cannot edit a record ignores `key` and loads nothing
/// ([`ResolveRequest::read_ignoring_key`]). Build the form for this actor and record, resolve
/// [`changed_field`](Self::changed_field) against [`values_for_rules`](Self::values_for_rules),
/// and answer [`ResolveResponse::for_form`].
///
/// ```
/// use xitekit_core::{Key, ResolveRequest, ValidateRefusal};
///
/// let request =
///     ResolveRequest::read(br#"{"values": {"brand_id": 3}, "changed": "brand_id", "key": "12"}"#)
///         .unwrap();
/// assert_eq!(request.key, Some(Key::from("12")));
/// assert_eq!(
///     ResolveRequest::read(br#"{"values": {}, "changed": "brand_id", "key": null}"#),
///     Err(ValidateRefusal::UnknownRecord)
/// );
/// assert_eq!(
///     ResolveRequest::read(br#"{"values": {}}"#),
///     Err(ValidateRefusal::Malformed)
/// );
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
// `remote = "Self"`: the derives become inherent functions wrapped by the checked impls below.
#[serde(remote = "Self", deny_unknown_fields)]
#[non_exhaustive]
pub struct ResolveRequest {
    /// The form's values as the client holds them.
    pub values: Map<String, Value>,
    /// The field whose change asks for the resolve.
    pub changed: String,
    /// The form's `model.key`; `None` for a form that creates (`null` is not a key).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "some_key"
    )]
    pub key: Option<Key>,
}

impl ResolveRequest {
    /// A resolve after `changed` changed, without a record.
    #[must_use]
    pub fn new(values: Map<String, Value>, changed: impl Into<String>) -> Self {
        Self {
            values,
            changed: changed.into(),
            key: None,
        }
    }

    /// Reads a body as sent. A body that is not a `resolveRequest` is
    /// [`ValidateRefusal::Malformed`]; one that is, but for a `key` that breaks the key rule
    /// (`null`, an object, `..`, an unsafe integer), is [`ValidateRefusal::UnknownRecord`].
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
    /// profile presets): `key` is ignored whatever it holds (D94 item 5).
    ///
    /// # Errors
    ///
    /// [`ValidateRefusal::Malformed`] for a body that is not a `resolveRequest`.
    pub fn read_ignoring_key(body: &[u8]) -> Result<Self, ValidateRefusal> {
        let Ok(Value::Object(mut object)) = serde_json::from_slice::<Value>(body) else {
            return Err(ValidateRefusal::Malformed);
        };
        object.remove("key");
        serde_json::from_value(Value::Object(object)).map_err(|_| ValidateRefusal::Malformed)
    }

    /// The changed field, when the actor may edit it: a field of `form` that is sent, not
    /// `visible: false`, `readonly`, `disabled` or `masked`. `None` means nothing the actor can
    /// change was changed: answer [`ResolveResponse::empty`].
    #[must_use]
    pub fn changed_field<'f>(&self, form: &'f Form) -> Option<&'f Field> {
        form.fields
            .iter()
            .find(|field| field.name == self.changed)
            .filter(|field| crate::validate::writes(field))
    }

    /// The values resolve rules see (D94 item 3): the sent value of each field the actor may
    /// edit (the stored one when it is not sent), the `stored` value of `readonly` and
    /// `disabled` fields, and nothing at all for a field the actor cannot see (not sent,
    /// `visible: false`, `masked`, `sensitive`, a password input), neither from the request nor
    /// from the record. A rule whose inputs include a name missing here keeps the outcome the
    /// load sent and is not re-evaluated, so the answer is never an oracle for those values.
    ///
    /// `form` is the form as built for this actor and record; `stored` holds the record's raw
    /// values, or the form's defaults without a record.
    #[must_use]
    pub fn values_for_rules(&self, form: &Form, stored: &Map<String, Value>) -> Map<String, Value> {
        crate::validate::values_as_saved(&self.values, form, stored)
            .into_iter()
            .filter(|(name, _)| {
                let base = name.strip_suffix("_confirmation").unwrap_or(name);
                form.fields
                    .iter()
                    .find(|field| field.name == *name || field.name == base)
                    .is_some_and(seen)
            })
            .collect()
    }

    /// Why this body breaks `resolveRequest`, if it does.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        (!is_name(&self.changed)).then(|| "resolve `changed` is not a name".to_owned())
    }
}

impl Serialize for ResolveRequest {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        ResolveRequest::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for ResolveRequest {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let request = ResolveRequest::deserialize(deserializer)?;
        match request.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(request),
        }
    }
}

/// The `200` answer of a resolve: the fields that changed, as the load would send them now, and
/// value patches.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ResolveResponse {
    /// Fields that changed, as full field specs.
    pub fields: Vec<Field>,
    /// Value patches (a cleared dependent field is `null`).
    pub values: Map<String, Value>,
}

impl ResolveResponse {
    /// Nothing changed.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// The fields named in `changed` as `form` (built for this actor and record) sends them,
    /// and the `values` patches of fields the actor can see (D94 item 3): a name that is no
    /// field of `form`, or a field not sent, `visible: false`, `masked`, `sensitive` or a
    /// password input, is dropped, whatever the rules computed. Computed `readonly` values may
    /// be patched.
    #[must_use]
    pub fn for_form<'n>(
        form: &Form,
        changed: impl IntoIterator<Item = &'n str>,
        values: Map<String, Value>,
    ) -> Self {
        let changed: Vec<&str> = changed.into_iter().collect();
        let field = |name: &str| form.fields.iter().find(|field| field.name == name);
        Self {
            fields: form
                .fields
                .iter()
                .filter(|field| changed.contains(&field.name.as_str()) && field.is_visible())
                .cloned()
                .collect(),
            values: values
                .into_iter()
                .filter(|(name, _)| field(name).is_some_and(seen))
                .collect(),
        }
    }
}

fn seen(field: &Field) -> bool {
    field.is_visible()
        && field.visible != Some(false)
        && field.masked != Some(true)
        && field.sensitive != Some(true)
        && field.input_type != Some(InputType::Password)
}

fn some_key<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Key>, D::Error> {
    Key::deserialize(deserializer).map(Some)
}

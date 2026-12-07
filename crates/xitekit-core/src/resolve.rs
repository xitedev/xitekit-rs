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
    /// `readonly`, `disabled`, `masked`, `sensitive` or a password input. `None` means nothing
    /// the actor can change was changed: answer [`ResolveResponse::empty`]. A field hidden by
    /// `displayIf` (`visible: false`) still counts: its visibility is the application's to
    /// recompute from the sent values (D94 item 3).
    #[must_use]
    pub fn changed_field<'f>(&self, form: &'f Form) -> Option<&'f Field> {
        form.fields
            .iter()
            .find(|field| field.name == self.changed)
            .filter(|field| editable(field))
    }

    /// The values resolve rules see (D94 item 3), by field of `form`:
    ///
    /// - a field the actor cannot see (not sent, `masked`, `sensitive`, a password input) has
    ///   no value at all, neither from the request nor from the record; a rule whose inputs
    ///   include a name missing here keeps the outcome the load sent and is not re-evaluated,
    ///   so the answer is never an oracle for those values;
    /// - a `readonly` or `disabled` field has its `stored` value, never the sent one;
    /// - every other field has its sent value (the stored one when it is not sent; a
    ///   translatable field merges its listed locales over the stored ones), including a field
    ///   hidden by `displayIf` (`visible: false`): recompute `displayIf` from these values, and
    ///   let a field it hides keep its value but feed no other rule;
    /// - `<name>_confirmation` only for an editable field `name` with `confirmation` that is not
    ///   itself a field name.
    ///
    /// Names that are no field of `form` are dropped. `form` is the form as built for this actor
    /// and record; `stored` holds the record's raw values (not mask strings), or the form's
    /// defaults without a record.
    #[must_use]
    pub fn values_for_rules(&self, form: &Form, stored: &Map<String, Value>) -> Map<String, Value> {
        let mut values = Map::new();
        for field in form.fields.iter().filter(|field| seen(field)) {
            let value = if editable(field) {
                merged(field, self.values.get(&field.name), stored.get(&field.name))
            } else {
                stored.get(&field.name).cloned()
            };
            if let Some(value) = value {
                values.insert(field.name.clone(), value);
            }
            let confirmation = format!("{}_confirmation", field.name);
            if editable(field)
                && field.confirmation == Some(true)
                && !form.fields.iter().any(|other| other.name == confirmation)
                && let Some(value) = self.values.get(&confirmation)
            {
                values.insert(confirmation, value.clone());
            }
        }
        values
    }

    /// Whether the rules may read `name` (D94 item 3, D103 item 2): a field of `form` the actor
    /// is sent and sees unmasked (not `masked`, `sensitive` or a password input). A readonly
    /// field is read, from the stored record. A dependent with an input this refuses keeps the
    /// outcome the load sent.
    #[must_use]
    pub fn reads(form: &Form, name: &str) -> bool {
        form.fields
            .iter()
            .any(|field| field.name == name && seen(field))
    }

    /// The answer of this resolve (D103), failing closed:
    ///
    /// - [`ResolveResponse::empty`] when [`changed_field`](Self::changed_field) is `None` (a
    ///   change the actor cannot write), whatever `listed` and `values` hold;
    /// - of `listed`, only fields whose `dependsOn` names [`changed`](Self::changed) and whose
    ///   every other `dependsOn` input the actor [`reads`](Self::reads), never the changed field
    ///   itself (list a `displayIf` dependent of the change by its name in `displayed`; check
    ///   that a dependent's own `displayIf` input is [`reads`](Self::reads) before listing it);
    /// - `values` patches only listed fields, as [`ResolveResponse::for_form`] sends them.
    ///
    /// `displayed` names dependents whose `displayIf` reads `changed`: they are listed with the
    /// visibility applied to `form` on every call when their `dependsOn` inputs are read too
    /// (D103 item 2).
    /// `form` is the form as built for this actor and record, with its `displayIf` outcome.
    #[must_use]
    pub fn answer<'n>(
        &self,
        form: &Form,
        listed: impl IntoIterator<Item = &'n str>,
        displayed: impl IntoIterator<Item = &'n str>,
        values: Map<String, Value>,
    ) -> ResolveResponse {
        if self.changed_field(form).is_none() {
            return ResolveResponse::empty();
        }
        let changed = self.changed.as_str();
        let inputs_read = |field: &Field| {
            field
                .depends_on
                .iter()
                .flatten()
                .all(|input| input == changed || Self::reads(form, input))
        };
        let depends = |field: &Field| {
            field
                .depends_on
                .iter()
                .flatten()
                .any(|input| input == changed)
        };
        let field = |name: &str| form.fields.iter().find(|field| field.name == name);
        let mut names: Vec<&str> = listed
            .into_iter()
            .filter(|name| {
                *name != changed && field(name).is_some_and(|f| depends(f) && inputs_read(f))
            })
            .collect();
        for name in displayed {
            if name != changed && !names.contains(&name) && field(name).is_some_and(inputs_read) {
                names.push(name);
            }
        }
        let values = values
            .into_iter()
            .filter(|(name, _)| names.contains(&name.as_str()))
            .collect();
        ResolveResponse::for_form(form, names, values)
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

    /// The fields named in `changed` as `form` (built for this actor and record, with its
    /// `displayIf` outcome applied) sends them, a field not sent to the actor left out, and the
    /// `values` patches of fields the actor can see (D94 item 3): a patch of a name that is no
    /// field of `form`, or of a field not sent, `masked`, `sensitive` or a password input, is
    /// dropped, whatever the rules computed. Computed `readonly` values may be patched; a field
    /// hidden by `displayIf` may be cleared. Each field is sent as in the form: `dependsOn`,
    /// rules and `fillFrom` never name a field the actor is not sent (D103).
    #[must_use]
    pub fn for_form<'n>(
        form: &Form,
        changed: impl IntoIterator<Item = &'n str>,
        values: Map<String, Value>,
    ) -> Self {
        let changed: Vec<&str> = changed.into_iter().collect();
        let field = |name: &str| form.fields.iter().find(|field| field.name == name);
        let hidden = crate::field::HiddenFields::of(&form.fields);
        let invisible: Vec<&str> = form
            .fields
            .iter()
            .filter(|field| field.visible == Some(false))
            .map(|field| field.name.as_str())
            .collect();
        Self {
            fields: form
                .fields
                .iter()
                .filter(|field| changed.contains(&field.name.as_str()) && field.is_visible())
                .map(|field| {
                    let mut field = hidden.strip(field);
                    // D73: a `fillFrom` source hidden by displayIf is not sent, as in the form.
                    crate::field::drop_fill_sources(&mut field, |source| {
                        invisible.contains(&source)
                    });
                    field
                })
                .collect(),
            values: values
                .into_iter()
                .filter(|(name, _)| field(name).is_some_and(seen))
                .collect(),
        }
    }
}

/// Whether the actor may see the field's value at all (D94 items 3 and 4): sent, and not
/// `masked`, `sensitive` or a password input.
pub(crate) fn seen(field: &Field) -> bool {
    field.is_visible()
        && field.masked != Some(true)
        && field.sensitive != Some(true)
        && field.input_type != Some(InputType::Password)
}

/// Whether the actor may change the field's value: seen, not `readonly` or `disabled`.
pub(crate) fn editable(field: &Field) -> bool {
    seen(field) && field.readonly != Some(true) && field.disabled != Some(true)
}

fn merged(field: &Field, sent: Option<&Value>, stored: Option<&Value>) -> Option<Value> {
    match (sent, stored, &field.translatable) {
        (Some(Value::Object(sent)), stored, Some(Some(locales))) => {
            let mut merged = match stored {
                Some(Value::Object(stored)) => stored.clone(),
                _ => Map::new(),
            };
            for (locale, value) in sent.iter().filter(|(locale, _)| locales.contains(locale)) {
                merged.insert(locale.clone(), value.clone());
            }
            Some(Value::Object(merged))
        }
        (Some(sent), _, _) => Some(sent.clone()),
        (None, stored, _) => stored.cloned(),
    }
}

fn some_key<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Key>, D::Error> {
    Key::deserialize(deserializer).map(Some)
}

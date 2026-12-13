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
/// ([`ResolveRequest::read_ignoring_key`]). Build the form for this actor and record, compute
/// the dependents of [`changed`](Self::changed) over [`values_for_rules`](Self::values_for_rules),
/// and answer [`answer`](Self::answer) (D103), which checks them.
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
            // D121: rules read only the children the actor is sent.
            let value = value.and_then(|value| crate::nested::visible_value(field, &value));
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
    /// is sent and sees unmasked (not `masked`, `sensitive` or a password input), and not
    /// hidden by `displayIf` (`visible: false`, which feeds no other rule). A readonly field is
    /// read, from the stored record. A dependent with an input this refuses keeps the outcome
    /// the load sent.
    #[must_use]
    pub fn reads(form: &Form, name: &str) -> bool {
        form.fields
            .iter()
            .any(|field| field.name == name && seen(field) && field.visible != Some(false))
    }

    /// The answer of this resolve (D103), checked whatever the handler computed:
    ///
    /// - [`ResolveResponse::empty`] when [`changed_field`](Self::changed_field) is `None` (a
    ///   change the actor cannot write);
    /// - a dependent is listed only when it is a field of `form` sent to the actor, not the
    ///   changed field, every `dependsOn` input other than [`changed`](Self::changed) is
    ///   [`reads`](Self::reads), and it depends on the change: its `dependsOn` names it, or
    ///   its declared [`display_if`](ResolveDependent::display_if) input is the change;
    /// - a `displayIf` dependent of the change is sent with the declared visibility, and its
    ///   patch, if any, is `null`; a dependent whose `displayIf` reads another field needs that
    ///   field [`reads`](Self::reads) and is sent without `visible`; a dependent declared
    ///   without `displayIf` that `form` holds hidden is not listed;
    /// - `values` patches only listed fields the actor sees.
    ///
    /// `form` is the form as built for this actor and record (its `displayIf` outcome is set
    /// here from the declarations, not read from `form`).
    #[must_use]
    pub fn answer(
        &self,
        form: &Form,
        dependents: impl IntoIterator<Item = ResolveDependent>,
    ) -> ResolveResponse {
        if self.changed_field(form).is_none() {
            return ResolveResponse::empty();
        }
        let changed = self.changed.as_str();
        let mut form = form.clone();
        let mut names: Vec<String> = Vec::new();
        let mut values = Map::new();
        for dependent in dependents {
            let Some(index) = form
                .fields
                .iter()
                .position(|field| field.name == dependent.name)
            else {
                continue;
            };
            let field = &form.fields[index];
            let depends = field
                .depends_on
                .iter()
                .flatten()
                .any(|input| input == changed);
            let inputs_read = field
                .depends_on
                .iter()
                .flatten()
                .all(|input| input == changed || Self::reads(&form, input));
            if dependent.name == changed
                || !field.is_visible()
                || !inputs_read
                || names.contains(&dependent.name)
            {
                continue;
            }
            let (visible, value) = match &dependent.display_if {
                Some((input, visible)) if input == changed => {
                    (Some(*visible), dependent.value.map(|_| Value::Null))
                }
                Some((input, _)) if depends && Self::reads(&form, input) => (None, dependent.value),
                None if depends && field.visible != Some(false) => (None, dependent.value),
                _ => continue,
            };
            form.fields[index].visible = (visible == Some(false)).then_some(false);
            if let Some(value) = value {
                values.insert(dependent.name.clone(), value);
            }
            names.push(dependent.name);
        }
        ResolveResponse::for_form(&form, names.iter().map(String::as_str), values)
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

/// A dependent of a resolve's change, as the handler computed it, checked by
/// [`ResolveRequest::answer`] (D103).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ResolveDependent {
    name: String,
    display_if: Option<(String, bool)>,
    value: Option<Value>,
}

impl ResolveDependent {
    /// The field `name`, moved by the change (its `dependsOn` names it).
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            display_if: None,
            value: None,
        }
    }

    /// Its server-side `displayIf` reads `input` and, from the values the rules see, shows the
    /// field (`visible`) or hides it.
    #[must_use]
    pub fn display_if(mut self, input: impl Into<String>, visible: bool) -> Self {
        self.display_if = Some((input.into(), visible));
        self
    }

    /// Patch its value (`null` clears it; a `displayIf` dependent of the change is only ever
    /// cleared).
    #[must_use]
    pub fn patch(mut self, value: Value) -> Self {
        self.value = Some(value);
        self
    }
}

/// The `200` answer of a resolve: the fields that changed, as the load would send them now, and
/// value patches.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
// `remote = "Self"`: the derives become inherent functions wrapped by the checked impls below.
#[serde(remote = "Self", deny_unknown_fields)]
#[non_exhaustive]
pub struct ResolveResponse {
    /// Fields that changed, as full field specs.
    pub fields: Vec<Field>,
    /// Value patches (a cleared dependent field is `null`).
    pub values: Map<String, Value>,
}

impl Serialize for ResolveResponse {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        ResolveResponse::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for ResolveResponse {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let response = ResolveResponse::deserialize(deserializer)?;
        match response.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(response),
        }
    }
}

impl ResolveResponse {
    /// Why this answer may not be sent, if it may not: a patch of a listed upload field other
    /// than kept media or upload tokens (D69 item 7), or of a listed `phone` field (or a group or
    /// repeater child) that carries a non-geographic number although the field does not accept
    /// one (D114). Only
    /// listed fields are checked, as the spec does: build answers with
    /// [`ResolveResponse::for_form`], which checks every patch.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if let Some((field, problem)) = self.fields.iter().find_map(|field| {
            crate::upload::value_problem(field, &self.values).map(|problem| (field, problem))
        }) {
            return Some(format!(
                "resolve patch of upload field `{}` {problem} (D69)",
                field.name
            ));
        }
        self.fields
            .iter()
            .find(|field| {
                self.values
                    .get(&field.name)
                    .is_some_and(|value| field.stray_non_geographic(value))
            })
            .map(|field| {
                format!(
                    "resolve patch of phone input `{}` carries a non-geographic value without \
                     `nonGeographic` (D114)",
                    field.name
                )
            })
    }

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
        let hidden = crate::field::HiddenFields::of_form(&form.fields);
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
                // D121, D122: a group or repeater as the form sends it to this actor.
                .filter_map(|field| crate::nested::settle(field).ok().flatten())
                .map(|field| {
                    let mut field = hidden.strip(&field);
                    // D73: a `fillFrom` source hidden by displayIf is not sent, as in the form.
                    crate::field::drop_fill_sources(&mut field, |source| {
                        invisible.contains(&source)
                    });
                    field
                })
                .collect(),
            values: values
                .into_iter()
                .filter_map(|(name, value)| {
                    let field = field(&name).filter(|field| seen(field))?;
                    // D114 item 2: a non-geographic number the field does not accept goes out
                    // as `null`.
                    let value = field.sendable_phone_value(value);
                    let value = crate::nested::visible_value(field, &value)?;
                    // D69 item 7: an upload patch other than kept media or upload tokens is
                    // left out.
                    let single = serde_json::Map::from_iter([(name.clone(), value)]);
                    if crate::upload::value_problem(field, &single).is_some() {
                        return None;
                    }
                    let value = single.into_iter().next()?.1;
                    Some((name, value))
                })
                .collect(),
        }
    }
}

/// Whether the actor may see the field's value at all (D94 items 3 and 4): sent, and not
/// `masked`, `sensitive` or a password input.
pub(crate) fn seen(field: &Field) -> bool {
    crate::nested::sent_at_all(field)
        && field.is_visible()
        && field.masked != Some(true)
        && field.sensitive != Some(true)
        && field.input_type != Some(InputType::Password)
}

/// Whether the actor may change the field's value: seen, not `readonly` or `disabled`.
pub(crate) fn editable(field: &Field) -> bool {
    seen(field)
        && field.readonly != Some(true)
        && field.disabled != Some(true)
        && crate::nested::editable_as_sent(field)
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
        (Some(sent), stored, _) if field.is_nested() => {
            Some(crate::nested::saved_value(field, sent, stored))
        }
        (Some(sent), _, _) => Some(sent.clone()),
        (None, stored, _) => stored.cloned(),
    }
}

fn some_key<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Key>, D::Error> {
    Key::deserialize(deserializer).map(Some)
}

//! The modal load request `GET {endpoint}?key=&fill[name]=` (D59,
//! `form.schema.json#/$defs/loadRequest`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::common::{Key, is_name};
use crate::field::{FieldType, InputType};
use crate::form::Form;
use crate::number::SafeInt;
use crate::options::MAX_OPTIONS_VALUES;
use crate::query::MAX_LIST_ITEMS;

/// Longest fill value kept, in characters (`plainText`).
const MAX_FILL_VALUE: usize = 4000;

/// One prefill value as the server decodes it (D58 encoding): a string, or a list of strings
/// sent as `fill[name][]=` once per item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum FillValue {
    /// `fill[name]=v`; a boolean is `1` / `0`, `null` is empty.
    One(String),
    /// `fill[name][]=v` per item.
    Many(Vec<String>),
}

/// The query of a modal form load (D59): the record to edit, and prefill values.
///
/// ```
/// use xitekit_core::{FillValue, Key, LoadRequest};
///
/// let request = LoadRequest::parse("key=12&fill[name]=Preset&fill[tags][]=new&parent=x");
/// assert_eq!(request.key, Some(Key::from(12)));
/// assert_eq!(request.fill["name"], FillValue::One("Preset".into()));
/// assert!(LoadRequest::parse("key=..").key.is_none());
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
// `remote = "Self"`: the derives become inherent functions wrapped by the checked impls below.
#[serde(remote = "Self", deny_unknown_fields)]
#[non_exhaustive]
pub struct LoadRequest {
    /// The record to edit; `None` for a form that creates.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "some_key"
    )]
    pub key: Option<Key>,
    /// Prefill values by field name, before the fill allowlist ([`LoadRequest::fill_for`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fill: BTreeMap<String, FillValue>,
}

impl LoadRequest {
    /// Reads a raw query string (without `?`). `key` is a safe integer when it is one in
    /// decimal (`12`), else a string key; a key that breaks `common.schema.json#/$defs/key`
    /// (`..`, a `/`) is dropped, so the caller answers it as an unknown record (404), never
    /// as a form that creates: check [`LoadRequest::sent_key`]. `fill[name]` and
    /// `fill[name][]` keep plain names only, at most [`MAX_OPTIONS_VALUES`] names and
    /// [`MAX_LIST_ITEMS`] items a list, with control characters other than line breaks and
    /// tabs dropped. Mixing `fill[x]=` and `fill[x][]=` keeps the last form sent. Every other parameter (`parent` of the draft) is not read, and
    /// no input panics.
    #[must_use]
    pub fn parse(query: &str) -> Self {
        let mut request = Self::default();
        for (name, value) in crate::query::split_query(query).take(crate::query::MAX_QUERY_PAIRS) {
            if name == "key" {
                request.key = parse_key(&value);
                continue;
            }
            let Some(inner) = name.strip_prefix("fill[") else {
                continue;
            };
            let (field, list) = match inner.strip_suffix("][]") {
                Some(field) => (field, true),
                None => (inner.strip_suffix(']').unwrap_or_default(), false),
            };
            if !is_name(field)
                || (request.fill.len() >= MAX_OPTIONS_VALUES && !request.fill.contains_key(field))
            {
                continue;
            }
            let value = fill_text(&value);
            if list {
                let entry = request
                    .fill
                    .entry(field.to_owned())
                    .or_insert_with(|| FillValue::Many(vec![]));
                match entry {
                    FillValue::Many(items) if items.len() < MAX_LIST_ITEMS => items.push(value),
                    FillValue::Many(_) => {}
                    one => *one = FillValue::Many(vec![value]),
                }
            } else {
                request.fill.insert(field.to_owned(), FillValue::One(value));
            }
        }
        request
    }

    /// Whether the raw query names a `key` at all, valid or not: a form opened with a key that
    /// [`LoadRequest::parse`] dropped is an unknown record (404), not a create.
    #[must_use]
    pub fn sent_key(query: &str) -> bool {
        // Every pair, not only the ones `parse` reads: a key past the cap is still a key.
        crate::query::split_query(query).any(|(name, _)| name == "key")
    }

    /// The fill values `form` accepts (§6a.6): fields it has that are sent, editable
    /// (not read-only or disabled), not masked and not password inputs, of a type whose value
    /// a query string can carry (D58 sends no objects: not `money`, `phone`, `key_value`,
    /// `file`, `media_gallery`, `component` or a translatable field). Unknown names are
    /// ignored. The values are strings (`1` / `0` for a boolean): convert them to the field's
    /// type before putting them in `values`.
    #[must_use]
    pub fn fill_for<'r>(&'r self, form: &Form) -> BTreeMap<&'r str, &'r FillValue> {
        self.fill
            .iter()
            .filter(|(name, _)| {
                form.fields.iter().any(|field| {
                    field.name == **name
                        && field.is_visible()
                        && field.readonly != Some(true)
                        && field.disabled != Some(true)
                        && field.masked != Some(true)
                        && field.input_type != Some(InputType::Password)
                        && field.translatable.is_none()
                        && !matches!(
                            field.field_type,
                            FieldType::Money
                                | FieldType::Phone
                                | FieldType::KeyValue
                                | FieldType::File
                                | FieldType::MediaGallery
                                | FieldType::Component
                        )
                })
            })
            .map(|(name, value)| (name.as_str(), value))
            .collect()
    }
}

impl Serialize for LoadRequest {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        LoadRequest::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for LoadRequest {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let request = LoadRequest::deserialize(deserializer)?;
        match request.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(request),
        }
    }
}

impl LoadRequest {
    /// Why this request breaks the schema, if it does: a fill name that is not a plain name.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        self.fill
            .keys()
            .find(|name| !is_name(name))
            .map(|name| format!("fill name `{}` is not a field name", name.escape_debug()))
    }
}

/// `key` is a `common.schema.json#/$defs/key` when present, never `null`.
fn some_key<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Key>, D::Error> {
    Key::deserialize(deserializer).map(Some)
}

/// A fill value as sent (D59: strings as is): line breaks and tabs stay, other control
/// characters are dropped (a database may refuse them), nothing is trimmed, and the value is
/// cut to [`MAX_FILL_VALUE`] characters.
fn fill_text(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
        .take(MAX_FILL_VALUE)
        .collect()
}

fn parse_key(value: &str) -> Option<Key> {
    if value.chars().any(char::is_control) {
        return None;
    }
    let digits = value.strip_prefix('-').unwrap_or(value);
    // `String(-0)` is `"0"`, so `-0` is no integer a client sends.
    let decimal = !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && (digits == "0" || !digits.starts_with('0'))
        && value != "-0";
    let key = match value.parse::<i64>().ok().and_then(SafeInt::new) {
        Some(int) if decimal => Key::Int(int),
        _ => Key::Str(value.to_owned()),
    };
    key.problem().is_none().then_some(key)
}

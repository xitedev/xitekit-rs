//! Async options of filters (`options.schema.json`, §8.14, Q6, D25):
//! `GET {endpoint}/options/{name}?search=&limit=&cursor=`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::common::{SelectOption, is_name};
use crate::field::{Field, FieldType};
use crate::filter::Filter;
use crate::form::Form;
use crate::query::MAX_LIST_ITEMS;
use crate::serde_util::{chars_between, present};
use crate::table::Table;

/// Most items of one options page (`limit`, `options.schema.json#/$defs/request`).
pub const MAX_OPTIONS_LIMIT: u32 = 100;
/// Items of one page when the request names no `limit`.
pub const DEFAULT_OPTIONS_LIMIT: u32 = 20;
/// Longest options `search` term, in characters.
pub const MAX_OPTIONS_SEARCH: usize = 255;
/// Longest `cursor`, in characters.
pub const MAX_CURSOR: usize = 512;
/// Most `values[name]` entries read from an options request.
pub const MAX_OPTIONS_VALUES: usize = 50;

/// The query of an options request (`options.schema.json#/$defs/request`), read leniently and
/// bounded ([`OptionsRequest::parse`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
// `remote = "Self"`: the derives become inherent functions wrapped by the checked impls below.
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct OptionsRequest {
    /// Search term (at most 255 characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<String>,
    /// Page size, 1 to 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Opaque cursor from the previous page (at most 512 characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// Values the options depend on (D58): `values[name]=..` as a string, `values[name][]=..`
    /// as a list of strings. Read them with [`OptionsRequest::value`], [`OptionsRequest::list`]
    /// and [`OptionsRequest::flag`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<BTreeMap<String, serde_json::Value>>,
    /// The record of the edit form whose field asks (D94, `key=`); `None` without one. Read
    /// it through the actor's scope before computing options (the adapter's
    /// `field_options_request`); a filter has no record and ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<crate::common::Key>,
    /// Dependency names whose value was invalid (D58: answer empty items).
    #[serde(skip)]
    invalid: BTreeSet<String>,
    /// A `key` was sent but is no key (D94 item 2: the same `404` as an unknown record).
    #[serde(skip)]
    key_refused: bool,
}

impl OptionsRequest {
    /// Reads a raw query string (without `?`): `search` (control characters become spaces,
    /// then trimmed and cut to 255 characters), `limit` (D42: not an integer or below 1 is
    /// [`DEFAULT_OPTIONS_LIMIT`], above 100 is 100), `cursor` (one longer than 512 characters or with a control
    /// character is dropped: the first page), and `values[name]` and `values[name][]` (D58; plain names only, at most
    /// [`MAX_OPTIONS_VALUES`]; an invalid value is left out and reported by
    /// [`OptionsRequest::has_invalid_values`]). Mixing `values[x]=` and `values[x][]=` keeps
    /// the last form sent. Every other parameter, the
    /// `q=` and `page=` of the old spelling included (Q6), is not read. No input panics, and no
    /// value read holds a control character (U+0000 to U+001F, U+007F to U+009F), which a
    /// database may refuse as a parameter.
    ///
    /// ```
    /// use xitekit_core::OptionsRequest;
    ///
    /// let request = OptionsRequest::parse("search=acm&limit=1000&cursor=eyJpZCI6Mn0&q=x");
    /// assert_eq!(request.search.as_deref(), Some("acm"));
    /// assert_eq!(request.limit(), 100);
    /// assert_eq!(OptionsRequest::parse("limit=1.5").limit(), 20);
    /// assert_eq!(request.cursor.as_deref(), Some("eyJpZCI6Mn0"));
    /// ```
    #[must_use]
    pub fn parse(query: &str) -> Self {
        let mut request = Self {
            search: None,
            limit: None,
            cursor: None,
            values: None,
            key: None,
            invalid: BTreeSet::new(),
            key_refused: false,
        };
        for (name, value) in crate::query::split_query(query).take(crate::query::MAX_QUERY_PAIRS) {
            match name.as_str() {
                "search" => {
                    let term = crate::query::clean_term(&value, MAX_OPTIONS_SEARCH);
                    request.search = Some(term).filter(|term| !term.is_empty());
                }
                // D42: lenient and bounded, never a 422. Not an integer or below 1 is the
                // default, above 100 is 100.
                "limit" => {
                    let digits = value.trim_start_matches('-');
                    let integer = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
                    let positive =
                        integer && !value.starts_with('-') && digits.bytes().any(|b| b != b'0');
                    request.limit = positive.then(|| {
                        digits
                            .parse::<u32>()
                            .map_or(MAX_OPTIONS_LIMIT, |limit| limit.min(MAX_OPTIONS_LIMIT))
                    });
                }
                "cursor" => {
                    request.cursor = Some(value).filter(|cursor| {
                        chars_between(cursor, 1, MAX_CURSOR)
                            && !cursor.chars().any(char::is_control)
                    });
                }
                _ => {
                    let Some(inner) = name.strip_prefix("values[") else {
                        continue;
                    };
                    // D58: `values[name][]=` once per item of a list.
                    let (key, list) = match inner.strip_suffix("][]") {
                        Some(key) => (key, true),
                        None => (inner.strip_suffix(']').unwrap_or_default(), false),
                    };
                    if !is_name(key) {
                        continue;
                    }
                    let values = request.values.get_or_insert_with(BTreeMap::new);
                    if values.len() >= MAX_OPTIONS_VALUES && !values.contains_key(key) {
                        continue;
                    }
                    // D58 validates a dependency value as the field's own value (D41): one with
                    // a control character, longer than 255 characters, or a list longer than
                    // `MAX_LIST_ITEMS` is invalid, so the caller answers empty items.
                    let too_long = matches!(
                        values.get(key),
                        Some(serde_json::Value::Array(items)) if list && items.len() >= MAX_LIST_ITEMS
                    );
                    if too_long
                        || value.chars().any(char::is_control)
                        || value.chars().count() > MAX_OPTIONS_SEARCH
                    {
                        values.remove(key);
                        request.invalid.insert(key.to_owned());
                        continue;
                    }
                    if request.invalid.contains(key) {
                        continue;
                    }
                    if list {
                        let entry = values
                            .entry(key.to_owned())
                            .or_insert_with(|| serde_json::Value::Array(vec![]));
                        match entry {
                            serde_json::Value::Array(items) => items.push(value.into()),
                            scalar => *scalar = serde_json::Value::Array(vec![value.into()]),
                        }
                    } else {
                        values.insert(key.to_owned(), value.into());
                    }
                }
            }
        }
        // D94: one `key`, a valid key, looked for in every pair (a key past the pair cap is
        // still a key); a repeated, bracketed or malformed one is refused (404).
        let mut keys = crate::query::split_query(query)
            .filter(|(name, _)| name == "key" || name.starts_with("key["));
        match (keys.next(), keys.next()) {
            (None, _) => {}
            (Some((name, value)), None) if name == "key" => {
                request.key = crate::common::Key::from_url(&value);
                request.key_refused = request.key.is_none();
            }
            _ => request.key_refused = true,
        }
        request
    }

    /// The request without its `key`, for a filter's options or a form that cannot edit a
    /// record: they have no record and ignore it (D94 items 1 and 5).
    #[must_use]
    pub fn without_key(mut self) -> Self {
        self.key = None;
        self.key_refused = false;
        self
    }

    /// Whether a `key` was sent that is no key: repeated, bracketed (`key[..]`), empty, `.`,
    /// `..`, longer than 191 characters or with `/` or `\\` (D94 item 2). Answer it as an
    /// unknown record (`404`) on a form field's options; a filter ignores it.
    #[must_use]
    pub fn key_refused(&self) -> bool {
        self.key_refused
    }

    /// The dependency values the options of form field `field` may use (D94 item 4, D58,
    /// D150): only the names in `field.depends_on`, each a field of `form` (built for this actor
    /// and record). A dependency on a `readonly` or `disabled` field takes its `stored` value,
    /// never the sent one; a dependency on a field the actor cannot see (not sent, `masked`,
    /// `sensitive`, a password input) is absent (empty) whatever was sent, never its stored
    /// value; the others keep the sent value as [`OptionsRequest::values`] decoded it. A value
    /// a dependency with static `options` (select, radio, checkbox) does not offer is absent
    /// too, validated as the field's own value (compared as text, a list only for a `multiple`
    /// field). What is kept is still untrusted: scope by it, never widen. `stored` holds the
    /// record's raw values. Without a record, and to answer the options, use
    /// [`for_field`](Self::for_field).
    #[must_use]
    pub fn values_for_options(
        &self,
        form: &Form,
        field: &Field,
        stored: &serde_json::Map<String, serde_json::Value>,
    ) -> BTreeMap<String, serde_json::Value> {
        self.dependency_values(form, field, Some(stored)).0
    }

    /// The usable dependency values, and the names refused outright (an unseen dependency, a
    /// value its field does not offer): those answer empty items even when optional.
    fn dependency_values(
        &self,
        form: &Form,
        field: &Field,
        record: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> (BTreeMap<String, serde_json::Value>, BTreeSet<String>) {
        let sent = self.values.as_ref();
        let mut values = BTreeMap::new();
        let mut refused = BTreeSet::new();
        for name in field.depends_on.iter().flatten() {
            let Some(dependency) = form.fields.iter().find(|other| other.name == *name) else {
                refused.insert(name.clone());
                continue;
            };
            let seen = crate::resolve::seen(dependency);
            let value = match record {
                _ if crate::resolve::editable(dependency) => sent.and_then(|sent| sent.get(name)),
                Some(stored) if seen => stored.get(name),
                None if seen => sent.and_then(|sent| sent.get(name)),
                _ => {
                    refused.insert(name.clone());
                    continue;
                }
            };
            let Some(value) = value else {
                continue;
            };
            if offered(dependency, value) {
                values.insert(name.clone(), value.clone());
            } else {
                refused.insert(name.clone());
            }
        }
        (values, refused)
    }

    /// This request with only the dependency values the options of `field` may use (D150):
    /// answer a field's options with it, so a value the actor could not send, see or pick
    /// never reaches a dependency rule. `record` is the stored values of the record the `key`
    /// reached (`None` without a key). With a record it is
    /// [`values_for_options`](Self::values_for_options); without one a seen `readonly`
    /// dependency keeps its sent value (there is no stored one to read, D150 item 2), still
    /// checked as the field's own value. Stored numbers and booleans read as their wire text
    /// (`10`, `1`/`0`). An unseen dependency, a value its field does not offer and an invalid
    /// sent value mark the request invalid, so even an optional dependency answers empty
    /// items (never the unfiltered list). Every other dependency name is dropped, and so are
    /// the invalid markers of names the field does not depend on.
    #[must_use]
    pub fn for_field(
        &self,
        form: &Form,
        field: &Field,
        record: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Self {
        let (values, refused) = self.dependency_values(form, field, record);
        let values: BTreeMap<String, serde_json::Value> = values
            .into_iter()
            .filter_map(|(name, value)| Some((name, wire_text(&value)?)))
            .collect();
        let mut request = self.clone();
        request.invalid.retain(|name| {
            field
                .depends_on
                .iter()
                .flatten()
                .any(|depends| depends == name)
                && !values.contains_key(name)
        });
        request.invalid.extend(refused);
        request.values = (!values.is_empty()).then_some(values);
        request
    }

    /// Whether a dependency value was invalid (a control character, more than 255 characters,
    /// a list of more than [`MAX_LIST_ITEMS`] items). D58: answer empty items, never a 422. An
    /// invalid value is not in `values`, so check this first: a missing value reads as empty.
    #[must_use]
    pub fn has_invalid_values(&self) -> bool {
        !self.invalid.is_empty()
    }

    /// The single dependency value `name` (D58): `None` when it was not sent or is empty
    /// (`null`, an absent value and an empty list are all sent empty), or when a list came.
    #[must_use]
    pub fn value(&self, name: &str) -> Option<&str> {
        self.values
            .as_ref()?
            .get(name)?
            .as_str()
            .filter(|value| !value.is_empty())
    }

    /// The list dependency value `name` (D58: `values[name][]=` per item); empty when it was
    /// not sent or sent empty. A single value reads as a list of one.
    #[must_use]
    pub fn list(&self, name: &str) -> Vec<&str> {
        match self.values.as_ref().and_then(|values| values.get(name)) {
            Some(serde_json::Value::Array(items)) => items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .filter(|item| !item.is_empty())
                .collect(),
            Some(serde_json::Value::String(value)) if !value.is_empty() => vec![value.as_str()],
            _ => vec![],
        }
    }

    /// The boolean dependency value `name` (D58: `1` or `0`); `None` when empty or not a
    /// boolean, so the application answers empty items rather than a 422.
    #[must_use]
    pub fn flag(&self, name: &str) -> Option<bool> {
        match self.value(name)? {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        }
    }

    /// The page size: `limit`, or [`DEFAULT_OPTIONS_LIMIT`].
    #[must_use]
    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(DEFAULT_OPTIONS_LIMIT)
    }

    /// Why this request breaks the schema, if it does.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if self
            .search
            .as_ref()
            .is_some_and(|search| search.chars().count() > MAX_OPTIONS_SEARCH)
        {
            return Some("options `search` is longer than 255 characters".into());
        }
        if self
            .limit
            .is_some_and(|limit| !(1..=MAX_OPTIONS_LIMIT).contains(&limit))
        {
            return Some("options `limit` is not 1 to 100".into());
        }
        if self
            .cursor
            .as_ref()
            .is_some_and(|cursor| cursor.chars().count() > MAX_CURSOR)
        {
            return Some("options `cursor` is longer than 512 characters".into());
        }
        None
    }
}

impl Serialize for OptionsRequest {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        OptionsRequest::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for OptionsRequest {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let request = OptionsRequest::deserialize(deserializer)?;
        match request.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(request),
        }
    }
}

/// One page of options (`options.schema.json`): items already scoped and authorized for the
/// actor, whether more follow, and the cursor of the next page (`null` on the last).
///
/// ```
/// use xitekit_core::{OptionsResponse, SelectOption};
///
/// let page = OptionsResponse::page([SelectOption::new(1, "Acme")], "eyJpZCI6MX0");
/// assert_eq!(serde_json::to_value(&page).unwrap()["hasMore"], true);
/// let last = OptionsResponse::last([]);
/// assert_eq!(serde_json::to_string(&last).unwrap(), r#"{"items":[],"hasMore":false,"cursor":null}"#);
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
// `remote = "Self"`: the derives become inherent functions wrapped by the checked impls below.
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct OptionsResponse {
    /// Options.
    pub items: Vec<SelectOption>,
    /// More pages follow.
    pub has_more: bool,
    /// Cursor of the next page; `Some(None)` is `null`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub cursor: Option<Option<String>>,
}

impl OptionsResponse {
    /// A page followed by more, from `cursor` on.
    pub fn page(items: impl IntoIterator<Item = SelectOption>, cursor: impl Into<String>) -> Self {
        Self {
            items: items.into_iter().collect(),
            has_more: true,
            cursor: Some(Some(cursor.into())),
        }
    }

    /// The last page (`hasMore: false`, `cursor: null`).
    pub fn last(items: impl IntoIterator<Item = SelectOption>) -> Self {
        Self {
            items: items.into_iter().collect(),
            has_more: false,
            cursor: Some(None),
        }
    }

    /// Why this page may not be sent, if it may not: a cursor longer than 512 characters, an
    /// option value that is not a string, safe integer or boolean.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if let Some(Some(cursor)) = &self.cursor
            && cursor.chars().count() > MAX_CURSOR
        {
            return Some("options `cursor` is longer than 512 characters".into());
        }
        self.items.iter().find_map(|option| {
            let ok = match &option.value {
                serde_json::Value::String(_) | serde_json::Value::Bool(_) => true,
                serde_json::Value::Number(number) => number
                    .as_i64()
                    .is_some_and(|int| crate::number::SafeInt::new(int).is_some()),
                _ => false,
            };
            (!ok).then(|| {
                format!(
                    "option value `{}` is not a string, safe integer or boolean",
                    option.value
                )
            })
        })
    }
}

impl Serialize for OptionsResponse {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        OptionsResponse::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for OptionsResponse {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let response = OptionsResponse::deserialize(deserializer)?;
        match response.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(response),
        }
    }
}

impl Table {
    /// The filter whose async options are named `name` (`source.options`), if the actor is
    /// sent it: not hidden, not of a hidden or masked column. An options endpoint answers 404
    /// for any other name, before it checks the actor's ability.
    #[must_use]
    pub fn options_filter(&self, name: &str) -> Option<&Filter> {
        self.query_scope()
            .filters
            .into_iter()
            .find(|filter| filter.options_name() == Some(name))
    }
}

impl Form {
    /// The `file` or `media_gallery` field `name`, if the actor is sent it (not hidden, not
    /// `visible: false`). Its upload endpoint (`POST {endpoint}/upload/{name}`) answers 404 for
    /// any other name, and a save leaves the media of any other name untouched (D69).
    #[must_use]
    pub fn upload_field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|field| {
            field.name == name
                && matches!(field.field_type, FieldType::File | FieldType::MediaGallery)
                && field.is_visible()
                && field.visible != Some(false)
        })
    }

    /// The `async_select` field whose options are named `name` (`source.options`), if the
    /// actor is sent it: not hidden, not masked. A form's options endpoint
    /// (`GET {endpoint}/options/{name}`) answers 404 for any other name, before it checks the
    /// actor's ability. The values of the fields it depends on come as `values[name]=..`
    /// ([`OptionsRequest::values`]).
    #[must_use]
    pub fn options_field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|field| {
            field.field_type == FieldType::AsyncSelect
                && field
                    .source
                    .as_ref()
                    .is_some_and(|source| source.options == name)
                && field.is_visible()
                && field.visible != Some(false)
                && field.masked != Some(true)
        })
    }
}

/// Whether a dependency with static `options` (select, radio, checkbox) offers `value`,
/// compared as text (D150: a dependency is validated as the field's own value); a list only
/// for a `multiple` field, every item offered. Other fields take any value here.
fn offered(dependency: &Field, value: &serde_json::Value) -> bool {
    if dependency.field_type == FieldType::AsyncSelect {
        return true;
    }
    let Some(options) = &dependency.options else {
        return true;
    };
    let picks = |item: &serde_json::Value| {
        let Some(item) = wire_text(item) else {
            return false;
        };
        options
            .iter()
            .any(|option| wire_text(&option.value).is_some_and(|value| value == item))
    };
    match value {
        serde_json::Value::Array(items) => {
            dependency.multiple == Some(true) && items.iter().all(picks)
        }
        serde_json::Value::Null => true,
        serde_json::Value::String(text) if text.is_empty() => true,
        other => picks(other),
    }
}

/// A dependency value as the query carries it (D58): text as is, a number in decimal, a
/// boolean as `1` or `0`, a list item by item; `None` for `null` and other shapes.
fn wire_text(value: &serde_json::Value) -> Option<serde_json::Value> {
    use serde_json::Value;
    match value {
        Value::String(_) => Some(value.clone()),
        Value::Number(number) => Some(Value::String(number.to_string())),
        Value::Bool(flag) => Some(Value::String(if *flag { "1" } else { "0" }.to_owned())),
        Value::Array(items) => items
            .iter()
            .map(|item| match wire_text(item)? {
                Value::Array(_) => None,
                text => Some(text),
            })
            .collect::<Option<Vec<_>>>()
            .map(Value::Array),
        _ => None,
    }
}

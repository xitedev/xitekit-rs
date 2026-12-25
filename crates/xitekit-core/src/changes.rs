//! The `changes` detail block and the change-log rules shared by every backend (D249).
//!
//! A [`ChangesBlock`] shows the fields one change-log entry changed, for the actor: fields the
//! actor may not see are absent, masked ones ([`ChangeItem::masked`]) carry no value.
//! [`change_log_secret`] is the name rule that keeps a value out of the change log, and
//! [`change_log_text`] the display text of a stored value.
//!
//! ```
//! use xitekit_core::{ChangeEvent, ChangeItem, ChangesBlock, Detail, Page};
//!
//! let detail = Detail::new("change-log.show", "Item #1", "/_xk/change-log/2", 2).block(
//!     ChangesBlock::new("changes", ChangeEvent::Updated)
//!         .title("Changes")
//!         .item(ChangeItem::shown("price", "Price", Some("10.00".into()), Some("12.50".into())))
//!         .item(ChangeItem::masked("api_token", "API token")),
//! );
//! let json = serde_json::to_value(Page::detail(detail)).unwrap();
//! let items = &json["schema"]["blocks"][0]["items"];
//! assert_eq!(items[0]["old"], "10.00");
//! assert_eq!(items[1]["masked"], true);
//! assert!(items[1].get("new").is_none());
//! ```

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::ColumnRef;
use crate::access::{Gate, gate_builders};
use crate::common::{MAX_PLAIN_TEXT, is_identifier, is_name};
use crate::detail::{InvalidDetail, check_label, check_plain, invalid};

/// Most items in a changes block.
pub const MAX_CHANGE_ITEMS: usize = 200;

/// Longest display text of a stored value, in code points (D249 item 10).
pub const MAX_CHANGE_TEXT: usize = 1000;

/// D250 items 1 and 6: whether `name` may name an application's own change-log event or a log
/// (`change-log.schema.json#/$defs/ownEvent`): lower-case ASCII letters, digits and `_`, starting
/// with a letter, at most 64 characters. An own event is also none of `created`, `updated` and
/// `deleted`, which the caller checks.
///
/// ```
/// use xitekit_core::change_log_name;
///
/// assert!(change_log_name("price_checked"));
/// assert!(!change_log_name("Put on sale"));
/// assert!(!change_log_name("published\n"));
/// ```
#[must_use]
pub fn change_log_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    (1..=64).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
}

/// Whether an attribute name is secret by name alone (D249 item 3, `changeLogSecret`): the
/// name is normalized (acronym and camelCase runs split, lower-cased, every run of other
/// characters one `_`) and is secret when one of its words is `password`, `passwd`,
/// `passcode`, `secret`, `token`, `pin`, `apikey`, `credential`, `credentials`, `hash` or
/// `salt`, when it starts with `password`, `otp`, `recovery` or `two_factor`, or when it ends
/// with `_key`.
///
/// ```
/// use xitekit_core::change_log_secret;
///
/// assert!(change_log_secret("apiToken"));
/// assert!(change_log_secret("stripe_key"));
/// assert!(!change_log_secret("pinned"));
/// ```
#[must_use]
pub fn change_log_secret(name: &str) -> bool {
    let snake = snake(name);
    if snake.split('_').any(|word| {
        [
            "password",
            "passwd",
            "passcode",
            "secret",
            "token",
            "pin",
            "apikey",
            "credential",
            "credentials",
            "hash",
            "salt",
        ]
        .contains(&word)
    }) {
        return true;
    }
    ["password", "otp", "recovery", "two_factor"]
        .iter()
        .any(|prefix| snake.starts_with(prefix))
        || snake.ends_with("_key")
}

/// `HTTPServer2FAToken` → `http_server2_fa_token`, as the spec's normalization does.
fn snake(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut split = String::with_capacity(name.len() + 8);
    for (i, &c) in chars.iter().enumerate() {
        if i > 0 && c.is_ascii_uppercase() {
            let previous = chars[i - 1];
            let next_lower = chars.get(i + 1).is_some_and(char::is_ascii_lowercase);
            // `ABCDef`: `ABC_Def`; `abC` / `1C`: `ab_C` / `1_C`.
            if (previous.is_ascii_uppercase() && next_lower)
                || previous.is_ascii_lowercase()
                || previous.is_ascii_digit()
            {
                split.push('_');
            }
        }
        split.push(c);
    }
    let mut snake = String::with_capacity(split.len());
    let mut gap = false;
    for c in split.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if gap && !snake.is_empty() {
                snake.push('_');
            }
            gap = false;
            snake.push(c);
        } else {
            gap = true;
        }
    }
    snake
}

/// The display text of a stored value (D249 item 10): `None` for `null`, a string as stored, a
/// number as its decimal text, a boolean `true` or `false`, anything else its canonical JSON
/// (keys sorted); a text longer than [`MAX_CHANGE_TEXT`] code points is cut to 999 and `…`.
#[must_use]
pub fn change_log_text(value: &serde_json::Value) -> Option<String> {
    let text = match value {
        serde_json::Value::Null => return None,
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Number(number) => number.to_string(),
        serde_json::Value::Bool(flag) => flag.to_string(),
        other => canonical_json(other),
    };
    Some(if text.chars().count() > MAX_CHANGE_TEXT {
        let mut cut: String = text.chars().take(MAX_CHANGE_TEXT - 1).collect();
        cut.push('…');
        cut
    } else {
        text
    })
}

/// `value` as JSON with every object's keys sorted.
#[must_use]
pub fn canonical_json(value: &serde_json::Value) -> String {
    fn sorted(value: &serde_json::Value) -> serde_json::Value {
        match value {
            serde_json::Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                let mut out = serde_json::Map::new();
                for key in keys {
                    out.insert(key.clone(), sorted(&map[key]));
                }
                serde_json::Value::Object(out)
            }
            serde_json::Value::Array(items) => {
                serde_json::Value::Array(items.iter().map(sorted).collect())
            }
            other => other.clone(),
        }
    }
    // A `serde_json::Map` keeps insertion order or sorts, depending on features; written by
    // hand so the order is the sorted one either way.
    fn write(value: &serde_json::Value, out: &mut String) {
        match value {
            serde_json::Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                out.push('{');
                for (index, key) in keys.into_iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    out.push_str(&serde_json::Value::String(key.clone()).to_string());
                    out.push(':');
                    write(&map[key], out);
                }
                out.push('}');
            }
            serde_json::Value::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    write(item, out);
                }
                out.push(']');
            }
            other => out.push_str(&other.to_string()),
        }
    }
    let mut out = String::new();
    write(&sorted(value), &mut out);
    out
}

/// The event of a change-log entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeEvent {
    /// The record was created: items carry no `old`.
    Created,
    /// The record was updated.
    Updated,
    /// The record was deleted: items carry no `new`.
    Deleted,
}

impl ChangeEvent {
    /// The stored event name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Updated => "updated",
            Self::Deleted => "deleted",
        }
    }

    /// The event of a stored name, `None` for any other.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "created" => Some(Self::Created),
            "updated" => Some(Self::Updated),
            "deleted" => Some(Self::Deleted),
            _ => None,
        }
    }
}

/// One changed field of a [`ChangesBlock`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ChangeItem {
    /// The attribute name.
    pub name: String,
    /// The field label (plain text, not empty).
    pub label: String,
    /// The display texts before and after (`None` for an empty value), or `None` when masked.
    pub values: Option<(Option<String>, Option<String>)>,
}

impl ChangeItem {
    /// A shown item: the display texts before and after ([`change_log_text`]). The block's
    /// event decides which of them go out.
    pub fn shown(
        name: impl ColumnRef,
        label: impl Into<String>,
        old: Option<String>,
        new: Option<String>,
    ) -> Self {
        Self {
            name: name.into_column_name(),
            label: label.into(),
            values: Some((old, new)),
        }
    }

    /// A masked item: its name and label, no value (a sensitive field without the unmask
    /// ability, or a secret).
    pub fn masked(name: impl ColumnRef, label: impl Into<String>) -> Self {
        Self {
            name: name.into_column_name(),
            label: label.into(),
            values: None,
        }
    }

    /// Whether the item carries no value.
    #[must_use]
    pub fn is_masked(&self) -> bool {
        self.values.is_none()
    }
}

/// `changes`: the fields one change-log entry changed (D249 item 10). Sent with its items as
/// they are, also with none (a `created` or `deleted` entry whose fields the actor may not
/// see); send it only to renderers pinned on spec 1.9.0 or later.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ChangesBlock {
    /// Identifier, unique among the page's blocks.
    pub id: String,
    /// Title (not empty).
    pub title: Option<String>,
    /// Description.
    pub description: Option<String>,
    /// Grid columns the block covers.
    pub span: Option<u8>,
    /// The entry's event.
    pub event: ChangeEvent,
    /// Items, in field declaration order.
    pub items: Vec<ChangeItem>,
    pub(crate) gate: Gate,
}

gate_builders!(ChangesBlock);

impl ChangesBlock {
    /// An empty changes block `id` of an entry of `event`.
    pub fn new(id: impl Into<String>, event: ChangeEvent) -> Self {
        Self {
            id: id.into(),
            title: None,
            description: None,
            span: None,
            event,
            items: Vec::new(),
            gate: Gate::default(),
        }
    }

    /// Title (not empty).
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Description.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Grid columns the block covers (at most `grid.cols`); the full row without it.
    #[must_use]
    pub fn span(mut self, span: u8) -> Self {
        self.span = Some(span);
        self
    }

    /// Add an item.
    #[must_use]
    pub fn item(mut self, item: ChangeItem) -> Self {
        self.items.push(item);
        self
    }

    /// Add items.
    #[must_use]
    pub fn items(mut self, items: impl IntoIterator<Item = ChangeItem>) -> Self {
        self.items.extend(items);
        self
    }

    pub(crate) fn check(&self) -> Result<(), InvalidDetail> {
        let what = format!("changes block `{}`", self.id);
        if !is_identifier(&self.id) {
            return Err(invalid(format!("{what}: the id is not an identifier")));
        }
        if let Some(title) = &self.title {
            check_label(&format!("{what} title"), title)?;
        }
        check_plain(&format!("{what} description"), self.description.as_ref())?;
        if self.items.len() > MAX_CHANGE_ITEMS {
            return Err(invalid(format!(
                "{what} has {} items, more than {MAX_CHANGE_ITEMS}",
                self.items.len()
            )));
        }
        let mut names = BTreeSet::new();
        for item in &self.items {
            if !is_name(&item.name) {
                return Err(invalid(format!(
                    "{what}: item name `{}` is not a name",
                    item.name.escape_debug()
                )));
            }
            if !names.insert(item.name.as_str()) {
                return Err(invalid(format!("{what}: item `{}` twice", item.name)));
            }
            check_label(&format!("{what} item `{}` label", item.name), &item.label)?;
            if let Some((old, new)) = &item.values {
                // D249 item 3: a value under a secret name never goes out.
                if change_log_secret(&item.name) {
                    return Err(invalid(format!(
                        "{what}: item `{}` has a secret name and must be masked",
                        item.name
                    )));
                }
                for text in [old, new].into_iter().flatten() {
                    if text.chars().count() > MAX_PLAIN_TEXT {
                        return Err(invalid(format!(
                            "{what}: a value of item `{}` is longer than {MAX_PLAIN_TEXT} characters",
                            item.name
                        )));
                    }
                }
            }
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub(crate) struct ChangesOut<'a> {
    #[serde(rename = "type")]
    block_type: &'static str,
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    span: Option<u8>,
    event: ChangeEvent,
    items: Vec<ItemOut<'a>>,
}

#[derive(Serialize)]
struct ItemOut<'a> {
    name: &'a str,
    label: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    old: Option<&'a Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    new: Option<&'a Option<String>>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    masked: bool,
}

impl<'a> ChangesOut<'a> {
    pub(crate) fn of(block: &'a ChangesBlock) -> Self {
        let event = block.event;
        Self {
            block_type: "changes",
            id: &block.id,
            title: block.title.as_ref(),
            description: block.description.as_ref(),
            span: block.span,
            event,
            items: block
                .items
                .iter()
                .map(|item| match &item.values {
                    None => ItemOut {
                        name: &item.name,
                        label: &item.label,
                        old: None,
                        new: None,
                        masked: true,
                    },
                    Some((old, new)) => ItemOut {
                        name: &item.name,
                        label: &item.label,
                        old: (event != ChangeEvent::Created).then_some(old),
                        new: (event != ChangeEvent::Deleted).then_some(new),
                        masked: false,
                    },
                })
                .collect(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChangesWire {
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    span: Option<u8>,
    event: ChangeEvent,
    items: Vec<ItemWire>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemWire {
    name: String,
    label: String,
    #[serde(default, deserialize_with = "present")]
    old: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    new: Option<Option<String>>,
    #[serde(default)]
    masked: Option<bool>,
}

/// A key that is present, `null` included: `Some(None)` for `null`.
fn present<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(deserializer).map(Some)
}

impl ChangesWire {
    pub(crate) fn into_block(self) -> Result<ChangesBlock, String> {
        let event = self.event;
        let mut items = Vec::with_capacity(self.items.len());
        for item in self.items {
            let values = match (item.masked, item.old, item.new) {
                (Some(true), None, None) => None,
                (Some(_), _, _) => {
                    return Err(format!(
                        "changes item `{}`: `masked` is `true` and carries no value",
                        item.name
                    ));
                }
                (None, old, new) => {
                    if event == ChangeEvent::Created && old.is_some() {
                        return Err(format!(
                            "changes item `{}`: a created item has no old",
                            item.name
                        ));
                    }
                    if event == ChangeEvent::Deleted && new.is_some() {
                        return Err(format!(
                            "changes item `{}`: a deleted item has no new",
                            item.name
                        ));
                    }
                    Some((old.flatten(), new.flatten()))
                }
            };
            items.push(ChangeItem {
                name: item.name,
                label: item.label,
                values,
            });
        }
        let block = ChangesBlock {
            id: self.id,
            title: self.title,
            description: self.description,
            span: self.span,
            event,
            items,
            gate: Gate::default(),
        };
        block.check().map_err(|error| error.0)?;
        Ok(block)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_change_log_name_is_the_own_event_pattern() {
        assert!(change_log_name("a"));
        assert!(change_log_name(&format!("a{}", "b".repeat(63))));
        assert!(!change_log_name(&format!("a{}", "b".repeat(64))));
        for name in ["", "_a", "1a", "é", "aé", "A", "a-b", "a b"] {
            assert!(!change_log_name(name), "{name:?}");
        }
    }

    use super::*;

    #[test]
    fn the_spec_vectors_hold() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../vendor/xitekit-spec/fixtures/change-log-secret/names/case.json"
        );
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let case: serde_json::Value = serde_json::from_str(&text).unwrap();
        let vectors = case["vectors"].as_array().expect("vectors");
        assert!(!vectors.is_empty());
        for vector in vectors {
            let name = vector["input"]["name"].as_str().unwrap();
            assert_eq!(
                change_log_secret(name),
                vector["expected"].as_bool().unwrap(),
                "{name}"
            );
        }
    }

    #[test]
    fn texts_are_cut_at_a_thousand_code_points() {
        let long = "é".repeat(1001);
        let text = change_log_text(&serde_json::Value::String(long)).unwrap();
        assert_eq!(text.chars().count(), 1000);
        assert!(text.ends_with('…'));
        assert_eq!(
            change_log_text(&serde_json::json!({"b": 1, "a": [true, null]})).as_deref(),
            Some(r#"{"a":[true,null],"b":1}"#)
        );
        assert_eq!(
            change_log_text(&serde_json::json!(12.5)).as_deref(),
            Some("12.5")
        );
    }

    #[test]
    fn a_shown_secret_fails_the_check() {
        let block = ChangesBlock::new("changes", ChangeEvent::Updated).item(ChangeItem::shown(
            "api_token",
            "Token",
            None,
            Some("x".into()),
        ));
        assert!(block.check().is_err());
    }
}

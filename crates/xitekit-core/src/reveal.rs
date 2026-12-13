//! Reveal v1 (`reveal.schema.json`, §6a.5, §8.16): `POST {endpoint}/reveal {key, column}`
//! returns the raw value of one masked cell, and every successful call writes an audit entry
//! (`common.schema.json#/$defs/auditEntry`).
//!
//! Order of checks: the column must be a `revealable` masked column the actor is sent (else
//! there is no reveal target), the row is loaded through the actor's scope (`404`), the reveal
//! right is checked (`403`), the audit entry is written, and only then the value goes out.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::column::Column;
use crate::common::{Key, is_identifier, is_name};
use crate::money::{Money, Phone};
use crate::number::SafeInt;
use crate::table::Table;

/// The body of `POST {endpoint}/reveal` (`reveal.schema.json#/$defs/request`): the row key and
/// the column name, checked both ways.
///
/// ```
/// use xitekit_core::{Key, RevealRequest};
///
/// let request: RevealRequest = serde_json::from_str(r#"{"key":7,"column":"phone"}"#).unwrap();
/// assert_eq!(request.key, Key::from(7));
/// assert!(serde_json::from_str::<RevealRequest>(r#"{"key":7,"column":"a b"}"#).is_err());
/// assert!(serde_json::from_str::<RevealRequest>(r#"{"key":"../x","column":"phone"}"#).is_err());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, remote = "Self")]
#[non_exhaustive]
pub struct RevealRequest {
    /// Row key.
    pub key: Key,
    /// Column name.
    pub column: String,
}

impl RevealRequest {
    /// The cell `column` of row `key`.
    pub fn new(key: impl Into<Key>, column: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            column: column.into(),
        }
    }

    fn problem(&self) -> Option<String> {
        if let Some(problem) = self.key.problem() {
            return Some(format!("reveal: {problem}"));
        }
        (!is_name(&self.column)).then(|| {
            format!(
                "reveal: column `{}` is not a name",
                self.column.escape_debug()
            )
        })
    }
}

impl Serialize for RevealRequest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        Self::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for RevealRequest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let request = Self::deserialize(deserializer)?;
        match request.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(request),
        }
    }
}

/// The raw value of a revealed cell (`reveal.schema.json`, `value`). Fractions travel as
/// decimal strings ([`RevealValue::Text`]), one encoding per figure (D19).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RevealValue {
    /// `null`.
    Null,
    /// Boolean.
    Bool(bool),
    /// Safe integer.
    Int(SafeInt),
    /// Text (including a decimal string).
    Text(String),
    /// Money (`money.schema.json`).
    Money(Money),
    /// Phone (`phone.schema.json`).
    Phone(Phone),
}

impl From<&str> for RevealValue {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<String> for RevealValue {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<bool> for RevealValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<SafeInt> for RevealValue {
    fn from(value: SafeInt) -> Self {
        Self::Int(value)
    }
}

impl From<Money> for RevealValue {
    fn from(value: Money) -> Self {
        Self::Money(value)
    }
}

impl From<Phone> for RevealValue {
    fn from(value: Phone) -> Self {
        Self::Phone(value)
    }
}

impl Serialize for RevealValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Null => serializer.serialize_unit(),
            Self::Bool(flag) => serializer.serialize_bool(*flag),
            Self::Int(int) => int.serialize(serializer),
            Self::Text(text) => serializer.serialize_str(text),
            Self::Money(money) => money.serialize(serializer),
            Self::Phone(phone) => phone.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for RevealValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        use serde_json::Value;

        let value = Value::deserialize(deserializer)?;
        Ok(match value {
            Value::Null => Self::Null,
            Value::Bool(flag) => Self::Bool(flag),
            Value::String(text) => Self::Text(text),
            Value::Number(number) => Self::Int(
                number
                    .as_i64()
                    .and_then(SafeInt::new)
                    .ok_or_else(|| D::Error::custom("reveal: a number is a safe integer"))?,
            ),
            Value::Object(ref map) if map.contains_key("amount") => {
                Self::Money(serde_json::from_value(value).map_err(D::Error::custom)?)
            }
            Value::Object(_) => {
                Self::Phone(serde_json::from_value(value).map_err(D::Error::custom)?)
            }
            Value::Array(_) => return Err(D::Error::custom("reveal: a value is not a list")),
        })
    }
}

/// The answer of a reveal (`reveal.schema.json`): `{value}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct RevealResponse {
    /// The raw value.
    pub value: RevealValue,
}

impl RevealResponse {
    /// `{value}`.
    pub fn new(value: impl Into<RevealValue>) -> Self {
        Self {
            value: value.into(),
        }
    }
}

/// A server-side audit record of a reveal (`common.schema.json#/$defs/auditEntry`). It is never
/// sent to the client; serde writes it for the application's audit log and checks it both ways.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, remote = "Self")]
#[non_exhaustive]
pub struct AuditEntry {
    /// Always `reveal`.
    pub action: AuditAction,
    /// The actor's key.
    pub actor: Key,
    /// The resource (an identifier such as `users`, usually the table id).
    pub resource: String,
    /// The row key.
    pub key: Key,
    /// The column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<String>,
    /// When, a UTC instant such as `2026-01-31T12:00:00Z`.
    pub at: String,
}

/// The action of an [`AuditEntry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum AuditAction {
    /// A masked value was revealed.
    Reveal,
}

impl AuditEntry {
    /// The audit entry of revealing `request` to `actor` in `resource` at `at`.
    ///
    /// # Errors
    ///
    /// When `resource` is not an identifier, `at` is not a UTC instant, or a key breaks the key
    /// rule: the entry could not be written, so the value must not go out.
    pub fn reveal(
        actor: impl Into<Key>,
        resource: impl Into<String>,
        request: &RevealRequest,
        at: impl Into<String>,
    ) -> Result<Self, String> {
        let entry = Self {
            action: AuditAction::Reveal,
            actor: actor.into(),
            resource: resource.into(),
            key: request.key.clone(),
            column: Some(request.column.clone()),
            at: at.into(),
        };
        match entry.problem() {
            Some(problem) => Err(problem),
            None => Ok(entry),
        }
    }

    fn problem(&self) -> Option<String> {
        if let Some(problem) = self.actor.problem().or_else(|| self.key.problem()) {
            return Some(format!("audit: {problem}"));
        }
        if !is_identifier(&self.resource) {
            return Some(format!(
                "audit: resource `{}` is not an identifier",
                self.resource.escape_debug()
            ));
        }
        if self
            .column
            .as_deref()
            .is_some_and(|column| !is_name(column))
        {
            return Some("audit: column is not a name".into());
        }
        (!crate::form::is_instant(&self.at))
            .then(|| format!("audit: `{}` is not a UTC instant", self.at.escape_debug()))
    }
}

impl Serialize for AuditEntry {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        Self::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for AuditEntry {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entry = Self::deserialize(deserializer)?;
        match entry.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(entry),
        }
    }
}

impl Table {
    /// The column `name` when the actor may ask to reveal it: sent (visible, permissions held),
    /// masked and `revealable`. Any other name has no reveal target. Call it on the table as
    /// authorized; the reveal right itself is still the handler's check (`403`).
    #[must_use]
    pub fn revealable_column(&self, name: &str) -> Option<&Column> {
        // Stack children included: a child is reached only through a visible stack.
        self.columns
            .iter()
            .filter(|column| column.is_visible())
            .flat_map(Column::cell_columns)
            .find(|column| {
                column.name == name
                    && column.is_visible()
                    && column.is_masked()
                    && column.revealable == Some(true)
            })
    }
}

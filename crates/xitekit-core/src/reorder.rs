//! The reorder request of a table with `sortableRows` (`table.schema.json#/$defs/reorderRequest`,
//! §8.3.2, S9, D34): `POST {endpoint}/reorder` with `{op: "up" | "down", key}` or
//! `{op: "order", keys}`.
//!
//! This module reads and writes the request only. Moving rows is the application's: every key
//! goes through the actor scope first (any key outside it is `404` for the whole call, nothing
//! changes), then the reorder ability is checked (`403`), and success is `204` without a body
//! (S9). `up` / `down` swap the order value of `key` with its neighbour among the rows the actor
//! can see (nothing changes at the edge); `order` takes the order values the rows of `keys`
//! already hold, sorts them ascending and assigns them to `keys` in the given order.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::common::Key;

/// Most keys of one `order` request. The schema sets no maximum; a drag and drop reorders the
/// rows of one page, and a page has at most 500 rows (`perPage`, §8.1).
pub const MAX_REORDER_KEYS: usize = 500;

/// A reorder request (`table.schema.json#/$defs/reorderRequest`, D34), checked when it is read
/// and when it is written: every key is a `common.schema.json#/$defs/key` (a safe integer, or a
/// string of 1 to 191 characters that is not `.` or `..` and has no `/` or `\`), and `order`
/// names at least two and at most [`MAX_REORDER_KEYS`] keys, none twice.
///
/// ```
/// use xitekit_core::{Key, ReorderRequest};
///
/// let request: ReorderRequest = serde_json::from_str(r#"{"op":"order","keys":[5,3,1]}"#).unwrap();
/// assert_eq!(request.keys(), [Key::from(5), Key::from(3), Key::from(1)]);
/// assert!(serde_json::from_str::<ReorderRequest>(r#"{"op":"order","keys":[5]}"#).is_err());
///
/// let up = ReorderRequest::Up(Key::from(2));
/// assert_eq!(serde_json::to_value(&up).unwrap(), serde_json::json!({"op": "up", "key": 2}));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReorderRequest {
    /// `{op: "up", key}`: move the row one place up (moveUp).
    Up(Key),
    /// `{op: "down", key}`: move the row one place down (moveDown).
    Down(Key),
    /// `{op: "order", keys}`: the new order of these rows (drag and drop).
    Order(Vec<Key>),
}

impl ReorderRequest {
    /// The keys the request names, in request order: one for `up` / `down`, the list for
    /// `order`. Load every one of them through the actor scope before anything changes (S9).
    #[must_use]
    pub fn keys(&self) -> &[Key] {
        match self {
            Self::Up(key) | Self::Down(key) => std::slice::from_ref(key),
            Self::Order(keys) => keys,
        }
    }

    /// The `op` on the wire: `up`, `down` or `order`.
    #[must_use]
    pub fn op(&self) -> &'static str {
        match self {
            Self::Up(_) => "up",
            Self::Down(_) => "down",
            Self::Order(_) => "order",
        }
    }

    /// Why this request breaks `reorderRequest` or the cap, if it does.
    ///
    /// Two keys of an `order` count as the same row when they are equal as the client sends
    /// them in a URL (`String(key)`): `1` and `"1"` are refused together, although JSON Schema's
    /// `uniqueItems` tells them apart, since a backend that looks rows up by either would move
    /// one row twice.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if let Some(problem) = self.keys().iter().find_map(Key::problem) {
            return Some(format!("reorder: {problem}"));
        }
        let Self::Order(keys) = self else {
            return None;
        };
        if keys.len() < 2 {
            return Some("reorder: `order` names at least two keys".into());
        }
        if keys.len() > MAX_REORDER_KEYS {
            return Some(format!(
                "reorder: `order` names at most {MAX_REORDER_KEYS} keys"
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        for key in keys {
            let text = match key {
                Key::Int(int) => int.get().to_string(),
                Key::Str(text) => text.clone(),
            };
            if !seen.insert(text) {
                return Some("reorder: `order` names a key twice".into());
            }
        }
        None
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Op {
    Up,
    Down,
    Order,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    op: Op,
    #[serde(default)]
    key: Option<Key>,
    #[serde(default)]
    keys: Option<Vec<Key>>,
}

impl<'de> Deserialize<'de> for ReorderRequest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;

        let wire = Wire::deserialize(deserializer)?;
        let request = match (wire.op, wire.key, wire.keys) {
            (Op::Up, Some(key), None) => Self::Up(key),
            (Op::Down, Some(key), None) => Self::Down(key),
            (Op::Order, None, Some(keys)) => Self::Order(keys),
            (Op::Up | Op::Down, _, _) => {
                return Err(D::Error::custom(
                    "reorder: `up` and `down` carry `key` and no `keys`",
                ));
            }
            (Op::Order, _, _) => {
                return Err(D::Error::custom(
                    "reorder: `order` carries `keys` and no `key`",
                ));
            }
        };
        match request.problem() {
            Some(problem) => Err(D::Error::custom(problem)),
            None => Ok(request),
        }
    }
}

impl Serialize for ReorderRequest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{Error, SerializeStruct};

        if let Some(problem) = self.problem() {
            return Err(S::Error::custom(problem));
        }
        let mut out = serializer.serialize_struct("ReorderRequest", 2)?;
        out.serialize_field("op", self.op())?;
        match self {
            Self::Up(key) | Self::Down(key) => out.serialize_field("key", key)?,
            Self::Order(keys) => out.serialize_field("keys", keys)?,
        }
        out.end()
    }
}

//! Server-side row selection (`selection.schema.json`, §3, §8.3.1): the request of
//! `POST {endpoint}/selection` and the state an application keeps per table and actor.
//!
//! The selection lives on the server, scoped by table id and actor, never by `Referer`. The
//! client only sends operations; bulk actions run on what the server stored
//! ([`crate::RunRequest`] carries no keys). This module reads the operations and keeps the
//! state ([`SelectedRows`]); where it is stored (session, cache) and which keys are in the
//! actor's scope stay the application's.

use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::common::Key;
use crate::table::Table;
use crate::table_data::Selection;

/// Most keys of one `add` or `remove` request (`selection.schema.json#/$defs/request`).
pub const MAX_SELECTION_KEYS: usize = 1000;

/// A selection request (`selection.schema.json#/$defs/request`), checked when it is read and
/// when it is written: `add` and `remove` name 1 to [`MAX_SELECTION_KEYS`] keys, each a
/// `common.schema.json#/$defs/key`; `all`, `clear` and `toggleShowSelected` name none.
///
/// ```
/// use xitekit_core::{Key, SelectionRequest};
///
/// let add: SelectionRequest = serde_json::from_str(r#"{"op":"add","keys":[1,"b"]}"#).unwrap();
/// assert_eq!(add.keys(), [Key::from(1), Key::from("b")]);
/// assert!(serde_json::from_str::<SelectionRequest>(r#"{"op":"all","keys":[1]}"#).is_err());
/// assert!(serde_json::from_str::<SelectionRequest>(r#"{"op":"add","keys":[]}"#).is_err());
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SelectionRequest {
    /// `{op: "add", keys}`.
    Add(Vec<Key>),
    /// `{op: "remove", keys}`.
    Remove(Vec<Key>),
    /// `{op: "all"}`: every row in the actor's scope under the current filters.
    All,
    /// `{op: "clear"}`.
    Clear,
    /// `{op: "toggleShowSelected"}`.
    ToggleShowSelected,
}

impl SelectionRequest {
    /// The keys the request names, in request order (none for `all`, `clear` and
    /// `toggleShowSelected`). Keep only those in the actor's scope ([`retain`](Self::retain))
    /// before applying the request: keys outside it are dropped, not an error.
    #[must_use]
    pub fn keys(&self) -> &[Key] {
        match self {
            Self::Add(keys) | Self::Remove(keys) => keys,
            Self::All | Self::Clear | Self::ToggleShowSelected => &[],
        }
    }

    /// Keep the keys for which `in_scope` holds (the rows the actor's scope loads).
    pub fn retain(&mut self, mut in_scope: impl FnMut(&Key) -> bool) {
        if let Self::Add(keys) | Self::Remove(keys) = self {
            keys.retain(|key| in_scope(key));
        }
    }

    /// The `op` on the wire.
    #[must_use]
    pub fn op(&self) -> &'static str {
        match self {
            Self::Add(_) => "add",
            Self::Remove(_) => "remove",
            Self::All => "all",
            Self::Clear => "clear",
            Self::ToggleShowSelected => "toggleShowSelected",
        }
    }

    /// Why this request breaks `selection.schema.json#/$defs/request`, if it does.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let (Self::Add(keys) | Self::Remove(keys)) = self else {
            return None;
        };
        if keys.is_empty() || keys.len() > MAX_SELECTION_KEYS {
            return Some(format!(
                "selection: `{}` names 1 to {MAX_SELECTION_KEYS} keys",
                self.op()
            ));
        }
        keys.iter()
            .find_map(Key::problem)
            .map(|problem| format!("selection: {problem}"))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Op {
    Add,
    Remove,
    All,
    Clear,
    ToggleShowSelected,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    op: Op,
    #[serde(default)]
    keys: Option<Vec<Key>>,
}

impl<'de> Deserialize<'de> for SelectionRequest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;

        let wire = Wire::deserialize(deserializer)?;
        let request = match (wire.op, wire.keys) {
            (Op::Add, Some(keys)) => Self::Add(keys),
            (Op::Remove, Some(keys)) => Self::Remove(keys),
            (Op::All, None) => Self::All,
            (Op::Clear, None) => Self::Clear,
            (Op::ToggleShowSelected, None) => Self::ToggleShowSelected,
            (Op::Add | Op::Remove, None) => {
                return Err(D::Error::custom(
                    "selection: `add` and `remove` need `keys`",
                ));
            }
            _ => {
                return Err(D::Error::custom(
                    "selection: `all`, `clear` and `toggleShowSelected` take no `keys`",
                ));
            }
        };
        match request.problem() {
            Some(problem) => Err(D::Error::custom(problem)),
            None => Ok(request),
        }
    }
}

impl Serialize for SelectionRequest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{Error, SerializeStruct};

        if let Some(problem) = self.problem() {
            return Err(S::Error::custom(problem));
        }
        let keys = self.keys();
        let mut state =
            serializer.serialize_struct("SelectionRequest", 1 + usize::from(!keys.is_empty()))?;
        state.serialize_field("op", self.op())?;
        if !keys.is_empty() {
            state.serialize_field("keys", keys)?;
        }
        state.end()
    }
}

/// The selection of one table for one actor, as the application stores it (session, cache),
/// keyed by table id and actor. Serde round-trips it for that storage; it is never sent to the
/// client, which gets [`Selection`] ([`SelectedRows::selection`]).
///
/// After `all`, the stored keys are the rows taken out again (`remove`); otherwise they are the
/// rows selected. Keys compare as the client writes them in a URL, so `1` and `"1"` are one row.
///
/// ```
/// use xitekit_core::{Key, SelectedRows, SelectionRequest};
///
/// let mut rows = SelectedRows::default();
/// rows.apply(&SelectionRequest::Add(vec![Key::from(1), Key::from(2)]));
/// rows.apply(&SelectionRequest::Remove(vec![Key::from("2")]));
/// assert!(rows.is_selected(&Key::from(1)));
/// assert!(!rows.is_selected(&Key::from(2)));
/// assert_eq!(rows.selection(10).count, 1);
///
/// rows.apply(&SelectionRequest::All);
/// rows.apply(&SelectionRequest::Remove(vec![Key::from(3)]));
/// assert_eq!(rows.selection(10).count, 9);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct SelectedRows {
    /// `all` was applied: every row in scope under the current filters, except `keys`.
    pub all: bool,
    /// Selected rows, or with `all` the rows taken out; each row once.
    pub keys: Vec<Key>,
    /// The table shows only selected rows.
    pub show_selected: bool,
}

impl SelectedRows {
    /// Apply a request whose keys the application has already narrowed to the actor's scope
    /// ([`SelectionRequest::retain`]). `all` and `clear` start over; `add` and `remove` keep
    /// each row once.
    pub fn apply(&mut self, request: &SelectionRequest) {
        match request {
            SelectionRequest::All => {
                self.all = true;
                self.keys.clear();
            }
            SelectionRequest::Clear => {
                self.all = false;
                self.keys.clear();
            }
            SelectionRequest::ToggleShowSelected => self.show_selected = !self.show_selected,
            SelectionRequest::Add(keys) if self.all => self.forget(keys),
            SelectionRequest::Add(keys) => self.remember(keys),
            SelectionRequest::Remove(keys) if self.all => self.remember(keys),
            SelectionRequest::Remove(keys) => self.forget(keys),
        }
    }

    /// Whether the row `key` is selected (within the scope the application already checked).
    #[must_use]
    pub fn is_selected(&self, key: &Key) -> bool {
        let listed = self.keys.iter().any(|kept| same_row(kept, key));
        listed != self.all
    }

    /// The answer for the client. `total` is the number of rows in the actor's scope under the
    /// current filters; it is used only after `all` (`total` minus the rows taken out).
    #[must_use]
    pub fn selection(&self, total: u64) -> Selection {
        let listed = u64::try_from(self.keys.len()).unwrap_or(u64::MAX);
        let count = if self.all {
            total.saturating_sub(listed)
        } else {
            listed
        };
        Selection {
            count,
            show_selected: self.show_selected,
            state: None,
        }
    }

    fn remember(&mut self, keys: &[Key]) {
        for key in keys {
            if !self.keys.iter().any(|kept| same_row(kept, key)) {
                self.keys.push(key.clone());
            }
        }
    }

    fn forget(&mut self, keys: &[Key]) {
        let gone: BTreeSet<String> = keys.iter().map(url_form).collect();
        self.keys.retain(|kept| !gone.contains(&url_form(kept)));
    }
}

fn url_form(key: &Key) -> String {
    match key {
        Key::Int(int) => int.get().to_string(),
        Key::Str(text) => text.clone(),
    }
}

fn same_row(a: &Key, b: &Key) -> bool {
    url_form(a) == url_form(b)
}

impl Table {
    /// Whether the table has a selection target (`{endpoint}/selection`) for the actor: it is
    /// `selectable`, or it sends at least one bulk action. Call it on the table as authorized.
    #[must_use]
    pub fn has_selection(&self) -> bool {
        self.selectable == Some(true) || self.actions.iter().flatten().any(|c| c.is_visible())
    }
}

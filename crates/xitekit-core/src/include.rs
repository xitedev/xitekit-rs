//! Relation loading and `include=` (D120).
//!
//! The server loads every relation its declared columns and row output need (relation cells
//! and counts, stacks, row links and confirms) with a number of queries that does not grow with
//! the number of rows: [`Table::relations`](crate::Table::relations) names them, the
//! application eager-loads them (one query per relation, keyed by the page's row keys).
//!
//! A table MAY also offer up to [`MAX_INCLUDES`] relations to plain-JSON clients
//! ([`Table::include`](crate::Table::include), gated per actor like columns). Such a client
//! asks for them with `include=a,b` ([`TableQuery::parse_json`](crate::TableQuery::parse_json)
//! reads it; Inertia visits never do) and gets them in `included`
//! ([`TableData::include`](crate::TableData::include)): per row, a [`RelatedRow`] or `null`
//! for a to-one relation, the first [`MAX_INCLUDED`] related records in the actor's scope,
//! ordered by key, for a to-many one. Related records pass the related resource's own scope,
//! visibility and masks: build them with [`RelatedRow::for_table`].

use std::cmp::Ordering;
use std::collections::BTreeMap;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::access::{Gate, gate_builders};
use crate::common::Key;
use crate::table::{InvalidTableData, Table};
use crate::table_data::{Cell, Row, TableData, TableMeta};

/// Most relations a table offers to one actor (`table.includes`).
pub const MAX_INCLUDES: usize = 10;
/// Most related records of a to-many relation per row (`table-data.included`).
pub const MAX_INCLUDED: usize = 100;

/// One relation a table offers to `include=` (`table.includes`, D120).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TableInclude {
    /// The relation name (`common.schema.json#/$defs/name`).
    pub name: String,
    gate: Gate,
}

gate_builders!(TableInclude);

impl TableInclude {
    /// The relation `name`.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            gate: Gate::default(),
        }
    }

    pub(crate) fn authorize<P: crate::Permissions + ?Sized>(&mut self, permissions: &P) {
        self.gate.authorize(permissions);
    }

    pub(crate) fn gate_check(&self) -> Result<bool, crate::UnresolvedPermission> {
        self.gate.check()
    }
}

impl From<&str> for TableInclude {
    fn from(name: &str) -> Self {
        Self::new(name)
    }
}

impl From<String> for TableInclude {
    fn from(name: String) -> Self {
        Self::new(name)
    }
}

impl Serialize for TableInclude {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.name)
    }
}

impl<'de> Deserialize<'de> for TableInclude {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::new)
    }
}

/// One related record (`table-data.schema.json#/$defs/relatedRow`): its key and the cells of
/// the related resource's columns the actor may see.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct RelatedRow {
    /// Key of the related record.
    pub key: Key,
    /// Cells by the related table's column names.
    pub cells: BTreeMap<String, Cell>,
}

impl RelatedRow {
    /// A related record as the actor sees it in `table`, the related resource's table built
    /// and [`authorize`](Table::authorize)d for the actor: cells of hidden columns dropped, a
    /// cell of a masked column refused unless masked (D113). The record itself must come from
    /// the related resource's scope.
    ///
    /// # Errors
    ///
    /// As [`Table::visible_data`].
    pub fn for_table(
        table: &Table,
        key: impl Into<Key>,
        cells: impl IntoIterator<Item = (String, Cell)>,
    ) -> Result<Self, InvalidTableData> {
        let mut row = Row::new(key);
        row.cells = cells.into_iter().collect();
        let data = TableData::new(vec![row], TableMeta::paginate(1, 1, 1));
        let mut visible = table.visible_data(&data)?;
        let row = visible.rows.remove(0);
        Ok(Self {
            key: row.key,
            cells: row.cells,
        })
    }
}

/// What a row has under one `included` name.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Included {
    /// A to-one relation: the related record, or `None` when there is none or it is outside
    /// the actor's scope (the same `null`).
    One(Option<RelatedRow>),
    /// A to-many relation: related records in the actor's scope, ordered by key, at most
    /// [`MAX_INCLUDED`].
    Many(Vec<RelatedRow>),
}

impl Included {
    /// A to-one relation.
    #[must_use]
    pub fn one(row: Option<RelatedRow>) -> Self {
        Self::One(row)
    }

    /// A to-many relation from the related records in the actor's scope: ordered by key
    /// (integers numerically before strings, strings by UTF-16 code units; a database
    /// collation may order string keys otherwise, so fetch more than 100 or order integer
    /// keys only when the cut matters), the first
    /// [`MAX_INCLUDED`] kept, a key whose `String(key)` came already (`4` and `"4"`) once.
    /// Apply the relation's scope in the query before any limit: the 100 count only rows the
    /// actor may see, per parent row (D186). In a batched query cut per parent
    /// (`ROW_NUMBER() OVER (PARTITION BY fk ORDER BY key) <= 100` after the scope's `WHERE`),
    /// never with one `LIMIT` for the whole query.
    pub fn many(rows: impl IntoIterator<Item = RelatedRow>) -> Self {
        let mut rows: Vec<RelatedRow> = rows.into_iter().collect();
        rows.sort_by(|a, b| key_order(&a.key, &b.key));
        let mut seen = std::collections::BTreeSet::new();
        rows.retain(|row| seen.insert(key_string(&row.key)));
        rows.truncate(MAX_INCLUDED);
        Self::Many(rows)
    }
}

impl Serialize for Included {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::One(row) => row.serialize(serializer),
            Self::Many(rows) => rows.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for Included {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::Null => Ok(Self::One(None)),
            rows @ serde_json::Value::Array(_) => serde_json::from_value(rows)
                .map(Self::Many)
                .map_err(D::Error::custom),
            row => serde_json::from_value(row)
                .map(|row| Self::One(Some(row)))
                .map_err(D::Error::custom),
        }
    }
}

/// D120 item 3: integers numerically before strings, strings by UTF-16 code units.
pub(crate) fn key_order(a: &Key, b: &Key) -> Ordering {
    match (a, b) {
        (Key::Int(a), Key::Int(b)) => a.cmp(b),
        (Key::Int(_), Key::Str(_)) => Ordering::Less,
        (Key::Str(_), Key::Int(_)) => Ordering::Greater,
        (Key::Str(a), Key::Str(b)) => a.encode_utf16().cmp(b.encode_utf16()),
    }
}

/// `String(key)`: the row key as an `included` member name.
pub(crate) fn key_string(key: &Key) -> String {
    match key {
        Key::Int(int) => int.to_string(),
        Key::Str(text) => text.clone(),
    }
}

/// The `included` rules (D120 item 3) against the rows and `meta.ignored` of `data`.
pub(crate) fn included_problem(data: &TableData) -> Option<String> {
    let included = data.included.as_ref()?;
    if included.is_empty() || included.len() > MAX_INCLUDES {
        return Some(format!(
            "table data: `included` has 1 to {MAX_INCLUDES} names, not {}",
            included.len()
        ));
    }
    let row_keys: Vec<String> = data.rows.iter().map(|row| key_string(&row.key)).collect();
    for (name, entries) in included {
        if !crate::common::is_name(name) {
            return Some(format!(
                "table data: included name `{}` is not a name",
                name.escape_debug()
            ));
        }
        if data.meta.ignored.iter().any(|ignored| {
            ignored.param == "include" && ignored.value.as_deref() == Some(name.as_str())
        }) {
            return Some(format!(
                "table data: included `{name}` is also in meta.ignored"
            ));
        }
        if entries.len() != row_keys.len() || row_keys.iter().any(|key| !entries.contains_key(key))
        {
            return Some(format!(
                "table data: included `{name}` has an entry for every row and no other"
            ));
        }
        let many = entries
            .values()
            .filter(|entry| matches!(entry, Included::Many(_)))
            .count();
        if many != 0 && many != entries.len() {
            return Some(format!(
                "table data: included `{name}` is either to-one or to-many in every entry"
            ));
        }
        for entry in entries.values() {
            if let Included::Many(rows) = entry {
                if rows.len() > MAX_INCLUDED {
                    return Some(format!(
                        "table data: included `{name}` has more than {MAX_INCLUDED} records for a row"
                    ));
                }
                let mut seen = std::collections::BTreeSet::new();
                if rows
                    .windows(2)
                    .any(|pair| key_order(&pair[0].key, &pair[1].key) != Ordering::Less)
                    || !rows.iter().all(|row| seen.insert(key_string(&row.key)))
                {
                    return Some(format!(
                        "table data: included `{name}` records are not ordered by key, once each"
                    ));
                }
            }
            let related = match entry {
                Included::One(row) => row.iter().collect::<Vec<_>>(),
                Included::Many(rows) => rows.iter().collect(),
            };
            if let Some(cell) = related
                .iter()
                .flat_map(|row| row.cells.keys())
                .find(|cell| !crate::common::is_name(cell))
            {
                return Some(format!(
                    "table data: included `{name}` cell key `{}` is not a name",
                    cell.escape_debug()
                ));
            }
        }
    }
    None
}

impl TableData {
    /// Adds the related records of `name` for the rows of the page (D120): one entry per row
    /// key (a second call for the same name replaces the first). Call it for every name
    /// [`TableQuery::includes`](crate::TableQuery::includes) applied and no other, on data whose
    /// meta comes from [`TableQuery::meta`](crate::TableQuery::meta)
    /// ([`Table::visible_data`](crate::Table::visible_data) fails otherwise); serializing fails
    /// when a row has no entry, an entry names no row, or the name mixes to-one and to-many
    /// entries.
    #[must_use]
    pub fn include(
        mut self,
        name: impl Into<String>,
        entries: impl IntoIterator<Item = (Key, Included)>,
    ) -> Self {
        let entries: BTreeMap<String, Included> = entries
            .into_iter()
            .map(|(key, entry)| (key_string(&key), entry))
            .collect();
        self.included
            .get_or_insert_with(BTreeMap::new)
            .insert(name.into(), entries);
        self
    }
}

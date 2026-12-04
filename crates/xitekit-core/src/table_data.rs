//! Table data props (`table-data.schema.json`): `rows` and `meta`, reloaded with Inertia partial
//! reloads.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::column::TextFormat;
use crate::common::{Key, Media};
use crate::money::{Money, Phone};
use crate::serde_util::{present, wire_enum};

/// String, integer, number or boolean.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Scalar {
    /// Boolean.
    Bool(bool),
    /// Number (integers stay integers).
    Number(serde_json::Number),
    /// String.
    String(String),
}

impl From<&str> for Scalar {
    fn from(value: &str) -> Self {
        Self::String(value.to_owned())
    }
}

impl From<String> for Scalar {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl From<i64> for Scalar {
    fn from(value: i64) -> Self {
        Self::Number(value.into())
    }
}

impl From<bool> for Scalar {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

/// Raw cell value `v`: scalar, money, phone, list of scalars, or `null`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CellValue {
    /// `null`.
    Null,
    /// Scalar.
    Scalar(Scalar),
    /// Money.
    Money(Money),
    /// Phone.
    Phone(Phone),
    /// List of scalars.
    List(Vec<Scalar>),
}

impl<T: Into<Scalar>> From<T> for CellValue {
    fn from(value: T) -> Self {
        Self::Scalar(value.into())
    }
}

impl From<Money> for CellValue {
    fn from(value: Money) -> Self {
        Self::Money(value)
    }
}

/// Popover text or `{title?, text}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Popover {
    /// Text.
    Text(String),
    /// Titled.
    Titled {
        /// Title.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        /// Text.
        text: String,
    },
}

/// Quick filter applied from a cell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CellFilter {
    /// Filter name.
    pub name: String,
    /// String or integer value.
    pub value: serde_json::Value,
}

/// Many-relation item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CellItem {
    /// Label.
    pub label: String,
    /// Key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Key>,
    /// Link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    /// Color token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// One cell: structured JSON, never HTML (§2.1, §8.2).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Cell {
    /// Raw value; `Some(CellValue::Null)` is `null`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub v: Option<CellValue>,
    /// Server display text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Client format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<TextFormat>,
    /// Server display string for client formats (always present for money).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formatted: Option<String>,
    /// `v` is a mask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub masked: Option<bool>,
    /// Related key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Key>,
    /// Link; `Some(None)` is `null`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub href: Option<Option<String>>,
    /// CSS classes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// Color token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Icon token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Tooltip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    /// Popover.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub popover: Option<Popover>,
    /// Clipboard text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<String>,
    /// Quick filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<CellFilter>,
    /// Search matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<Vec<String>>,
    /// Many-relation items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<CellItem>>,
    /// Items not listed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more: Option<u64>,
    /// Media items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<Vec<Media>>,
    /// Component props.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub props: Option<serde_json::Map<String, serde_json::Value>>,
}

impl Cell {
    /// `{v}`.
    pub fn new(v: impl Into<CellValue>) -> Self {
        Self {
            v: Some(v.into()),
            ..Self::default()
        }
    }

    /// `{v: null}`.
    #[must_use]
    pub fn null() -> Self {
        Self {
            v: Some(CellValue::Null),
            ..Self::default()
        }
    }

    /// Money cell `{v, format: money, formatted}`.
    pub fn money(money: Money, formatted: impl Into<String>) -> Self {
        Self {
            format: Some(TextFormat::Money),
            formatted: Some(formatted.into()),
            ..Self::new(money)
        }
    }

    /// Masked cell `{v: mask, masked: true}`; nothing that could rebuild the raw value.
    pub fn masked(mask: impl Into<String>) -> Self {
        Self {
            masked: Some(true),
            ..Self::new(mask.into())
        }
    }

    /// Display text.
    #[must_use]
    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// Client format.
    #[must_use]
    pub fn format(mut self, format: TextFormat) -> Self {
        self.format = Some(format);
        self
    }

    /// Color token.
    #[must_use]
    pub fn color(mut self, color: impl Into<String>) -> Self {
        self.color = Some(color.into());
        self
    }

    /// Link.
    #[must_use]
    pub fn href(mut self, href: impl Into<String>) -> Self {
        self.href = Some(Some(href.into()));
        self
    }
}

/// One row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Row {
    /// Key.
    pub key: Key,
    /// Cells by column name.
    pub cells: BTreeMap<String, Cell>,
    /// Row CSS classes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// Keys of the visible row commands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buttons: Option<Vec<String>>,
    /// Per-row hrefs of link commands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub links: Option<BTreeMap<String, String>>,
    /// Selectable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selectable: Option<bool>,
}

impl Row {
    /// A row without cells.
    pub fn new(key: impl Into<Key>) -> Self {
        Self {
            key: key.into(),
            cells: BTreeMap::new(),
            class: None,
            buttons: None,
            links: None,
            selectable: None,
        }
    }

    /// Add a cell.
    #[must_use]
    pub fn cell(mut self, column: impl Into<String>, cell: Cell) -> Self {
        self.cells.insert(column.into(), cell);
        self
    }

    /// Visible row command keys.
    #[must_use]
    pub fn buttons(mut self, keys: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.buttons = Some(keys.into_iter().map(Into::into).collect());
        self
    }
}

/// Range filter value; at least one bound.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Range {
    /// Lower bound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<serde_json::Value>,
    /// Upper bound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<serde_json::Value>,
}

/// Typed filter state: scalar, list or range.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FilterValue {
    /// Scalar.
    Scalar(Scalar),
    /// List.
    List(Vec<Scalar>),
    /// Range.
    Range(Range),
}

/// Effective search state; all keys always present.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchState {
    /// Global term.
    pub term: String,
    /// Accepted `search[key]=` values.
    pub fields: BTreeMap<String, String>,
    /// Strict mode.
    pub strict: bool,
}

/// Selection state (`selection.schema.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Selection {
    /// Selected rows.
    pub count: u64,
    /// Showing only selected rows.
    pub show_selected: bool,
    /// Locked state handle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<crate::LockedState>,
}

wire_enum! {
    /// Why a query parameter was dropped.
    pub enum IgnoreReason {
        /// Not a visible column, filter or search key.
        Unknown = "unknown",
        /// Refers to a masked column.
        Masked = "masked",
        /// Visible but not allowed.
        NotAllowed = "not_allowed",
        /// Feature switched off.
        Disabled = "disabled",
    }
}

/// A dropped query parameter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IgnoredParam {
    /// Query key as sent.
    pub param: String,
    /// Echoed value for unbracketed parameters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Reason.
    pub reason: IgnoreReason,
}

/// Effective table state after the server applied the query.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TableMeta {
    /// Current page (from 1).
    pub page: u64,
    /// Rows per page.
    pub per_page: u64,
    /// Rows in the actor's scope.
    pub total: u64,
    /// Last page (at least 1).
    pub last_page: u64,
    /// Effective sort; empty when unsorted.
    pub sort: String,
    /// Search state.
    pub search: SearchState,
    /// Applied filters.
    pub filters: BTreeMap<String, FilterValue>,
    /// Selection, exactly when the table is selectable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<Selection>,
    /// Dropped parameters, in query-string order.
    pub ignored: Vec<IgnoredParam>,
}

impl TableMeta {
    /// Meta for `page` of `total` rows, `per_page` per page, without sort, search or filters.
    #[must_use]
    pub fn paginate(page: u64, per_page: u64, total: u64) -> Self {
        let per_page = per_page.max(1);
        Self {
            page: page.max(1),
            per_page,
            total,
            last_page: total.div_ceil(per_page).max(1),
            sort: String::new(),
            search: SearchState::default(),
            filters: BTreeMap::new(),
            selection: None,
            ignored: Vec::new(),
        }
    }

    /// Effective sort expression.
    #[must_use]
    pub fn sort(mut self, sort: impl Into<String>) -> Self {
        self.sort = sort.into();
        self
    }
}

/// `table.rows` and `table.meta`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TableData {
    /// Rows.
    pub rows: Vec<Row>,
    /// Meta.
    pub meta: TableMeta,
}

impl TableData {
    /// Data from rows and meta.
    #[must_use]
    pub fn new(rows: Vec<Row>, meta: TableMeta) -> Self {
        Self { rows, meta }
    }
}

//! Table data props (`table-data.schema.json`): `rows` and `meta`, reloaded with Inertia partial
//! reloads.

use crate::ColumnRef;
use std::collections::BTreeMap;

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::column::TextFormat;
use crate::common::{Href, Key, LocalHref, Media};
use crate::money::{Money, Phone};
use crate::number::{Figure, SafeInt, checked, figure, int_or_string, safe_u64, safe_u64_opt};
use crate::serde_util::{present, wire_enum};

/// Boolean, safe integer or string.
///
/// Integers beyond ±(2^53 − 1) and decimals become strings; there is no float (see
/// [`crate::number`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Scalar {
    /// Boolean.
    Bool(bool),
    /// Safe integer.
    Int(SafeInt),
    /// String, including decimal strings.
    String(String),
}

macro_rules! scalar_from_int {
    ($($t:ty),*) => {$(
        impl From<$t> for Scalar {
            fn from(value: $t) -> Self {
                int_or_string(value).map_or_else(Self::String, Self::Int)
            }
        }
    )*};
}
scalar_from_int!(i8, i16, i32, i64, u8, u16, u32, u64, isize, usize);

impl From<SafeInt> for Scalar {
    fn from(value: SafeInt) -> Self {
        Self::Int(value)
    }
}

/// A decimal in its one encoding (spec D19): an integral value is a JSON number (`12.00` is
/// `12`), a fraction a canonical decimal string (`12.50` is `"12.5"`). Integral values beyond
/// ±(2^53 − 1) become their decimal string, like large integers.
impl From<Decimal> for Scalar {
    fn from(value: Decimal) -> Self {
        match figure(value) {
            Ok(Figure::Int(int)) => Self::Int(int),
            Ok(Figure::Decimal(text)) => Self::String(text),
            Err(_) => Self::String(value.normalize().to_string()),
        }
    }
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

impl From<bool> for Scalar {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

/// Raw cell value `v`: scalar, money, phone, list of scalars, or `null`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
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
#[non_exhaustive]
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
#[non_exhaustive]
pub struct CellFilter {
    /// Filter name (`^[A-Za-z_][A-Za-z0-9_]*$`; checked when serialized and read).
    #[serde(
        serialize_with = "crate::common::ser_name",
        deserialize_with = "crate::common::de_name"
    )]
    pub name: String,
    /// String or integer value.
    #[serde(serialize_with = "checked")]
    pub value: serde_json::Value,
}

/// Many-relation item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct CellItem {
    /// Label.
    pub label: String,
    /// Key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Key>,
    /// Link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<Href>,
    /// Color token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// One cell: structured JSON, never HTML (§2.1, §8.2).
///
/// A masked cell (`masked: true`) is `{v: mask}` plus at most `class`, `color` and `icon`
/// (`table-data.schema.json#/$defs/cell`, columns.md): every other key could carry or rebuild
/// the raw value, so serializing or reading a masked cell with one fails ([`Cell::problem`]).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
// `remote = "Self"` turns the derives into inherent `Cell::serialize` / `Cell::deserialize`,
// which the checked trait impls below wrap.
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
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
    pub href: Option<Option<Href>>,
    /// CSS classes.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::common::ser_css_class",
        deserialize_with = "crate::common::de_css_class"
    )]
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
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "safe_u64_opt"
    )]
    pub more: Option<u64>,
    /// Media items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<Vec<Media>>,
    /// Component props.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "checked"
    )]
    pub props: Option<serde_json::Map<String, serde_json::Value>>,
}

impl Cell {
    /// Why this cell may not be sent, if it may not: a money cell without `formatted`, a
    /// masked cell whose `v` is not the mask string, or that carries a key other than `class`,
    /// `color` and `icon`. The message names the key, never its value.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if self.format == Some(TextFormat::Money) && self.formatted.is_none() {
            return Some("a money cell (`format: money`) needs `formatted`".into());
        }
        if self.masked != Some(true) {
            return None;
        }
        if !matches!(self.v, Some(CellValue::Scalar(Scalar::String(_)))) {
            return Some("a masked cell needs `v`, the mask string".into());
        }
        let others = [
            ("text", self.text.is_some()),
            ("format", self.format.is_some()),
            ("formatted", self.formatted.is_some()),
            ("id", self.id.is_some()),
            ("href", self.href.is_some()),
            ("tooltip", self.tooltip.is_some()),
            ("popover", self.popover.is_some()),
            ("copy", self.copy.is_some()),
            ("filter", self.filter.is_some()),
            ("highlight", self.highlight.is_some()),
            ("items", self.items.is_some()),
            ("more", self.more.is_some()),
            ("media", self.media.is_some()),
            ("props", self.props.is_some()),
        ];
        others.iter().find(|(_, set)| *set).map(|(key, _)| {
            format!(
                "a masked cell carries `{key}`, which could rebuild the raw value \
                 (only `v`, `masked`, `class`, `color` and `icon` are allowed)"
            )
        })
    }

    /// Whether this is a masked cell whose `v` has a shape `mask` can produce (D113).
    pub(crate) fn fits_mask(&self, mask: &crate::Mask) -> bool {
        match &self.v {
            Some(CellValue::Scalar(Scalar::String(masked))) => {
                self.is_masked() && mask.fits(masked)
            }
            _ => false,
        }
    }

    /// Whether `v` is a mask (`masked: true`).
    #[must_use]
    pub fn is_masked(&self) -> bool {
        self.masked == Some(true)
    }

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

    /// Masked cell `{v: mask, masked: true}`. Only [`class`](Self::class),
    /// [`color`](Self::color) and [`icon`](Self::icon) may be added; a masked cell with any other
    /// key fails to serialize ([`Cell::problem`]).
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

    /// Icon token.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// CSS classes.
    #[must_use]
    pub fn class(mut self, class: impl Into<String>) -> Self {
        self.class = Some(class.into());
        self
    }

    /// Link.
    #[must_use]
    pub fn href(mut self, href: impl Into<Href>) -> Self {
        self.href = Some(Some(href.into()));
        self
    }

    /// A single relation (D90): the related record's label, linked to its page when the actor
    /// may open it; set `id` to the related key. Only for a related record inside the actor's
    /// scope: for one outside it, or none, send no cell at all (D145), so a hidden and a
    /// missing record answer alike.
    pub fn relation(label: impl Into<String>, page: Option<LocalHref>) -> Self {
        let mut cell = Self::new(label.into());
        cell.href = page.map(|page| Some(Href::new(page.as_str())));
        cell
    }

    /// A single relation whose related record is outside the actor's scope (D90): no `id`,
    /// `href` or `filter`, only `label`, a neutral text of the application's policy. Prefer
    /// sending no cell (D145): a neutral or blank cell tells a hidden record from a missing
    /// one unless a missing record gets the same, and the access cases expect none.
    pub fn relation_outside_scope(label: impl Into<String>) -> Self {
        Self::new(label.into())
    }

    /// A relation counter (D90): the number of related records inside the actor's scope,
    /// linked by `related` ([`crate::Table::related_href`]), a link that never depends on
    /// whether related rows exist.
    pub fn count(count: u32, related: Option<LocalHref>) -> Self {
        let mut cell = Self::new(count);
        cell.href = related.map(|related| Some(Href::new(related.as_str())));
        cell
    }

    /// A many relation (D90): at most the column's `limit` items, the rest counted in `more`
    /// (inside the actor's scope), "+N" linked by `related` ([`crate::Table::related_href`]).
    pub fn items(
        items: impl IntoIterator<Item = CellItem>,
        more: u32,
        related: Option<LocalHref>,
    ) -> Self {
        Self {
            items: Some(items.into_iter().collect()),
            more: (more > 0).then_some(u64::from(more)),
            href: related.map(|related| Some(Href::new(related.as_str()))),
            ..Self::default()
        }
    }

    /// Click to filter (D90): the cell's value applies `filter[name]=value` on its table. Sent
    /// only when the column has a `quick_filter` decoration for `name` and the table declares
    /// that filter (not a range or `boolean` filter) for the actor; otherwise it is dropped
    /// when the table data is sent. Never on a masked, `sensitive` or secret value.
    #[must_use]
    pub fn quick_filter(mut self, name: impl ColumnRef, value: impl Into<Key>) -> Self {
        self.filter = Some(CellFilter::new(name, value));
        self
    }
}

impl CellFilter {
    /// `{name, value}`: a string or safe-integer value.
    pub fn new(name: impl ColumnRef, value: impl Into<Key>) -> Self {
        let value = match value.into() {
            Key::Int(int) => serde_json::Value::from(int.get()),
            Key::Str(text) => serde_json::Value::String(text),
        };
        Self {
            name: name.into_column_name(),
            value,
        }
    }
}

impl CellItem {
    /// An item of a many relation (D90).
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            id: None,
            href: None,
            color: None,
        }
    }

    /// The related record's key.
    #[must_use]
    pub fn id(mut self, id: impl Into<Key>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// The related record's page; only a same-origin target is a link (D90).
    #[must_use]
    pub fn href(mut self, page: LocalHref) -> Self {
        self.href = Some(Href::new(page.as_str()));
        self
    }

    /// Color token of the chip.
    #[must_use]
    pub fn color(mut self, color: impl Into<String>) -> Self {
        self.color = Some(color.into());
        self
    }
}

impl Serialize for Cell {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        Cell::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Cell {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let cell = Cell::deserialize(deserializer)?;
        match cell.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(cell),
        }
    }
}

/// One row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Row {
    /// Key.
    pub key: Key,
    /// Cells by column name.
    pub cells: BTreeMap<String, Cell>,
    /// Row CSS classes.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::common::ser_css_class",
        deserialize_with = "crate::common::de_css_class"
    )]
    pub class: Option<String>,
    /// Keys of the visible row commands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buttons: Option<Vec<String>>,
    /// Per-row same-origin targets of link commands, by command key ([`LocalHref`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub links: Option<BTreeMap<String, LocalHref>>,
    /// Selectable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selectable: Option<bool>,
    /// D96: this row's wording of row commands' confirmations, by command key. Only
    /// [`Table::row_confirm`](crate::Table::row_confirm) (and reading JSON) writes it; read it
    /// with [`Row::confirms`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) confirms: Option<BTreeMap<String, RowConfirm>>,
    /// D96: what each confirm was built from (the row key and the cell texts it read), checked
    /// again when the row is sent.
    #[serde(skip)]
    pub(crate) confirm_sources: BTreeMap<String, ConfirmSources>,
}

/// What a row confirm read when it was built ([`Table::row_confirm`](crate::Table::row_confirm)).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ConfirmSources {
    pub(crate) key: Option<Key>,
    pub(crate) cells: Vec<(String, String)>,
}

/// Most `rows[].confirms` entries (D96).
pub const MAX_ROW_CONFIRMS: usize = 50;

/// D96: a row-specific confirmation (`common.schema.json#/$defs/rowConfirm`): a message, or a
/// dialog whose `title`, labels and `danger` override the command's own `confirm`. It rewords a
/// confirmation the command shows anyway; it never adds, removes or weakens one (`danger` set by
/// the command stays). Every text is plain, at most 4000 characters, with a non-space character
/// (checked both ways); there is no `false`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum RowConfirm {
    /// The message.
    Message(String),
    /// A dialog.
    Dialog(crate::common::ConfirmDialog),
}

impl RowConfirm {
    /// The message `message`.
    pub fn message(message: impl Into<String>) -> Self {
        Self::Message(message.into())
    }

    /// Why this entry breaks `rowConfirm`, if it does: a blank text (no character outside
    /// ECMAScript's `\\s`, as the schema's `\\S` pattern reads it) or one longer than 4000
    /// characters.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let texts: Vec<(&str, &str)> = match self {
            Self::Message(message) => vec![("message", message)],
            Self::Dialog(dialog) => [
                ("title", dialog.title.as_deref()),
                ("message", Some(dialog.message.as_str())),
                ("confirmLabel", dialog.confirm_label.as_deref()),
                ("cancelLabel", dialog.cancel_label.as_deref()),
            ]
            .into_iter()
            .filter_map(|(name, text)| Some((name, text?)))
            .collect(),
        };
        texts.into_iter().find_map(|(name, text)| {
            if !text.chars().any(|c| !is_js_space(c)) {
                Some(format!("row confirm `{name}` is blank (D96)"))
            } else if text.chars().count() > crate::common::MAX_PLAIN_TEXT {
                Some(format!(
                    "row confirm `{name}` is longer than 4000 characters (D96)"
                ))
            } else {
                None
            }
        })
    }
}

impl From<&str> for RowConfirm {
    fn from(message: &str) -> Self {
        Self::message(message)
    }
}

impl From<String> for RowConfirm {
    fn from(message: String) -> Self {
        Self::message(message)
    }
}

impl From<crate::common::ConfirmDialog> for RowConfirm {
    fn from(dialog: crate::common::ConfirmDialog) -> Self {
        Self::Dialog(dialog)
    }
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
            confirms: None,
            confirm_sources: BTreeMap::new(),
        }
    }

    /// D96: this row's confirm wording by command key.
    #[must_use]
    pub fn confirms(&self) -> Option<&BTreeMap<String, RowConfirm>> {
        self.confirms.as_ref()
    }

    /// Add a cell.
    #[must_use]
    pub fn cell(mut self, column: impl ColumnRef, cell: Cell) -> Self {
        self.cells.insert(column.into_column_name(), cell);
        self
    }

    /// The same-origin target of the `link` command `command` for this row.
    #[must_use]
    pub fn link(mut self, command: impl Into<String>, href: impl Into<LocalHref>) -> Self {
        self.links
            .get_or_insert_with(BTreeMap::new)
            .insert(command.into(), href.into());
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
#[non_exhaustive]
pub struct Range {
    /// Lower bound: a safe integer or a string (dates, decimals).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "checked"
    )]
    pub from: Option<serde_json::Value>,
    /// Upper bound.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "checked"
    )]
    pub to: Option<serde_json::Value>,
}

impl Range {
    /// A range from `from` to `to`; give at least one bound.
    #[must_use]
    pub fn new(from: Option<serde_json::Value>, to: Option<serde_json::Value>) -> Self {
        Self { from, to }
    }
}

/// Typed filter state (`filter.schema.json#/$defs/value`): scalar, non-empty list of
/// scalars, or a range with at least one bound that is a string or a safe integer. Checked when
/// serialized and read ([`FilterValue::problem`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
// `remote = "Self"`: the derives become inherent functions wrapped by the checked impls below.
#[serde(remote = "Self", untagged)]
#[non_exhaustive]
pub enum FilterValue {
    /// Scalar.
    Scalar(Scalar),
    /// List.
    List(Vec<Scalar>),
    /// Range.
    Range(Range),
}

impl FilterValue {
    /// Why this value breaks `filter.schema.json#/$defs/value`, if it does: an empty list, a
    /// range without a bound, or a bound that is not a string or a safe integer.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        match self {
            Self::Scalar(_) => None,
            Self::List(items) if items.is_empty() => {
                Some("a filter value list needs at least one item".into())
            }
            Self::List(_) => None,
            Self::Range(range) => {
                if range.from.is_none() && range.to.is_none() {
                    return Some("a filter range needs `from` or `to`".into());
                }
                [&range.from, &range.to]
                    .into_iter()
                    .flatten()
                    .find(|bound| match bound {
                        serde_json::Value::String(_) => false,
                        serde_json::Value::Number(number) => !number
                            .as_i64()
                            .is_some_and(|int| SafeInt::new(int).is_some()),
                        _ => true,
                    })
                    .map(|bound| {
                        format!("filter range bound `{bound}` is not a string or safe integer")
                    })
            }
        }
    }
}

impl Serialize for FilterValue {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        FilterValue::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for FilterValue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = FilterValue::deserialize(deserializer)?;
        match value.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(value),
        }
    }
}

impl From<Scalar> for serde_json::Value {
    fn from(value: Scalar) -> Self {
        match value {
            Scalar::Bool(flag) => Self::Bool(flag),
            Scalar::Int(int) => Self::from(int.get()),
            Scalar::String(text) => Self::String(text),
        }
    }
}

impl Scalar {
    /// The value as it appears in a query string (`filter[x]=..`): booleans are `1` / `0`
    /// (D32), integers in decimal.
    #[must_use]
    pub fn to_query(&self) -> String {
        match self {
            Self::String(text) => text.clone(),
            Self::Bool(flag) => if *flag { "1" } else { "0" }.to_owned(),
            Self::Int(int) => int.get().to_string(),
        }
    }
}

impl From<Scalar> for FilterValue {
    fn from(value: Scalar) -> Self {
        Self::Scalar(value)
    }
}

/// Effective search state; all keys always present.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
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
#[non_exhaustive]
pub struct Selection {
    /// Selected rows.
    #[serde(serialize_with = "safe_u64")]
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
#[non_exhaustive]
pub struct IgnoredParam {
    /// Query key as sent.
    pub param: String,
    /// Echoed value for unbracketed parameters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Reason.
    pub reason: IgnoreReason,
}

impl IgnoredParam {
    /// The query key `param` (`sort`, `filter[status]`, ...) was dropped for `reason`.
    pub fn new(param: impl Into<String>, reason: IgnoreReason) -> Self {
        Self {
            param: param.into(),
            value: None,
            reason,
        }
    }

    /// The echoed value of an unbracketed parameter (`sort=-id` gives `-id`).
    #[must_use]
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }
}

/// Effective table state after the server applied the query.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct TableMeta {
    /// Current page (from 1).
    #[serde(serialize_with = "safe_u64")]
    pub page: u64,
    /// Rows per page.
    #[serde(serialize_with = "safe_u64")]
    pub per_page: u64,
    /// Rows in the actor's scope.
    #[serde(serialize_with = "safe_u64")]
    pub total: u64,
    /// Last page (at least 1).
    #[serde(serialize_with = "safe_u64")]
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
    /// D120: the names [`TableQuery::meta`](crate::TableQuery::meta) applied, which
    /// [`Table::visible_data`](crate::Table::visible_data) holds `included` to. Never sent.
    #[serde(skip)]
    pub(crate) applied_includes: Option<Vec<String>>,
}

impl TableMeta {
    /// Meta for `page` of `total` rows, `per_page` per page, without sort, search or filters.
    ///
    /// `page` and `per_page` are at least 1, and all three are capped at
    /// [`MAX_SAFE_INTEGER`](crate::number::MAX_SAFE_INTEGER), so the meta always serializes,
    /// whatever page number a query asked for (`lastPage` follows from the capped values). The
    /// fields are public: a value above that range written into them directly fails to
    /// serialize, like every other integer on the wire.
    ///
    /// ```
    /// use xitekit_core::number::MAX_SAFE_INTEGER;
    /// use xitekit_core::TableMeta;
    ///
    /// let meta = TableMeta::paginate(u64::MAX, 25, 4);
    /// assert_eq!(meta.page, MAX_SAFE_INTEGER.unsigned_abs());
    /// assert_eq!(meta.last_page, 1);
    /// assert!(serde_json::to_string(&meta).is_ok());
    /// ```
    #[must_use]
    pub fn paginate(page: u64, per_page: u64, total: u64) -> Self {
        let safe = |value: u64| value.min(crate::number::MAX_SAFE_INTEGER.unsigned_abs());
        let per_page = safe(per_page).max(1);
        let total = safe(total);
        Self {
            page: safe(page).max(1),
            per_page,
            total,
            last_page: total.div_ceil(per_page).max(1),
            sort: String::new(),
            search: SearchState::default(),
            filters: BTreeMap::new(),
            selection: None,
            ignored: Vec::new(),
            applied_includes: None,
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
///
/// The names the client reads back into queries and cell lookups are checked when serialized
/// and read ([`TableData::problem`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
// `remote = "Self"`: the derives become inherent functions wrapped by the checked impls below.
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct TableData {
    /// Rows.
    pub rows: Vec<Row>,
    /// Meta.
    pub meta: TableMeta,
    /// D120: related records asked for with `include=`, by relation name, then by
    /// `String(row key)` ([`TableData::include`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub included: Option<BTreeMap<String, BTreeMap<String, crate::Included>>>,
}

impl TableData {
    /// Data from rows and meta.
    #[must_use]
    pub fn new(rows: Vec<Row>, meta: TableMeta) -> Self {
        Self {
            rows,
            meta,
            included: None,
        }
    }

    /// Why this data may not be sent, if it may not: a cell key or `meta.filters` key that is
    /// not a name, a row button that is not a command key or is listed twice, a `meta.search.fields` key that is
    /// not a path, a `meta.sort` that is not a sort expression, a `meta.ignored` entry
    /// without its query key, or an `included` that breaks D120 item 3 (an entry for every row
    /// and no other, one shape per name, to-many lists ordered by key, each key once, at most
    /// 100, no name also in `meta.ignored`, 1 to 10 names).
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        use crate::common::{is_command_key, is_name, is_path, is_sort_expression};

        let bad = |what: &str, value: &str| {
            Some(format!(
                "table data: {what} `{}` is not allowed",
                value.escape_debug()
            ))
        };
        for row in &self.rows {
            if let Some(name) = row.cells.keys().find(|name| !is_name(name)) {
                return bad("cell key", name);
            }
            if let Some(key) = row
                .buttons
                .iter()
                .flatten()
                .find(|key| !is_command_key(key))
            {
                return bad("row button", key);
            }
            if let Some(problem) = row
                .buttons
                .as_deref()
                .and_then(|buttons| crate::serde_util::duplicate("a row's buttons", buttons))
            {
                return Some(format!("table data: {problem}"));
            }
            if let Some(key) = row
                .links
                .iter()
                .flat_map(BTreeMap::keys)
                .find(|key| !is_command_key(key))
            {
                return bad("row link key", key);
            }
            if let Some(confirms) = &row.confirms {
                if confirms.len() > MAX_ROW_CONFIRMS {
                    return Some(format!(
                        "table data: a row has more than {MAX_ROW_CONFIRMS} confirms (D96)"
                    ));
                }
                if let Some(key) = confirms.keys().find(|key| !is_command_key(key)) {
                    return bad("row confirm key", key);
                }
                if let Some(problem) = confirms.values().find_map(RowConfirm::problem) {
                    return Some(format!("table data: {problem}"));
                }
            }
        }
        let meta = &self.meta;
        if let Some(name) = meta.filters.keys().find(|name| !is_name(name)) {
            return bad("filter", name);
        }
        if let Some(key) = meta.search.fields.keys().find(|key| !is_path(key)) {
            return bad("search key", key);
        }
        if !meta.sort.is_empty() && !is_sort_expression(&meta.sort) {
            return bad("sort", &meta.sort);
        }
        if meta.ignored.iter().any(|ignored| ignored.param.is_empty()) {
            return Some("table data: an ignored parameter needs its query key".into());
        }
        crate::include::included_problem(self)
    }
}

impl Serialize for TableData {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        TableData::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for TableData {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let data = TableData::deserialize(deserializer)?;
        match data.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(data),
        }
    }
}

/// ECMAScript's `\\s`: Unicode White_Space without U+0085, plus U+FEFF.
fn is_js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

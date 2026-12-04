//! Dashboard pages (`dashboard.schema.json`, spec `docs/dashboard.md`, decision D14).
//!
//! `{$v, kind: "dashboard", id, title?, description?, grid?: {cols}, widgets}`, where a widget
//! is a `stat` (one figure with an optional delta) or a `table` (embedded `table` + `data`, or
//! loaded lazily from a `url` under `/_xk/`).
//!
//! A widget the actor may not see is absent: gate widgets with `.can(..)` / `.visible_if(..)`
//! and resolve them with [`Dashboard::authorize`], as for menu entries and columns. Widget ids
//! and embedded `table.id`s must be unique within the page; serialization (and
//! deserialization) fail otherwise, since JSON Schema cannot express the rule.
//!
//! ```
//! use rust_decimal::Decimal;
//! use xitekit_core::{Currency, Dashboard, Money, StatDelta, Tone, Widget};
//!
//! let revenue = Money::new(Decimal::new(1_025_000, 2), Currency::USD).unwrap();
//! let page = Dashboard::new("admin.dashboard")
//!     .title("Dashboard")
//!     .grid(12)
//!     .widget(Widget::stat("orders-today", "Orders today", 128).span(3))
//!     .widget(
//!         Widget::stat("revenue", "Revenue", revenue)
//!             .delta(StatDelta::down(Decimal::new(43_000, 2)).tone(Tone::Danger))
//!             .span(3),
//!     )
//!     .widget(Widget::lazy_table(
//!         "top-products",
//!         "/_xk/dashboard/admin.dashboard/widgets/top-products",
//!     ));
//! let json = serde_json::to_value(&page).unwrap();
//! assert_eq!(json["widgets"][1]["value"]["amount"], "10250.00");
//! assert_eq!(json["widgets"][1]["delta"]["value"], "430.00");
//! ```

use std::collections::BTreeSet;
use std::fmt;

use rust_decimal::Decimal;
use serde::de::Error as _;
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::access::{Gate, Permissions, gate_builders, visible};
use crate::common::SchemaVersion;
use crate::money::{Money, parse_amount};
use crate::number::{SafeInt, decimal_string, int_or_string};
use crate::serde_util::wire_enum;
use crate::table::Table;
use crate::table_data::TableData;

wire_enum! {
    /// The dashboard `kind`, always `dashboard`.
    pub enum DashboardKind {
        /// `dashboard`.
        Dashboard = "dashboard",
    }
}

wire_enum! {
    /// Direction of a [`StatDelta`]; it carries the sign of the change.
    pub enum Direction {
        /// Rising.
        Up = "up",
        /// Falling.
        Down = "down",
        /// No change worth showing.
        Flat = "flat",
    }
}

wire_enum! {
    /// Whether a change is good or bad, independently of its direction (`$defs/tone`).
    pub enum Tone {
        /// Good.
        Success = "success",
        /// Bad.
        Danger = "danger",
        /// Needs attention.
        Warning = "warning",
        /// Neither (the default).
        Neutral = "neutral",
        /// Informational.
        Info = "info",
    }
}

wire_enum! {
    /// Unit of a [`StatDelta`] value other than the stat's own.
    pub enum DeltaUnit {
        /// The value is a percentage (`"12.5"` is 12.5 %).
        Percent = "percent",
    }
}

/// A dashboard rule the payload breaks: duplicate ids, a span or grid outside 1–12, a lazy URL
/// outside `/_xk/`, a negative delta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidDashboard(pub String);

impl fmt::Display for InvalidDashboard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid dashboard: {}", self.0)
    }
}

impl std::error::Error for InvalidDashboard {}

fn invalid(message: impl Into<String>) -> InvalidDashboard {
    InvalidDashboard(message.into())
}

fn check_size(what: &str, size: u8) -> Result<(), InvalidDashboard> {
    if (1..=12).contains(&size) {
        Ok(())
    } else {
        Err(invalid(format!("{what} {size} is outside 1..=12")))
    }
}

/// `stat.value`: a safe integer, a plain decimal string, or money.
///
/// Integers beyond ±(2^53 − 1) become decimal strings; there is no float.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatValue {
    /// JSON number (a safe integer).
    Int(SafeInt),
    /// Plain decimal string (`"3.75"`).
    Decimal(Decimal),
    /// Money `{amount, currency}`.
    Money(Money),
}

macro_rules! stat_from_int {
    ($($t:ty),*) => {$(
        impl From<$t> for StatValue {
            fn from(value: $t) -> Self {
                match int_or_string(value) {
                    Ok(int) => Self::Int(int),
                    // Out of range: the same integer as a decimal string.
                    Err(_) => Self::Decimal(Decimal::from(value)),
                }
            }
        }
    )*};
}
stat_from_int!(i8, i16, i32, i64, u8, u16, u32, u64, isize, usize);

impl From<SafeInt> for StatValue {
    fn from(value: SafeInt) -> Self {
        Self::Int(value)
    }
}

impl From<Decimal> for StatValue {
    fn from(value: Decimal) -> Self {
        Self::Decimal(value)
    }
}

impl From<Money> for StatValue {
    fn from(value: Money) -> Self {
        Self::Money(value)
    }
}

impl Serialize for StatValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Int(int) => int.serialize(serializer),
            Self::Decimal(decimal) => serializer.serialize_str(&decimal_string(*decimal)),
            Self::Money(money) => money.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for StatValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::String(text) => parse_amount(&text)
                .map(Self::Decimal)
                .map_err(D::Error::custom),
            object @ serde_json::Value::Object(_) => serde_json::from_value(object)
                .map(Self::Money)
                .map_err(D::Error::custom),
            number => serde_json::from_value(number)
                .map(Self::Int)
                .map_err(D::Error::custom),
        }
    }
}

/// Change against a comparison period: a non-negative magnitude and a [`Direction`].
///
/// ```
/// use rust_decimal::Decimal;
/// use xitekit_core::{Direction, StatDelta};
///
/// let delta = StatDelta::change(Decimal::new(-125, 1)).percent();
/// assert_eq!(delta.direction, Direction::Down);
/// assert_eq!(serde_json::to_value(&delta).unwrap()["value"], "12.5");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatDelta {
    /// Magnitude, never negative; serialized as a decimal string.
    pub value: Decimal,
    /// Direction (the sign).
    pub direction: Direction,
    /// Tone; `None` is `neutral`.
    pub tone: Option<Tone>,
    /// Unit; `None` is the unit of the stat value.
    pub unit: Option<DeltaUnit>,
}

impl StatDelta {
    /// A delta with magnitude `value` (must not be negative) and `direction`.
    #[must_use]
    pub fn new(value: Decimal, direction: Direction) -> Self {
        Self {
            value,
            direction,
            tone: None,
            unit: None,
        }
    }

    /// Rising by `value`.
    #[must_use]
    pub fn up(value: Decimal) -> Self {
        Self::new(value, Direction::Up)
    }

    /// Falling by `value`.
    #[must_use]
    pub fn down(value: Decimal) -> Self {
        Self::new(value, Direction::Down)
    }

    /// Flat, with the (negligible) change `value`.
    #[must_use]
    pub fn flat(value: Decimal) -> Self {
        Self::new(value, Direction::Flat)
    }

    /// From a signed change: positive is `up`, negative `down`, zero `flat`.
    #[must_use]
    pub fn change(change: Decimal) -> Self {
        let direction = if change.is_sign_positive() && !change.is_zero() {
            Direction::Up
        } else if change.is_zero() {
            Direction::Flat
        } else {
            Direction::Down
        };
        Self::new(change.abs(), direction)
    }

    /// Tone.
    #[must_use]
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = Some(tone);
        self
    }

    /// The value is a percentage.
    #[must_use]
    pub fn percent(mut self) -> Self {
        self.unit = Some(DeltaUnit::Percent);
        self
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeltaWire {
    value: String,
    direction: Direction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tone: Option<Tone>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unit: Option<DeltaUnit>,
}

impl Serialize for StatDelta {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.value.is_sign_negative() && !self.value.is_zero() {
            return Err(S::Error::custom(invalid(format!(
                "delta value {} is negative; the sign goes in `direction`",
                self.value
            ))));
        }
        DeltaWire {
            value: decimal_string(self.value),
            direction: self.direction,
            tone: self.tone,
            unit: self.unit,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for StatDelta {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = DeltaWire::deserialize(deserializer)?;
        if wire.value.starts_with('-') {
            return Err(D::Error::custom(invalid("delta value is negative")));
        }
        Ok(Self {
            value: parse_amount(&wire.value).map_err(D::Error::custom)?,
            direction: wire.direction,
            tone: wire.tone,
            unit: wire.unit,
        })
    }
}

/// `stat` widget: one figure. Stats are hidden, never masked; there is no `formatted`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StatWidget {
    /// Label (server-localized plain text).
    pub label: String,
    /// Value.
    pub value: StatValue,
    /// Change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta: Option<StatDelta>,
    /// Icon token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Link of the card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<crate::Href>,
}

/// Where a `table` widget's table comes from.
#[derive(Debug, Clone, PartialEq)]
pub enum TableSource {
    /// The table schema and its first page, inline.
    Embedded {
        /// Table schema.
        table: Box<Table>,
        /// First page.
        data: Box<TableData>,
    },
    /// `GET {url}` after the page renders, answering [`TableWidgetResponse`].
    Lazy {
        /// Path under `/_xk/`, without query or fragment.
        url: String,
    },
}

/// What a widget shows.
#[derive(Debug, Clone, PartialEq)]
pub enum WidgetKind {
    /// `stat`.
    Stat(StatWidget),
    /// `table`.
    Table {
        /// Title.
        title: Option<String>,
        /// Source.
        source: TableSource,
    },
}

/// One dashboard widget.
#[derive(Debug, Clone, PartialEq)]
pub struct Widget {
    /// Identifier, unique within the page.
    pub id: String,
    /// Grid columns spanned, 1–12.
    pub span: Option<u8>,
    /// What it shows.
    pub kind: WidgetKind,
    gate: Gate,
}

gate_builders!(Widget);

impl Widget {
    fn new(id: impl Into<String>, kind: WidgetKind) -> Self {
        Self {
            id: id.into(),
            span: None,
            kind,
            gate: Gate::default(),
        }
    }

    /// A `stat` widget.
    pub fn stat(
        id: impl Into<String>,
        label: impl Into<String>,
        value: impl Into<StatValue>,
    ) -> Self {
        Self::new(
            id,
            WidgetKind::Stat(StatWidget {
                label: label.into(),
                value: value.into(),
                delta: None,
                icon: None,
                href: None,
            }),
        )
    }

    /// A `table` widget with the table and its first page inline. Build `data` from the
    /// authorized table (its row buttons, visible columns).
    pub fn table(id: impl Into<String>, table: Table, data: TableData) -> Self {
        Self::new(
            id,
            WidgetKind::Table {
                title: None,
                source: TableSource::Embedded {
                    table: Box::new(table),
                    data: Box::new(data),
                },
            },
        )
    }

    /// A `table` widget the client loads from `url` (a path under `/_xk/`). The endpoint
    /// answers [`TableWidgetResponse`] and re-checks access.
    pub fn lazy_table(id: impl Into<String>, url: impl Into<String>) -> Self {
        Self::new(
            id,
            WidgetKind::Table {
                title: None,
                source: TableSource::Lazy { url: url.into() },
            },
        )
    }

    /// Grid columns spanned, 1–12.
    #[must_use]
    pub fn span(mut self, span: u8) -> Self {
        self.span = Some(span);
        self
    }

    /// Title of a table widget (stats use their label).
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        if let WidgetKind::Table { title: t, .. } = &mut self.kind {
            *t = Some(title.into());
        }
        self
    }

    /// Change of a stat.
    #[must_use]
    pub fn delta(mut self, delta: StatDelta) -> Self {
        if let WidgetKind::Stat(stat) = &mut self.kind {
            stat.delta = Some(delta);
        }
        self
    }

    /// Icon token of a stat.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        if let WidgetKind::Stat(stat) = &mut self.kind {
            stat.icon = Some(icon.into());
        }
        self
    }

    /// Link of a stat card.
    #[must_use]
    pub fn href(mut self, href: impl Into<crate::Href>) -> Self {
        if let WidgetKind::Stat(stat) = &mut self.kind {
            stat.href = Some(href.into());
        }
        self
    }

    /// The `table.id` of an embedded table.
    fn embedded_table_id(&self) -> Option<&str> {
        match &self.kind {
            WidgetKind::Table {
                source: TableSource::Embedded { table, .. },
                ..
            } => Some(&table.id),
            _ => None,
        }
    }

    fn check(&self) -> Result<(), InvalidDashboard> {
        if let Some(span) = self.span {
            check_size(&format!("widget `{}` span", self.id), span)?;
        }
        if let WidgetKind::Table {
            source: TableSource::Lazy { url },
            ..
        } = &self.kind
        {
            check_widget_url(url)?;
        }
        Ok(())
    }
}

/// `$defs/widgetUrl`: an app-relative path under `/_xk/`, no query, fragment or whitespace.
fn check_widget_url(url: &str) -> Result<(), InvalidDashboard> {
    let ok = url
        .strip_prefix("/_xk/")
        .and_then(|rest| rest.bytes().next())
        .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && url.len() <= 2048
        && !url.contains(['?', '#'])
        && !url.chars().any(char::is_whitespace);
    if ok {
        Ok(())
    } else {
        Err(invalid(format!(
            "widget url `{url}` must be a path under /_xk/ without query or fragment"
        )))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WidgetWire<'a> {
    #[serde(rename = "type")]
    widget_type: &'static str,
    id: &'a str,
    #[serde(flatten)]
    stat: Option<&'a StatWidget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    span: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    table: Option<&'a Table>,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<TableData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<&'a String>,
}

impl Serialize for Widget {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.check().map_err(S::Error::custom)?;
        let mut wire = WidgetWire {
            widget_type: "stat",
            id: &self.id,
            stat: None,
            title: None,
            span: self.span,
            table: None,
            data: None,
            url: None,
        };
        match &self.kind {
            WidgetKind::Stat(stat) => wire.stat = Some(stat),
            WidgetKind::Table { title, source } => {
                wire.widget_type = "table";
                wire.title = title.as_ref();
                match source {
                    TableSource::Embedded { table, data } => {
                        wire.table = Some(table);
                        wire.data = Some(table.visible_data(data).map_err(S::Error::custom)?);
                    }
                    TableSource::Lazy { url } => wire.url = Some(url),
                }
            }
        }
        wire.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Widget {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        fn take<T: serde::de::DeserializeOwned, E: serde::de::Error>(
            map: &mut serde_json::Map<String, serde_json::Value>,
            key: &str,
        ) -> Result<Option<T>, E> {
            map.remove(key)
                .map(|value| serde_json::from_value(value).map_err(E::custom))
                .transpose()
        }

        let mut map = serde_json::Map::deserialize(deserializer)?;
        let widget_type: String =
            take(&mut map, "type")?.ok_or_else(|| D::Error::missing_field("type"))?;
        let id: String = take(&mut map, "id")?.ok_or_else(|| D::Error::missing_field("id"))?;
        let span: Option<u8> = take(&mut map, "span")?;
        let kind = match widget_type.as_str() {
            // The rest is the stat body, which denies unknown keys.
            "stat" => WidgetKind::Stat(
                serde_json::from_value(serde_json::Value::Object(map)).map_err(D::Error::custom)?,
            ),
            "table" => {
                let title: Option<String> = take(&mut map, "title")?;
                let table: Option<Box<Table>> = take(&mut map, "table")?;
                let data: Option<Box<TableData>> = take(&mut map, "data")?;
                let url: Option<String> = take(&mut map, "url")?;
                if let Some(key) = map.keys().next() {
                    return Err(D::Error::custom(format!(
                        "unknown field `{key}` in table widget `{id}`"
                    )));
                }
                let source = match (table, data, url) {
                    (Some(table), Some(data), None) => TableSource::Embedded { table, data },
                    (None, None, Some(url)) => TableSource::Lazy { url },
                    _ => {
                        return Err(D::Error::custom(invalid(format!(
                            "table widget `{id}` needs either `table` with `data`, or `url`"
                        ))));
                    }
                };
                WidgetKind::Table { title, source }
            }
            other => {
                return Err(D::Error::unknown_variant(other, &["stat", "table"]));
            }
        };
        let widget = Self {
            span,
            ..Self::new(id, kind)
        };
        widget.check().map_err(D::Error::custom)?;
        Ok(widget)
    }
}

/// Body of `GET {url}` for a lazy table widget: the table and its first page. Cells of hidden
/// columns are left out when it serializes ([`Table::visible_data`]).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TableWidgetResponse {
    /// Table schema.
    pub table: Table,
    /// First page.
    pub data: TableData,
}

impl Serialize for TableWidgetResponse {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Wire<'a> {
            table: &'a Table,
            data: TableData,
        }
        Wire {
            table: &self.table,
            data: self
                .table
                .visible_data(&self.data)
                .map_err(S::Error::custom)?,
        }
        .serialize(serializer)
    }
}

/// `grid`: columns of the widget grid on wide screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Grid {
    /// 1–12.
    pub cols: u8,
}

/// A dashboard page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[serde(try_from = "DashboardWire")]
pub struct Dashboard {
    /// `$v`.
    #[serde(rename = "$v")]
    pub v: SchemaVersion,
    /// `dashboard`.
    pub kind: DashboardKind,
    /// Page identifier.
    pub id: String,
    /// Title; without it the client shows `ui.dashboard.title`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Grid hint.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "checked_grid"
    )]
    pub grid: Option<Grid>,
    /// Widgets in display order; hidden widgets are left out.
    #[serde(serialize_with = "visible_unique")]
    pub widgets: Vec<Widget>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DashboardWire {
    #[serde(rename = "$v")]
    v: SchemaVersion,
    kind: DashboardKind,
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    grid: Option<Grid>,
    widgets: Vec<Widget>,
}

impl TryFrom<DashboardWire> for Dashboard {
    type Error = InvalidDashboard;

    fn try_from(wire: DashboardWire) -> Result<Self, InvalidDashboard> {
        if let Some(grid) = wire.grid {
            check_size("grid cols", grid.cols)?;
        }
        check_unique(wire.widgets.iter())?;
        Ok(Self {
            v: wire.v,
            kind: wire.kind,
            id: wire.id,
            title: wire.title,
            description: wire.description,
            grid: wire.grid,
            widgets: wire.widgets,
        })
    }
}

fn check_unique<'a>(widgets: impl Iterator<Item = &'a Widget>) -> Result<(), InvalidDashboard> {
    let mut ids = BTreeSet::new();
    let mut tables = BTreeSet::new();
    for widget in widgets {
        if !ids.insert(widget.id.as_str()) {
            return Err(invalid(format!("duplicate widget id `{}`", widget.id)));
        }
        if let Some(table) = widget.embedded_table_id()
            && !tables.insert(table)
        {
            return Err(invalid(format!("duplicate embedded table id `{table}`")));
        }
    }
    Ok(())
}

fn checked_grid<S: Serializer>(grid: &Option<Grid>, serializer: S) -> Result<S::Ok, S::Error> {
    if let Some(grid) = grid {
        check_size("grid cols", grid.cols).map_err(S::Error::custom)?;
    }
    grid.serialize(serializer)
}

fn visible_unique<S: Serializer>(widgets: &[Widget], serializer: S) -> Result<S::Ok, S::Error> {
    let mut sent = Vec::new();
    for widget in widgets {
        if crate::access::Gated::gate(widget)
            .check()
            .map_err(S::Error::custom)?
        {
            sent.push(widget);
        }
    }
    check_unique(sent.into_iter()).map_err(S::Error::custom)?;
    visible(widgets, serializer)
}

impl Dashboard {
    /// An empty dashboard `id`.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            v: SchemaVersion,
            kind: DashboardKind::Dashboard,
            id: id.into(),
            title: None,
            description: None,
            grid: None,
            widgets: Vec::new(),
        }
    }

    /// Title.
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

    /// Grid columns on wide screens, 1–12.
    #[must_use]
    pub fn grid(mut self, cols: u8) -> Self {
        self.grid = Some(Grid { cols });
        self
    }

    /// Add a widget.
    #[must_use]
    pub fn widget(mut self, widget: Widget) -> Self {
        self.widgets.push(widget);
        self
    }

    /// Resolve `.can(..)` on widgets and inside embedded tables (columns, commands).
    #[must_use]
    pub fn authorize<P: Permissions + ?Sized>(mut self, permissions: &P) -> Self {
        self.widgets = self
            .widgets
            .into_iter()
            .map(|mut widget| {
                widget.gate.authorize(permissions);
                if let WidgetKind::Table {
                    source: TableSource::Embedded { table, .. },
                    ..
                } = &mut widget.kind
                {
                    let owned = std::mem::replace(table.as_mut(), Table::new("authorizing"));
                    **table = owned.authorize(permissions);
                }
                widget
            })
            .collect();
        self
    }
}

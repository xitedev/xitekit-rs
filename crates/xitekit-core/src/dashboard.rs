//! Dashboard pages (`dashboard.schema.json`, spec `docs/dashboard.md`, decisions D14, D17, D19).
//!
//! `{$v, kind: "dashboard", id, title?, description?, grid?: {cols}, widgets}`, where a widget
//! is a `stat` (one figure with an optional delta) or a `table` (embedded `table` + `data`, or
//! loaded lazily from a `url` under `/_xk/`).
//!
//! A widget the actor may not see is absent: gate widgets with `.can(..)` / `.visible_if(..)`
//! and resolve them with [`Dashboard::authorize`], as for menu entries and columns. The rules
//! JSON Schema cannot express are checked when a dashboard is serialized (and deserialized),
//! which fails instead of sending a payload the spec's `check:schema` would reject: unique
//! widget ids and embedded `table.id`s, every `span` within `grid.cols` (12 without `grid`),
//! the SearchSpec rules of embedded tables.
//!
//! Figures follow the number rule (D19): an integer is a JSON number, a fraction a canonical
//! decimal string (`"3.75"`, never `"3.750"` or `"128.0"`), money is at its currency's minor
//! unit, and a money delta without `unit` is a money amount string.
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
//!             .delta(StatDelta::down(Decimal::new(430, 0)).tone(Tone::Danger))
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

use crate::access::{Gate, Gated, Permissions, gate_builders};
use crate::common::{Href, SchemaVersion, is_endpoint};
use crate::money::{Currency, Money, parse_amount};
use crate::number::{Figure, SafeInt, figure, int_or_string, parse_canonical_decimal};
use crate::serde_util::{present, wire_enum};
use crate::table::Table;
use crate::table_data::TableData;

/// Grid columns when a dashboard has no `grid`.
pub const DEFAULT_GRID_COLS: u8 = 12;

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

/// A dashboard rule the payload breaks: duplicate ids, a span wider than the grid, a lazy URL
/// outside `/_xk/`, an empty title, a figure in a non-canonical encoding, a negative delta.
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

fn check_identifier(what: &str, id: &str) -> Result<(), InvalidDashboard> {
    if crate::common::is_identifier(id) {
        Ok(())
    } else {
        Err(invalid(format!(
            "{what} `{}` is not an identifier (`^[a-z0-9][a-z0-9_.-]*$`)",
            id.escape_debug()
        )))
    }
}

fn check_text(what: &str, text: Option<&String>) -> Result<(), InvalidDashboard> {
    match text {
        Some(text) if text.is_empty() => Err(invalid(format!("{what} is empty"))),
        _ => Ok(()),
    }
}

/// `stat.value`: an integer, a non-integral decimal, or money (D19).
///
/// An integer is sent as a JSON number and must lie within ±(2^53 − 1); a decimal as its
/// canonical string (an integral decimal is sent as a number); money at its currency's minor
/// unit. A value with no wire encoding (an integer beyond 2^53 − 1, money at a larger scale)
/// fails serialization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StatValue {
    /// JSON number (a safe integer).
    Int(SafeInt),
    /// A decimal, sent in its one encoding ([`figure`]).
    Decimal(Decimal),
    /// Money `{amount, currency}` at the canonical currency scale.
    Money(Money),
}

macro_rules! stat_from_int {
    ($($t:ty),*) => {$(
        impl From<$t> for StatValue {
            fn from(value: $t) -> Self {
                match int_or_string(value) {
                    Ok(int) => Self::Int(int),
                    // Out of range: kept, and refused when serialized (no wire encoding).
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

fn canonical_money(money: &Money) -> Result<(), InvalidDashboard> {
    let minor = money.currency().minor_unit();
    if money.amount().scale() == minor {
        Ok(())
    } else {
        Err(invalid(format!(
            "money `{}` {} is not at the canonical scale ({minor} digits); a stat has no precision",
            money.amount_string(),
            money.currency()
        )))
    }
}

impl Serialize for StatValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Int(int) => int.serialize(serializer),
            Self::Decimal(decimal) => figure(*decimal)
                .map_err(S::Error::custom)?
                .serialize(serializer),
            Self::Money(money) => {
                canonical_money(money).map_err(S::Error::custom)?;
                money.serialize(serializer)
            }
        }
    }
}

impl<'de> Deserialize<'de> for StatValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::String(text) => parse_canonical_decimal(&text)
                .map(Self::Decimal)
                .map_err(D::Error::custom),
            object @ serde_json::Value::Object(_) => {
                let money: Money = serde_json::from_value(object).map_err(D::Error::custom)?;
                canonical_money(&money).map_err(D::Error::custom)?;
                Ok(Self::Money(money))
            }
            number => serde_json::from_value(number)
                .map(Self::Int)
                .map_err(D::Error::custom),
        }
    }
}

/// Change against a comparison period: a non-negative magnitude and a [`Direction`].
///
/// The magnitude follows the number rule of its stat (D19): an integer is a JSON number, a
/// fraction a canonical decimal string, and for a money stat without `unit` an amount string
/// at the currency's minor unit (`"430.00"` USD). `up` and `down` need a non-zero magnitude.
///
/// ```
/// use rust_decimal::Decimal;
/// use xitekit_core::{Direction, StatDelta};
///
/// let delta = StatDelta::change(Decimal::new(-1250, 2)).percent();
/// assert_eq!(delta.direction, Direction::Down);
/// assert_eq!(serde_json::to_value(&delta).unwrap()["value"], "12.5");
/// assert_eq!(serde_json::to_value(StatDelta::up(Decimal::TWO)).unwrap()["value"], 2);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct StatDelta {
    /// Magnitude, never negative.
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

    /// Rising by `value` (non-zero).
    #[must_use]
    pub fn up(value: Decimal) -> Self {
        Self::new(value, Direction::Up)
    }

    /// Falling by `value` (non-zero).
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
        let direction = if change.is_zero() {
            Direction::Flat
        } else if change.is_sign_positive() {
            Direction::Up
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

    fn check(&self) -> Result<(), InvalidDashboard> {
        if self.value.is_sign_negative() && !self.value.is_zero() {
            return Err(invalid(format!(
                "delta value {} is negative; the sign goes in `direction`",
                self.value
            )));
        }
        if self.value.is_zero() && matches!(self.direction, Direction::Up | Direction::Down) {
            return Err(invalid(format!(
                "a `{}` delta needs a non-zero magnitude",
                self.direction
            )));
        }
        Ok(())
    }

    /// The wire magnitude: a money amount string in `currency` (a money stat without `unit`),
    /// otherwise the number rule.
    fn wire_value(&self, currency: Option<Currency>) -> Result<DeltaValue, InvalidDashboard> {
        self.check()?;
        match currency {
            Some(currency) if self.unit.is_none() => Money::new(self.value.abs(), currency)
                .map(|money| DeltaValue::Amount(money.amount_string()))
                .map_err(|error| invalid(format!("money delta: {error}"))),
            _ => figure(self.value.abs())
                .map(DeltaValue::Figure)
                .map_err(|error| invalid(error.to_string())),
        }
    }
}

/// How a delta magnitude is written.
#[derive(Serialize)]
#[serde(untagged)]
enum DeltaValue {
    Figure(Figure),
    Amount(String),
}

#[derive(Serialize)]
struct DeltaOut {
    value: DeltaValue,
    direction: Direction,
    #[serde(skip_serializing_if = "Option::is_none")]
    tone: Option<Tone>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unit: Option<DeltaUnit>,
}

impl StatDelta {
    fn out(&self, currency: Option<Currency>) -> Result<DeltaOut, InvalidDashboard> {
        Ok(DeltaOut {
            value: self.wire_value(currency)?,
            direction: self.direction,
            tone: self.tone,
            unit: self.unit,
        })
    }
}

/// A delta on its own, outside a stat: the number rule applies.
impl Serialize for StatDelta {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.out(None)
            .map_err(S::Error::custom)?
            .serialize(serializer)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeltaIn {
    value: serde_json::Value,
    direction: Direction,
    #[serde(default)]
    tone: Option<Tone>,
    #[serde(default)]
    unit: Option<DeltaUnit>,
}

/// What a delta's magnitude must look like.
#[derive(Clone, Copy)]
enum DeltaRule {
    /// Outside a stat: either encoding (`$defs/deltaMagnitude`).
    Any,
    /// The number rule (`$defs/numberMagnitude`).
    Number,
    /// A money amount at the currency's scale (`$defs/moneyMagnitude`).
    Money(Currency),
}

impl DeltaIn {
    fn into_delta(self, rule: DeltaRule) -> Result<StatDelta, InvalidDashboard> {
        let number = |value: &serde_json::Value| -> Result<Decimal, InvalidDashboard> {
            match value {
                serde_json::Value::String(text) => parse_canonical_decimal(text)
                    .map_err(|error| invalid(format!("delta value: {error}"))),
                other => serde_json::from_value::<SafeInt>(other.clone())
                    .map(|int| Decimal::from(int.get()))
                    .map_err(|error| invalid(format!("delta value: {error}"))),
            }
        };
        let amount = |value: &serde_json::Value,
                      currency: Option<Currency>|
         -> Result<Decimal, InvalidDashboard> {
            let serde_json::Value::String(text) = value else {
                return Err(invalid("a money delta is an amount string"));
            };
            let amount =
                parse_amount(text).map_err(|error| invalid(format!("delta value: {error}")))?;
            if let Some(currency) = currency
                && amount.scale() != currency.minor_unit()
            {
                return Err(invalid(format!(
                    "money delta `{text}` is not at the scale of {currency}"
                )));
            }
            Ok(amount)
        };
        let value = match rule {
            DeltaRule::Number => number(&self.value)?,
            DeltaRule::Money(currency) => amount(&self.value, Some(currency))?,
            DeltaRule::Any => number(&self.value).or_else(|_| amount(&self.value, None))?,
        };
        if value.is_sign_negative()
            || matches!(&self.value, serde_json::Value::String(t) if t.starts_with('-'))
        {
            return Err(invalid("delta value is negative"));
        }
        let delta = StatDelta {
            value,
            direction: self.direction,
            tone: self.tone,
            unit: self.unit,
        };
        delta.check()?;
        Ok(delta)
    }
}

impl<'de> Deserialize<'de> for StatDelta {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        DeltaIn::deserialize(deserializer)?
            .into_delta(DeltaRule::Any)
            .map_err(D::Error::custom)
    }
}

/// `stat` widget: one figure. Stats are hidden, never masked; there is no `formatted`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct StatWidget {
    /// Label (server-localized plain text, not empty).
    pub label: String,
    /// Value.
    pub value: StatValue,
    /// Change.
    pub delta: Option<StatDelta>,
    /// Icon token.
    pub icon: Option<String>,
    /// Link of the card.
    pub href: Option<Href>,
}

impl StatWidget {
    fn currency(&self) -> Option<Currency> {
        match &self.value {
            StatValue::Money(money) => Some(money.currency()),
            _ => None,
        }
    }
}

#[derive(Serialize)]
struct StatOut<'a> {
    label: &'a str,
    value: &'a StatValue,
    #[serde(skip_serializing_if = "Option::is_none")]
    delta: Option<DeltaOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    href: Option<&'a Href>,
}

impl Serialize for StatWidget {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        check_text("stat label", Some(&self.label)).map_err(S::Error::custom)?;
        let delta = self
            .delta
            .as_ref()
            .map(|delta| delta.out(self.currency()))
            .transpose()
            .map_err(S::Error::custom)?;
        StatOut {
            label: &self.label,
            value: &self.value,
            delta,
            icon: self.icon.as_ref(),
            href: self.href.as_ref(),
        }
        .serialize(serializer)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatIn {
    label: String,
    value: StatValue,
    #[serde(default)]
    delta: Option<DeltaIn>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    href: Option<Href>,
}

impl<'de> Deserialize<'de> for StatWidget {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = StatIn::deserialize(deserializer)?;
        check_text("stat label", Some(&wire.label)).map_err(D::Error::custom)?;
        let rule = match (&wire.value, wire.delta.as_ref().and_then(|d| d.unit)) {
            (StatValue::Money(money), None) => DeltaRule::Money(money.currency()),
            _ => DeltaRule::Number,
        };
        let delta = wire
            .delta
            .map(|delta| delta.into_delta(rule))
            .transpose()
            .map_err(D::Error::custom)?;
        Ok(Self {
            label: wire.label,
            value: wire.value,
            delta,
            icon: wire.icon,
            href: wire.href,
        })
    }
}

/// `features` of a table widget (`$defs/tableFeatures`): opt-in controls, all off by default.
///
/// With a flag off the client renders no control and the lazy endpoint ignores the matching
/// query parameters (`meta.ignored`, reason `disabled`). An embedded widget may only switch on
/// `selection`; the others need a lazy widget.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct TableFeatures {
    /// Paging (`page`, `perPage`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pagination: Option<bool>,
    /// Sorting (`sort`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub sort: Option<bool>,
    /// Filters (`filter[...]`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub filters: Option<bool>,
    /// Search (`search`, `search[...]`, `strict`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub search: Option<bool>,
    /// Row selection and bulk commands.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub selection: Option<bool>,
}

impl TableFeatures {
    /// Every control off.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Switch paging on (lazy widgets only).
    #[must_use]
    pub fn pagination(mut self) -> Self {
        self.pagination = Some(true);
        self
    }

    /// Switch sorting on (lazy widgets only).
    #[must_use]
    pub fn sort(mut self) -> Self {
        self.sort = Some(true);
        self
    }

    /// Switch filters on (lazy widgets only).
    #[must_use]
    pub fn filters(mut self) -> Self {
        self.filters = Some(true);
        self
    }

    /// Switch search on (lazy widgets only).
    #[must_use]
    pub fn search(mut self) -> Self {
        self.search = Some(true);
        self
    }

    /// Switch row selection on.
    #[must_use]
    pub fn selection(mut self) -> Self {
        self.selection = Some(true);
        self
    }

    fn check_embedded(&self, id: &str) -> Result<(), InvalidDashboard> {
        let needs_url = [
            ("pagination", self.pagination),
            ("sort", self.sort),
            ("filters", self.filters),
            ("search", self.search),
        ];
        match needs_url.iter().find(|(_, on)| *on == Some(true)) {
            Some((name, _)) => Err(invalid(format!(
                "embedded table widget `{id}` cannot enable `{name}`; use a lazy widget"
            ))),
            None => Ok(()),
        }
    }
}

/// Where a `table` widget's table comes from.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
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
#[non_exhaustive]
pub enum WidgetKind {
    /// `stat`.
    Stat(StatWidget),
    /// `table`.
    Table {
        /// Title (not empty).
        title: Option<String>,
        /// Opt-in controls.
        features: Option<TableFeatures>,
        /// Source.
        source: TableSource,
    },
}

/// One dashboard widget.
///
/// Kind-specific builders ([`title`](Self::title) on tables; [`delta`](Self::delta),
/// [`icon`](Self::icon) and [`href`](Self::href) on stats; [`features`](Self::features) on
/// tables) panic in debug builds when called on the other kind, and do nothing in release
/// builds.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Widget {
    /// Identifier, unique within the page.
    pub id: String,
    /// Grid columns spanned, `1 <= span <= grid.cols`.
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

    /// A `table` widget with the table and its first page inline. Give the table an id of its
    /// own, not the id of a full-page table (D17). Cells of hidden columns are left out when it
    /// serializes ([`Table::visible_data`]).
    pub fn table(id: impl Into<String>, table: Table, data: TableData) -> Self {
        Self::new(
            id,
            WidgetKind::Table {
                title: None,
                features: None,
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
                features: None,
                source: TableSource::Lazy { url: url.into() },
            },
        )
    }

    /// Grid columns spanned, `1 <= span <= grid.cols` (12 without a grid).
    #[must_use]
    pub fn span(mut self, span: u8) -> Self {
        self.span = Some(span);
        self
    }

    /// Title of a table widget (stats use their label).
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        match &mut self.kind {
            WidgetKind::Table { title: t, .. } => *t = Some(title.into()),
            WidgetKind::Stat(_) => debug_assert!(false, "`title` is for table widgets"),
        }
        self
    }

    /// Opt-in controls of a table widget.
    #[must_use]
    pub fn features(mut self, features: TableFeatures) -> Self {
        match &mut self.kind {
            WidgetKind::Table { features: f, .. } => *f = Some(features),
            WidgetKind::Stat(_) => debug_assert!(false, "`features` is for table widgets"),
        }
        self
    }

    fn stat_mut(&mut self, what: &str) -> Option<&mut StatWidget> {
        match &mut self.kind {
            WidgetKind::Stat(stat) => Some(stat),
            WidgetKind::Table { .. } => {
                debug_assert!(false, "`{what}` is for stat widgets");
                None
            }
        }
    }

    /// Change of a stat.
    #[must_use]
    pub fn delta(mut self, delta: StatDelta) -> Self {
        if let Some(stat) = self.stat_mut("delta") {
            stat.delta = Some(delta);
        }
        self
    }

    /// Icon token of a stat.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        if let Some(stat) = self.stat_mut("icon") {
            stat.icon = Some(icon.into());
        }
        self
    }

    /// Link of a stat card.
    #[must_use]
    pub fn href(mut self, href: impl Into<Href>) -> Self {
        if let Some(stat) = self.stat_mut("href") {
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
        check_identifier("widget id", &self.id)?;
        if let Some(span) = self.span {
            check_size(&format!("widget `{}` span", self.id), span)?;
        }
        if let WidgetKind::Table {
            title,
            features,
            source,
        } = &self.kind
        {
            check_text(&format!("widget `{}` title", self.id), title.as_ref())?;
            match source {
                TableSource::Lazy { url } => check_widget_url(url)?,
                TableSource::Embedded { .. } => {
                    if let Some(features) = features {
                        features.check_embedded(&self.id)?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// `$defs/widgetUrl`: a protocol endpoint (segment-wise, no `.`/`..`, `%`, `\`, whitespace,
/// query or fragment) whose first segment is `_xk` and whose second starts with `a-z` or `0-9`.
fn check_widget_url(url: &str) -> Result<(), InvalidDashboard> {
    let ok = is_endpoint(url)
        && url
            .strip_prefix("/_xk/")
            .and_then(|rest| rest.bytes().next())
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    if ok {
        Ok(())
    } else {
        Err(invalid(format!(
            "widget url `{}` must be a path under /_xk/ of plain segments (no `.` or `..`, \
             `%`, `\\`, query or fragment)",
            url.escape_debug()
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
    features: Option<&'a TableFeatures>,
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
            features: None,
            table: None,
            data: None,
            url: None,
        };
        match &self.kind {
            WidgetKind::Stat(stat) => wire.stat = Some(stat),
            WidgetKind::Table {
                title,
                features,
                source,
            } => {
                wire.widget_type = "table";
                wire.title = title.as_ref();
                wire.features = features.as_ref();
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
        // No widget key is nullable: `null` is not "absent" (`features: null` is invalid).
        if let Some((key, _)) = map.iter().find(|(_, value)| value.is_null()) {
            return Err(D::Error::custom(format!(
                "widget key `{key}` may not be null"
            )));
        }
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
                let features: Option<TableFeatures> = take(&mut map, "features")?;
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
                WidgetKind::Table {
                    title,
                    features,
                    source,
                }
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
///
/// The lazy widget transport (spec `docs/dashboard.md`) is a plain JSON `GET` with
/// `Accept: application/json` and `X-Xitekit: 1`; answer 400 without the header, 200 with this
/// bare body, 403/404 with the S3 bodies.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct TableWidgetResponse {
    /// Table schema.
    pub table: Table,
    /// First page.
    pub data: TableData,
}

impl TableWidgetResponse {
    /// The response for `table` and its first page.
    #[must_use]
    pub fn new(table: Table, data: TableData) -> Self {
        Self { table, data }
    }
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

/// `grid`: the number of columns every widget `span` is measured in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Grid {
    /// 1–12.
    pub cols: u8,
}

/// A dashboard page.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[serde(try_from = "DashboardWire")]
#[non_exhaustive]
pub struct Dashboard {
    /// `$v`.
    #[serde(rename = "$v")]
    pub v: SchemaVersion,
    /// `dashboard`.
    pub kind: DashboardKind,
    /// Page identifier.
    pub id: String,
    /// Title (not empty); without it the client shows `ui.dashboard.title`.
    pub title: Option<String>,
    /// Description.
    pub description: Option<String>,
    /// Grid; without it spans count in 12 columns.
    pub grid: Option<Grid>,
    /// Widgets in display order; hidden widgets are left out.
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
        let dashboard = Self {
            v: wire.v,
            kind: wire.kind,
            id: wire.id,
            title: wire.title,
            description: wire.description,
            grid: wire.grid,
            widgets: wire.widgets,
        };
        dashboard.check(dashboard.widgets.iter())?;
        Ok(dashboard)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DashboardOut<'a> {
    #[serde(rename = "$v")]
    v: SchemaVersion,
    kind: DashboardKind,
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    grid: Option<&'a Grid>,
    widgets: Vec<&'a Widget>,
}

impl Serialize for Dashboard {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sent = Vec::new();
        for widget in &self.widgets {
            if widget.gate().check().map_err(S::Error::custom)? {
                sent.push(widget);
            }
        }
        self.check(sent.iter().copied()).map_err(S::Error::custom)?;
        DashboardOut {
            v: self.v,
            kind: self.kind,
            id: &self.id,
            title: self.title.as_ref(),
            description: self.description.as_ref(),
            grid: self.grid.as_ref(),
            widgets: sent,
        }
        .serialize(serializer)
    }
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

    /// Grid columns every `span` is measured in, 1–12.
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

    /// The page rules over the widgets that are sent.
    fn check<'a>(&self, widgets: impl Iterator<Item = &'a Widget>) -> Result<(), InvalidDashboard> {
        check_identifier("dashboard id", &self.id)?;
        check_text("dashboard title", self.title.as_ref())?;
        let cols = match self.grid {
            Some(grid) => {
                check_size("grid cols", grid.cols)?;
                grid.cols
            }
            None => DEFAULT_GRID_COLS,
        };
        let mut ids = BTreeSet::new();
        let mut tables = BTreeSet::new();
        for widget in widgets {
            if !ids.insert(widget.id.as_str()) {
                return Err(invalid(format!("duplicate widget id `{}`", widget.id)));
            }
            if let Some(span) = widget.span
                && span > cols
            {
                return Err(invalid(format!(
                    "widget `{}` span {span} exceeds grid cols {cols}",
                    widget.id
                )));
            }
            if let Some(table) = widget.embedded_table_id()
                && !tables.insert(table)
            {
                return Err(invalid(format!("duplicate embedded table id `{table}`")));
            }
        }
        Ok(())
    }
}

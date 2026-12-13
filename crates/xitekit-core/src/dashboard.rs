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
//! use xitekit_core::Decimal;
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
use crate::chart::{
    ChartData, ChartHeight, ChartKind, ChartSource, ChartValue, ChartWidget, ValueFormat, XType,
    XUnit, YScale,
};
use crate::command::{Command, CommandKind, CommandScope};
use crate::common::{Badge, LocalHref, SchemaVersion, is_endpoint};
use crate::list_progress::{
    ListItem, ListSource, ListWidget, ProgressReading, ProgressSource, ProgressWidget,
};
use crate::money::{Currency, Money, parse_amount};
use crate::number::{Figure, SafeInt, figure, int_or_string, parse_canonical_decimal};
use crate::query::Date;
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

pub(crate) fn invalid(message: impl Into<String>) -> InvalidDashboard {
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

pub(crate) fn check_text(what: &str, text: Option<&String>) -> Result<(), InvalidDashboard> {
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
/// use xitekit_core::Decimal;
/// use xitekit_core::{Direction, StatDelta};
///
/// let delta = StatDelta::change(Decimal::new(-1250, 2)).percent();
/// assert_eq!(delta.direction, Direction::Down);
/// assert_eq!(serde_json::to_value(&delta).unwrap()["value"], "12.5");
/// assert_eq!(serde_json::to_value(StatDelta::up(Decimal::TWO)).unwrap()["value"], 2);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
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
    /// Comparison period (D64), such as "vs last month": server-localized plain text on one
    /// line, 1 to 60 code points, not blank, naming the period only (no figures). The delta
    /// object is closed, so send it only to renderers on spec 0.5.0-alpha.7 or later.
    pub label: Option<String>,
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
            label: None,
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

    /// The comparison period (D64), such as "vs last month"; checked when serialized.
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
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
        if let Some(label) = &self.label {
            check_delta_label(label)?;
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
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
}

impl StatDelta {
    fn out(&self, currency: Option<Currency>) -> Result<DeltaOut, InvalidDashboard> {
        Ok(DeltaOut {
            value: self.wire_value(currency)?,
            direction: self.direction,
            tone: self.tone,
            unit: self.unit,
            label: self.label.clone(),
        })
    }
}

/// `$defs/delta` `label` (D64): 1 to 60 code points, not blank, no control character and no
/// line or paragraph separator.
fn check_delta_label(label: &str) -> Result<(), InvalidDashboard> {
    let count = label.chars().count();
    // JavaScript `\s` (the schema's blank test) also covers U+FEFF.
    let blank = label.chars().all(|c| c.is_whitespace() || c == '\u{feff}');
    let breaks = label
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'));
    if !(1..=60).contains(&count) || blank || breaks {
        return Err(invalid(
            "a delta `label` is one line of 1 to 60 characters, not blank",
        ));
    }
    Ok(())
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
    #[serde(default)]
    label: Option<String>,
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
            label: self.label,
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

wire_enum! {
    /// Kind of a stat value that is not a number (D55). Without one, a stat is a number or
    /// money ([`StatValue`]), the only kind that may carry a [`StatDelta`].
    pub enum StatValueType {
        /// Short plain text, 1 to 120 characters.
        Text = "text",
        /// A calendar date `YYYY-MM-DD`.
        Date = "date",
        /// A UTC instant `YYYY-MM-DDTHH:MM:SSZ`, shown in the display time zone.
        Datetime = "datetime",
        /// A label with a color token.
        Badge = "badge",
        /// A label that links into the app.
        Link = "link",
    }
}

/// Value of a `link` stat (`$defs/statLink`): a label and a same-origin target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct StatLink {
    /// Label (plain text, not empty).
    pub label: String,
    /// Same-origin target.
    pub href: LocalHref,
}

impl StatLink {
    /// A link labelled `label` to `href`.
    pub fn new(label: impl Into<String>, href: impl Into<LocalHref>) -> Self {
        Self {
            label: label.into(),
            href: href.into(),
        }
    }
}

/// Longest text of a `text` stat, in characters.
const MAX_STAT_TEXT: usize = 120;
/// Longest `common.schema.json#/$defs/plainText`, in characters.
use crate::common::MAX_PLAIN_TEXT;

/// What a stat shows (D55): a number or money with an optional change, or a typed value.
/// A typed value may be `None`, "no value yet" (`value: null`; the card shows
/// `ui.dashboard.no_value`).
///
/// It is also the body of `GET {url}` for a lazy stat ([`StatWidgetResponse`], D56):
/// `{valueType?, value, delta?}`.
///
/// ```
/// use xitekit_core::{Date, StatContent, StatLink};
///
/// let json = |content: StatContent| serde_json::to_value(content).unwrap();
/// assert_eq!(json(StatContent::number(42))["value"], 42);
/// assert_eq!(json(StatContent::date(Date::parse("2026-12-01")))["value"], "2026-12-01");
/// let link = json(StatContent::link(StatLink::new("INV-0042", "/admin/invoices/42")));
/// assert_eq!(link["valueType"], "link");
/// assert_eq!(json(StatContent::text(None))["value"], serde_json::Value::Null);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum StatContent {
    /// A number or money (D14, D19), with an optional change.
    Number {
        /// The figure.
        value: StatValue,
        /// Change against a comparison period.
        delta: Option<StatDelta>,
    },
    /// `text`: plain text, 1 to 120 characters.
    Text(Option<String>),
    /// `date`: a calendar date.
    Date(Option<Date>),
    /// `datetime`: a UTC instant `YYYY-MM-DDTHH:MM:SSZ` (checked when sent and read).
    Datetime(Option<String>),
    /// `badge`: `{text, color?}` with a color token.
    Badge(Option<Badge>),
    /// `link`: `{label, href}`.
    Link(Option<StatLink>),
}

/// Body of `GET {url}` for a lazy stat (`$defs/statWidgetResponse`, D56): the value part of the
/// stat, under the rules of an embedded one. Its `valueType` is the widget's own.
///
/// The transport is the lazy widget transport (plain JSON, `X-Xitekit: 1`); answer 400 without
/// the header, 403/404 with `{message}`, 429 with `Retry-After` (D50).
pub type StatWidgetResponse = StatContent;

impl StatContent {
    /// A number or money without a change.
    pub fn number(value: impl Into<StatValue>) -> Self {
        Self::Number {
            value: value.into(),
            delta: None,
        }
    }

    /// A `text` value.
    pub fn text(text: impl Into<Option<String>>) -> Self {
        Self::Text(text.into())
    }

    /// A `date` value.
    #[must_use]
    pub fn date(date: Option<Date>) -> Self {
        Self::Date(date)
    }

    /// A `datetime` value, a UTC instant `YYYY-MM-DDTHH:MM:SSZ`.
    pub fn datetime(instant: impl Into<Option<String>>) -> Self {
        Self::Datetime(instant.into())
    }

    /// A `badge` value.
    pub fn badge(badge: impl Into<Option<Badge>>) -> Self {
        Self::Badge(badge.into())
    }

    /// A `link` value.
    pub fn link(link: impl Into<Option<StatLink>>) -> Self {
        Self::Link(link.into())
    }

    /// No value yet, of `value_type`.
    #[must_use]
    pub fn none(value_type: StatValueType) -> Self {
        match value_type {
            StatValueType::Text => Self::Text(None),
            StatValueType::Date => Self::Date(None),
            StatValueType::Datetime => Self::Datetime(None),
            StatValueType::Badge => Self::Badge(None),
            StatValueType::Link => Self::Link(None),
        }
    }

    /// The change of a number; `None` on typed values, which have none.
    #[must_use]
    pub fn delta(mut self, change: StatDelta) -> Self {
        match &mut self {
            Self::Number { delta, .. } => *delta = Some(change),
            _ => debug_assert!(false, "only a number stat has a `delta`"),
        }
        self
    }

    /// `valueType`; `None` for a number.
    #[must_use]
    pub fn value_type(&self) -> Option<StatValueType> {
        Some(match self {
            Self::Number { .. } => return None,
            Self::Text(_) => StatValueType::Text,
            Self::Date(_) => StatValueType::Date,
            Self::Datetime(_) => StatValueType::Datetime,
            Self::Badge(_) => StatValueType::Badge,
            Self::Link(_) => StatValueType::Link,
        })
    }

    fn currency(&self) -> Option<Currency> {
        match self {
            Self::Number {
                value: StatValue::Money(money),
                ..
            } => Some(money.currency()),
            _ => None,
        }
    }

    /// Why this value breaks `$defs/statValueRules`, if it does.
    pub(crate) fn check(&self) -> Result<(), InvalidDashboard> {
        match self {
            Self::Number { .. } | Self::Date(_) | Self::Text(None) => Ok(()),
            Self::Text(Some(text)) => {
                let chars = text.chars().count();
                if (1..=MAX_STAT_TEXT).contains(&chars) {
                    Ok(())
                } else {
                    Err(invalid(format!(
                        "a text stat has 1 to {MAX_STAT_TEXT} characters, not {chars}"
                    )))
                }
            }
            Self::Datetime(Some(instant)) if !crate::form::is_instant(instant) => {
                Err(invalid(format!(
                    "datetime stat `{}` is not a UTC instant `YYYY-MM-DDTHH:MM:SSZ`",
                    instant.escape_debug()
                )))
            }
            Self::Badge(Some(badge)) => match &badge.color {
                Some(color) if !is_color_token(color) => Err(invalid(format!(
                    "badge color `{}` is not a color token",
                    color.escape_debug()
                ))),
                _ => Ok(()),
            },
            Self::Link(Some(link)) => {
                if link.label.is_empty() || link.label.chars().count() > MAX_PLAIN_TEXT {
                    Err(invalid("a link stat label is plain text, not empty"))
                } else {
                    Ok(())
                }
            }
            Self::Datetime(_) | Self::Badge(None) | Self::Link(None) => Ok(()),
        }
    }

    /// The wire value and delta.
    pub(crate) fn out(&self) -> Result<StatContentOut<'_>, InvalidDashboard> {
        self.check()?;
        let value = match self {
            Self::Number { value, .. } => StatValueOut::Number(value),
            Self::Text(text) => StatValueOut::Text(text.as_deref()),
            Self::Date(date) => StatValueOut::Date(date.map(|date| date.to_string())),
            Self::Datetime(instant) => StatValueOut::Text(instant.as_deref()),
            Self::Badge(badge) => StatValueOut::Badge(badge.as_ref()),
            Self::Link(link) => StatValueOut::Link(link.as_ref()),
        };
        let delta = match self {
            Self::Number {
                delta: Some(delta), ..
            } => Some(delta.out(self.currency())?),
            _ => None,
        };
        Ok(StatContentOut {
            value_type: self.value_type(),
            value,
            delta,
        })
    }

    /// Reads `valueType`, `value` and `delta` out of `map`.
    pub(crate) fn take(
        map: &mut serde_json::Map<String, serde_json::Value>,
    ) -> Result<Self, String> {
        let value_type: Option<StatValueType> = map
            .remove("valueType")
            .map(serde_json::from_value)
            .transpose()
            .map_err(|error| format!("valueType: {error}"))?;
        let value = map.remove("value").ok_or("a stat value needs `value`")?;
        let delta = map.remove("delta");
        let typed = |value: serde_json::Value| -> Result<Option<serde_json::Value>, String> {
            if delta.is_some() {
                return Err("a stat with `valueType` has no `delta`".into());
            }
            Ok((!value.is_null()).then_some(value))
        };
        fn parse<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> Result<T, String> {
            serde_json::from_value(value).map_err(|error| error.to_string())
        }
        let content = match value_type {
            None => {
                if value.is_null() {
                    return Err("a number stat has a value; `null` needs a `valueType`".into());
                }
                let value: StatValue = parse(value)?;
                let delta = delta
                    .map(|delta| {
                        let delta: DeltaIn = parse(delta)?;
                        let rule = match (&value, delta.unit) {
                            (StatValue::Money(money), None) => DeltaRule::Money(money.currency()),
                            _ => DeltaRule::Number,
                        };
                        delta.into_delta(rule).map_err(|error| error.to_string())
                    })
                    .transpose()?;
                Self::Number { value, delta }
            }
            Some(StatValueType::Text) => Self::Text(typed(value)?.map(parse).transpose()?),
            Some(StatValueType::Date) => Self::Date(
                typed(value)?
                    .map(|value| {
                        let text: String = parse(value)?;
                        Date::parse(&text).ok_or(format!("`{text}` is not a date `YYYY-MM-DD`"))
                    })
                    .transpose()?,
            ),
            Some(StatValueType::Datetime) => Self::Datetime(typed(value)?.map(parse).transpose()?),
            Some(StatValueType::Badge) => Self::Badge(typed(value)?.map(parse).transpose()?),
            Some(StatValueType::Link) => Self::Link(typed(value)?.map(parse).transpose()?),
        };
        content.check().map_err(|error| error.to_string())?;
        Ok(content)
    }
}

use crate::common::is_color_token;

#[derive(Serialize)]
#[serde(untagged)]
enum StatValueOut<'a> {
    Number(&'a StatValue),
    Text(Option<&'a str>),
    Date(Option<String>),
    Badge(Option<&'a Badge>),
    Link(Option<&'a StatLink>),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StatContentOut<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    value_type: Option<StatValueType>,
    value: StatValueOut<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    delta: Option<DeltaOut>,
}

impl Serialize for StatContent {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.out().map_err(S::Error::custom)?.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for StatContent {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut map = serde_json::Map::deserialize(deserializer)?;
        let content = Self::take(&mut map).map_err(D::Error::custom)?;
        if let Some(key) = map.keys().next() {
            return Err(D::Error::custom(format!(
                "unknown field `{key}` in a stat answer"
            )));
        }
        Ok(content)
    }
}

/// Where a stat's value comes from (D56).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum StatSource {
    /// In the page.
    Embedded(StatContent),
    /// `GET {url}` after the page renders, answering [`StatWidgetResponse`] with this
    /// `valueType`.
    Lazy {
        /// Path under `/_xk/`, without query or fragment.
        url: String,
        /// The `valueType` of the answer; `None` for a number.
        value_type: Option<StatValueType>,
    },
}

/// `stat` widget: one value. Stats are hidden, never masked; there is no `formatted`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct StatWidget {
    /// Label (server-localized plain text, not empty).
    pub label: String,
    /// The value, or where to load it.
    pub source: StatSource,
    /// Icon token.
    pub icon: Option<String>,
    /// Link of the card, a same-origin [`LocalHref`] (D68); never on a `link` stat.
    pub href: Option<LocalHref>,
    /// Live refresh of a lazy stat (`refreshMs`, D110): 15 seconds to one hour, whole
    /// milliseconds, only with a `url`.
    pub refresh: Option<std::time::Duration>,
}

impl StatWidget {
    fn refresh_ms(&self) -> Result<Option<u64>, InvalidDashboard> {
        let Some(refresh) = self.refresh else {
            return Ok(None);
        };
        if matches!(self.source, StatSource::Embedded(_)) {
            return Err(invalid(
                "`refreshMs` is only on a lazy stat (with `url`, D110)",
            ));
        }
        if !(crate::chart::MIN_REFRESH..=crate::chart::MAX_REFRESH).contains(&refresh)
            || refresh.subsec_nanos() % 1_000_000 != 0
        {
            return Err(invalid(format!(
                "refreshMs is whole milliseconds from 15000 to 3600000, not {refresh:?}"
            )));
        }
        Ok(u64::try_from(refresh.as_millis()).ok())
    }

    fn value_type(&self) -> Option<StatValueType> {
        match &self.source {
            StatSource::Embedded(content) => content.value_type(),
            StatSource::Lazy { value_type, .. } => *value_type,
        }
    }

    fn check(&self) -> Result<(), InvalidDashboard> {
        check_text("stat label", Some(&self.label))?;
        if self.href.is_some() && self.value_type() == Some(StatValueType::Link) {
            return Err(invalid("a link stat has no card `href`"));
        }
        self.refresh_ms()?;
        match &self.source {
            StatSource::Embedded(content) => content.check(),
            StatSource::Lazy { url, .. } => check_widget_url(url),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StatOut<'a> {
    label: &'a str,
    #[serde(flatten)]
    content: Option<StatContentOut<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    value_type: Option<StatValueType>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    refresh_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    href: Option<&'a LocalHref>,
}

impl Serialize for StatWidget {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.check().map_err(S::Error::custom)?;
        let mut out = StatOut {
            label: &self.label,
            content: None,
            value_type: None,
            url: None,
            refresh_ms: self.refresh_ms().map_err(S::Error::custom)?,
            icon: self.icon.as_ref(),
            href: self.href.as_ref(),
        };
        match &self.source {
            StatSource::Embedded(content) => {
                out.content = Some(content.out().map_err(S::Error::custom)?);
            }
            StatSource::Lazy { url, value_type } => {
                out.url = Some(url);
                out.value_type = *value_type;
            }
        }
        out.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for StatWidget {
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
        let label: String =
            take(&mut map, "label")?.ok_or_else(|| D::Error::missing_field("label"))?;
        let icon: Option<String> = take(&mut map, "icon")?;
        let href: Option<LocalHref> = take(&mut map, "href")?;
        let url: Option<String> = take(&mut map, "url")?;
        let refresh: Option<u64> = take(&mut map, "refreshMs")?;
        let source = match (url, map.contains_key("value")) {
            (Some(_), true) => {
                return Err(D::Error::custom("a stat has `value` or `url`, not both"));
            }
            (None, false) => {
                return Err(D::Error::custom("a stat needs `value` or `url`"));
            }
            (Some(url), false) => {
                if map.contains_key("delta") {
                    return Err(D::Error::custom(
                        "a lazy stat has no `delta`; the answer carries it",
                    ));
                }
                let value_type = take(&mut map, "valueType")?;
                StatSource::Lazy { url, value_type }
            }
            (None, true) => {
                StatSource::Embedded(StatContent::take(&mut map).map_err(D::Error::custom)?)
            }
        };
        if let Some(key) = map.keys().next() {
            return Err(D::Error::custom(format!("unknown field `{key}` in a stat")));
        }
        let stat = Self {
            label,
            source,
            icon,
            href,
            refresh: refresh.map(std::time::Duration::from_millis),
        };
        stat.check().map_err(D::Error::custom)?;
        Ok(stat)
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
    /// D72: keep the state of the enabled controls in the page URL under the namespace
    /// `{id}[` (lazy widgets only), so a reload, back/forward or a shared link restores it.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub history: Option<bool>,
    /// D92: row reordering through the table's drag handle (lazy widgets only; shown only when
    /// the widget answer's table has `sortableRows`). Set it through
    /// [`TableFeatures::reorder_for`]: setting the field directly skips every D92 item 2 check
    /// (a lazy widget carries no table to check at serialize time). Send it only to renderers
    /// on spec 0.6.0-alpha.14 or later: `tableFeatures` is closed, so an older renderer
    /// refuses the page.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub reorder: Option<bool>,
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

    /// D72: keep the widget's state in the page URL (lazy widgets only). The page handler
    /// ignores the namespaced parameters and echoes the page query unchanged; the widget id
    /// may not be `filter`, `search`, `sort`, `page` or `strict` (checked when serialized).
    /// Filter values and search terms then reach the address bar, history and access logs:
    /// switch it on only where the page needs it.
    #[must_use]
    pub fn history(mut self) -> Self {
        self.history = Some(true);
        self
    }

    /// D92: switch row reordering on (lazy widgets only) when `table`, the table the widget's
    /// `url` answers, can be reordered by `order_column` ([`Table::reorder_problem`]); otherwise
    /// leave it off (fail closed). The application still owes item 2's data duties: the lazy
    /// query without `sort` orders by `order_column` ascending, then key; the order values of
    /// those rows are distinct; and the reorder endpoint is scoped exactly like the widget's
    /// rows (on a detail page, to its record). A widget answered with a pinned sort
    /// (`table_widget_query_sorted`) cannot reorder: do not combine the two.
    #[must_use]
    pub fn reorder_for(mut self, table: &Table, order_column: &str) -> Self {
        self.reorder = table
            .reorder_problem(order_column)
            .is_none()
            .then_some(true);
        self
    }

    fn check_embedded(&self, id: &str) -> Result<(), InvalidDashboard> {
        let needs_url = [
            ("pagination", self.pagination),
            ("sort", self.sort),
            ("filters", self.filters),
            ("search", self.search),
            ("history", self.history),
            ("reorder", self.reorder),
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
    /// `chart` (D78).
    Chart(Box<ChartWidget>),
    /// `list` (D119).
    List(Box<ListWidget>),
    /// `progress` (D119).
    Progress(Box<ProgressWidget>),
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
    /// Grid columns spanned, `1 <= span <= grid.cols`. Without it the renderer uses the D62
    /// default: `ceil(cols / 4)` for a stat, the full row for a table.
    pub span: Option<u8>,
    /// What it shows.
    pub kind: WidgetKind,
    gate: Gate,
    /// A chart builder called on the wrong widget; serializing fails with it.
    misuse: Option<String>,
}

gate_builders!(Widget);

impl Widget {
    fn new(id: impl Into<String>, kind: WidgetKind) -> Self {
        Self {
            id: id.into(),
            span: None,
            kind,
            gate: Gate::default(),
            misuse: None,
        }
    }

    /// A number or money `stat` widget (D14, D19).
    pub fn stat(
        id: impl Into<String>,
        label: impl Into<String>,
        value: impl Into<StatValue>,
    ) -> Self {
        Self::stat_content(id, label, StatContent::number(value))
    }

    /// A `stat` widget with any value (D55): a number, a text, a date, an instant, a badge or
    /// a link.
    pub fn stat_content(
        id: impl Into<String>,
        label: impl Into<String>,
        content: StatContent,
    ) -> Self {
        Self::new(
            id,
            WidgetKind::Stat(StatWidget {
                label: label.into(),
                source: StatSource::Embedded(content),
                icon: None,
                href: None,
                refresh: None,
            }),
        )
    }

    /// A `stat` widget whose value the client loads from `url` (a path under `/_xk/`, D56),
    /// answered with [`StatWidgetResponse`]. A number without [`value_type`](Self::value_type).
    pub fn lazy_stat(
        id: impl Into<String>,
        label: impl Into<String>,
        url: impl Into<String>,
    ) -> Self {
        Self::new(
            id,
            WidgetKind::Stat(StatWidget {
                label: label.into(),
                source: StatSource::Lazy {
                    url: url.into(),
                    value_type: None,
                },
                icon: None,
                href: None,
                refresh: None,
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

    /// A `list` widget (D119) with its rows in the page: at most 50 rows the actor is sent,
    /// counted after the gates, so query at most 50 and test with the widest actor (more fail
    /// the render; nothing is cut silently). Gate rows with `.can(..)` and resolve them with
    /// the page's `authorize`. Without
    /// [`span`](Self::span) it covers `ceil(cols / 4)` columns, like a stat.
    pub fn list(
        id: impl Into<String>,
        title: impl Into<String>,
        items: impl IntoIterator<Item = ListItem>,
    ) -> Self {
        Self::new(
            id,
            WidgetKind::List(Box::new(ListWidget::new(
                title.into(),
                ListSource::Embedded(items.into_iter().collect()),
            ))),
        )
    }

    /// A `list` widget the client loads from `url` (a path under `/_xk/`), answered with
    /// [`ListWidgetResponse`](crate::ListWidgetResponse) (D119). Live with [`refresh_every`](Self::refresh_every).
    pub fn lazy_list(
        id: impl Into<String>,
        title: impl Into<String>,
        url: impl Into<String>,
    ) -> Self {
        Self::new(
            id,
            WidgetKind::List(Box::new(ListWidget::new(
                title.into(),
                ListSource::Lazy { url: url.into() },
            ))),
        )
    }

    /// A `progress` widget (D119): `value` of `max` in the page, both non-negative,
    /// `max > 0` and `value <= max` (checked when serialized). Add a reading with
    /// [`value_text`](Self::value_text) and a [`tone`](Self::tone).
    pub fn progress(
        id: impl Into<String>,
        label: impl Into<String>,
        value: impl Into<Decimal>,
        max: impl Into<Decimal>,
    ) -> Self {
        Self::new(
            id,
            WidgetKind::Progress(Box::new(ProgressWidget::new(
                label.into(),
                ProgressSource::Embedded(ProgressReading::new(value, max)),
            ))),
        )
    }

    /// A `progress` widget the client loads from `url` (a path under `/_xk/`), answered with
    /// [`ProgressWidgetResponse`](crate::ProgressWidgetResponse) (D119). Live with [`refresh_every`](Self::refresh_every).
    pub fn lazy_progress(
        id: impl Into<String>,
        label: impl Into<String>,
        url: impl Into<String>,
    ) -> Self {
        Self::new(
            id,
            WidgetKind::Progress(Box::new(ProgressWidget::new(
                label.into(),
                ProgressSource::Lazy { url: url.into() },
            ))),
        )
    }

    /// The shown reading of a progress bar in the page, such as `3 of 5 steps` (a lazy bar's
    /// answer carries its own).
    #[must_use]
    pub fn value_text(mut self, text: impl Into<String>) -> Self {
        match &mut self.kind {
            WidgetKind::Progress(progress) => match &mut progress.source {
                ProgressSource::Embedded(reading) => reading.value_text = Some(text.into()),
                ProgressSource::Lazy { .. } => {
                    self.misuse.get_or_insert(
                        "`value_text` is for a progress bar in the page; a lazy answer carries it"
                            .into(),
                    );
                }
            },
            _ => {
                self.misuse
                    .get_or_insert("`value_text` is for progress widgets".into());
            }
        }
        self
    }

    /// The tone of a progress bar in the page (a lazy bar's answer carries its own).
    #[must_use]
    pub fn tone(mut self, tone: Tone) -> Self {
        match &mut self.kind {
            WidgetKind::Progress(progress) => match &mut progress.source {
                ProgressSource::Embedded(reading) => reading.tone = Some(tone),
                ProgressSource::Lazy { .. } => {
                    self.misuse.get_or_insert(
                        "`tone` is for a progress bar in the page; a lazy answer carries it".into(),
                    );
                }
            },
            _ => {
                self.misuse
                    .get_or_insert("`tone` is for progress widgets".into());
            }
        }
        self
    }

    /// A `chart` widget (D78) of `kind` with its data in the page. `title` is required: it is
    /// the chart's accessible name. Without [`span`](Self::span) it covers the full row. The
    /// typed shortcuts ([`line`](Self::line), [`bar`](Self::bar), ..., [`gauge`](Self::gauge))
    /// name the kind.
    pub fn chart(
        id: impl Into<String>,
        title: impl Into<String>,
        kind: ChartKind,
        data: ChartData,
    ) -> Self {
        Self::new(
            id,
            WidgetKind::Chart(Box::new(ChartWidget::new(
                title.into(),
                kind,
                ChartSource::Embedded(data),
            ))),
        )
    }

    /// A `chart` widget of `kind` whose data the client loads from `url` (a path under
    /// `/_xk/`, D56), answered with [`crate::ChartWidgetResponse`]. Add a live refresh with
    /// [`refresh_every`](Self::refresh_every) and a time axis with
    /// [`time_axis`](Self::time_axis).
    pub fn lazy_chart(
        id: impl Into<String>,
        title: impl Into<String>,
        kind: ChartKind,
        url: impl Into<String>,
    ) -> Self {
        Self::new(
            id,
            WidgetKind::Chart(Box::new(ChartWidget::new(
                title.into(),
                kind,
                ChartSource::Lazy {
                    url: url.into(),
                    refresh: None,
                },
            ))),
        )
    }

    /// A `line` chart: series of values against category labels or a [`crate::TimeAxis`].
    pub fn line(id: impl Into<String>, title: impl Into<String>, data: ChartData) -> Self {
        Self::chart(id, title, ChartKind::Line, data)
    }

    /// An `area` chart: filled lines.
    pub fn area(id: impl Into<String>, title: impl Into<String>, data: ChartData) -> Self {
        Self::chart(id, title, ChartKind::Area, data)
    }

    /// A `bar` chart: vertical bars.
    pub fn bar(id: impl Into<String>, title: impl Into<String>, data: ChartData) -> Self {
        Self::chart(id, title, ChartKind::Bar, data)
    }

    /// A `bar_horizontal` chart: horizontal bars.
    pub fn bar_horizontal(
        id: impl Into<String>,
        title: impl Into<String>,
        data: ChartData,
    ) -> Self {
        Self::chart(id, title, ChartKind::BarHorizontal, data)
    }

    /// A `radar` chart: at least 3 labels.
    pub fn radar(id: impl Into<String>, title: impl Into<String>, data: ChartData) -> Self {
        Self::chart(id, title, ChartKind::Radar, data)
    }

    /// A `pie` chart: one series of non-negative values ([`ChartData::parts`]).
    pub fn pie(id: impl Into<String>, title: impl Into<String>, data: ChartData) -> Self {
        Self::chart(id, title, ChartKind::Pie, data)
    }

    /// A `donut` chart: one series of non-negative values ([`ChartData::parts`]).
    pub fn donut(id: impl Into<String>, title: impl Into<String>, data: ChartData) -> Self {
        Self::chart(id, title, ChartKind::Donut, data)
    }

    /// A `waterfall` chart: changes and running totals ([`ChartData::waterfall`], D228).
    pub fn waterfall(id: impl Into<String>, title: impl Into<String>, data: ChartData) -> Self {
        Self::chart(id, title, ChartKind::Waterfall, data)
    }

    /// A `funnel` chart: stages in the order sent ([`ChartData::parts`]).
    pub fn funnel(id: impl Into<String>, title: impl Into<String>, data: ChartData) -> Self {
        Self::chart(id, title, ChartKind::Funnel, data)
    }

    /// A `scatter` chart: `{x, y}` points ([`ChartData::points`]).
    pub fn scatter(id: impl Into<String>, title: impl Into<String>, data: ChartData) -> Self {
        Self::chart(id, title, ChartKind::Scatter, data)
    }

    /// A `gauge`: one value between `min` and `max` ([`ChartData::gauge`]).
    pub fn gauge(id: impl Into<String>, title: impl Into<String>, data: ChartData) -> Self {
        Self::chart(id, title, ChartKind::Gauge, data)
    }

    fn chart_mut(&mut self, what: &str) -> Option<&mut ChartWidget> {
        match &mut self.kind {
            WidgetKind::Chart(chart) => Some(chart),
            _ => {
                self.misuse
                    .get_or_insert(format!("`{what}` is for chart widgets"));
                None
            }
        }
    }

    /// Description of a chart (plain text).
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        if let Some(chart) = self.chart_mut("description") {
            chart.description = Some(description.into());
        }
        self
    }

    /// Stack the series of a `line`, `area`, `bar` or `bar_horizontal` chart.
    #[must_use]
    pub fn stacked(mut self) -> Self {
        if let Some(chart) = self.chart_mut("stacked") {
            chart.stacked = Some(true);
        }
        self
    }

    /// The time axis of a lazy chart (an embedded chart takes it from its
    /// [`crate::TimeAxis`]): `xType` and `xUnit`.
    #[must_use]
    pub fn time_axis(mut self, x_type: XType, unit: XUnit) -> Self {
        if let Some(chart) = self.chart_mut("time_axis") {
            chart.x_type = Some(x_type);
            chart.x_unit = Some(unit);
        }
        self
    }

    /// Axis titles of a line, area, bar or scatter chart (plain text, 1 to 100 characters).
    #[must_use]
    pub fn axis_labels(mut self, x: impl Into<String>, y: impl Into<String>) -> Self {
        if let Some(chart) = self.chart_mut("axis_labels") {
            chart.x_label = Some(x.into());
            chart.y_label = Some(y.into());
        }
        self
    }

    /// Value axis title only (plain text, 1 to 100 characters).
    #[must_use]
    pub fn y_label(mut self, label: impl Into<String>) -> Self {
        if let Some(chart) = self.chart_mut("y_label") {
            chart.y_label = Some(label.into());
        }
        self
    }

    /// Where the value axis of an unstacked `line` or `scatter` chart starts (D108): `Auto`
    /// (the default without it) fits the axis to the data and bounds, `Zero` always includes
    /// zero (the look of bars, for amounts measured from nothing).
    #[must_use]
    pub fn y_scale(mut self, scale: YScale) -> Self {
        if let Some(chart) = self.chart_mut("y_scale") {
            chart.y_scale = Some(scale);
        }
        self
    }

    /// The lowest value the value axis of an unstacked `line` or `scatter` chart shows (D108):
    /// with every value at or above it, the axis ends exactly there; data below still extends
    /// the axis (a bound never clips). Not with [`YScale::Zero`]; below [`Widget::y_max`].
    #[must_use]
    pub fn y_min(mut self, value: impl ChartValue) -> Self {
        if let Some(figure) = self.axis_bound("y_min", value)
            && let Some(chart) = self.chart_mut("y_min")
        {
            chart.y_min = Some(figure);
        }
        self
    }

    /// The highest value the value axis of an unstacked `line` or `scatter` chart shows (D108):
    /// with every value at or below it, the axis ends exactly there; data above still extends
    /// the axis. Above [`Widget::y_min`]; with [`YScale::Zero`], above zero (a percent line
    /// from 0 to 100 is `.y_scale(YScale::Zero).y_max(100)`). Send both bounds for an axis that
    /// stays put across the refreshes of a live chart.
    #[must_use]
    pub fn y_max(mut self, value: impl ChartValue) -> Self {
        if let Some(figure) = self.axis_bound("y_max", value)
            && let Some(chart) = self.chart_mut("y_max")
        {
            chart.y_max = Some(figure);
        }
        self
    }

    fn axis_bound(&mut self, what: &str, value: impl ChartValue) -> Option<Figure> {
        self.chart_mut(what)?;
        match crate::chart::required(value, what) {
            Ok(figure) => Some(figure),
            Err(error) => {
                self.misuse.get_or_insert(format!("`{what}`: {error}"));
                None
            }
        }
    }

    /// Plot height of a chart.
    #[must_use]
    pub fn height(mut self, height: ChartHeight) -> Self {
        if let Some(chart) = self.chart_mut("height") {
            chart.height = Some(height);
        }
        self
    }

    /// Show or hide a chart's legend (default: two or more series, or part of whole).
    #[must_use]
    pub fn legend(mut self, legend: bool) -> Self {
        if let Some(chart) = self.chart_mut("legend") {
            chart.legend = Some(legend);
        }
        self
    }

    /// How a chart formats its values.
    #[must_use]
    pub fn value_format(mut self, format: ValueFormat) -> Self {
        if let Some(chart) = self.chart_mut("value_format") {
            chart.value_format = Some(format);
        }
        self
    }

    /// Live refresh of a lazy chart (D78 item 7), lazy stat (D110), lazy list or lazy progress
    /// bar (D119): re-requested every `interval` (15 seconds to one hour) while the page is
    /// visible. The endpoint re-checks ability and scope on every request and answers through
    /// `chart_answer` / `stat_answer` / `list_answer` / `progress_answer` of
    /// `xitekit-laravel-rust` with `interval`, whose HTTP cache stays below it. Send it only
    /// to renderers on 0.6.0-alpha.31 or later for a stat. Table widgets have no timer.
    #[must_use]
    pub fn refresh_every(mut self, interval: std::time::Duration) -> Self {
        if let WidgetKind::Stat(stat) = &mut self.kind {
            if matches!(stat.source, StatSource::Lazy { .. }) {
                stat.refresh = Some(interval);
            } else {
                self.misuse.get_or_insert(
                    "`refresh_every` is for lazy stats; refreshMs needs a url".into(),
                );
            }
            return self;
        }
        let misuse = match &mut self.kind {
            WidgetKind::Chart(chart) => match &mut chart.source {
                ChartSource::Lazy { refresh, .. } => {
                    *refresh = Some(interval);
                    return self;
                }
                ChartSource::Embedded(_) => {
                    "`refresh_every` is for lazy charts; refreshMs needs a url"
                }
            },
            WidgetKind::List(list) => match list.source {
                ListSource::Lazy { .. } => {
                    list.refresh = Some(interval);
                    return self;
                }
                ListSource::Embedded(_) => {
                    "`refresh_every` is for lazy lists; refreshMs needs a url"
                }
            },
            WidgetKind::Progress(progress) => match progress.source {
                ProgressSource::Lazy { .. } => {
                    progress.refresh = Some(interval);
                    return self;
                }
                ProgressSource::Embedded(_) => {
                    "`refresh_every` is for lazy progress bars; refreshMs needs a url"
                }
            },
            _ => "`refresh_every` is for lazy charts, stats, lists and progress bars",
        };
        self.misuse.get_or_insert(misuse.into());
        self
    }

    /// Grid columns spanned, `1 <= span <= grid.cols` (12 without a grid). Without it the
    /// renderer uses the D62 default: `ceil(cols / 4)` for a stat, the full row for a table.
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
            WidgetKind::Chart(chart) => chart.title = title.into(),
            WidgetKind::List(list) => list.title = title.into(),
            WidgetKind::Stat(_) => {
                debug_assert!(false, "`title` is for table, chart and list widgets")
            }
            WidgetKind::Progress(_) => {
                self.misuse
                    .get_or_insert("a progress bar has a `label`, not a `title`".into());
            }
        }
        self
    }

    /// Opt-in controls of a table widget.
    #[must_use]
    pub fn features(mut self, features: TableFeatures) -> Self {
        match &mut self.kind {
            WidgetKind::Table { features: f, .. } => *f = Some(features),
            _ => debug_assert!(false, "`features` is for table widgets"),
        }
        self
    }

    fn stat_mut(&mut self, what: &str) -> Option<&mut StatWidget> {
        match &mut self.kind {
            WidgetKind::Stat(stat) => Some(stat),
            _ => {
                debug_assert!(false, "`{what}` is for stat widgets");
                None
            }
        }
    }

    /// Change of a number stat in the page (a lazy stat's answer carries its own).
    #[must_use]
    pub fn delta(mut self, delta: StatDelta) -> Self {
        if let Some(stat) = self.stat_mut("delta") {
            match &mut stat.source {
                StatSource::Embedded(content @ StatContent::Number { .. }) => {
                    *content = content.clone().delta(delta);
                }
                _ => debug_assert!(false, "`delta` is for number stats in the page"),
            }
        }
        self
    }

    /// The `valueType` of a lazy stat's answer (D55, D56).
    #[must_use]
    pub fn value_type(mut self, value_type: StatValueType) -> Self {
        if let Some(stat) = self.stat_mut("value_type") {
            match &mut stat.source {
                StatSource::Lazy { value_type: t, .. } => *t = Some(value_type),
                StatSource::Embedded(_) => {
                    debug_assert!(false, "`value_type` is for lazy stats");
                }
            }
        }
        self
    }

    /// Icon token of a stat, list or progress bar.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        match &mut self.kind {
            WidgetKind::List(list) => list.icon = Some(icon.into()),
            WidgetKind::Progress(progress) => progress.icon = Some(icon.into()),
            _ => {
                if let Some(stat) = self.stat_mut("icon") {
                    stat.icon = Some(icon.into());
                }
            }
        }
        self
    }

    /// Link of a stat card or progress bar, a same-origin target (D68); a list links its rows.
    #[must_use]
    pub fn href(mut self, href: impl Into<LocalHref>) -> Self {
        match &mut self.kind {
            WidgetKind::Progress(progress) => progress.href = Some(href.into()),
            WidgetKind::List(_) => {
                self.misuse
                    .get_or_insert("a list has no `href`; link its rows".into());
            }
            _ => {
                if let Some(stat) = self.stat_mut("href") {
                    stat.href = Some(href.into());
                }
            }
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

    pub(crate) fn check(&self) -> Result<(), InvalidDashboard> {
        check_identifier("widget id", &self.id)?;
        if let Some(misuse) = &self.misuse {
            return Err(invalid(format!("widget `{}`: {misuse}", self.id)));
        }
        if let Some(span) = self.span {
            check_size(&format!("widget `{}` span", self.id), span)?;
        }
        if let WidgetKind::Chart(chart) = &self.kind {
            chart
                .check()
                .map_err(|error| invalid(format!("widget `{}`: {}", self.id, error.0)))?;
        }
        let d119 = match &self.kind {
            WidgetKind::List(list) => list.check(),
            WidgetKind::Progress(progress) => progress.check(),
            _ => Ok(()),
        };
        d119.map_err(|error| invalid(format!("widget `{}`: {}", self.id, error.0)))?;
        if let WidgetKind::Table {
            title,
            features,
            source,
        } = &self.kind
        {
            check_text(&format!("widget `{}` title", self.id), title.as_ref())?;
            // D72, D112 item 8.
            if features
                .as_ref()
                .is_some_and(|features| features.history == Some(true))
                && RESERVED_HISTORY_IDS.contains(&self.id.as_str())
            {
                return Err(invalid(format!(
                    "history widget id `{}` is a bare table key; choose another id (D72, D112)",
                    self.id
                )));
            }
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

/// Whether `url` is a `widgetUrl`: a path under `/_xk/` of plain segments, without query or
/// fragment (lazy widgets, D14; activity "load more", D99).
#[must_use]
pub fn is_widget_url(url: &str) -> bool {
    check_widget_url(url).is_ok()
}

/// `$defs/widgetUrl`: a protocol endpoint (segment-wise, no `.`/`..`, `%`, `\`, whitespace,
/// query or fragment) whose first segment is `_xk` and whose second starts with `a-z` or `0-9`.
pub(crate) fn check_widget_url(url: &str) -> Result<(), InvalidDashboard> {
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
    #[serde(flatten)]
    chart: Option<&'a ChartWidget>,
    #[serde(flatten)]
    list: Option<&'a ListWidget>,
    #[serde(flatten)]
    progress: Option<&'a ProgressWidget>,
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

/// D72: the ids a history widget may not have, because `{id}[` would prefix a bare table key.
const RESERVED_HISTORY_IDS: [&str; 5] = ["filter", "search", "sort", "page", "strict"];

impl Serialize for Widget {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.check().map_err(S::Error::custom)?;
        let mut wire = WidgetWire {
            widget_type: "stat",
            id: &self.id,
            stat: None,
            chart: None,
            list: None,
            progress: None,
            title: None,
            span: self.span,
            features: None,
            table: None,
            data: None,
            url: None,
        };
        match &self.kind {
            WidgetKind::Stat(stat) => wire.stat = Some(stat),
            WidgetKind::Chart(chart) => {
                wire.widget_type = "chart";
                wire.chart = Some(chart);
            }
            WidgetKind::List(list) => {
                wire.widget_type = "list";
                wire.list = Some(list);
            }
            WidgetKind::Progress(progress) => {
                wire.widget_type = "progress";
                wire.progress = Some(progress);
            }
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
        // No widget key is nullable but a typed stat's `value` (D55): `null` is not "absent"
        // (`features: null` is invalid).
        if let Some((key, _)) = map
            .iter()
            .find(|(key, value)| value.is_null() && key.as_str() != "value")
        {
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
            "chart" => WidgetKind::Chart(Box::new(
                serde_json::from_value(serde_json::Value::Object(map)).map_err(D::Error::custom)?,
            )),
            "list" => WidgetKind::List(Box::new(ListWidget::read(map).map_err(D::Error::custom)?)),
            "progress" => WidgetKind::Progress(Box::new(
                ProgressWidget::read(map).map_err(D::Error::custom)?,
            )),
            other => {
                return Err(D::Error::unknown_variant(
                    other,
                    &["stat", "table", "chart", "list", "progress"],
                ));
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
    /// Page commands (D100): global `link` or `modal` commands in display order; hidden ones
    /// are left out, and so is the list when none is left (a read `[]` goes out absent, which
    /// means the same).
    pub buttons: Vec<Command>,
}

/// Most page commands on a dashboard (D100).
pub const MAX_DASHBOARD_BUTTONS: usize = 50;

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
    #[serde(default)]
    buttons: Vec<Command>,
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
            buttons: wire.buttons,
        };
        dashboard.check(dashboard.widgets.iter(), dashboard.buttons.iter())?;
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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    buttons: Vec<&'a Command>,
}

impl Serialize for Dashboard {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let sent = sent_widgets(&self.widgets).map_err(S::Error::custom)?;
        let mut buttons = Vec::new();
        for command in &self.buttons {
            if command.gate().check().map_err(S::Error::custom)? {
                buttons.push(command);
            }
        }
        self.check(sent.iter().copied(), buttons.iter().copied())
            .map_err(S::Error::custom)?;
        DashboardOut {
            v: self.v,
            kind: self.kind,
            id: &self.id,
            title: self.title.as_ref(),
            description: self.description.as_ref(),
            grid: self.grid.as_ref(),
            widgets: sent,
            buttons,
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
            buttons: Vec::new(),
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

    /// Add a page command (D100): a global `link` (`Command::link`) or `modal`
    /// (`Command::global_modal`, D95 `keyless` allowed) shown in the page header. A dashboard has
    /// no endpoint, so an `action` command fails the render; gate commands with `.can(..)`. The
    /// list carries no grant: the modal form's endpoint and the link target authorize every
    /// call themselves.
    #[must_use]
    pub fn button(mut self, command: Command) -> Self {
        self.buttons.push(command);
        self
    }

    /// Resolve `.can(..)` on widgets, inside embedded tables (columns, commands) and on page
    /// commands.
    #[must_use]
    pub fn authorize<P: Permissions + ?Sized>(mut self, permissions: &P) -> Self {
        self.widgets = self
            .widgets
            .into_iter()
            .map(|widget| authorize_widget(widget, permissions))
            .collect();
        self.buttons = self
            .buttons
            .into_iter()
            .map(|command| command.authorize(permissions))
            .collect();
        self
    }

    /// The page rules over the widgets and commands that are sent. Every command, sent or
    /// not, is checked for its own rules and its kind, so a builder mistake fails for every
    /// actor.
    fn check<'a>(
        &self,
        widgets: impl Iterator<Item = &'a Widget>,
        buttons: impl Iterator<Item = &'a Command>,
    ) -> Result<(), InvalidDashboard> {
        check_identifier("dashboard id", &self.id)?;
        check_text("dashboard title", self.title.as_ref())?;
        if self.buttons.len() > MAX_DASHBOARD_BUTTONS {
            return Err(invalid(format!(
                "a dashboard has {} commands, more than {MAX_DASHBOARD_BUTTONS}",
                self.buttons.len()
            )));
        }
        for command in &self.buttons {
            check_dashboard_command(command)?;
        }
        let mut keys = BTreeSet::new();
        for command in buttons {
            if !keys.insert(command.key.as_str()) {
                return Err(invalid(format!(
                    "duplicate dashboard command key `{}`",
                    command.key.escape_debug()
                )));
            }
        }
        check_widgets(self.grid, widgets)
    }
}

/// A dashboard command's own rules (D100), checked for every command, sent or not: its key,
/// [`Command::problem`], a global `link` with `href` or `modal` with its form, a title, and
/// nothing of a bulk command.
fn check_dashboard_command(command: &Command) -> Result<(), InvalidDashboard> {
    let key = command.key.escape_debug();
    if !crate::common::is_command_key(&command.key) {
        return Err(invalid(format!(
            "dashboard command key `{key}` is not a command key"
        )));
    }
    if let Some(problem) = command.problem() {
        return Err(invalid(problem));
    }
    let shape = match (command.scope, command.kind) {
        (CommandScope::Global, CommandKind::Link) if command.href.is_none() => {
            Some("a link without `href`")
        }
        (CommandScope::Global, CommandKind::Modal) if command.modal.is_none() => {
            Some("a modal without its form")
        }
        (CommandScope::Global, CommandKind::Link | CommandKind::Modal) => None,
        _ => Some("not a global link or modal command"),
    };
    let shape = shape
        .or_else(|| command.title.is_none().then_some("without a title"))
        .or_else(|| {
            (command.fields.is_some()
                || command.background_only.is_some()
                || command.realtime.is_some())
            .then_some("with bulk keys (`fields`, `backgroundOnly`, `realtime`)")
        });
    match shape {
        Some(shape) => Err(invalid(format!(
            "dashboard command `{key}` is {shape}; a dashboard takes only global link and \
             modal commands (D100)"
        ))),
        None => Ok(()),
    }
}

/// The widget rules of a page (a dashboard, or a detail page's `widgets`): unique widget ids
/// and embedded `table.id`s, every `span` within `grid.cols` (12 without a grid).
pub(crate) fn check_widgets<'a>(
    grid: Option<Grid>,
    widgets: impl Iterator<Item = &'a Widget>,
) -> Result<(), InvalidDashboard> {
    let cols = match grid {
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

/// The widgets the actor may see; an unresolved `.can(..)` is an error.
pub(crate) fn sent_widgets(
    widgets: &[Widget],
) -> Result<Vec<&Widget>, crate::access::UnresolvedPermission> {
    let mut sent = Vec::new();
    for widget in widgets {
        if widget.gate().check()? {
            sent.push(widget);
        }
    }
    Ok(sent)
}

/// Resolve `.can(..)` on a widget and inside its embedded table (columns, commands).
pub(crate) fn authorize_widget<P: Permissions + ?Sized>(
    mut widget: Widget,
    permissions: &P,
) -> Widget {
    widget.gate.authorize(permissions);
    if let WidgetKind::List(list) = &mut widget.kind {
        list.authorize(permissions);
    }
    if let WidgetKind::Table {
        source: TableSource::Embedded { table, .. },
        ..
    } = &mut widget.kind
    {
        let owned = std::mem::replace(table.as_mut(), Table::new("authorizing"));
        **table = owned.authorize(permissions);
    }
    widget
}

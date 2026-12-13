//! Chart widgets (`dashboard.schema.json#/$defs/chart`, spec `docs/dashboard.md`, D78).
//!
//! A chart is a dashboard widget (and a detail block, D77) of one of eleven kinds, fed by a
//! value-only [`ChartData`]: category labels with series of values, one part-of-whole series,
//! scatter points, or a gauge reading. No formatting code, callbacks, markup or CSS travel:
//! labels are plain text the renderer escapes, colors are tokens, and [`ValueFormat`] names a
//! style. Every figure is a safe integer or a canonical decimal string (D68), compared exactly.
//!
//! [`ChartData`] is the backend data builder. It takes aggregates the application has already
//! scoped and authorized (it never queries anything), and lays them out as the contract wants:
//! [`TimeAxis`] cuts evenly spaced date or hour buckets and [`ChartData::series_at`] puts each
//! figure into its bucket, sending missing buckets as `null`; [`ChartData::series_by_label`]
//! does the same for category labels. Which figures, from which data and for whom stays the
//! application's.
//!
//! ```
//! use xitekit_core::{ChartData, Date, Decimal, TimeAxis, ValueFormat, Widget, Currency};
//!
//! let days = TimeAxis::days(Date::new(2026, 12, 1).unwrap(), Date::new(2026, 12, 3).unwrap());
//! let revenue = ChartData::over(days)
//!     .series_at(
//!         "revenue",
//!         "Revenue",
//!         [
//!             (Date::new(2026, 12, 1).unwrap(), Decimal::new(125_050, 2)),
//!             (Date::new(2026, 12, 3).unwrap(), Decimal::new(98_000, 2)),
//!         ],
//!     );
//! let widget = Widget::line("revenue", "Revenue", revenue)
//!     .value_format(ValueFormat::money(Currency::EUR))
//!     .span(8);
//! let json = serde_json::to_value(&widget).unwrap();
//! assert_eq!(json["xType"], "date");
//! assert_eq!(json["data"]["labels"][1], "2026-12-02");
//! assert_eq!(json["data"]["series"][0]["values"], serde_json::json!(["1250.5", null, 980]));
//! ```

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::Duration;

use rust_decimal::Decimal;
use serde::de::Error as _;
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::common::{MAX_PLAIN_TEXT, is_color_token, is_identifier};
use crate::money::Currency;
use crate::number::{Figure, SafeInt, figure};
use crate::query::Date;
use crate::serde_util::wire_enum;

/// Most labels of a chart.
pub const MAX_CHART_LABELS: usize = 1000;
/// Most series of a chart.
pub const MAX_CHART_SERIES: usize = 20;
/// Most values or points of one series.
pub const MAX_CHART_POINTS: usize = 1000;
/// Most labels of a part-of-whole chart (`pie`, `donut`, `funnel`).
pub const MAX_PART_LABELS: usize = 50;
/// Most labels of a `waterfall` chart (D228).
pub const MAX_WATERFALL_LABELS: usize = 100;
/// Shortest live refresh (`refreshMs`), 15 seconds.
pub const MIN_REFRESH: Duration = Duration::from_secs(15);
/// Longest live refresh (`refreshMs`), one hour.
pub const MAX_REFRESH: Duration = Duration::from_secs(3600);

const MAX_LABEL: usize = 200;
const MAX_AXIS_LABEL: usize = 100;

wire_enum! {
    /// The chart kinds (`$defs/chartKind`): D78's ten and `waterfall` (D228).
    pub enum ChartKind {
        /// Lines over category labels.
        Line = "line",
        /// Filled lines over category labels.
        Area = "area",
        /// Vertical bars over category labels.
        Bar = "bar",
        /// Horizontal bars over category labels.
        BarHorizontal = "bar_horizontal",
        /// Values around a circle (at least 3 labels).
        Radar = "radar",
        /// Part of whole: slices.
        Pie = "pie",
        /// Part of whole: a ring.
        Donut = "donut",
        /// Part of whole: stages in the order sent.
        Funnel = "funnel",
        /// `{x, y}` points.
        Scatter = "scatter",
        /// One value between `min` and `max`.
        Gauge = "gauge",
        /// One series of changes, each bar starting where the previous ended; totals at
        /// [`ChartData::totals`] (D228).
        Waterfall = "waterfall",
    }
}

impl ChartKind {
    /// `line`, `area`, `bar`, `bar_horizontal` or `radar`: series of values against labels.
    #[must_use]
    pub const fn is_category(self) -> bool {
        matches!(
            self,
            Self::Line | Self::Area | Self::Bar | Self::BarHorizontal | Self::Radar
        )
    }

    /// `pie`, `donut` or `funnel`: one series of non-negative values against labels.
    #[must_use]
    pub const fn is_part_of_whole(self) -> bool {
        matches!(self, Self::Pie | Self::Donut | Self::Funnel)
    }

    const fn stackable(self) -> bool {
        matches!(
            self,
            Self::Line | Self::Area | Self::Bar | Self::BarHorizontal
        )
    }

    const fn has_axis_titles(self) -> bool {
        matches!(
            self,
            Self::Line
                | Self::Area
                | Self::Bar
                | Self::BarHorizontal
                | Self::Scatter
                | Self::Waterfall
        )
    }
}

/// One bar of [`ChartData::waterfall`] (D228).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum WaterfallStep {
    /// A change, drawn from where the previous bar ended.
    Change(String, Decimal),
    /// The running sum so far, drawn from zero.
    Total(String),
}

impl WaterfallStep {
    /// A change labelled `label`.
    pub fn change(label: impl Into<String>, value: Decimal) -> Self {
        Self::Change(label.into(), value)
    }

    /// The running total labelled `label`.
    pub fn total(label: impl Into<String>) -> Self {
        Self::Total(label.into())
    }
}

wire_enum! {
    /// The category axis of a category chart (`xType`).
    pub enum XType {
        /// Plain labels in the order sent (the default).
        Category = "category",
        /// `YYYY-MM-DD` buckets, cut by the server and shown without time-zone conversion.
        Date = "date",
        /// UTC instants, shown in the browser's time zone.
        Datetime = "datetime",
    }
}

wire_enum! {
    /// Bucket size of a time axis (`xUnit`), for label formatting only.
    pub enum XUnit {
        /// Hours (only with `datetime`).
        Hour = "hour",
        /// Days.
        Day = "day",
        /// Weeks.
        Week = "week",
        /// Months.
        Month = "month",
        /// Quarters.
        Quarter = "quarter",
        /// Years.
        Year = "year",
    }
}

wire_enum! {
    /// Where the value axis of an unstacked `line` or `scatter` chart starts (`yScale`, D108).
    pub enum YScale {
        /// Fitted to the data and the bounds, never extended to zero for its own sake (the
        /// default).
        Auto = "auto",
        /// Always includes zero, for lines that measure an amount from nothing.
        Zero = "zero",
    }
}

wire_enum! {
    /// Plot height (`height`); the renderer maps it to its sizes.
    pub enum ChartHeight {
        /// Small.
        Sm = "sm",
        /// Medium (the default).
        Md = "md",
        /// Large.
        Lg = "lg",
    }
}

wire_enum! {
    /// Number style of a [`ValueFormat`].
    pub enum FormatStyle {
        /// A plain number (the default).
        Number = "number",
        /// The value is already a percentage (`12.5` shows as 12.5 %).
        Percent = "percent",
        /// Amounts in currency units of `currency`.
        Money = "money",
    }
}

/// A chart rule the payload breaks. Builders keep the first problem and fail when the chart
/// is serialized, so a broken chart never reaches the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidChart(pub String);

impl fmt::Display for InvalidChart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid chart: {}", self.0)
    }
}

impl std::error::Error for InvalidChart {}

fn invalid(message: impl Into<String>) -> InvalidChart {
    InvalidChart(message.into())
}

/// How the renderer formats values on axes, tooltips and the table view (`valueFormat`).
///
/// ```
/// use xitekit_core::{Currency, ValueFormat};
///
/// let json = serde_json::to_value(ValueFormat::percent().decimals(1)).unwrap();
/// assert_eq!(json, serde_json::json!({"style": "percent", "decimals": 1}));
/// let json = serde_json::to_value(ValueFormat::money(Currency::UAH)).unwrap();
/// assert_eq!(json, serde_json::json!({"style": "money", "currency": "UAH"}));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ValueFormat {
    /// Style; `None` is `number`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<FormatStyle>,
    /// ISO 4217 currency, only with `money`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<Currency>,
    /// Fraction digits for `number` and `percent`, 0 to 6.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
}

impl ValueFormat {
    /// `number`.
    #[must_use]
    pub fn number() -> Self {
        Self {
            style: Some(FormatStyle::Number),
            ..Self::default()
        }
    }

    /// `percent`: the values are already percentages.
    #[must_use]
    pub fn percent() -> Self {
        Self {
            style: Some(FormatStyle::Percent),
            ..Self::default()
        }
    }

    /// `money` in `currency`: the values are amounts in currency units (`"1250.5"`), not money
    /// amounts at the currency scale.
    #[must_use]
    pub fn money(currency: Currency) -> Self {
        Self {
            style: Some(FormatStyle::Money),
            currency: Some(currency),
            decimals: None,
        }
    }

    /// Fraction digits (0 to 6) for `number` and `percent`.
    #[must_use]
    pub fn decimals(mut self, decimals: u8) -> Self {
        self.decimals = Some(decimals);
        self
    }

    fn check(&self) -> Result<(), InvalidChart> {
        if self.decimals.is_some_and(|d| d > 6) {
            return Err(invalid("valueFormat decimals is 0 to 6"));
        }
        match (self.style, self.currency) {
            (Some(FormatStyle::Money), None) => {
                Err(invalid("a money valueFormat needs a currency"))
            }
            (Some(FormatStyle::Money), Some(_)) | (_, None) => Ok(()),
            (_, Some(_)) => Err(invalid("a currency needs the money style")),
        }
    }
}

/// A figure the builders accept: integers, [`Decimal`] and [`SafeInt`], or `None` for a gap.
/// An integer beyond ±(2^53 − 1) has no wire encoding and fails when the chart serializes.
pub trait ChartValue {
    /// The figure, or the reason it has no encoding; `Ok(None)` is a gap (`null`).
    ///
    /// # Errors
    ///
    /// An integral value outside ±(2^53 − 1).
    fn into_figure(self) -> Result<Option<Figure>, InvalidChart>;
}

impl ChartValue for Decimal {
    fn into_figure(self) -> Result<Option<Figure>, InvalidChart> {
        figure(self)
            .map(Some)
            .map_err(|error| invalid(error.to_string()))
    }
}

impl ChartValue for Figure {
    fn into_figure(self) -> Result<Option<Figure>, InvalidChart> {
        Ok(Some(self))
    }
}

impl ChartValue for SafeInt {
    fn into_figure(self) -> Result<Option<Figure>, InvalidChart> {
        Ok(Some(Figure::Int(self)))
    }
}

macro_rules! chart_value_int {
    ($($t:ty),*) => {$(
        impl ChartValue for $t {
            fn into_figure(self) -> Result<Option<Figure>, InvalidChart> {
                SafeInt::try_from(self)
                    .map(|int| Some(Figure::Int(int)))
                    .map_err(|error| invalid(error.to_string()))
            }
        }
    )*};
}
chart_value_int!(i64, u64, i128, u128, isize, usize);

macro_rules! chart_value_small {
    ($($t:ty),*) => {$(
        impl ChartValue for $t {
            fn into_figure(self) -> Result<Option<Figure>, InvalidChart> {
                Ok(Some(Figure::from(self)))
            }
        }
    )*};
}
chart_value_small!(i8, i16, i32, u8, u16, u32);

impl<T: ChartValue> ChartValue for Option<T> {
    fn into_figure(self) -> Result<Option<Figure>, InvalidChart> {
        match self {
            Some(value) => value.into_figure(),
            None => Ok(None),
        }
    }
}

pub(crate) fn required<T: ChartValue>(value: T, what: &str) -> Result<Figure, InvalidChart> {
    value
        .into_figure()?
        .ok_or_else(|| invalid(format!("{what} may not be null")))
}

/// Exact order of two figures (no rounding, any length).
fn compare(a: &Figure, b: &Figure) -> Ordering {
    fn parts(figure: &Figure) -> (bool, String, String) {
        let text = match figure {
            Figure::Int(int) => int.to_string(),
            Figure::Decimal(text) => text.clone(),
        };
        let (negative, unsigned) = match text.strip_prefix('-') {
            Some(rest) => (true, rest.to_owned()),
            None => (false, text),
        };
        let (int, frac) = unsigned
            .split_once('.')
            .map_or((unsigned.clone(), String::new()), |(i, f)| {
                (i.to_owned(), f.to_owned())
            });
        let zero = int.bytes().all(|b| b == b'0') && frac.bytes().all(|b| b == b'0');
        (negative && !zero, int, frac)
    }
    let (a_neg, a_int, a_frac) = parts(a);
    let (b_neg, b_int, b_frac) = parts(b);
    let magnitude = || {
        a_int
            .len()
            .cmp(&b_int.len())
            .then_with(|| a_int.cmp(&b_int))
            .then_with(|| {
                let width = a_frac.len().max(b_frac.len());
                format!("{a_frac:0<width$}").cmp(&format!("{b_frac:0<width$}"))
            })
    };
    match (a_neg, b_neg) {
        (false, true) => Ordering::Greater,
        (true, false) => Ordering::Less,
        (false, false) => magnitude(),
        (true, true) => magnitude().reverse(),
    }
}

fn is_negative(figure: &Figure) -> bool {
    compare(figure, &Figure::from(0_u8)) == Ordering::Less
}

fn check_plain(what: &str, text: &str, max: usize) -> Result<(), InvalidChart> {
    let chars = text.chars().count();
    if (1..=max).contains(&chars) {
        Ok(())
    } else {
        Err(invalid(format!(
            "{what} has 1 to {max} characters, not {chars}"
        )))
    }
}

/// One `{x, y}` point of a scatter series.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ChartPoint {
    /// Horizontal value.
    pub x: Figure,
    /// Vertical value.
    pub y: Figure,
}

/// One series (`$defs/chartSeries`): `values` against the chart's labels, or scatter `points`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ChartSeries {
    /// Identifier, unique in the chart.
    pub key: String,
    /// Legend and tooltip text (server-localized plain text, 1 to 200 characters).
    pub label: String,
    /// Color token; without it the renderer picks from its palette.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// One figure per label, `None` for a gap.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<Option<Figure>>>,
    /// Scatter points.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<ChartPoint>>,
}

impl ChartSeries {
    fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            color: None,
            values: None,
            points: None,
        }
    }

    fn check(&self) -> Result<(), InvalidChart> {
        if !is_identifier(&self.key) {
            return Err(invalid(format!(
                "series key `{}` is not an identifier",
                self.key.escape_debug()
            )));
        }
        check_plain(
            &format!("series `{}` label", self.key),
            &self.label,
            MAX_LABEL,
        )?;
        if let Some(color) = &self.color
            && !is_color_token(color)
        {
            return Err(invalid(format!(
                "series `{}` color `{}` is not a color token",
                self.key,
                color.escape_debug()
            )));
        }
        let count = match (&self.values, &self.points) {
            (Some(_), Some(_)) => {
                return Err(invalid(format!(
                    "series `{}` has both values and points",
                    self.key
                )));
            }
            (Some(values), None) => values.len(),
            (None, Some(points)) => points.len(),
            (None, None) => 0,
        };
        if count > MAX_CHART_POINTS {
            return Err(invalid(format!(
                "series `{}` has {count} entries, at most {MAX_CHART_POINTS}",
                self.key
            )));
        }
        Ok(())
    }
}

/// A gauge reading.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Gauge {
    value: Figure,
    min: Figure,
    max: Figure,
}

/// A time axis: evenly spaced buckets, one label each (D78 item 4).
///
/// `date` buckets (`days`, `weeks`, `months`, `quarters`, `years`) are calendar dates the
/// application already cut in its own or the actor's zone; a bucket's label is its first day
/// (weeks start on Monday). `hours` buckets are UTC instants on the hour. A figure dated inside
/// a bucket lands in it ([`ChartData::series_at`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeAxis {
    x_type: XType,
    unit: XUnit,
    labels: Vec<String>,
    problem: Option<String>,
}

/// A moment a figure belongs to: a [`Date`] on a date axis, or a UTC instant
/// (`2026-12-06T18:00:00Z`) on an hour axis.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TimePoint {
    /// A calendar date.
    Date(Date),
    /// A UTC instant `YYYY-MM-DDTHH:MM:SSZ`.
    Instant(String),
}

impl From<Date> for TimePoint {
    fn from(date: Date) -> Self {
        Self::Date(date)
    }
}

impl From<&str> for TimePoint {
    fn from(instant: &str) -> Self {
        Self::Instant(instant.to_owned())
    }
}

impl From<String> for TimePoint {
    fn from(instant: String) -> Self {
        Self::Instant(instant)
    }
}

/// Days since 1970-01-01 (proleptic Gregorian).
fn days_from_civil(date: Date) -> i64 {
    let (y, m, d) = (
        i64::from(date.year()),
        i64::from(date.month()),
        i64::from(date.day()),
    );
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> Option<Date> {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    Date::new(
        u16::try_from(y).ok()?,
        u8::try_from(m).ok()?,
        u8::try_from(d).ok()?,
    )
}

/// The first day of the bucket of `unit` holding `date`.
fn bucket_start(date: Date, unit: XUnit) -> Date {
    let month_start = |month: u8| Date::new(date.year(), month, 1).unwrap_or(date);
    match unit {
        XUnit::Week => {
            let days = days_from_civil(date);
            civil_from_days(days - (days + 3).rem_euclid(7)).unwrap_or(date)
        }
        XUnit::Month => month_start(date.month()),
        XUnit::Quarter => month_start((date.month() - 1) / 3 * 3 + 1),
        XUnit::Year => month_start(1),
        XUnit::Day | XUnit::Hour => date,
    }
}

fn next_bucket(date: Date, unit: XUnit) -> Option<Date> {
    let add_months = |months: u8| {
        let index = u32::from(date.year()) * 12 + u32::from(date.month() - 1) + u32::from(months);
        Date::new(u16::try_from(index / 12).ok()?, (index % 12) as u8 + 1, 1)
    };
    match unit {
        XUnit::Day | XUnit::Hour => civil_from_days(days_from_civil(date) + 1),
        XUnit::Week => civil_from_days(days_from_civil(date) + 7),
        XUnit::Month => add_months(1),
        XUnit::Quarter => add_months(3),
        XUnit::Year => add_months(12),
    }
}

/// `(date, hour)` of a UTC instant, if it is one.
fn instant_hour(instant: &str) -> Option<(Date, u8)> {
    if !crate::form::is_instant(instant) {
        return None;
    }
    let date = Date::parse(&instant[..10])?;
    let hour = instant[11..13].parse().ok()?;
    Some((date, hour))
}

fn hour_label(date: Date, hour: u8) -> String {
    format!("{date}T{hour:02}:00:00Z")
}

impl TimeAxis {
    fn dates(from: Date, to: Date, unit: XUnit) -> Self {
        let mut axis = Self {
            x_type: XType::Date,
            unit,
            labels: Vec::new(),
            problem: None,
        };
        if from > to {
            axis.problem = Some(format!("time axis from {from} is after to {to}"));
            return axis;
        }
        let last = bucket_start(to, unit);
        let mut at = Some(bucket_start(from, unit));
        while let Some(date) = at.filter(|date| *date <= last) {
            if axis.labels.len() == MAX_CHART_LABELS {
                axis.problem = Some(format!(
                    "time axis {from}..{to} has more than {MAX_CHART_LABELS} {unit} buckets"
                ));
                axis.labels.clear();
                return axis;
            }
            axis.labels.push(date.to_string());
            at = next_bucket(date, unit);
        }
        axis
    }

    /// One bucket per day from `from` to `to`, both included.
    #[must_use]
    pub fn days(from: Date, to: Date) -> Self {
        Self::dates(from, to, XUnit::Day)
    }

    /// One bucket per ISO week (Monday first) from the week of `from` to the week of `to`.
    #[must_use]
    pub fn weeks(from: Date, to: Date) -> Self {
        Self::dates(from, to, XUnit::Week)
    }

    /// One bucket per month from the month of `from` to the month of `to`.
    #[must_use]
    pub fn months(from: Date, to: Date) -> Self {
        Self::dates(from, to, XUnit::Month)
    }

    /// One bucket per quarter from the quarter of `from` to the quarter of `to`.
    #[must_use]
    pub fn quarters(from: Date, to: Date) -> Self {
        Self::dates(from, to, XUnit::Quarter)
    }

    /// One bucket per year from the year of `from` to the year of `to`.
    #[must_use]
    pub fn years(from: Date, to: Date) -> Self {
        Self::dates(from, to, XUnit::Year)
    }

    /// One bucket per UTC hour from the hour of `from` to the hour of `to` (UTC instants
    /// `YYYY-MM-DDTHH:MM:SSZ`), an `xType: "datetime"` axis.
    #[must_use]
    pub fn hours(from: &str, to: &str) -> Self {
        let mut axis = Self {
            x_type: XType::Datetime,
            unit: XUnit::Hour,
            labels: Vec::new(),
            problem: None,
        };
        let (Some((from_day, from_hour)), Some((to_day, to_hour))) =
            (instant_hour(from), instant_hour(to))
        else {
            axis.problem = Some("an hour axis takes UTC instants `YYYY-MM-DDTHH:MM:SSZ`".into());
            return axis;
        };
        let start = days_from_civil(from_day) * 24 + i64::from(from_hour);
        let end = days_from_civil(to_day) * 24 + i64::from(to_hour);
        if start > end {
            axis.problem = Some(format!("time axis from {from} is after to {to}"));
            return axis;
        }
        if end - start >= MAX_CHART_LABELS as i64 {
            axis.problem = Some(format!(
                "time axis {from}..{to} has more than {MAX_CHART_LABELS} hour buckets"
            ));
            return axis;
        }
        for hours in start..=end {
            let Some(date) = civil_from_days(hours.div_euclid(24)) else {
                axis.problem = Some("time axis leaves years 1 to 9999".into());
                axis.labels.clear();
                return axis;
            };
            let hour = u8::try_from(hours.rem_euclid(24)).unwrap_or_default();
            axis.labels.push(hour_label(date, hour));
        }
        axis
    }

    /// `xType`: `date` or `datetime`.
    #[must_use]
    pub const fn x_type(&self) -> XType {
        self.x_type
    }

    /// `xUnit`.
    #[must_use]
    pub const fn unit(&self) -> XUnit {
        self.unit
    }

    /// The bucket labels in order.
    #[must_use]
    pub fn labels(&self) -> &[String] {
        &self.labels
    }

    /// The label of the bucket holding `at`.
    fn bucket_of(&self, at: &TimePoint) -> Result<String, InvalidChart> {
        match (self.x_type, at) {
            (XType::Date, TimePoint::Date(date)) => Ok(bucket_start(*date, self.unit).to_string()),
            (XType::Datetime, TimePoint::Instant(instant)) => instant_hour(instant)
                .map(|(date, hour)| hour_label(date, hour))
                .ok_or_else(|| {
                    invalid(format!(
                        "`{}` is not a UTC instant `YYYY-MM-DDTHH:MM:SSZ`",
                        instant.escape_debug()
                    ))
                }),
            (XType::Date, TimePoint::Instant(_)) => {
                Err(invalid("a date axis takes dates, not instants"))
            }
            _ => Err(invalid("an hour axis takes UTC instants, not dates")),
        }
    }
}

/// The data of a chart (`$defs/chartData`): the series group (`labels` + `series`) or the
/// gauge group (`value`, `min`, `max`). Built from aggregates the application has already
/// scoped and authorized; it never queries anything.
///
/// Builder methods keep the first problem (an unknown label, a figure without wire encoding, a
/// bucket outside the axis, a duplicate) and the chart fails to serialize with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChartData {
    labels: Option<Vec<String>>,
    series: Vec<ChartSeries>,
    gauge: Option<Gauge>,
    axis: Option<(XType, XUnit)>,
    totals: Option<Vec<usize>>,
    problem: Option<String>,
}

impl ChartData {
    fn empty() -> Self {
        Self {
            labels: None,
            series: Vec::new(),
            gauge: None,
            axis: None,
            totals: None,
            problem: None,
        }
    }

    fn fail(&mut self, problem: impl Into<String>) {
        if self.problem.is_none() {
            self.problem = Some(problem.into());
        }
    }

    /// No data yet (`series: []`): the renderer shows `ui.chart.empty`.
    #[must_use]
    pub fn none() -> Self {
        Self::empty()
    }

    /// Category labels (plain text, unique, in display order) for a category or part-of-whole
    /// chart; add series with [`values`](Self::values) or
    /// [`series_by_label`](Self::series_by_label).
    #[must_use]
    pub fn categories<L: Into<String>>(labels: impl IntoIterator<Item = L>) -> Self {
        Self {
            labels: Some(labels.into_iter().map(Into::into).collect()),
            ..Self::empty()
        }
    }

    /// The buckets of a [`TimeAxis`] as labels; the chart's `xType` and `xUnit` follow it.
    /// Add series with [`series_at`](Self::series_at).
    #[must_use]
    pub fn over(axis: TimeAxis) -> Self {
        let mut data = Self {
            labels: Some(axis.labels),
            axis: Some((axis.x_type, axis.unit)),
            ..Self::empty()
        };
        if let Some(problem) = axis.problem {
            data.fail(problem);
        }
        data
    }

    /// A part-of-whole chart (`pie`, `donut`, `funnel`): one series `key` / `label` of
    /// `(label, value)` slices or stages, in order.
    #[must_use]
    pub fn parts<L, V>(
        key: impl Into<String>,
        label: impl Into<String>,
        parts: impl IntoIterator<Item = (L, V)>,
    ) -> Self
    where
        L: Into<String>,
        V: ChartValue,
    {
        let (labels, values): (Vec<String>, Vec<V>) =
            parts.into_iter().map(|(l, v)| (l.into(), v)).unzip();
        Self::categories(labels).values(key, label, values)
    }

    /// A `waterfall` (D228): one series `key` / `label` of changes and running totals, in
    /// order. A total's value is the exact sum of the changes before it, in `Decimal` (a sum
    /// past its 28 digits fails the chart). Labels stay unique: name each total.
    #[must_use]
    pub fn waterfall(
        key: impl Into<String>,
        label: impl Into<String>,
        steps: impl IntoIterator<Item = WaterfallStep>,
    ) -> Self {
        let mut labels = Vec::new();
        let mut values = Vec::new();
        let mut totals = Vec::new();
        let mut sum = Decimal::ZERO;
        let mut problem = None;
        for step in steps {
            match step {
                WaterfallStep::Change(text, value) => {
                    labels.push(text);
                    values.push(value);
                    match sum.checked_add(value) {
                        Some(next) => sum = next,
                        None => problem = problem.or(Some("the waterfall's running sum overflows")),
                    }
                }
                WaterfallStep::Total(text) => {
                    totals.push(labels.len());
                    labels.push(text);
                    values.push(sum);
                }
            }
        }
        let mut data = Self::categories(labels).values(key, label, values);
        data.totals = Some(totals).filter(|totals| !totals.is_empty());
        if let Some(problem) = problem {
            data.fail(problem);
        }
        data
    }

    /// The indexes of the labels of a `waterfall` that show the running total (D228).
    #[must_use]
    pub fn totals(&self) -> Option<&[usize]> {
        self.totals.as_deref()
    }

    /// Scatter data; add series with [`points`](Self::points).
    #[must_use]
    pub fn scatter() -> Self {
        Self::empty()
    }

    /// A gauge reading, `min <= value <= max` and `min < max`.
    #[must_use]
    pub fn gauge(value: impl ChartValue, min: impl ChartValue, max: impl ChartValue) -> Self {
        let mut data = Self::empty();
        match (
            required(value, "gauge value"),
            required(min, "gauge min"),
            required(max, "gauge max"),
        ) {
            (Ok(value), Ok(min), Ok(max)) => data.gauge = Some(Gauge { value, min, max }),
            (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => data.fail(e.0),
        }
        data
    }

    fn push(&mut self, series: ChartSeries) {
        self.series.push(series);
    }

    /// A series of one figure per label, in label order (`None` for a gap).
    #[must_use]
    pub fn values<V: ChartValue>(
        mut self,
        key: impl Into<String>,
        label: impl Into<String>,
        values: impl IntoIterator<Item = V>,
    ) -> Self {
        let mut series = ChartSeries::new(key, label);
        let mut figures = Vec::new();
        for value in values {
            match value.into_figure() {
                Ok(figure) => figures.push(figure),
                Err(error) => self.fail(format!("series `{}`: {}", series.key, error.0)),
            }
        }
        series.values = Some(figures);
        self.push(series);
        self
    }

    /// A series from `(label, value)` pairs: each figure goes under its label, labels without
    /// one get `null`. A label the chart does not have, or one given twice, is a problem.
    #[must_use]
    pub fn series_by_label<L: AsRef<str>, V: ChartValue>(
        mut self,
        key: impl Into<String>,
        label: impl Into<String>,
        values: impl IntoIterator<Item = (L, V)>,
    ) -> Self {
        let key = key.into();
        let index: BTreeMap<&str, usize> = self
            .labels
            .iter()
            .flatten()
            .enumerate()
            .map(|(at, label)| (label.as_str(), at))
            .collect();
        let mut figures = vec![None; index.len()];
        let mut seen = BTreeSet::new();
        let mut problem = None;
        for (at, value) in values {
            let at = at.as_ref();
            let Some(&slot) = index.get(at) else {
                problem.get_or_insert(format!(
                    "series `{key}`: label `{}` is not on the chart",
                    at.escape_debug()
                ));
                continue;
            };
            if !seen.insert(slot) {
                problem.get_or_insert(format!(
                    "series `{key}`: label `{}` is given twice",
                    at.escape_debug()
                ));
            }
            match value.into_figure() {
                Ok(figure) => figures[slot] = figure,
                Err(error) => {
                    problem.get_or_insert(format!("series `{key}`: {}", error.0));
                }
            }
        }
        if let Some(problem) = problem {
            self.fail(problem);
        }
        let mut series = ChartSeries::new(key, label);
        series.values = Some(figures);
        self.push(series);
        self
    }

    /// A series on a time axis ([`over`](Self::over)) from `(moment, value)` pairs: each
    /// figure goes into the bucket holding its moment ([`Date`] or UTC instant), buckets
    /// without one get `null`. A moment outside the axis, or two figures in one bucket, is a
    /// problem: the application aggregates per bucket, the builder never sums.
    #[must_use]
    pub fn series_at<T: Into<TimePoint>, V: ChartValue>(
        mut self,
        key: impl Into<String>,
        label: impl Into<String>,
        values: impl IntoIterator<Item = (T, V)>,
    ) -> Self {
        let key = key.into();
        let Some((x_type, unit)) = self.axis else {
            self.fail(format!(
                "series `{key}`: series_at needs a time axis (ChartData::over)"
            ));
            return self;
        };
        let axis = TimeAxis {
            x_type,
            unit,
            labels: Vec::new(),
            problem: None,
        };
        let mut pairs = Vec::new();
        let mut problem = None;
        for (at, value) in values {
            match axis.bucket_of(&at.into()) {
                Ok(bucket) => pairs.push((bucket, value)),
                Err(error) => {
                    problem.get_or_insert(format!("series `{key}`: {}", error.0));
                }
            }
        }
        let mut data = self.series_by_label(key, label, pairs);
        if let Some(problem) = problem {
            data.fail(problem);
        }
        data
    }

    /// A scatter series of `(x, y)` points.
    #[must_use]
    pub fn points<X: ChartValue, Y: ChartValue>(
        mut self,
        key: impl Into<String>,
        label: impl Into<String>,
        points: impl IntoIterator<Item = (X, Y)>,
    ) -> Self {
        let mut series = ChartSeries::new(key, label);
        let mut out = Vec::new();
        for (x, y) in points {
            match (required(x, "point x"), required(y, "point y")) {
                (Ok(x), Ok(y)) => out.push(ChartPoint { x, y }),
                (Err(e), _) | (_, Err(e)) => self.fail(format!("series `{}`: {}", series.key, e.0)),
            }
        }
        series.points = Some(out);
        self.push(series);
        self
    }

    /// Color token of the series `key` (`primary`, `success`, ...); never a CSS color.
    #[must_use]
    pub fn color(mut self, key: &str, color: impl Into<String>) -> Self {
        match self.series.iter_mut().find(|series| series.key == key) {
            Some(series) => series.color = Some(color.into()),
            None => self.fail(format!("color for unknown series `{key}`")),
        }
        self
    }

    /// The labels, when the data has them.
    #[must_use]
    pub fn labels(&self) -> Option<&[String]> {
        self.labels.as_deref()
    }

    /// The series.
    #[must_use]
    pub fn series(&self) -> &[ChartSeries] {
        &self.series
    }

    /// The axis of [`over`](Self::over), if any.
    #[must_use]
    pub fn axis(&self) -> Option<(XType, XUnit)> {
        self.axis
    }

    /// Whether a renderer shows `ui.chart.empty`: no series, every value `null`, no points,
    /// or a part-of-whole total of 0 (for a gauge, never).
    #[must_use]
    pub fn is_empty(&self, kind: ChartKind) -> bool {
        if self.gauge.is_some() {
            return false;
        }
        let mut figures = self.series.iter().flat_map(|series| {
            let values = series.values.iter().flatten().flatten();
            let points = series.points.iter().flatten().map(|point| &point.y);
            values.chain(points)
        });
        if kind.is_part_of_whole() {
            figures.all(|figure| compare(figure, &Figure::from(0_u8)) == Ordering::Equal)
        } else {
            figures.next().is_none()
        }
    }

    /// Why the data breaks the contract, for `kind` and `x_type` when given (the kind rules
    /// depend on the widget; a lazy answer alone checks only the kind-independent ones).
    ///
    /// # Errors
    ///
    /// The first rule broken.
    pub fn check(
        &self,
        kind: Option<ChartKind>,
        x_type: Option<XType>,
    ) -> Result<(), InvalidChart> {
        if let Some(problem) = &self.problem {
            return Err(invalid(problem.clone()));
        }
        if let Some(gauge) = &self.gauge {
            if self.labels.is_some() || !self.series.is_empty() {
                return Err(invalid("a gauge has no labels or series"));
            }
            if compare(&gauge.min, &gauge.max) != Ordering::Less {
                return Err(invalid("gauge min is not below max"));
            }
            if compare(&gauge.value, &gauge.min) == Ordering::Less
                || compare(&gauge.value, &gauge.max) == Ordering::Greater
            {
                return Err(invalid("gauge value is outside min and max"));
            }
            return match kind {
                None | Some(ChartKind::Gauge) => Ok(()),
                Some(kind) => Err(invalid(format!("a {kind} chart has series, not a gauge"))),
            };
        }
        if kind == Some(ChartKind::Gauge) {
            return Err(invalid("a gauge needs value, min and max"));
        }
        if self.series.len() > MAX_CHART_SERIES {
            return Err(invalid(format!(
                "{} series, at most {MAX_CHART_SERIES}",
                self.series.len()
            )));
        }
        let labels = self.labels.as_deref();
        if let Some(labels) = labels {
            if labels.len() > MAX_CHART_LABELS {
                return Err(invalid(format!(
                    "{} labels, at most {MAX_CHART_LABELS}",
                    labels.len()
                )));
            }
            let mut unique = BTreeSet::new();
            for label in labels {
                check_plain("label", label, MAX_LABEL)?;
                if !unique.insert(label) {
                    return Err(invalid(format!(
                        "label `{}` is not unique",
                        label.escape_debug()
                    )));
                }
            }
        }
        let mut keys = BTreeSet::new();
        for series in &self.series {
            series.check()?;
            if !keys.insert(series.key.as_str()) {
                return Err(invalid(format!(
                    "series key `{}` is not unique",
                    series.key
                )));
            }
            if let Some(values) = &series.values {
                match labels {
                    None if !values.is_empty() => {
                        return Err(invalid(format!(
                            "series `{}` has values but the chart has no labels",
                            series.key
                        )));
                    }
                    Some(labels) if values.len() != labels.len() => {
                        return Err(invalid(format!(
                            "series `{}` has {} values for {} labels",
                            series.key,
                            values.len(),
                            labels.len()
                        )));
                    }
                    _ => {}
                }
            }
        }
        if let Some(totals) = &self.totals {
            self.check_totals(totals, labels)?;
        }
        let Some(kind) = kind else {
            return Ok(());
        };
        if self.totals.is_some() && kind != ChartKind::Waterfall {
            return Err(invalid("totals are only on a waterfall chart"));
        }
        if kind == ChartKind::Waterfall {
            if self.series.len() > 1 {
                return Err(invalid("a waterfall chart has at most one series"));
            }
            if labels.is_some_and(|labels| labels.len() > MAX_WATERFALL_LABELS) {
                return Err(invalid(format!(
                    "a waterfall chart has at most {MAX_WATERFALL_LABELS} labels"
                )));
            }
            if let Some(series) = self.series.iter().find(|s| {
                s.values
                    .as_ref()
                    .is_none_or(|values| values.contains(&None))
            }) {
                return Err(invalid(format!(
                    "series `{}` of a waterfall chart needs values without gaps",
                    series.key
                )));
            }
            return Ok(());
        }
        if kind == ChartKind::Scatter {
            if labels.is_some() {
                return Err(invalid("a scatter chart has no labels"));
            }
            if let Some(series) = self.series.iter().find(|s| s.points.is_none()) {
                return Err(invalid(format!(
                    "series `{}` of a scatter chart needs points",
                    series.key
                )));
            }
            return Ok(());
        }
        if let Some(series) = self.series.iter().find(|s| s.values.is_none()) {
            return Err(invalid(format!(
                "series `{}` of a {kind} chart needs values",
                series.key
            )));
        }
        if kind == ChartKind::Radar
            && !self.series.is_empty()
            && labels.is_some_and(|labels| labels.len() < 3)
        {
            return Err(invalid("a radar chart needs at least 3 labels"));
        }
        if kind.is_part_of_whole() {
            if self.series.len() > 1 {
                return Err(invalid(format!("a {kind} chart has at most one series")));
            }
            if labels.is_some_and(|labels| labels.len() > MAX_PART_LABELS) {
                return Err(invalid(format!(
                    "a {kind} chart has at most {MAX_PART_LABELS} labels"
                )));
            }
            let negative = self
                .series
                .iter()
                .flat_map(|series| series.values.iter().flatten().flatten())
                .any(is_negative);
            if negative {
                return Err(invalid(format!("{kind} values must not be negative")));
            }
        }
        if let (Some(x_type @ (XType::Date | XType::Datetime)), Some(labels)) = (x_type, labels) {
            let mut previous: Option<&String> = None;
            for label in labels {
                let ok = match x_type {
                    XType::Date => Date::parse(label).is_some(),
                    // `chartProblems` takes seconds 00 to 59 only: no leap second on an axis.
                    _ => crate::form::is_instant(label) && &label[17..19] != "60",
                };
                if !ok {
                    return Err(invalid(format!(
                        "label `{}` is not a {x_type}",
                        label.escape_debug()
                    )));
                }
                if previous.is_some_and(|previous| label <= previous) {
                    return Err(invalid(format!(
                        "{x_type} labels are not strictly ascending"
                    )));
                }
                previous = Some(label);
            }
        }
        if let Some((axis_type, _)) = self.axis
            && x_type != Some(axis_type)
        {
            return Err(invalid(format!(
                "the data is on a {axis_type} axis but the chart's xType is {}",
                x_type.map_or("category", XType::as_str)
            )));
        }
        Ok(())
    }
}

impl ChartData {
    /// D228: ascending unique label indexes whose values are the running sums.
    fn check_totals(
        &self,
        totals: &[usize],
        labels: Option<&[String]>,
    ) -> Result<(), InvalidChart> {
        if totals.len() > MAX_WATERFALL_LABELS {
            return Err(invalid(format!("at most {MAX_WATERFALL_LABELS} totals")));
        }
        let count = labels.map_or(0, <[String]>::len);
        if totals
            .iter()
            .enumerate()
            .any(|(at, &index)| index >= count || (at > 0 && index <= totals[at - 1]))
        {
            return Err(invalid("totals are ascending unique indexes of labels"));
        }
        let Some(values) = self
            .series
            .first()
            .and_then(|series| series.values.as_ref())
        else {
            return Ok(());
        };
        let mut sum = Decimal::ZERO;
        for (index, value) in values.iter().enumerate() {
            // A gap leaves the sum undefined; the kind rule refuses gaps on a waterfall.
            let Some(value) = value else {
                return Ok(());
            };
            let value = decimal_of(value)?;
            if totals.contains(&index) {
                if value != sum {
                    return Err(invalid(format!(
                        "the total at label {index} is not the sum of the changes before it"
                    )));
                }
            } else {
                sum = sum
                    .checked_add(value)
                    .ok_or_else(|| invalid("the waterfall's running sum overflows"))?;
            }
        }
        Ok(())
    }
}

fn decimal_of(figure: &Figure) -> Result<Decimal, InvalidChart> {
    let text = match figure {
        Figure::Int(int) => int.to_string(),
        Figure::Decimal(text) => text.clone(),
    };
    text.parse::<Decimal>()
        .map_err(|_| invalid(format!("{text} does not fit a decimal")))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DataWire {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    labels: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    series: Option<Vec<ChartSeries>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<Figure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    min: Option<Figure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max: Option<Figure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    totals: Option<Vec<usize>>,
}

impl ChartData {
    fn wire(&self) -> DataWire {
        match &self.gauge {
            Some(gauge) => DataWire {
                labels: None,
                series: None,
                value: Some(gauge.value.clone()),
                min: Some(gauge.min.clone()),
                max: Some(gauge.max.clone()),
                totals: None,
            },
            None => DataWire {
                labels: self.labels.clone(),
                series: Some(self.series.clone()),
                value: None,
                min: None,
                max: None,
                totals: self.totals.clone(),
            },
        }
    }
}

/// The first `null` outside `series[].values[]`, where a gap is the only nullable figure.
fn stray_null(value: &serde_json::Value) -> Option<String> {
    fn walk(value: &serde_json::Value, path: &str, gaps: bool) -> Option<String> {
        match value {
            serde_json::Value::Null if !gaps => Some(path.to_owned()),
            serde_json::Value::Array(items) => items
                .iter()
                .enumerate()
                .find_map(|(i, item)| walk(item, &format!("{path}[{i}]"), false)),
            serde_json::Value::Object(map) => map.iter().find_map(|(key, item)| {
                let path = format!("{path}.{key}");
                match (key.as_str(), item) {
                    ("values", serde_json::Value::Array(values)) => values
                        .iter()
                        .enumerate()
                        .find_map(|(i, v)| walk(v, &format!("{path}[{i}]"), true)),
                    _ => walk(item, &path, false),
                }
            }),
            _ => None,
        }
    }
    walk(value, "", false)
}

fn refuse_stray_null<E: serde::de::Error>(value: &serde_json::Value) -> Result<(), E> {
    match stray_null(value) {
        Some(path) => Err(E::custom(format!("chart key `{path}` may not be null"))),
        None => Ok(()),
    }
}

impl Serialize for ChartData {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.check(None, None).map_err(S::Error::custom)?;
        self.wire().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ChartData {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        refuse_stray_null::<D::Error>(&value)?;
        let wire = DataWire::deserialize(value).map_err(D::Error::custom)?;
        let data = match wire {
            DataWire {
                labels: None,
                series: None,
                value: Some(value),
                min: Some(min),
                max: Some(max),
                totals: None,
            } => Self {
                gauge: Some(Gauge { value, min, max }),
                ..Self::empty()
            },
            DataWire {
                labels,
                series: Some(series),
                value: None,
                min: None,
                max: None,
                totals,
            } => Self {
                labels,
                series,
                totals,
                ..Self::empty()
            },
            _ => {
                return Err(D::Error::custom(
                    "chart data is `series` (with `labels`) or a gauge `value`, `min`, `max`",
                ));
            }
        };
        data.check(None, None).map_err(D::Error::custom)?;
        Ok(data)
    }
}

/// Body of `GET {url}` for a lazy chart (`$defs/chartWidgetResponse`): exactly the data.
///
/// Built with [`ChartWidgetResponse::new`] it knows the widget's kind and time axis and checks
/// the per-kind rules too, so an answer that would not fit the widget fails here rather than
/// as the widget's error state in the browser. The endpoint re-checks the widget's ability and
/// scope on every request, refreshes included (D78 item 8).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ChartWidgetResponse {
    /// The data.
    pub data: ChartData,
    kind: Option<ChartKind>,
    x_type: Option<XType>,
}

impl ChartWidgetResponse {
    /// The answer for a lazy `kind` chart. A [`TimeAxis`] in the data sets the `xType` to
    /// check against; for a lazy chart declared with another `xType`, use
    /// [`x_type`](Self::x_type).
    #[must_use]
    pub fn new(kind: ChartKind, data: ChartData) -> Self {
        let x_type = data.axis.map(|(x_type, _)| x_type);
        Self {
            data,
            kind: Some(kind),
            x_type,
        }
    }

    /// The answer for the lazy chart `widget`: its kind and `xType` come from the widget's
    /// declaration, so the page and the endpoint cannot drift apart. Build the widget with the
    /// same function in both handlers. A widget that is not a chart makes the answer fail.
    #[must_use]
    pub fn for_widget(widget: &crate::Widget, data: ChartData) -> Self {
        match &widget.kind {
            crate::WidgetKind::Chart(chart) => Self {
                data,
                kind: Some(chart.chart),
                x_type: Some(chart.x_type.unwrap_or(XType::Category)),
            },
            _ => {
                let mut data = data;
                data.fail(format!("widget `{}` is not a chart", widget.id));
                Self {
                    data,
                    kind: None,
                    x_type: None,
                }
            }
        }
    }

    /// The widget's `xType`, checked against the labels.
    #[must_use]
    pub fn x_type(mut self, x_type: XType) -> Self {
        self.x_type = Some(x_type);
        self
    }

    /// Why the answer breaks the contract or does not fit its widget.
    ///
    /// # Errors
    ///
    /// The first rule broken.
    pub fn check(&self) -> Result<(), InvalidChart> {
        self.data.check(self.kind, self.x_type)
    }
}

impl Serialize for ChartWidgetResponse {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.check().map_err(S::Error::custom)?;
        self.data.wire().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ChartWidgetResponse {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self {
            data: ChartData::deserialize(deserializer)?,
            kind: None,
            x_type: None,
        })
    }
}

/// Where a chart's data comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ChartSource {
    /// In the page.
    Embedded(ChartData),
    /// `GET {url}` after the page renders, answering [`ChartWidgetResponse`], re-requested
    /// every `refresh` while the page is visible when set (D78 item 7).
    Lazy {
        /// Path under `/_xk/`, without query or fragment.
        url: String,
        /// Live refresh interval, 15 seconds to one hour, whole milliseconds.
        refresh: Option<Duration>,
    },
}

/// A `chart` widget: everything but the widget's `id` and `span` ([`crate::Widget`]).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ChartWidget {
    /// Title, the chart's accessible name (plain text, not empty).
    pub title: String,
    /// Description (plain text).
    pub description: Option<String>,
    /// Kind.
    pub chart: ChartKind,
    /// Stack the series (`line`, `area`, `bar`, `bar_horizontal`).
    pub stacked: Option<bool>,
    /// Category axis of a category chart; an embedded [`TimeAxis`] sets it.
    pub x_type: Option<XType>,
    /// Bucket size of a time axis; an embedded [`TimeAxis`] sets it.
    pub x_unit: Option<XUnit>,
    /// Category (or scatter x) axis title (1 to 100 characters).
    pub x_label: Option<String>,
    /// Value (or scatter y) axis title (1 to 100 characters).
    pub y_label: Option<String>,
    /// Plot height.
    pub height: Option<ChartHeight>,
    /// Show the legend; default from the received data.
    pub legend: Option<bool>,
    /// Value style.
    pub value_format: Option<ValueFormat>,
    /// Where the value axis starts (D108; unstacked `line` and `scatter` only).
    pub y_scale: Option<YScale>,
    /// The lowest value the axis shows when every value is at or above it (D108).
    pub y_min: Option<Figure>,
    /// The highest value the axis shows when every value is at or below it (D108).
    pub y_max: Option<Figure>,
    /// The data, or where to load it.
    pub source: ChartSource,
}

impl ChartWidget {
    pub(crate) fn new(title: String, chart: ChartKind, source: ChartSource) -> Self {
        Self {
            title,
            description: None,
            chart,
            stacked: None,
            x_type: None,
            x_unit: None,
            x_label: None,
            y_label: None,
            height: None,
            legend: None,
            value_format: None,
            y_scale: None,
            y_min: None,
            y_max: None,
            source,
        }
    }

    /// D108: the value-axis keys only on an unstacked `line` or a `scatter`; `zero` takes a
    /// positive `yMax` and no `yMin`; `yMin` below `yMax`, compared exactly.
    fn value_axis(&self) -> Result<(), InvalidChart> {
        if self.y_scale.is_none() && self.y_min.is_none() && self.y_max.is_none() {
            return Ok(());
        }
        let kind = self.chart;
        let fitted =
            (kind == ChartKind::Line && self.stacked != Some(true)) || kind == ChartKind::Scatter;
        if !fitted {
            return Err(invalid(format!(
                "yScale, yMin and yMax are for unstacked line and scatter charts, not a {}{kind} chart",
                if self.stacked == Some(true) {
                    "stacked "
                } else {
                    ""
                }
            )));
        }
        if let (Some(min), Some(max)) = (&self.y_min, &self.y_max)
            && compare(min, max) != Ordering::Less
        {
            return Err(invalid("yMin is not below yMax"));
        }
        if self.y_scale == Some(YScale::Zero) {
            if self.y_min.is_some() {
                return Err(invalid("yScale zero takes no yMin"));
            }
            if self
                .y_max
                .as_ref()
                .is_some_and(|max| compare(max, &Figure::Int(0.into())) != Ordering::Greater)
            {
                return Err(invalid("yMax with yScale zero is not above zero"));
            }
        }
        Ok(())
    }

    /// `xType` and `xUnit` as sent: the explicit ones, else those of an embedded time axis.
    fn axis_conflict(&self) -> Result<(), InvalidChart> {
        let ChartSource::Embedded(ChartData {
            axis: Some((x_type, unit)),
            ..
        }) = &self.source
        else {
            return Ok(());
        };
        if self.x_type.is_some_and(|t| t != *x_type) || self.x_unit.is_some_and(|u| u != *unit) {
            return Err(invalid(format!(
                "the data is on a {x_type} axis by {unit}; time_axis must match it or be left out"
            )));
        }
        Ok(())
    }

    fn axis(&self) -> (Option<XType>, Option<XUnit>) {
        let from_data = match &self.source {
            ChartSource::Embedded(data) => data.axis,
            ChartSource::Lazy { .. } => None,
        };
        match (self.x_type, from_data) {
            (None, Some((x_type, unit))) => (Some(x_type), self.x_unit.or(Some(unit))),
            _ => (self.x_type, self.x_unit),
        }
    }

    fn refresh_ms(&self) -> Result<Option<u64>, InvalidChart> {
        let ChartSource::Lazy {
            refresh: Some(refresh),
            ..
        } = &self.source
        else {
            return Ok(None);
        };
        if !(MIN_REFRESH..=MAX_REFRESH).contains(refresh) || refresh.subsec_nanos() % 1_000_000 != 0
        {
            return Err(invalid(format!(
                "refreshMs is whole milliseconds from 15000 to 3600000, not {refresh:?}"
            )));
        }
        Ok(u64::try_from(refresh.as_millis()).ok())
    }

    /// Why the chart breaks the contract (`$defs/chart` and `chartProblems`).
    ///
    /// # Errors
    ///
    /// The first rule broken.
    pub fn check(&self) -> Result<(), InvalidChart> {
        let kind = self.chart;
        check_plain("chart title", &self.title, MAX_PLAIN_TEXT)?;
        if let Some(description) = &self.description
            && description.chars().count() > MAX_PLAIN_TEXT
        {
            return Err(invalid("chart description is longer than 4000 characters"));
        }
        self.axis_conflict()?;
        if self.stacked.is_some() && !kind.stackable() {
            return Err(invalid(format!("a {kind} chart is not stacked")));
        }
        let (x_type, x_unit) = self.axis();
        if x_type.is_some() && !kind.is_category() {
            return Err(invalid(format!("a {kind} chart has no xType")));
        }
        match (x_type, x_unit) {
            (_, None) | (Some(XType::Datetime), Some(_)) => {}
            (Some(XType::Date), Some(unit)) if unit != XUnit::Hour => {}
            (Some(XType::Date), Some(_)) => return Err(invalid("xUnit hour needs xType datetime")),
            _ => return Err(invalid("xUnit needs xType date or datetime")),
        }
        for (what, label) in [("xLabel", &self.x_label), ("yLabel", &self.y_label)] {
            if let Some(label) = label {
                if !kind.has_axis_titles() {
                    return Err(invalid(format!("a {kind} chart has no {what}")));
                }
                check_plain(what, label, MAX_AXIS_LABEL)?;
            }
        }
        if let Some(format) = &self.value_format {
            format.check()?;
        }
        self.value_axis()?;
        self.refresh_ms()?;
        match &self.source {
            ChartSource::Embedded(data) => data.check(Some(kind), x_type),
            ChartSource::Lazy { url, .. } => {
                crate::dashboard::check_widget_url(url).map_err(|error| invalid(error.0))
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ChartWire {
    title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    chart: ChartKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stacked: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    x_type: Option<XType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    x_unit: Option<XUnit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    x_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    y_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    height: Option<ChartHeight>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    legend: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value_format: Option<ValueFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    y_scale: Option<YScale>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    y_min: Option<Figure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    y_max: Option<Figure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    data: Option<ChartData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refresh_ms: Option<u64>,
}

impl Serialize for ChartWidget {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.check().map_err(S::Error::custom)?;
        let (x_type, x_unit) = self.axis();
        let (data, url) = match &self.source {
            ChartSource::Embedded(data) => (Some(data.clone()), None),
            ChartSource::Lazy { url, .. } => (None, Some(url.clone())),
        };
        ChartWire {
            title: self.title.clone(),
            description: self.description.clone(),
            chart: self.chart,
            stacked: self.stacked,
            x_type,
            x_unit,
            x_label: self.x_label.clone(),
            y_label: self.y_label.clone(),
            height: self.height,
            legend: self.legend,
            value_format: self.value_format,
            y_scale: self.y_scale,
            y_min: self.y_min.clone(),
            y_max: self.y_max.clone(),
            data,
            url,
            refresh_ms: self.refresh_ms().map_err(S::Error::custom)?,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ChartWidget {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        refuse_stray_null::<D::Error>(&value)?;
        let wire = ChartWire::deserialize(value).map_err(D::Error::custom)?;
        let source = match (wire.data, wire.url, wire.refresh_ms) {
            (Some(data), None, None) => ChartSource::Embedded(data),
            (None, Some(url), refresh) => ChartSource::Lazy {
                url,
                refresh: refresh.map(Duration::from_millis),
            },
            (Some(_), _, _) => {
                return Err(D::Error::custom(
                    "a chart has `data` or `url`, not both; `refreshMs` only with `url`",
                ));
            }
            (None, None, _) => return Err(D::Error::custom("a chart needs `data` or `url`")),
        };
        let chart = Self {
            title: wire.title,
            description: wire.description,
            chart: wire.chart,
            stacked: wire.stacked,
            x_type: wire.x_type,
            x_unit: wire.x_unit,
            x_label: wire.x_label,
            y_label: wire.y_label,
            height: wire.height,
            legend: wire.legend,
            value_format: wire.value_format,
            y_scale: wire.y_scale,
            y_min: wire.y_min,
            y_max: wire.y_max,
            source,
        };
        chart.check().map_err(D::Error::custom)?;
        Ok(chart)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: u16, m: u8, day: u8) -> Date {
        Date::new(y, m, day).unwrap()
    }

    #[test]
    fn civil_days_roundtrip() {
        for days in [-719_162, -1, 0, 1, 19_000, 2_932_896] {
            let date = civil_from_days(days).unwrap();
            assert_eq!(days_from_civil(date), days, "{date}");
        }
        assert_eq!(days_from_civil(d(1970, 1, 1)), 0);
        assert_eq!(
            civil_from_days(days_from_civil(d(2024, 2, 28)) + 1),
            Some(d(2024, 2, 29))
        );
    }

    #[test]
    fn buckets_start_where_they_should() {
        // 2026-12-06 is a Sunday; its ISO week starts on Monday 2026-11-30.
        assert_eq!(bucket_start(d(2026, 12, 6), XUnit::Week), d(2026, 11, 30));
        assert_eq!(bucket_start(d(2026, 11, 30), XUnit::Week), d(2026, 11, 30));
        assert_eq!(bucket_start(d(2026, 8, 17), XUnit::Quarter), d(2026, 7, 1));
        assert_eq!(bucket_start(d(2026, 8, 17), XUnit::Year), d(2026, 1, 1));
        assert_eq!(
            next_bucket(d(2026, 11, 1), XUnit::Quarter),
            Some(d(2027, 2, 1))
        );
    }

    #[test]
    fn exact_comparison() {
        let f = |text: &str| serde_json::from_str::<Figure>(text).unwrap();
        assert_eq!(
            compare(&f("\"0.1\""), &f("\"0.10000000000000000001\"")),
            Ordering::Less
        );
        assert_eq!(compare(&f("-1"), &f("\"-0.5\"")), Ordering::Less);
        assert_eq!(compare(&f("\"-1.5\""), &f("\"-1.25\"")), Ordering::Less);
        assert_eq!(compare(&f("10"), &f("\"9.99\"")), Ordering::Greater);
        assert_eq!(compare(&f("0"), &f("0")), Ordering::Equal);
        assert!(is_negative(&f("\"-0.1\"")));
        assert!(!is_negative(&f("0")));
    }
}

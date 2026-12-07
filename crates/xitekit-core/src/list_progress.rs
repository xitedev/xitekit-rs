//! List and progress widgets (D119).
//!
//! A `list` is a short, flat list of labelled rows (latest orders, top sellers, tasks): at most
//! [`MAX_LIST_WIDGET_ITEMS`] rows, each with a label, an optional second line, an optional value under
//! the stat value rules (D19, D55), an optional icon and an optional same-origin link. No nested
//! lists, row commands or selection: those stay with table widgets.
//!
//! A `progress` widget is one labelled bar from 0 to `max`: `value` and `max` are non-negative
//! safe integers or decimals, `max > 0` and `value <= max`, compared exactly.
//!
//! Both can be lazy (`url`, answered with [`ListWidgetResponse`] or [`ProgressWidgetResponse`])
//! and live (`refreshMs`, as D110 for lazy stats). Rows and bars the actor may not see are
//! absent: gate a row with `.can(..)` / `.visible_if(..)` and resolve it with the dashboard's
//! (or detail page's, or answer's) `authorize`. Values are never masked: leave out a row whose
//! value the actor would only see masked.
//!
//! ```
//! use xitekit_core::{ListItem, StatContent, Widget};
//!
//! let latest = Widget::list(
//!     "latest-orders",
//!     "Latest orders",
//!     [
//!         ListItem::new("Order A-1042").description("Acme Ltd").href("/orders/1042"),
//!         ListItem::new("Margin").value(StatContent::number(12)).can("finance.view"),
//!     ],
//! );
//! let onboarding = Widget::progress("onboarding", "Onboarding", 3, 5).value_text("3 of 5 steps");
//! let json = serde_json::to_value(onboarding).unwrap();
//! assert_eq!(json["max"], 5);
//! # let _ = latest;
//! ```

use std::time::Duration;

use serde::de::Error as _;
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::access::{Gate, Permissions, gate_builders};
use crate::common::{LocalHref, MAX_PLAIN_TEXT, is_icon};
use crate::dashboard::{
    InvalidDashboard, StatContent, StatContentOut, StatValueType, Tone, check_widget_url, invalid,
};
use crate::number::{Figure, figure};
use rust_decimal::Decimal;

/// Most rows of a list widget (`$defs/listItems`).
pub const MAX_LIST_WIDGET_ITEMS: usize = 50;
const MAX_LABEL: usize = 200;
const MAX_DESCRIPTION: usize = 500;
const MAX_VALUE_TEXT: usize = 64;

fn check_len(what: &str, text: &str, max: usize) -> Result<(), InvalidDashboard> {
    let chars = text.chars().count();
    if (1..=max.min(MAX_PLAIN_TEXT)).contains(&chars) {
        Ok(())
    } else {
        Err(invalid(format!(
            "{what} has 1 to {max} characters, not {chars}"
        )))
    }
}

fn check_icon(icon: Option<&String>) -> Result<(), InvalidDashboard> {
    match icon {
        Some(icon) if !is_icon(icon) => Err(invalid(format!(
            "`{}` is not an icon token",
            icon.escape_debug()
        ))),
        _ => Ok(()),
    }
}

/// `refreshMs` of a lazy list or progress widget: as D110, 15 s to 1 h in whole milliseconds,
/// only with a `url`.
fn refresh_ms(refresh: Option<Duration>, lazy: bool) -> Result<Option<u64>, InvalidDashboard> {
    let Some(refresh) = refresh else {
        return Ok(None);
    };
    if !lazy {
        return Err(invalid(
            "`refreshMs` is only on a lazy widget (with `url`, D110)",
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

type JsonMap = serde_json::Map<String, serde_json::Value>;

fn take<T: serde::de::DeserializeOwned>(map: &mut JsonMap, key: &str) -> Result<Option<T>, String> {
    map.remove(key)
        .map(|value| serde_json::from_value(value).map_err(|error| format!("{key}: {error}")))
        .transpose()
}

fn no_more_keys(map: &JsonMap, what: &str) -> Result<(), String> {
    match map.keys().next() {
        Some(key) => Err(format!("unknown field `{key}` in {what}")),
        None => Ok(()),
    }
}

/// One row of a list widget (`$defs/listItem`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ListItem {
    /// Server-localized label, 1 to 200 characters.
    pub label: String,
    /// Second line, 1 to 500 characters.
    pub description: Option<String>,
    /// A value under the stat value rules (D55), without a change: a number or money, or a typed
    /// value (`None` inside it is "no value yet").
    pub value: Option<StatContent>,
    /// Icon token.
    pub icon: Option<String>,
    /// Same-origin link of the row; never on a `link` value (no link inside a link).
    pub href: Option<LocalHref>,
    gate: Gate,
}

gate_builders!(ListItem);

impl ListItem {
    /// A row with `label`.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            description: None,
            value: None,
            icon: None,
            href: None,
            gate: Gate::default(),
        }
    }

    /// The second line.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// The value, under the stat value rules (D55). A number without a change: a row has no
    /// `delta`.
    #[must_use]
    pub fn value(mut self, value: StatContent) -> Self {
        self.value = Some(value);
        self
    }

    /// Icon token.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Same-origin link of the row.
    #[must_use]
    pub fn href(mut self, href: impl Into<LocalHref>) -> Self {
        self.href = Some(href.into());
        self
    }

    fn check(&self) -> Result<(), InvalidDashboard> {
        check_len("a list row label", &self.label, MAX_LABEL)?;
        if let Some(description) = &self.description {
            check_len("a list row description", description, MAX_DESCRIPTION)?;
        }
        check_icon(self.icon.as_ref())?;
        if let Some(value) = &self.value {
            if matches!(value, StatContent::Number { delta: Some(_), .. }) {
                return Err(invalid("a list row value has no `delta`"));
            }
            if self.href.is_some() && value.value_type() == Some(StatValueType::Link) {
                return Err(invalid("a list row with a `link` value has no `href`"));
            }
            value.check()?;
        }
        Ok(())
    }

    fn read(mut map: JsonMap) -> Result<Self, String> {
        let label: String = take(&mut map, "label")?.ok_or("a list row needs `label`")?;
        let description = take(&mut map, "description")?;
        let icon = take(&mut map, "icon")?;
        let href = take(&mut map, "href")?;
        let value = if map.contains_key("value") {
            if map.contains_key("delta") {
                return Err("a list row value has no `delta`".into());
            }
            Some(StatContent::take(&mut map)?)
        } else if map.contains_key("valueType") {
            return Err("a list row has `valueType` only with `value`".into());
        } else {
            None
        };
        no_more_keys(&map, "a list row")?;
        let item = Self {
            label,
            description,
            value,
            icon,
            href,
            gate: Gate::default(),
        };
        item.check().map_err(|error| error.0)?;
        Ok(item)
    }
}

#[derive(Serialize)]
struct ListItemOut<'a> {
    label: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a String>,
    #[serde(flatten)]
    value: Option<StatContentOut<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    href: Option<&'a LocalHref>,
}

impl ListItem {
    fn out(&self) -> Result<ListItemOut<'_>, InvalidDashboard> {
        self.check()?;
        Ok(ListItemOut {
            label: &self.label,
            description: self.description.as_ref(),
            value: self.value.as_ref().map(StatContent::out).transpose()?,
            icon: self.icon.as_ref(),
            href: self.href.as_ref(),
        })
    }
}

impl Serialize for ListItem {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if !self.gate.check().map_err(S::Error::custom)? {
            return Err(S::Error::custom(
                "a hidden list row is left out by its list, not serialized alone",
            ));
        }
        self.out().map_err(S::Error::custom)?.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ListItem {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::read(JsonMap::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}

/// The rows the actor is sent: hidden rows left out, an unresolved gate an error, at most
/// [`MAX_LIST_WIDGET_ITEMS`].
fn sent_items(items: &[ListItem]) -> Result<Vec<ListItemOut<'_>>, InvalidDashboard> {
    let mut sent = Vec::new();
    for item in items {
        if item
            .gate
            .check()
            .map_err(|error| invalid(error.to_string()))?
        {
            sent.push(item.out()?);
        }
    }
    if sent.len() > MAX_LIST_WIDGET_ITEMS {
        return Err(invalid(format!(
            "a list has at most {MAX_LIST_WIDGET_ITEMS} rows, not {}",
            sent.len()
        )));
    }
    Ok(sent)
}

fn read_items(value: serde_json::Value) -> Result<Vec<ListItem>, String> {
    let serde_json::Value::Array(rows) = value else {
        return Err("`items` is an array".into());
    };
    if rows.len() > MAX_LIST_WIDGET_ITEMS {
        return Err(format!(
            "a list has at most {MAX_LIST_WIDGET_ITEMS} rows, not {}",
            rows.len()
        ));
    }
    rows.into_iter()
        .map(|row| match row {
            serde_json::Value::Object(map) => ListItem::read(map),
            _ => Err("a list row is an object".into()),
        })
        .collect()
}

fn authorize_items<P: Permissions + ?Sized>(items: &mut [ListItem], permissions: &P) {
    for item in items {
        item.gate.authorize(permissions);
    }
}

/// Where a list's rows come from.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ListSource {
    /// In the page (`items`).
    Embedded(Vec<ListItem>),
    /// `GET {url}` after the page renders, answering [`ListWidgetResponse`].
    Lazy {
        /// Path under `/_xk/`, without query or fragment.
        url: String,
    },
}

/// `list` widget (`$defs/list`, D119).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ListWidget {
    /// Server-localized title, the list's accessible name (1 to 200 characters).
    pub title: String,
    /// Icon token.
    pub icon: Option<String>,
    /// The rows, or where to load them.
    pub source: ListSource,
    /// Live refresh of a lazy list (`refreshMs`, D110): 15 seconds to one hour.
    pub refresh: Option<Duration>,
}

impl ListWidget {
    pub(crate) fn new(title: String, source: ListSource) -> Self {
        Self {
            title,
            icon: None,
            source,
            refresh: None,
        }
    }

    pub(crate) fn check(&self) -> Result<(), InvalidDashboard> {
        check_len("a list title", &self.title, MAX_LABEL)?;
        check_icon(self.icon.as_ref())?;
        refresh_ms(self.refresh, matches!(self.source, ListSource::Lazy { .. }))?;
        match &self.source {
            ListSource::Embedded(items) => sent_items(items).map(drop),
            ListSource::Lazy { url } => check_widget_url(url),
        }
    }

    pub(crate) fn authorize<P: Permissions + ?Sized>(&mut self, permissions: &P) {
        if let ListSource::Embedded(items) = &mut self.source {
            authorize_items(items, permissions);
        }
    }

    pub(crate) fn read(mut map: JsonMap) -> Result<Self, String> {
        let title: String = take(&mut map, "title")?.ok_or("a list needs `title`")?;
        let icon = take(&mut map, "icon")?;
        let refresh: Option<u64> = take(&mut map, "refreshMs")?;
        let url: Option<String> = take(&mut map, "url")?;
        let items = map.remove("items");
        no_more_keys(&map, "a list widget")?;
        let source = match (items, url) {
            (Some(items), None) => ListSource::Embedded(read_items(items)?),
            (None, Some(url)) => ListSource::Lazy { url },
            (Some(_), Some(_)) => return Err("a list has `items` or `url`, not both".into()),
            (None, None) => return Err("a list needs `items` or `url`".into()),
        };
        let list = Self {
            title,
            icon,
            source,
            refresh: refresh.map(Duration::from_millis),
        };
        list.check().map_err(|error| error.0)?;
        Ok(list)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ListOut<'a> {
    title: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    items: Option<Vec<ListItemOut<'a>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    refresh_ms: Option<u64>,
}

impl Serialize for ListWidget {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.check().map_err(S::Error::custom)?;
        let (items, url) = match &self.source {
            ListSource::Embedded(items) => {
                (Some(sent_items(items).map_err(S::Error::custom)?), None)
            }
            ListSource::Lazy { url } => (None, Some(url)),
        };
        ListOut {
            title: &self.title,
            icon: self.icon.as_ref(),
            items,
            url,
            refresh_ms: refresh_ms(self.refresh, url.is_some()).map_err(S::Error::custom)?,
        }
        .serialize(serializer)
    }
}

/// Body of `GET {url}` for a lazy list (`$defs/listWidgetResponse`, D119): exactly `{items}`.
/// Answer it with `xitekit_laravel_rust::list_answer` after re-checking the widget's ability and
/// scope; gate rows with `.can(..)` and call [`authorize`](Self::authorize) first.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ListWidgetResponse {
    /// The rows, in display order.
    pub items: Vec<ListItem>,
}

impl ListWidgetResponse {
    /// An answer with `items`.
    pub fn new(items: impl IntoIterator<Item = ListItem>) -> Self {
        Self {
            items: items.into_iter().collect(),
        }
    }

    /// Resolve `.can(..)` on the rows for the actor.
    #[must_use]
    pub fn authorize<P: Permissions + ?Sized>(mut self, permissions: &P) -> Self {
        authorize_items(&mut self.items, permissions);
        self
    }
}

impl Serialize for ListWidgetResponse {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Out<'a> {
            items: Vec<ListItemOut<'a>>,
        }
        Out {
            items: sent_items(&self.items).map_err(S::Error::custom)?,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ListWidgetResponse {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut map = JsonMap::deserialize(deserializer)?;
        let items = map
            .remove("items")
            .ok_or_else(|| D::Error::missing_field("items"))?;
        no_more_keys(&map, "a list answer").map_err(D::Error::custom)?;
        Ok(Self {
            items: read_items(items).map_err(D::Error::custom)?,
        })
    }
}

/// A progress reading (`$defs/progressWidgetResponse`, D119): `value` of `max`, both
/// non-negative, `max > 0`, `value <= max`, compared exactly. Sent as safe integers or canonical
/// decimal strings (D68).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProgressReading {
    /// How far, from 0.
    pub value: Decimal,
    /// The end of the bar, above 0.
    pub max: Decimal,
    /// Server-localized reading such as `3 of 5 steps` (1 to 64 characters); without it the
    /// renderer shows the whole percentage.
    pub value_text: Option<String>,
    /// Tone of the bar.
    pub tone: Option<Tone>,
}

/// Body of `GET {url}` for a lazy progress widget (D119). Answer it with
/// `xitekit_laravel_rust::progress_answer` after re-checking the widget's ability and scope.
pub type ProgressWidgetResponse = ProgressReading;

impl ProgressReading {
    /// `value` of `max`.
    pub fn new(value: impl Into<Decimal>, max: impl Into<Decimal>) -> Self {
        Self {
            value: value.into(),
            max: max.into(),
            value_text: None,
            tone: None,
        }
    }

    /// The shown reading, such as `3 of 5 steps`.
    #[must_use]
    pub fn value_text(mut self, text: impl Into<String>) -> Self {
        self.value_text = Some(text.into());
        self
    }

    /// Tone of the bar.
    #[must_use]
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = Some(tone);
        self
    }

    /// Why this reading breaks the progress rules, if it does.
    pub(crate) fn check(&self) -> Result<(), InvalidDashboard> {
        if self.value.is_sign_negative() && !self.value.is_zero() {
            return Err(invalid(format!(
                "progress value {} is negative",
                self.value
            )));
        }
        if self.max <= Decimal::ZERO {
            return Err(invalid(format!("progress max {} is not above 0", self.max)));
        }
        if self.value > self.max {
            return Err(invalid(format!(
                "progress value {} is above its max {}",
                self.value, self.max
            )));
        }
        figure(self.value).map_err(|error| invalid(error.to_string()))?;
        figure(self.max).map_err(|error| invalid(error.to_string()))?;
        if let Some(text) = &self.value_text {
            check_len("a progress valueText", text, MAX_VALUE_TEXT)?;
        }
        Ok(())
    }

    fn out(&self) -> Result<ReadingOut<'_>, InvalidDashboard> {
        self.check()?;
        let encode = |value: Decimal| figure(value).map_err(|error| invalid(error.to_string()));
        Ok(ReadingOut {
            value: encode(self.value)?,
            max: encode(self.max)?,
            value_text: self.value_text.as_ref(),
            tone: self.tone,
        })
    }

    fn read(map: &mut JsonMap) -> Result<Self, String> {
        let number = |map: &mut JsonMap, key: &str| -> Result<Decimal, String> {
            let figure: Figure =
                take(map, key)?.ok_or(format!("a progress reading needs `{key}`"))?;
            if let Figure::Decimal(text) = &figure
                && text.starts_with('-')
            {
                return Err(format!("progress {key} `{text}` is negative"));
            }
            Ok(figure.to_decimal())
        };
        let reading = Self {
            value: number(map, "value")?,
            max: number(map, "max")?,
            value_text: take(map, "valueText")?,
            tone: take(map, "tone")?,
        };
        reading.check().map_err(|error| error.0)?;
        Ok(reading)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReadingOut<'a> {
    value: Figure,
    max: Figure,
    #[serde(skip_serializing_if = "Option::is_none")]
    value_text: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tone: Option<Tone>,
}

impl Serialize for ProgressReading {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.out().map_err(S::Error::custom)?.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ProgressReading {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut map = JsonMap::deserialize(deserializer)?;
        let reading = Self::read(&mut map).map_err(D::Error::custom)?;
        no_more_keys(&map, "a progress answer").map_err(D::Error::custom)?;
        Ok(reading)
    }
}

/// Where a progress bar's reading comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProgressSource {
    /// In the page (`value`, `max`, `valueText`, `tone`).
    Embedded(ProgressReading),
    /// `GET {url}` after the page renders, answering [`ProgressWidgetResponse`].
    Lazy {
        /// Path under `/_xk/`, without query or fragment.
        url: String,
    },
}

/// `progress` widget (`$defs/progress`, D119): one labelled bar from 0.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProgressWidget {
    /// Server-localized label, the bar's accessible name (1 to 200 characters).
    pub label: String,
    /// Icon token.
    pub icon: Option<String>,
    /// Same-origin link of the widget.
    pub href: Option<LocalHref>,
    /// The reading, or where to load it.
    pub source: ProgressSource,
    /// Live refresh of a lazy bar (`refreshMs`, D110): 15 seconds to one hour.
    pub refresh: Option<Duration>,
}

impl ProgressWidget {
    pub(crate) fn new(label: String, source: ProgressSource) -> Self {
        Self {
            label,
            icon: None,
            href: None,
            source,
            refresh: None,
        }
    }

    pub(crate) fn check(&self) -> Result<(), InvalidDashboard> {
        check_len("a progress label", &self.label, MAX_LABEL)?;
        check_icon(self.icon.as_ref())?;
        refresh_ms(
            self.refresh,
            matches!(self.source, ProgressSource::Lazy { .. }),
        )?;
        match &self.source {
            ProgressSource::Embedded(reading) => reading.check(),
            ProgressSource::Lazy { url } => check_widget_url(url),
        }
    }

    pub(crate) fn read(mut map: JsonMap) -> Result<Self, String> {
        let label: String = take(&mut map, "label")?.ok_or("a progress widget needs `label`")?;
        let icon = take(&mut map, "icon")?;
        let href = take(&mut map, "href")?;
        let refresh: Option<u64> = take(&mut map, "refreshMs")?;
        let url: Option<String> = take(&mut map, "url")?;
        let source = match url {
            Some(url) => {
                if let Some(key) = ["value", "max", "valueText", "tone"]
                    .into_iter()
                    .find(|key| map.contains_key(*key))
                {
                    return Err(format!(
                        "a lazy progress widget has no `{key}`; the answer carries it"
                    ));
                }
                ProgressSource::Lazy { url }
            }
            None => {
                if !map.contains_key("value") {
                    return Err("a progress widget needs `value` or `url`".into());
                }
                ProgressSource::Embedded(ProgressReading::read(&mut map)?)
            }
        };
        no_more_keys(&map, "a progress widget")?;
        let progress = Self {
            label,
            icon,
            href,
            source,
            refresh: refresh.map(Duration::from_millis),
        };
        progress.check().map_err(|error| error.0)?;
        Ok(progress)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProgressOut<'a> {
    label: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    href: Option<&'a LocalHref>,
    #[serde(flatten)]
    reading: Option<ReadingOut<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    refresh_ms: Option<u64>,
}

impl Serialize for ProgressWidget {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.check().map_err(S::Error::custom)?;
        let (reading, url) = match &self.source {
            ProgressSource::Embedded(reading) => {
                (Some(reading.out().map_err(S::Error::custom)?), None)
            }
            ProgressSource::Lazy { url } => (None, Some(url)),
        };
        ProgressOut {
            label: &self.label,
            icon: self.icon.as_ref(),
            href: self.href.as_ref(),
            reading,
            url,
            refresh_ms: refresh_ms(self.refresh, url.is_some()).map_err(S::Error::custom)?,
        }
        .serialize(serializer)
    }
}

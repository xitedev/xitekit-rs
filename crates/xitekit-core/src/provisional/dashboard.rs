//! **Provisional** dashboard page, behind the `provisional-dashboard` feature.
//!
//! Spec `0.2.0-alpha.0` (the pinned version) has no `dashboard` kind. This module mirrors the
//! shape announced for spec `0.3.0-alpha.0` (spec branch `xit-071-dashboard-kind`) and nothing
//! more:
//!
//! - page kind `dashboard` with `widgets`;
//! - widget `stat`: `label`, `value` (number, decimal string or money), `delta`
//!   (`value`, `direction`, `tone`), `icon`, `href`, `visibility`;
//! - widget `table`: reuses the table schema; its data travels in the page prop `table`.
//!
//! Details the announcement leaves open are kept as plain JSON or strings and listed in the
//! R2a questions: the widget tag key (`type` here), the enums of `direction` and `tone`, the
//! shape of `visibility`, how the `table` widget embeds the table schema (`table` key here), and
//! whether the root carries `$v`, `id` and `title` like other kinds. Not validated against the
//! vendored schemas. Remove or align this module when the spec PR is released.
//!
//! Server-side gating with `.visible_if(..)` / `.can(..)` works as for every other entry: a
//! hidden widget is left out.

use serde::{Deserialize, Serialize};

use crate::access::{Gate, Permissions, gate_builders, visible};
use crate::common::SchemaVersion;
use crate::money::Money;
use crate::serde_util::wire_enum;
use crate::table::Table;

wire_enum! {
    /// The dashboard `kind`, always `dashboard`.
    pub enum DashboardKind {
        /// `dashboard`.
        Dashboard = "dashboard",
    }
}

/// `stat.value`: a number, a decimal string, or money.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StatValue {
    /// JSON number.
    Number(serde_json::Number),
    /// Decimal string.
    Decimal(String),
    /// Money `{amount, currency}`.
    Money(Money),
}

impl From<i64> for StatValue {
    fn from(value: i64) -> Self {
        Self::Number(value.into())
    }
}

impl From<u64> for StatValue {
    fn from(value: u64) -> Self {
        Self::Number(value.into())
    }
}

impl From<rust_decimal::Decimal> for StatValue {
    fn from(value: rust_decimal::Decimal) -> Self {
        Self::Decimal(value.to_string())
    }
}

impl From<Money> for StatValue {
    fn from(value: Money) -> Self {
        Self::Money(value)
    }
}

/// `stat.delta`: change against a previous period.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatDelta {
    /// Change.
    pub value: StatValue,
    /// Direction (enum not announced yet).
    pub direction: String,
    /// Tone (enum not announced yet).
    pub tone: String,
}

/// `stat` widget.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatWidget {
    /// Label.
    pub label: String,
    /// Value.
    pub value: StatValue,
    /// Change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta: Option<StatDelta>,
    /// Icon token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    /// `visibility` as the spec will define it; passed through unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<serde_json::Value>,
}

/// `table` widget: a table schema; its rows and meta are the page prop `table`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableWidget {
    /// Table schema.
    pub table: Box<Table>,
}

/// Widget body, tagged by `type`.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WidgetKind {
    /// Stat card.
    Stat(StatWidget),
    /// Table.
    Table(TableWidget),
}

/// A widget with its server-side gate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Widget {
    /// Body.
    pub kind: WidgetKind,
    #[serde(skip)]
    gate: Gate,
}

gate_builders!(Widget);

impl Widget {
    /// A `stat` widget.
    pub fn stat(label: impl Into<String>, value: impl Into<StatValue>) -> Self {
        Self::from(WidgetKind::Stat(StatWidget {
            label: label.into(),
            value: value.into(),
            delta: None,
            icon: None,
            href: None,
            visibility: None,
        }))
    }

    /// A `table` widget.
    #[must_use]
    pub fn table(table: Table) -> Self {
        Self::from(WidgetKind::Table(TableWidget {
            table: Box::new(table),
        }))
    }

    /// `stat`: change against a previous period.
    #[must_use]
    pub fn delta(
        mut self,
        value: impl Into<StatValue>,
        direction: impl Into<String>,
        tone: impl Into<String>,
    ) -> Self {
        if let WidgetKind::Stat(stat) = &mut self.kind {
            stat.delta = Some(StatDelta {
                value: value.into(),
                direction: direction.into(),
                tone: tone.into(),
            });
        }
        self
    }

    /// `stat`: icon token.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        if let WidgetKind::Stat(stat) = &mut self.kind {
            stat.icon = Some(icon.into());
        }
        self
    }

    /// `stat`: link.
    #[must_use]
    pub fn href(mut self, href: impl Into<String>) -> Self {
        if let WidgetKind::Stat(stat) = &mut self.kind {
            stat.href = Some(href.into());
        }
        self
    }
}

impl From<WidgetKind> for Widget {
    fn from(kind: WidgetKind) -> Self {
        Self {
            kind,
            gate: Gate::default(),
        }
    }
}

/// Dashboard page schema (provisional).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dashboard {
    /// `$v`.
    #[serde(rename = "$v")]
    pub v: SchemaVersion,
    /// Always `dashboard`.
    pub kind: DashboardKind,
    /// Identifier.
    pub id: String,
    /// Title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Widgets in display order.
    #[serde(serialize_with = "visible")]
    pub widgets: Vec<Widget>,
}

impl Dashboard {
    /// A dashboard with id `id`.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            v: SchemaVersion,
            kind: DashboardKind::Dashboard,
            id: id.into(),
            title: None,
            widgets: Vec::new(),
        }
    }

    /// Title.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Add a widget.
    #[must_use]
    pub fn widget(mut self, widget: Widget) -> Self {
        self.widgets.push(widget);
        self
    }

    /// Resolve `.can(..)` permissions of the widgets (and of table widgets' columns and commands).
    #[must_use]
    pub fn authorize<P: Permissions + ?Sized>(mut self, permissions: &P) -> Self {
        for widget in &mut self.widgets {
            widget.gate.authorize(permissions);
            if let WidgetKind::Table(table) = &mut widget.kind {
                *table.table =
                    std::mem::replace(&mut *table.table, Table::new("")).authorize(permissions);
            }
        }
        self
    }
}

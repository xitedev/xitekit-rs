//! Detail pages (`detail.schema.json`, spec `docs/detail.md`, decision D54).
//!
//! One record, read-only: labelled values in sections, the record's commands, and related
//! lists and figures as dashboard widgets. A value is a table [`Cell`], so the renderer formats
//! it as on the list. Editing is a form (a `link` or `modal` command), never inline.
//!
//! What the actor may not see is absent: gate items, commands and widgets with `.can(..)` /
//! `.visible_if(..)` and resolve them with [`Detail::authorize`]; a section left without a
//! visible item is left out. The rules JSON Schema cannot express are checked when a detail
//! page is serialized and read: section ids unique, item names unique across the page (the
//! name is the reveal `column`), an item `span` within its section's `columns`, every command
//! a `global` one with unique keys, and the dashboard rules for `widgets`.
//!
//! ```
//! use xitekit_core::{Cell, Command, Detail, DetailItem, DetailSection, Page, Widget};
//!
//! let detail = Detail::new("admin.items.show", "Alpha Widget", "/_xk/items/12", 12)
//!     .updated_at("2026-12-01T09:00:00Z")
//!     .section(
//!         DetailSection::new("main")
//!             .title("Item")
//!             .columns(2)
//!             .item(DetailItem::new("status", "Status", Cell::new("draft").text("Draft")))
//!             .item(DetailItem::new("cost", "Cost", Cell::new("12.50")).can("items.cost")),
//!     )
//!     .button(Command::link("edit", "Edit", "/items/12/edit"))
//!     .widget(Widget::lazy_table("orders", "/_xk/items/12/widgets/orders"))
//!     .authorize(&["items.view"][..]);
//! let json = serde_json::to_value(Page::detail(detail)).unwrap();
//! assert_eq!(json["schema"]["kind"], "detail");
//! assert_eq!(json["schema"]["sections"][0]["items"].as_array().unwrap().len(), 1);
//! ```

use std::collections::BTreeSet;
use std::fmt;

use serde::de::Error as _;
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::access::{Gate, Gated, Permissions, gate_builders, visible};
use crate::command::{Command, CommandKind, CommandScope};
use crate::common::{Back, Breadcrumb, Key, SchemaVersion, is_endpoint, is_identifier, is_name};
use crate::dashboard::{Grid, Widget, authorize_widget, check_widgets, sent_widgets};
use crate::serde_util::wire_enum;
use crate::table_data::Cell;

wire_enum! {
    /// The detail page `kind`, always `detail`.
    pub enum DetailKind {
        /// `detail`.
        Detail = "detail",
    }
}

/// A detail page rule the payload breaks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidDetail(pub String);

impl fmt::Display for InvalidDetail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InvalidDetail {}

fn invalid(message: impl Into<String>) -> InvalidDetail {
    InvalidDetail(message.into())
}

/// Longest `common.schema.json#/$defs/plainText`, in characters.
use crate::common::MAX_PLAIN_TEXT;

fn check_label(what: &str, text: &str) -> Result<(), InvalidDetail> {
    if text.is_empty() || text.chars().count() > MAX_PLAIN_TEXT {
        Err(invalid(format!("{what} is plain text, not empty")))
    } else {
        Ok(())
    }
}

fn check_plain(what: &str, text: Option<&String>) -> Result<(), InvalidDetail> {
    match text {
        Some(text) if text.chars().count() > MAX_PLAIN_TEXT => Err(invalid(format!(
            "{what} is longer than {MAX_PLAIN_TEXT} characters"
        ))),
        _ => Ok(()),
    }
}

/// The record shown (`$defs/model`): its key (for reveal and forms opened from the page) and
/// its version when the page was built.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct DetailModel {
    /// Record key.
    pub key: Key,
    /// UTC instant `YYYY-MM-DDTHH:MM:SSZ`; informational (a form has its own lock token).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

/// One labelled value (`$defs/item`). `name` is unique across the page and is the `column` of
/// a reveal request for a masked value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct DetailItem {
    /// Name (`^[A-Za-z_][A-Za-z0-9_]*$`).
    pub name: String,
    /// Label (plain text, not empty).
    pub label: String,
    /// The value, a table cell; `{v: null}` when empty, a masked cell when masked.
    pub value: Cell,
    /// Columns of the section it covers, 1 to the section's `columns`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<u8>,
    #[serde(skip)]
    gate: Gate,
    /// Set by `.not_secret()`: the name only looks like a secret (XIT-154).
    #[serde(skip)]
    not_secret: bool,
}

gate_builders!(DetailItem);

impl DetailItem {
    /// The name only looks like a secret ([`crate::looks_secret`]), such as `token_count`:
    /// send the entry as it is. Without this, an entry whose name looks like a secret fails
    /// the render unless its value is masked (XIT-154).
    #[must_use]
    pub fn not_secret(mut self) -> Self {
        self.not_secret = true;
        self
    }

    /// Whether the name counts as a secret: it looks like one and `.not_secret()` was not set.
    #[must_use]
    pub fn is_secret_name(&self) -> bool {
        !self.not_secret && crate::looks_secret(&self.name)
    }
}

impl DetailItem {
    /// The value `value` labelled `label`.
    pub fn new(name: impl Into<String>, label: impl Into<String>, value: Cell) -> Self {
        Self {
            name: name.into(),
            label: label.into(),
            value,
            span: None,
            gate: Gate::default(),
            not_secret: false,
        }
    }

    /// Columns of the section it covers.
    #[must_use]
    pub fn span(mut self, span: u8) -> Self {
        self.span = Some(span);
        self
    }

    fn check(&self, columns: Option<u8>) -> Result<(), InvalidDetail> {
        if !is_name(&self.name) {
            return Err(invalid(format!(
                "item name `{}` is not a name",
                self.name.escape_debug()
            )));
        }
        check_label(&format!("item `{}` label", self.name), &self.label)?;
        if let Some(problem) = self.value.problem() {
            return Err(invalid(format!("item `{}`: {problem}", self.name)));
        }
        match (self.span, columns) {
            (Some(span), _) if !(1..=4).contains(&span) => Err(invalid(format!(
                "item `{}` span {span} is outside 1..=4",
                self.name
            ))),
            (Some(span), Some(columns)) if span > columns => Err(invalid(format!(
                "item `{}` span {span} exceeds the section's columns {columns}",
                self.name
            ))),
            _ => Ok(()),
        }
    }
}

/// A titled group of values (`$defs/section`). Sections do not nest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct DetailSection {
    /// Identifier, unique on the page.
    pub id: String,
    /// Title (not empty); without it the section has no heading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Label/value columns on wide screens, 1–4.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<u8>,
    /// Values; hidden ones are left out, and a section without a visible one is.
    #[serde(serialize_with = "visible")]
    pub items: Vec<DetailItem>,
}

impl DetailSection {
    /// An empty section `id`.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: None,
            description: None,
            columns: None,
            items: Vec::new(),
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

    /// Label/value columns on wide screens, 1–4.
    #[must_use]
    pub fn columns(mut self, columns: u8) -> Self {
        self.columns = Some(columns);
        self
    }

    /// Add a value.
    #[must_use]
    pub fn item(mut self, item: DetailItem) -> Self {
        self.items.push(item);
        self
    }

    fn sent_items(&self) -> Result<Vec<&DetailItem>, InvalidDetail> {
        let mut sent = Vec::new();
        for item in &self.items {
            if item
                .gate
                .check()
                .map_err(|error| invalid(error.to_string()))?
            {
                // XIT-154: a value under a secret-looking name goes out masked or not at all.
                let value = &item.value;
                let shows_value = !value.is_masked()
                    && (!matches!(value.v, None | Some(crate::CellValue::Null))
                        || value.text.is_some()
                        || value.formatted.is_some());
                if item.is_secret_name() && shows_value {
                    return Err(invalid(crate::secret::refused("detail item", &item.name)));
                }
                sent.push(item);
            }
        }
        Ok(sent)
    }

    fn check(&self, items: &[&DetailItem]) -> Result<(), InvalidDetail> {
        if !is_identifier(&self.id) {
            return Err(invalid(format!(
                "section id `{}` is not an identifier",
                self.id.escape_debug()
            )));
        }
        if let Some(title) = &self.title {
            check_label(&format!("section `{}` title", self.id), title)?;
        }
        check_plain("section description", self.description.as_ref())?;
        if let Some(columns) = self.columns
            && !(1..=4).contains(&columns)
        {
            return Err(invalid(format!(
                "section `{}` columns {columns} is outside 1..=4",
                self.id
            )));
        }
        if items.is_empty() {
            return Err(invalid(format!("section `{}` has no item", self.id)));
        }
        items.iter().try_for_each(|item| item.check(self.columns))
    }
}

/// A detail page (`kind: "detail"`, D54).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Detail {
    /// `$v`.
    pub v: SchemaVersion,
    /// `detail`.
    pub kind: DetailKind,
    /// Page identifier (the page, not the record), e.g. `admin.items.show`.
    pub id: String,
    /// Title, usually the record's label (not empty).
    pub title: String,
    /// Description.
    pub description: Option<String>,
    /// The record's protocol endpoint: commands post to `{endpoint}/buttons/{key}`, reveal to
    /// `{endpoint}/reveal`.
    pub endpoint: String,
    /// The record.
    pub model: DetailModel,
    /// Back link.
    pub back: Option<Back>,
    /// Breadcrumbs.
    pub breadcrumbs: Option<Vec<Breadcrumb>>,
    /// Sections in display order.
    pub sections: Vec<DetailSection>,
    /// The record's commands: `global` links, modals and actions.
    pub buttons: Option<Vec<Command>>,
    /// Grid of `widgets`; without it spans count in 12 columns.
    pub grid: Option<Grid>,
    /// Related lists and figures, as dashboard widgets.
    pub widgets: Option<Vec<Widget>>,
}

impl Detail {
    /// A detail page `id` titled `title` for the record `key` at `endpoint`, without sections.
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        endpoint: impl Into<String>,
        key: impl Into<Key>,
    ) -> Self {
        Self {
            v: SchemaVersion,
            kind: DetailKind::Detail,
            id: id.into(),
            title: title.into(),
            description: None,
            endpoint: endpoint.into(),
            model: DetailModel {
                key: key.into(),
                updated_at: None,
            },
            back: None,
            breadcrumbs: None,
            sections: Vec::new(),
            buttons: None,
            grid: None,
            widgets: None,
        }
    }

    /// Description.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// The record's version, a UTC instant `YYYY-MM-DDTHH:MM:SSZ`.
    #[must_use]
    pub fn updated_at(mut self, instant: impl Into<String>) -> Self {
        self.model.updated_at = Some(instant.into());
        self
    }

    /// Back link.
    #[must_use]
    pub fn back(mut self, back: Back) -> Self {
        self.back = Some(back);
        self
    }

    /// Breadcrumbs.
    #[must_use]
    pub fn breadcrumbs(mut self, breadcrumbs: impl IntoIterator<Item = Breadcrumb>) -> Self {
        self.breadcrumbs = Some(breadcrumbs.into_iter().collect());
        self
    }

    /// Add a section.
    #[must_use]
    pub fn section(mut self, section: DetailSection) -> Self {
        self.sections.push(section);
        self
    }

    /// Add a command: a `global` link, modal or action. An action posts
    /// `globalButtonRequest` to `{endpoint}/buttons/{key}` (D39, D40, D54).
    #[must_use]
    pub fn button(mut self, command: Command) -> Self {
        self.buttons.get_or_insert_with(Vec::new).push(command);
        self
    }

    /// Grid columns every widget `span` is measured in, 1–12.
    #[must_use]
    pub fn grid(mut self, cols: u8) -> Self {
        self.grid = Some(Grid { cols });
        self
    }

    /// Add a widget.
    #[must_use]
    pub fn widget(mut self, widget: Widget) -> Self {
        self.widgets.get_or_insert_with(Vec::new).push(widget);
        self
    }

    /// The visible `action` command `key`, the one `POST {endpoint}/buttons/{key}` runs
    /// (D39, D54); `None` is a `404`.
    #[must_use]
    pub fn button_call(&self, key: &str) -> Option<&Command> {
        self.buttons.iter().flatten().find(|command| {
            command.key == key && command.kind == CommandKind::Action && command.gate().is_visible()
        })
    }

    /// Resolve `.can(..)` on items, commands and widgets (and inside embedded tables).
    #[must_use]
    pub fn authorize<P: Permissions + ?Sized>(mut self, permissions: &P) -> Self {
        for section in &mut self.sections {
            for item in &mut section.items {
                item.gate.authorize(permissions);
            }
        }
        if let Some(buttons) = self.buttons.take() {
            self.buttons = Some(
                buttons
                    .into_iter()
                    .map(|command| command.authorize(permissions))
                    .collect(),
            );
        }
        if let Some(widgets) = self.widgets.take() {
            self.widgets = Some(
                widgets
                    .into_iter()
                    .map(|widget| authorize_widget(widget, permissions))
                    .collect(),
            );
        }
        self
    }

    /// The page rules over what is sent.
    fn check(
        &self,
        sections: &[(&DetailSection, Vec<&DetailItem>)],
        buttons: &[&Command],
        widgets: &[&Widget],
    ) -> Result<(), InvalidDetail> {
        if !is_identifier(&self.id) {
            return Err(invalid(format!(
                "detail id `{}` is not an identifier",
                self.id.escape_debug()
            )));
        }
        check_label("detail title", &self.title)?;
        check_plain("detail description", self.description.as_ref())?;
        if !is_endpoint(&self.endpoint) {
            return Err(invalid(format!(
                "detail endpoint `{}` is not a protocol endpoint",
                self.endpoint.escape_debug()
            )));
        }
        if let Some(problem) = self.model.key.problem() {
            return Err(invalid(problem));
        }
        if let Some(instant) = &self.model.updated_at
            && !crate::form::is_instant(instant)
        {
            return Err(invalid(format!(
                "model updatedAt `{}` is not a UTC instant",
                instant.escape_debug()
            )));
        }
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for (section, items) in sections {
            if !ids.insert(section.id.as_str()) {
                return Err(invalid(format!("duplicate section id `{}`", section.id)));
            }
            section.check(items)?;
            for item in items {
                if !names.insert(item.name.as_str()) {
                    return Err(invalid(format!("duplicate item name `{}`", item.name)));
                }
            }
        }
        let mut keys = BTreeSet::new();
        for command in buttons {
            if command.scope != CommandScope::Global {
                return Err(invalid(format!(
                    "command `{}` of a detail page is `global`, not `{}`",
                    command.key, command.scope
                )));
            }
            if !keys.insert(command.key.as_str()) {
                return Err(invalid(format!("duplicate command key `{}`", command.key)));
            }
        }
        check_widgets(self.grid, widgets.iter().copied()).map_err(|error| invalid(error.0))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SectionOut<'a> {
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    columns: Option<u8>,
    items: &'a [&'a DetailItem],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DetailOut<'a> {
    #[serde(rename = "$v")]
    v: SchemaVersion,
    kind: DetailKind,
    id: &'a str,
    title: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a String>,
    endpoint: &'a str,
    model: &'a DetailModel,
    #[serde(skip_serializing_if = "Option::is_none")]
    back: Option<&'a Back>,
    #[serde(skip_serializing_if = "Option::is_none")]
    breadcrumbs: Option<&'a Vec<Breadcrumb>>,
    sections: Vec<SectionOut<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    buttons: Option<Vec<&'a Command>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    grid: Option<&'a Grid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    widgets: Option<Vec<&'a Widget>>,
}

impl Serialize for Detail {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sections = Vec::new();
        for section in &self.sections {
            let items = section.sent_items().map_err(S::Error::custom)?;
            if !items.is_empty() {
                sections.push((section, items));
            }
        }
        let buttons = match &self.buttons {
            Some(buttons) => {
                let mut sent = Vec::new();
                for command in buttons {
                    if command.gate().check().map_err(S::Error::custom)? {
                        sent.push(command);
                    }
                }
                Some(sent)
            }
            None => None,
        };
        let widgets = self
            .widgets
            .as_deref()
            .map(sent_widgets)
            .transpose()
            .map_err(S::Error::custom)?;
        self.check(
            &sections,
            buttons.as_deref().unwrap_or_default(),
            widgets.as_deref().unwrap_or_default(),
        )
        .map_err(S::Error::custom)?;
        DetailOut {
            v: self.v,
            kind: self.kind,
            id: &self.id,
            title: &self.title,
            description: self.description.as_ref(),
            endpoint: &self.endpoint,
            model: &self.model,
            back: self.back.as_ref(),
            breadcrumbs: self.breadcrumbs.as_ref(),
            sections: sections
                .iter()
                .map(|(section, items)| SectionOut {
                    id: &section.id,
                    title: section.title.as_ref(),
                    description: section.description.as_ref(),
                    columns: section.columns,
                    items,
                })
                .collect(),
            buttons,
            grid: self.grid.as_ref(),
            widgets,
        }
        .serialize(serializer)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DetailWire {
    #[serde(rename = "$v")]
    v: SchemaVersion,
    kind: DetailKind,
    id: String,
    title: String,
    #[serde(default)]
    description: Option<String>,
    endpoint: String,
    model: DetailModel,
    #[serde(default)]
    back: Option<Back>,
    #[serde(default)]
    breadcrumbs: Option<Vec<Breadcrumb>>,
    sections: Vec<DetailSection>,
    #[serde(default)]
    buttons: Option<Vec<Command>>,
    #[serde(default)]
    grid: Option<Grid>,
    #[serde(default)]
    widgets: Option<Vec<Widget>>,
}

impl<'de> Deserialize<'de> for Detail {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = DetailWire::deserialize(deserializer)?;
        let detail = Self {
            v: wire.v,
            kind: wire.kind,
            id: wire.id,
            title: wire.title,
            description: wire.description,
            endpoint: wire.endpoint,
            model: wire.model,
            back: wire.back,
            breadcrumbs: wire.breadcrumbs,
            sections: wire.sections,
            buttons: wire.buttons,
            grid: wire.grid,
            widgets: wire.widgets,
        };
        let sections: Vec<_> = detail
            .sections
            .iter()
            .map(|section| (section, section.items.iter().collect()))
            .collect();
        let buttons: Vec<&Command> = detail.buttons.iter().flatten().collect();
        let widgets: Vec<&Widget> = detail.widgets.iter().flatten().collect();
        detail
            .check(&sections, &buttons, &widgets)
            .map_err(D::Error::custom)?;
        Ok(detail)
    }
}

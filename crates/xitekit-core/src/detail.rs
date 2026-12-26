//! Detail pages (`detail.schema.json`, spec `docs/detail.md`, decisions D54 and D77).
//!
//! One record, read-only: labelled values in sections, the record's commands, and related
//! lists and figures as dashboard widgets; or, since D77, the same built from typed blocks
//! (see [`crate::DetailBlock`]) with a header status and key facts. A value is a table
//! [`Cell`], so the renderer formats it as on the list. Editing is a form (a `link` or `modal`
//! command), never inline.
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
//!     .button(Command::link("edit", "Edit", "/items/12/edit").icon("i-lucide-pencil"))
//!     .widget(Widget::lazy_table("orders", "/_xk/items/12/widgets/orders"))
//!     .authorize(&["items.view"][..]);
//! let json = serde_json::to_value(Page::detail(detail)).unwrap();
//! assert_eq!(json["schema"]["kind"], "detail");
//! assert_eq!(json["schema"]["sections"][0]["items"].as_array().unwrap().len(), 1);
//! ```

use crate::ColumnRef;
use std::collections::BTreeSet;
use std::fmt;

use serde::de::Error as _;
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::access::{Gate, Gated, Permissions, gate_builders, visible};
use crate::command::{Command, CommandKind, CommandScope};
use crate::common::{
    Back, Badge, Breadcrumb, Key, SchemaVersion, is_endpoint, is_identifier, is_name,
};
use crate::dashboard::{
    DEFAULT_GRID_COLS, Grid, Widget, authorize_widget, check_widgets, sent_widgets,
};
use crate::detail_block::{DetailBlock, MAX_DETAIL_BLOCKS, SentBlock};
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

pub(crate) fn invalid(message: impl Into<String>) -> InvalidDetail {
    InvalidDetail(message.into())
}

/// Longest `common.schema.json#/$defs/plainText`, in characters.
use crate::common::MAX_PLAIN_TEXT;

pub(crate) fn check_label(what: &str, text: &str) -> Result<(), InvalidDetail> {
    if text.is_empty() || text.chars().count() > MAX_PLAIN_TEXT {
        Err(invalid(format!("{what} is plain text, not empty")))
    } else {
        Ok(())
    }
}

pub(crate) fn check_plain(what: &str, text: Option<&String>) -> Result<(), InvalidDetail> {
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
    pub fn new(name: impl ColumnRef, label: impl Into<String>, value: Cell) -> Self {
        Self {
            name: name.into_column_name(),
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

    pub(crate) fn authorize<P: Permissions + ?Sized>(&mut self, permissions: &P) {
        self.gate.authorize(permissions);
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

    pub(crate) fn sent_items(&self) -> Result<Vec<&DetailItem>, InvalidDetail> {
        sent_items(&self.items)
    }

    pub(crate) fn check(&self, what: &str, items: &[&DetailItem]) -> Result<(), InvalidDetail> {
        if !is_identifier(&self.id) {
            return Err(invalid(format!(
                "{what} id `{}` is not an identifier",
                self.id.escape_debug()
            )));
        }
        if let Some(title) = &self.title {
            check_label(&format!("{what} `{}` title", self.id), title)?;
        }
        check_plain(&format!("{what} description"), self.description.as_ref())?;
        if let Some(columns) = self.columns
            && !(1..=4).contains(&columns)
        {
            return Err(invalid(format!(
                "{what} `{}` columns {columns} is outside 1..=4",
                self.id
            )));
        }
        if items.is_empty() {
            return Err(invalid(format!("{what} `{}` has no item", self.id)));
        }
        items.iter().try_for_each(|item| item.check(self.columns))
    }
}

/// The items the actor may see; a secret-looking name with a clear value is refused.
fn sent_items(all: &[DetailItem]) -> Result<Vec<&DetailItem>, InvalidDetail> {
    let mut sent = Vec::new();
    for item in all {
        if item
            .gate
            .check()
            .map_err(|error| invalid(error.to_string()))?
        {
            // XIT-154: a value under a secret-looking name goes out masked or empty, with no
            // other cell key (copy, tooltip, href, ...) that could carry it.
            let value = &item.value;
            if item.is_secret_name() && !value.is_masked() && *value != crate::Cell::null() {
                return Err(invalid(crate::secret::refused("detail item", &item.name)));
            }
            sent.push(item);
        }
    }
    Ok(sent)
}

/// Most `meta` items under the title.
pub const MAX_META_ITEMS: usize = 6;

/// A detail page (`kind: "detail"`, D54, D77).
///
/// Two layouts: [`section`](Self::section)s with optional [`widget`](Self::widget)s (D54), or
/// typed [`block`](Self::block)s (D77), never both. A header [`status`](Self::status) badge and
/// up to six [`meta`](Self::meta) facts show under the title in both.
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
    /// The record's status under the title (D77); gate it with
    /// [`status_can`](Self::status_can) or [`status_visible_if`](Self::status_visible_if).
    /// A badge has no masked form: over a sensitive column, also require the column's unmask
    /// ability, so an actor who sees the column masked gets no status; without an unmask
    /// ability the column is masked for everyone, so set no status (D185).
    pub status: Option<Badge>,
    status_gate: Gate,
    /// Key facts under the title (D77): at most six visible, without `span`; left out when the
    /// actor may see none.
    pub meta: Vec<DetailItem>,
    /// Sections in display order (the D54 layout).
    pub sections: Vec<DetailSection>,
    /// Blocks in display order (the D77 layout); `Some` makes it a blocks page.
    pub blocks: Option<Vec<DetailBlock>>,
    /// The record's commands: `global` links, modals and actions.
    pub buttons: Option<Vec<Command>>,
    /// Grid of `widgets` or `blocks`; without it spans count in 12 columns.
    pub grid: Option<Grid>,
    /// Related lists and figures, as dashboard widgets (the D54 layout).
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
            status: None,
            status_gate: Gate::default(),
            meta: Vec::new(),
            sections: Vec::new(),
            blocks: None,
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

    /// The record's status as a badge under the title (D77).
    #[must_use]
    /// Over a sensitive column, also gate with `status_can(unmask)`, or set no status when
    /// the column has no unmask ability: a badge has no masked form (D185).
    pub fn status(mut self, status: Badge) -> Self {
        self.status = Some(status);
        self
    }

    /// Send the status only when the actor holds `permission` (resolved by
    /// [`authorize`](Self::authorize)); otherwise it is absent. Calls add up: every permission
    /// is required, so `status_can(see).status_can(unmask)` serves a sensitive column (D185).
    #[must_use]
    pub fn status_can(mut self, permission: impl Into<String>) -> Self {
        self.status_gate.require(permission);
        self
    }

    /// Send the status only when `visible` is true; otherwise it is absent.
    #[must_use]
    pub fn status_visible_if(mut self, visible: bool) -> Self {
        self.status_gate.visible_if(visible);
        self
    }

    /// Add a key fact under the title (D77): an item without `span`, gated like any item,
    /// revealed like any item when masked. At most six may be visible.
    #[must_use]
    pub fn meta(mut self, item: DetailItem) -> Self {
        self.meta.push(item);
        self
    }

    /// Add a section (the D54 layout).
    #[must_use]
    pub fn section(mut self, section: DetailSection) -> Self {
        self.sections.push(section);
        self
    }

    /// Add a block (the D77 layout): a [`FieldsBlock`](crate::FieldsBlock), a [`Widget`] (stat, table, chart), a
    /// [`MediaBlock`](crate::MediaBlock), an [`ActivityBlock`](crate::ActivityBlock) or a
    /// [`ComponentBlock`](crate::ComponentBlock). A page with blocks has no sections and no
    /// widgets.
    #[must_use]
    pub fn block(mut self, block: impl Into<DetailBlock>) -> Self {
        self.blocks.get_or_insert_with(Vec::new).push(block.into());
        self
    }

    /// Make it a blocks page (D77) and add `blocks`; with none, the page has an empty body.
    #[must_use]
    pub fn blocks<B: Into<DetailBlock>>(mut self, blocks: impl IntoIterator<Item = B>) -> Self {
        self.blocks
            .get_or_insert_with(Vec::new)
            .extend(blocks.into_iter().map(Into::into));
        self
    }

    /// Add a command: a `global` link, modal or action. An action posts
    /// `globalButtonRequest` to `{endpoint}/buttons/{key}` (D39, D40, D54).
    #[must_use]
    pub fn button(mut self, command: Command) -> Self {
        self.buttons.get_or_insert_with(Vec::new).push(command);
        self
    }

    /// Grid columns every widget or block `span` is measured in, 1–12.
    #[must_use]
    pub fn grid(mut self, cols: u8) -> Self {
        self.grid = Some(Grid { cols });
        self
    }

    /// Add a widget (the D54 layout).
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

    /// The item `name` when the actor may ask to reveal it: a masked item that is sent, in
    /// `meta`, a section or a visible `fields` block. Any other name has no reveal target
    /// (`404`). Call it on the page as authorized; the reveal right itself is still the
    /// handler's check (`403`).
    #[must_use]
    pub fn revealable_item(&self, name: &str) -> Option<&DetailItem> {
        let sections = self.sections.iter().map(|section| (true, section));
        let blocks = self
            .blocks
            .iter()
            .flatten()
            .filter_map(|block| match block {
                DetailBlock::Fields(block) => Some((block.is_visible(), block.section())),
                _ => None,
            });
        let in_body = sections
            .chain(blocks)
            .flat_map(|(visible, section)| section.items.iter().filter(move |_| visible));
        self.meta
            .iter()
            .chain(in_body)
            .find(|item| item.name == name && item.gate.is_visible() && item.value.is_masked())
    }

    /// Resolve `.can(..)` on items, meta, blocks, commands and widgets (and inside embedded
    /// tables).
    #[must_use]
    pub fn authorize<P: Permissions + ?Sized>(mut self, permissions: &P) -> Self {
        self.status_gate.authorize(permissions);
        for item in self.meta.iter_mut().chain(
            self.sections
                .iter_mut()
                .flat_map(|section| &mut section.items),
        ) {
            item.gate.authorize(permissions);
        }
        if let Some(blocks) = self.blocks.take() {
            self.blocks = Some(
                blocks
                    .into_iter()
                    .map(|block| block.authorize(permissions))
                    .collect(),
            );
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
    fn check(&self, sent: &Sent<'_>) -> Result<(), InvalidDetail> {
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
        if let Some(blocks) = &sent.blocks {
            if !sent.sections.is_empty() || sent.widgets.is_some() {
                return Err(invalid(
                    "a detail page has `blocks` or `sections` with `widgets`, never both (D77)",
                ));
            }
            if blocks.len() > MAX_DETAIL_BLOCKS {
                return Err(invalid(format!(
                    "a detail page has at most {MAX_DETAIL_BLOCKS} blocks, not {}",
                    blocks.len()
                )));
            }
        }

        let mut names = BTreeSet::new();
        let mut name = |item: &DetailItem| {
            if names.insert(item.name.clone()) {
                Ok(())
            } else {
                Err(invalid(format!("duplicate item name `{}`", item.name)))
            }
        };
        if let Some(meta) = &sent.meta {
            if meta.is_empty() || meta.len() > MAX_META_ITEMS {
                return Err(invalid(format!(
                    "`meta` has {} visible items, not 1 to {MAX_META_ITEMS}",
                    meta.len()
                )));
            }
            for item in meta {
                if item.span.is_some() {
                    return Err(invalid(format!("meta item `{}` has a `span`", item.name)));
                }
                item.check(None)?;
                name(item)?;
            }
        }

        let mut ids = BTreeSet::new();
        for (section, items) in &sent.sections {
            if !ids.insert(section.id.as_str()) {
                return Err(invalid(format!("duplicate section id `{}`", section.id)));
            }
            section.check("section", items)?;
            items.iter().try_for_each(|item| name(item))?;
        }

        let cols = sent.grid_cols();
        let mut block_ids = BTreeSet::new();
        for block in sent.blocks.iter().flatten() {
            block.check()?;
            if !block_ids.insert(block.id()) {
                return Err(invalid(format!("duplicate block id `{}`", block.id())));
            }
            if let Some(span) = block.span()
                && (span == 0 || span > cols)
            {
                return Err(invalid(format!(
                    "block `{}` span {span} exceeds grid cols {cols}",
                    block.id()
                )));
            }
            if let SentBlock::Fields(_, items) = block {
                items.iter().try_for_each(|item| name(item))?;
            }
        }

        // Every button, sent or not, checks itself (D95), so a builder mistake fails for every
        // actor, not only for the ones who pass its gate.
        if let Some(problem) = self.buttons.iter().flatten().find_map(Command::problem) {
            return Err(invalid(problem));
        }
        let mut keys = BTreeSet::new();
        for command in &sent.buttons {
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
        // Widget blocks follow the widget rules too: unique embedded table ids, the grid.
        let block_widgets = sent
            .blocks
            .iter()
            .flatten()
            .filter_map(|block| match block {
                SentBlock::Widget(widget) => Some(*widget),
                _ => None,
            });
        let widgets = sent.widgets.iter().flatten().copied();
        check_widgets(self.grid, widgets.chain(block_widgets)).map_err(|error| invalid(error.0))
    }
}

/// What a page sends to the actor, or holds as read.
struct Sent<'a> {
    grid: Option<Grid>,
    meta: Option<Vec<&'a DetailItem>>,
    sections: Vec<(&'a DetailSection, Vec<&'a DetailItem>)>,
    blocks: Option<Vec<SentBlock<'a>>>,
    buttons: Vec<&'a Command>,
    widgets: Option<Vec<&'a Widget>>,
}

impl Sent<'_> {
    fn grid_cols(&self) -> u8 {
        self.grid.map_or(DEFAULT_GRID_COLS, |grid| grid.cols)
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
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<&'a Badge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    meta: Option<&'a [&'a DetailItem]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sections: Option<Vec<SectionOut<'a>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    blocks: Option<&'a [SentBlock<'a>]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    buttons: Option<Vec<&'a Command>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    grid: Option<&'a Grid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    widgets: Option<&'a [&'a Widget]>,
}

impl Serialize for Detail {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let meta = sent_items(&self.meta).map_err(S::Error::custom)?;
        let mut sections = Vec::new();
        for section in &self.sections {
            let items = section.sent_items().map_err(S::Error::custom)?;
            if !items.is_empty() {
                sections.push((section, items));
            }
        }
        let blocks = match &self.blocks {
            Some(blocks) => {
                let mut sent = Vec::new();
                for block in blocks {
                    if let Some(block) = block.sent().map_err(S::Error::custom)? {
                        sent.push(block);
                    }
                }
                Some(sent)
            }
            None => None,
        };
        // XIT-154: secret-looking prop keys are refused when sent, not when read.
        for block in blocks.iter().flatten() {
            if let SentBlock::Component(component) = block
                && let Some(key) = component.secret_key()
            {
                return Err(S::Error::custom(crate::secret::refused(
                    "component block prop",
                    &key,
                )));
            }
        }
        let status = match &self.status {
            Some(status) if self.status_gate.check().map_err(S::Error::custom)? => Some(status),
            _ => None,
        };
        let mut buttons = None;
        if let Some(all) = &self.buttons {
            let mut sent = Vec::new();
            for command in all {
                if command.gate().check().map_err(S::Error::custom)? {
                    sent.push(command);
                }
            }
            buttons = Some(sent);
        }
        let widgets = self
            .widgets
            .as_deref()
            .map(sent_widgets)
            .transpose()
            .map_err(S::Error::custom)?;
        let sent = Sent {
            grid: self.grid,
            meta: (!meta.is_empty()).then_some(meta),
            sections,
            blocks,
            buttons: buttons.clone().unwrap_or_default(),
            widgets,
        };
        self.check(&sent).map_err(S::Error::custom)?;
        let sections = sent.blocks.is_none().then(|| {
            sent.sections
                .iter()
                .map(|(section, items)| SectionOut {
                    id: &section.id,
                    title: section.title.as_ref(),
                    description: section.description.as_ref(),
                    columns: section.columns,
                    items,
                })
                .collect()
        });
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
            status,
            meta: sent.meta.as_deref(),
            sections,
            blocks: sent.blocks.as_deref(),
            buttons,
            grid: self.grid.as_ref(),
            widgets: sent.widgets.as_deref(),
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
    #[serde(default)]
    status: Option<Badge>,
    #[serde(default)]
    meta: Option<Vec<DetailItem>>,
    #[serde(default)]
    sections: Option<Vec<DetailSection>>,
    #[serde(default)]
    blocks: Option<Vec<DetailBlock>>,
    #[serde(default)]
    buttons: Option<Vec<Command>>,
    #[serde(default)]
    grid: Option<Grid>,
    #[serde(default)]
    widgets: Option<Vec<Widget>>,
}

impl<'de> Deserialize<'de> for Detail {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // No detail key is nullable: the layout is decided by which keys are present.
        let map = serde_json::Map::deserialize(deserializer)?;
        if let Some((key, _)) = map.iter().find(|(_, value)| value.is_null()) {
            return Err(D::Error::custom(format!(
                "detail key `{key}` may not be null"
            )));
        }
        let wire =
            DetailWire::deserialize(serde_json::Value::Object(map)).map_err(D::Error::custom)?;
        let sections = match (&wire.blocks, wire.sections) {
            (Some(_), Some(_)) => {
                return Err(D::Error::custom(
                    "a detail page has `blocks` or `sections`, never both (D77)",
                ));
            }
            (None, None) => return Err(D::Error::missing_field("sections")),
            (_, sections) => sections.unwrap_or_default(),
        };
        if wire.blocks.is_some() && wire.widgets.is_some() {
            return Err(D::Error::custom(
                "a detail page has `blocks` or `widgets`, never both (D77)",
            ));
        }
        let meta_sent = wire.meta.is_some();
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
            status: wire.status,
            status_gate: Gate::default(),
            meta: wire.meta.unwrap_or_default(),
            sections,
            blocks: wire.blocks,
            buttons: wire.buttons,
            grid: wire.grid,
            widgets: wire.widgets,
        };
        let sent = Sent {
            grid: detail.grid,
            meta: meta_sent.then(|| detail.meta.iter().collect()),
            sections: detail
                .sections
                .iter()
                .map(|section| (section, section.items.iter().collect()))
                .collect(),
            blocks: detail
                .blocks
                .as_ref()
                .map(|blocks| blocks.iter().map(DetailBlock::as_read).collect()),
            buttons: detail.buttons.iter().flatten().collect(),
            widgets: detail
                .widgets
                .as_ref()
                .map(|widgets| widgets.iter().collect()),
        };
        detail.check(&sent).map_err(D::Error::custom)?;
        Ok(detail)
    }
}

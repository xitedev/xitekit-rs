//! Detail page blocks (D77): typed, reusable blocks a record page is built from instead of
//! sections plus widgets.
//!
//! A [`DetailBlock`] is a [`FieldsBlock`] (a section as a block), a dashboard [`Widget`] (a
//! stat, a table with its own filters, or a chart, unchanged), a [`MediaBlock`], an
//! [`ActivityBlock`] or a [`ComponentBlock`]. Every block gates with `.can(..)` /
//! `.visible_if(..)` like every other entry: a block the actor may not see is absent, and a
//! block with nothing left to show (no visible item, no file, no visible entry, an embedded
//! chart without data) is left out, with no placeholder.
//!
//! ```
//! use xitekit_core::{
//!     ActivityBlock, ActivityEntry, Badge, Cell, Detail, DetailItem, FieldsBlock, Page, Widget,
//! };
//!
//! let detail = Detail::new("admin.items.show", "Alpha Widget", "/_xk/items/12", 12)
//!     .status(Badge::new("Active").color("success"))
//!     .meta(DetailItem::new("sku", "SKU", Cell::new("AW-0012")))
//!     .block(
//!         FieldsBlock::new("main")
//!             .title("Item")
//!             .columns(2)
//!             .span(8)
//!             .item(DetailItem::new("name", "Name", Cell::new("Alpha Widget")))
//!             .item(DetailItem::new("cost", "Cost", Cell::new("12.50")).can("items.cost")),
//!     )
//!     .block(Widget::stat("orders", "Orders", 7).span(4))
//!     .block(
//!         ActivityBlock::new("history")
//!             .title("History")
//!             .entry(ActivityEntry::new("2026-12-01T09:00:00Z", "Status changed").actor("Dana"))
//!             .can("items.history"),
//!     )
//!     .authorize(&["items.view"][..]);
//! let json = serde_json::to_value(Page::detail(detail)).unwrap();
//! let blocks = json["schema"]["blocks"].as_array().unwrap();
//! assert_eq!(blocks.len(), 2, "the history block is absent");
//! assert_eq!(blocks[0]["items"].as_array().unwrap().len(), 1, "the cost is absent");
//! assert!(json["schema"].get("sections").is_none());
//! ```

use std::collections::BTreeSet;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

use crate::access::{Gate, Gated, Permissions, UnresolvedPermission, gate_builders};
use crate::changes::{ChangesBlock, ChangesOut, ChangesWire};
use crate::common::{LocalHref, Media, is_color_token, is_component_name, is_icon, is_identifier};
use crate::dashboard::{Widget, WidgetKind, authorize_widget};
use crate::detail::{DetailItem, DetailSection, InvalidDetail, check_label, check_plain, invalid};
use crate::flow::{FlowBlock, FlowWire, SentFlow};
use crate::upload::is_upload_mime;

/// Most entries an activity block sends; later visible entries are dropped (link the full
/// history with [`ActivityBlock::href`]).
pub const MAX_ACTIVITY_ENTRIES: usize = 100;

/// Most files in a media block.
pub const MAX_MEDIA_ITEMS: usize = 100;

/// Most blocks on a detail page.
pub const MAX_DETAIL_BLOCKS: usize = 100;

/// One block of a detail page (D77).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum DetailBlock {
    /// `fields`: labelled values, a section as a block.
    Fields(FieldsBlock),
    /// `stat`, `table` or `chart`: a dashboard widget, unchanged.
    Widget(Widget),
    /// `media`: files and images.
    Media(MediaBlock),
    /// `activity`: a timeline.
    Activity(ActivityBlock),
    /// `component`: an application block registered in the renderer.
    Component(ComponentBlock),
    /// `flow`: a graph of steps (D228).
    Flow(FlowBlock),
    /// `changes`: the fields one change-log entry changed (D249).
    Changes(ChangesBlock),
}

impl From<ChangesBlock> for DetailBlock {
    fn from(block: ChangesBlock) -> Self {
        Self::Changes(block)
    }
}

impl From<FlowBlock> for DetailBlock {
    fn from(block: FlowBlock) -> Self {
        Self::Flow(block)
    }
}

impl From<FieldsBlock> for DetailBlock {
    fn from(block: FieldsBlock) -> Self {
        Self::Fields(block)
    }
}

impl From<Widget> for DetailBlock {
    fn from(widget: Widget) -> Self {
        Self::Widget(widget)
    }
}

impl From<MediaBlock> for DetailBlock {
    fn from(block: MediaBlock) -> Self {
        Self::Media(block)
    }
}

impl From<ActivityBlock> for DetailBlock {
    fn from(block: ActivityBlock) -> Self {
        Self::Activity(block)
    }
}

impl From<ComponentBlock> for DetailBlock {
    fn from(block: ComponentBlock) -> Self {
        Self::Component(block)
    }
}

impl DetailBlock {
    /// The block id.
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::Fields(block) => &block.section.id,
            Self::Widget(widget) => &widget.id,
            Self::Media(block) => &block.id,
            Self::Activity(block) => &block.id,
            Self::Component(block) => &block.id,
            Self::Flow(block) => &block.id,
            Self::Changes(block) => &block.id,
        }
    }

    /// Grid columns the block covers.
    #[must_use]
    pub fn span(&self) -> Option<u8> {
        match self {
            Self::Fields(block) => block.span,
            Self::Widget(widget) => widget.span,
            Self::Media(block) => block.span,
            Self::Activity(block) => block.span,
            Self::Component(block) => block.span,
            Self::Flow(block) => block.span,
            Self::Changes(block) => block.span,
        }
    }

    fn gate(&self) -> &Gate {
        match self {
            Self::Fields(block) => &block.gate,
            Self::Widget(widget) => widget.gate(),
            Self::Media(block) => &block.gate,
            Self::Activity(block) => &block.gate,
            Self::Component(block) => &block.gate,
            Self::Flow(block) => &block.gate,
            Self::Changes(block) => &block.gate,
        }
    }

    pub(crate) fn authorize<P: Permissions + ?Sized>(self, permissions: &P) -> Self {
        match self {
            Self::Fields(mut block) => {
                block.gate.authorize(permissions);
                for item in &mut block.section.items {
                    item.authorize(permissions);
                }
                Self::Fields(block)
            }
            Self::Widget(widget) => Self::Widget(authorize_widget(widget, permissions)),
            Self::Media(mut block) => {
                block.gate.authorize(permissions);
                Self::Media(block)
            }
            Self::Activity(mut block) => {
                block.gate.authorize(permissions);
                for entry in &mut block.items {
                    entry.gate.authorize(permissions);
                }
                Self::Activity(block)
            }
            Self::Component(mut block) => {
                block.gate.authorize(permissions);
                Self::Component(block)
            }
            Self::Flow(mut block) => {
                block.authorize(permissions);
                Self::Flow(block)
            }
            Self::Changes(mut block) => {
                block.gate.authorize(permissions);
                Self::Changes(block)
            }
        }
    }

    /// What goes out for the actor: `None` when the block is hidden or has nothing to show.
    pub(crate) fn sent(&self) -> Result<Option<SentBlock<'_>>, InvalidDetail> {
        // Hidden or not: a page that holds one is broken for every actor (D119 item 5).
        if let Self::Widget(widget) = self
            && matches!(widget.kind, WidgetKind::List(_) | WidgetKind::Progress(_))
        {
            return Err(invalid(format!(
                "block `{}`: list and progress widgets go in a detail page's `widgets`, \
                 not its `blocks` (D119)",
                widget.id
            )));
        }
        if !self
            .gate()
            .check()
            .map_err(|error| invalid(error.to_string()))?
        {
            return Ok(None);
        }
        Ok(match self {
            Self::Fields(block) => {
                let items = block.section.sent_items()?;
                (!items.is_empty()).then_some(SentBlock::Fields(block, items))
            }
            Self::Widget(widget) => {
                widget.check().map_err(|error| invalid(error.0))?;
                let empty_chart = matches!(
                    &widget.kind,
                    WidgetKind::Chart(chart) if matches!(
                        &chart.source,
                        crate::chart::ChartSource::Embedded(data) if data.is_empty(chart.chart)
                    )
                );
                (!empty_chart).then_some(SentBlock::Widget(widget))
            }
            Self::Media(block) => (!block.items.is_empty()).then_some(SentBlock::Media(block)),
            Self::Activity(block) => {
                let mut entries = Vec::new();
                for entry in &block.items {
                    if entry
                        .gate
                        .check()
                        .map_err(|error| invalid(error.to_string()))?
                    {
                        entry.check(&format!("activity block `{}`", block.id))?;
                        entries.push(entry);
                    }
                }
                if block.more.is_none() {
                    entries.truncate(MAX_ACTIVITY_ENTRIES);
                }
                (!entries.is_empty()).then_some(SentBlock::Activity(block, entries))
            }
            Self::Component(block) => Some(SentBlock::Component(block)),
            Self::Flow(block) => block.sent()?.map(SentBlock::Flow),
            Self::Changes(block) => Some(SentBlock::Changes(block)),
        })
    }

    /// Everything, as read: the shape a received page is checked in.
    pub(crate) fn as_read(&self) -> SentBlock<'_> {
        match self {
            Self::Fields(block) => SentBlock::Fields(block, block.section.items.iter().collect()),
            Self::Widget(widget) => SentBlock::Widget(widget),
            Self::Media(block) => SentBlock::Media(block),
            Self::Activity(block) => SentBlock::Activity(block, block.items.iter().collect()),
            Self::Component(block) => SentBlock::Component(block),
            Self::Flow(block) => SentBlock::Flow(block.as_read()),
            Self::Changes(block) => SentBlock::Changes(block),
        }
    }
}

/// A block as it goes out, with its visible items or entries.
#[derive(Debug)]
pub(crate) enum SentBlock<'a> {
    Fields(&'a FieldsBlock, Vec<&'a DetailItem>),
    Widget(&'a Widget),
    Media(&'a MediaBlock),
    Activity(&'a ActivityBlock, Vec<&'a ActivityEntry>),
    Component(&'a ComponentBlock),
    Flow(SentFlow<'a>),
    Changes(&'a ChangesBlock),
}

impl SentBlock<'_> {
    pub(crate) fn id(&self) -> &str {
        match self {
            Self::Fields(block, _) => &block.section.id,
            Self::Widget(widget) => &widget.id,
            Self::Media(block) => &block.id,
            Self::Activity(block, _) => &block.id,
            Self::Component(block) => &block.id,
            Self::Flow(flow) => &flow.block.id,
            Self::Changes(block) => &block.id,
        }
    }

    pub(crate) fn span(&self) -> Option<u8> {
        match self {
            Self::Fields(block, _) => block.span,
            Self::Widget(widget) => widget.span,
            Self::Media(block) => block.span,
            Self::Activity(block, _) => block.span,
            Self::Component(block) => block.span,
            Self::Flow(flow) => flow.block.span,
            Self::Changes(block) => block.span,
        }
    }

    /// The block's own rules; page rules (unique ids and names, spans within the grid) are the
    /// page's.
    pub(crate) fn check(&self) -> Result<(), InvalidDetail> {
        match self {
            Self::Fields(block, items) => block.section.check("fields block", items),
            // The widget checks itself when it serializes and is read.
            Self::Widget(_) => Ok(()),
            Self::Media(block) => block.check(),
            Self::Activity(block, entries) => block.check(entries),
            Self::Component(block) => block.check(),
            Self::Flow(flow) => flow.check(),
            Self::Changes(block) => block.check(),
        }
    }
}

impl Serialize for SentBlock<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Fields(block, items) => FieldsOut {
                block_type: "fields",
                id: &block.section.id,
                title: block.section.title.as_ref(),
                description: block.section.description.as_ref(),
                span: block.span,
                columns: block.section.columns,
                items,
            }
            .serialize(serializer),
            Self::Widget(widget) => widget.serialize(serializer),
            Self::Media(block) => MediaOut {
                block_type: "media",
                id: &block.id,
                title: block.title.as_ref(),
                description: block.description.as_ref(),
                span: block.span,
                items: &block.items,
            }
            .serialize(serializer),
            Self::Activity(block, entries) => ActivityOut {
                block_type: "activity",
                id: &block.id,
                title: block.title.as_ref(),
                description: block.description.as_ref(),
                span: block.span,
                items: entries,
                href: block.href.as_ref(),
                url: block.more.as_ref().map(|more| more.url.as_str()),
                cursor: block.more.as_ref().map(|more| more.cursor.as_str()),
            }
            .serialize(serializer),
            Self::Component(block) => ComponentOut {
                block_type: "component",
                id: &block.id,
                title: block.title.as_ref(),
                description: block.description.as_ref(),
                span: block.span,
                component: &block.component,
                props: block.props.as_ref(),
            }
            .serialize(serializer),
            Self::Flow(flow) => flow.serialize(serializer),
            Self::Changes(block) => ChangesOut::of(block).serialize(serializer),
        }
    }
}

fn check_span(id: &str, span: Option<u8>) -> Result<(), InvalidDetail> {
    match span {
        Some(span) if !(1..=12).contains(&span) => Err(invalid(format!(
            "block `{id}` span {span} is outside 1..=12"
        ))),
        _ => Ok(()),
    }
}

fn check_head(
    what: &str,
    id: &str,
    title: Option<&String>,
    description: Option<&String>,
) -> Result<(), InvalidDetail> {
    if !is_identifier(id) {
        return Err(invalid(format!(
            "{what} id `{}` is not an identifier",
            id.escape_debug()
        )));
    }
    if let Some(title) = title {
        check_label(&format!("{what} `{id}` title"), title)?;
    }
    check_plain(&format!("{what} `{id}` description"), description)
}

/// A prop key that looks like a secret ([`crate::looks_secret`]) or names a handle, a cookie
/// or a signature, which [`crate::looks_secret`] leaves to other checks.
fn is_secret_prop(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    crate::looks_secret(key)
        || ["handle", "cookie", "signature"]
            .iter()
            .any(|word| lower.contains(word))
}

/// `fields`: labelled values, a section as a block. Item names are unique across the page
/// (the reveal `column`); a block left without a visible item is left out.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct FieldsBlock {
    section: DetailSection,
    /// Grid columns the block covers.
    pub span: Option<u8>,
    gate: Gate,
}

gate_builders!(FieldsBlock);

impl FieldsBlock {
    /// An empty fields block `id`.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            section: DetailSection::new(id),
            span: None,
            gate: Gate::default(),
        }
    }

    /// Title (not empty).
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.section = self.section.title(title);
        self
    }

    /// Description.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.section = self.section.description(description);
        self
    }

    /// Label/value columns on wide screens, 1–4.
    #[must_use]
    pub fn columns(mut self, columns: u8) -> Self {
        self.section = self.section.columns(columns);
        self
    }

    /// Grid columns the block covers (at most `grid.cols`); the full row without it.
    #[must_use]
    pub fn span(mut self, span: u8) -> Self {
        self.span = Some(span);
        self
    }

    /// Add a value.
    #[must_use]
    pub fn item(mut self, item: DetailItem) -> Self {
        self.section = self.section.item(item);
        self
    }

    /// Its values, as built (hidden ones included).
    #[must_use]
    pub fn items(&self) -> &[DetailItem] {
        &self.section.items
    }

    pub(crate) fn section(&self) -> &DetailSection {
        &self.section
    }
}

/// `media`: the record's files and images, 1 to 100. Only raster images show inline; other
/// files are download links. URLs must be served by an endpoint that checks the session and
/// scope on every request, or signed (spec `docs/security.md`); never a guessable public path
/// to a private file.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct MediaBlock {
    /// Identifier, unique among the page's blocks.
    pub id: String,
    /// Title (not empty).
    pub title: Option<String>,
    /// Description.
    pub description: Option<String>,
    /// Grid columns the block covers.
    pub span: Option<u8>,
    /// Files; a block without one is left out.
    pub items: Vec<Media>,
    gate: Gate,
}

gate_builders!(MediaBlock);

impl MediaBlock {
    /// An empty media block `id`.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: None,
            description: None,
            span: None,
            items: Vec::new(),
            gate: Gate::default(),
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

    /// Grid columns the block covers (at most `grid.cols`); the full row without it.
    #[must_use]
    pub fn span(mut self, span: u8) -> Self {
        self.span = Some(span);
        self
    }

    /// Add a file.
    #[must_use]
    pub fn item(mut self, media: Media) -> Self {
        self.items.push(media);
        self
    }

    /// Add files.
    #[must_use]
    pub fn items(mut self, media: impl IntoIterator<Item = Media>) -> Self {
        self.items.extend(media);
        self
    }

    fn check(&self) -> Result<(), InvalidDetail> {
        check_head(
            "media block",
            &self.id,
            self.title.as_ref(),
            self.description.as_ref(),
        )?;
        if self.items.is_empty() || self.items.len() > MAX_MEDIA_ITEMS {
            return Err(invalid(format!(
                "media block `{}` has {} files, not 1 to {MAX_MEDIA_ITEMS}",
                self.id,
                self.items.len()
            )));
        }
        let mut ids = BTreeSet::new();
        for media in &self.items {
            check_plain(
                &format!("media block `{}` file name", self.id),
                media.name.as_ref(),
            )?;
            if let Some(mime) = media.mime.as_deref().filter(|mime| !is_upload_mime(mime)) {
                return Err(invalid(format!(
                    "media block `{}`: `{}` is not a MIME type",
                    self.id,
                    mime.escape_debug()
                )));
            }
            if !ids.insert(&media.id) {
                return Err(invalid(format!(
                    "media block `{}`: duplicate media id {}",
                    self.id,
                    serde_json::to_string(&media.id).unwrap_or_default()
                )));
            }
        }
        Ok(())
    }
}

/// One timeline entry: when, what, optionally who. Plain text only. An entry about something
/// the actor may not see must be gated (`.can(..)` / `.visible_if(..)`), and its `text` and
/// `actor` never carry a value hidden from or masked for the actor, old or new: name the field
/// only ("Changed the cost"). `actor` is display text, never an id or an email the actor may
/// not see.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct ActivityEntry {
    /// UTC instant `YYYY-MM-DDTHH:MM:SSZ`.
    pub at: String,
    /// What happened (plain text, not empty).
    pub text: String,
    /// Who did it (display text, not empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    /// Icon token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Color token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip)]
    gate: Gate,
}

gate_builders!(ActivityEntry);

impl ActivityEntry {
    /// `text` at the UTC instant `at` (`YYYY-MM-DDTHH:MM:SSZ`).
    pub fn new(at: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            at: at.into(),
            text: text.into(),
            actor: None,
            icon: None,
            color: None,
            gate: Gate::default(),
        }
    }

    /// Who did it, as display text.
    #[must_use]
    pub fn actor(mut self, actor: impl Into<String>) -> Self {
        self.actor = Some(actor.into());
        self
    }

    /// Icon token (`i-heroicons-pencil`).
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Color token (`primary`, `success`, ...).
    #[must_use]
    pub fn color(mut self, color: impl Into<String>) -> Self {
        self.color = Some(color.into());
        self
    }

    /// Resolve the entry's `.can(..)` permissions for the actor. Entries of an
    /// [`ActivityPage`] are not authorized by a page: resolve them before they are paged.
    #[must_use]
    pub fn authorize<P: Permissions + ?Sized>(mut self, permissions: &P) -> Self {
        self.gate.authorize(permissions);
        self
    }

    /// Whether the entry is sent: `Ok(false)` when hidden, an error while a `.can(..)`
    /// permission is unresolved.
    ///
    /// # Errors
    ///
    /// [`UnresolvedPermission`] for a `.can(..)` not yet resolved with
    /// [`authorize`](Self::authorize).
    pub fn is_sent(&self) -> Result<bool, UnresolvedPermission> {
        self.gate.check()
    }

    fn check(&self, block: &str) -> Result<(), InvalidDetail> {
        if !crate::form::is_instant(&self.at) {
            return Err(invalid(format!(
                "{block}: `{}` is not a UTC instant",
                self.at.escape_debug()
            )));
        }
        check_label(&format!("{block} entry text"), &self.text)?;
        if let Some(actor) = &self.actor {
            check_label(&format!("{block} entry actor"), actor)?;
        }
        if let Some(icon) = self.icon.as_deref().filter(|icon| !is_icon(icon)) {
            return Err(invalid(format!(
                "{block}: icon `{}` is not an icon token",
                icon.escape_debug()
            )));
        }
        if let Some(color) = self.color.as_deref().filter(|color| !is_color_token(color)) {
            return Err(invalid(format!(
                "{block}: color `{}` is not a color token",
                color.escape_debug()
            )));
        }
        Ok(())
    }
}

/// `activity`: a timeline of the record, newest first in the order given. Hidden entries are
/// absent, at most [`MAX_ACTIVITY_ENTRIES`] visible ones go out, and a block left without one is
/// left out. Link the full history with [`href`](Self::href); older entries load in place
/// ("load more", D99) once the block carries [`older`](Self::older), which the adapter's
/// activity paging sets with a sealed cursor.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ActivityBlock {
    /// Identifier, unique among the page's blocks.
    pub id: String,
    /// Title (not empty).
    pub title: Option<String>,
    /// Description.
    pub description: Option<String>,
    /// Grid columns the block covers.
    pub span: Option<u8>,
    /// Entries, newest first.
    pub items: Vec<ActivityEntry>,
    /// "Show all": a page of the app with the full history.
    pub href: Option<LocalHref>,
    /// Where older entries load from (D99).
    pub more: Option<ActivityMore>,
    gate: Gate,
}

/// The "load more" endpoint of an [`ActivityBlock`] (D99): `GET {url}?cursor=` answers an
/// [`ActivityPage`] of older entries.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ActivityMore {
    /// A path under `/_xk/` without query (`widgetUrl`).
    pub url: String,
    /// The opaque position after the last embedded entry (`[A-Za-z0-9._~-]{1,512}`), bound by
    /// the server to the actor, the login session, the record and the block.
    pub cursor: String,
}

/// Whether `cursor` is an activity cursor (`[A-Za-z0-9._~-]{1,512}`, D99).
#[must_use]
pub fn is_activity_cursor(cursor: &str) -> bool {
    crate::is_palette_cursor(cursor)
}

/// The `cursor` of the query of `GET {url}?cursor=` (D99), decoded: the first one, `None`
/// without one or when it is not an activity cursor.
#[must_use]
pub fn activity_cursor(query: &str) -> Option<String> {
    crate::query::split_query(query)
        .take(crate::query::MAX_QUERY_PAIRS)
        .find(|(name, _)| name == "cursor")
        .map(|(_, value)| value)
        .filter(|cursor| is_activity_cursor(cursor))
}

fn check_more(block: &str, more: &ActivityMore) -> Result<(), InvalidDetail> {
    crate::dashboard::check_widget_url(&more.url)
        .map_err(|error| invalid(format!("activity block `{block}`: {}", error.0)))?;
    if !is_activity_cursor(&more.cursor) {
        return Err(invalid(format!(
            "activity block `{block}`: the cursor is not 1 to 512 characters of [A-Za-z0-9._~-]"
        )));
    }
    Ok(())
}

gate_builders!(ActivityBlock);

impl ActivityBlock {
    /// An empty activity block `id`.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: None,
            description: None,
            span: None,
            items: Vec::new(),
            href: None,
            more: None,
            gate: Gate::default(),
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

    /// Grid columns the block covers (at most `grid.cols`); the full row without it.
    #[must_use]
    pub fn span(mut self, span: u8) -> Self {
        self.span = Some(span);
        self
    }

    /// Add an entry; add them newest first.
    #[must_use]
    pub fn entry(mut self, entry: ActivityEntry) -> Self {
        self.items.push(entry);
        self
    }

    /// Add entries, newest first.
    #[must_use]
    pub fn entries(mut self, entries: impl IntoIterator<Item = ActivityEntry>) -> Self {
        self.items.extend(entries);
        self
    }

    /// The full history page, a same-origin link.
    #[must_use]
    pub fn href(mut self, href: impl Into<String>) -> Self {
        self.href = Some(LocalHref::new(href));
        self
    }

    /// Older entries load from `url` (a path under `/_xk/`, D99) after `cursor`, the position
    /// after the last entry of this block. `cursor` must be sealed and bound to the actor, the
    /// login session, the record and the block: take both from the adapter's activity paging
    /// rather than setting them by hand.
    #[must_use]
    pub fn older(mut self, url: impl Into<String>, cursor: impl Into<String>) -> Self {
        self.more = Some(ActivityMore {
            url: url.into(),
            cursor: cursor.into(),
        });
        self
    }

    fn check(&self, entries: &[&ActivityEntry]) -> Result<(), InvalidDetail> {
        check_head(
            "activity block",
            &self.id,
            self.title.as_ref(),
            self.description.as_ref(),
        )?;
        if let Some(more) = &self.more {
            check_more(&self.id, more)?;
        }
        if entries.is_empty() || entries.len() > MAX_ACTIVITY_ENTRIES {
            return Err(invalid(format!(
                "activity block `{}` has {} entries, not 1 to {MAX_ACTIVITY_ENTRIES}",
                self.id,
                entries.len()
            )));
        }
        let context = format!("activity block `{}`", self.id);
        entries.iter().try_for_each(|entry| entry.check(&context))
    }
}

/// `component`: an application block registered in the renderer (`registerBlock`) with JSON
/// props. Props are data for the actor: nothing hidden from or masked for them, no secret,
/// handle or token. A prop key that looks like a secret ([`crate::looks_secret`]) at any depth
/// fails the render unless named in [`not_secret`](Self::not_secret); numbers must be safe
/// integers, fractions decimal strings (D68).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ComponentBlock {
    /// Identifier, unique among the page's blocks.
    pub id: String,
    /// Title (not empty).
    pub title: Option<String>,
    /// Description.
    pub description: Option<String>,
    /// Grid columns the block covers.
    pub span: Option<u8>,
    /// Registered component name (`^[A-Z][A-Za-z0-9]*$`).
    pub component: String,
    /// JSON props.
    pub props: Option<serde_json::Map<String, serde_json::Value>>,
    not_secret: BTreeSet<String>,
    gate: Gate,
}

gate_builders!(ComponentBlock);

impl ComponentBlock {
    /// The registered component `component` as block `id`, without props.
    pub fn new(id: impl Into<String>, component: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: None,
            description: None,
            span: None,
            component: component.into(),
            props: None,
            not_secret: BTreeSet::new(),
            gate: Gate::default(),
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

    /// Grid columns the block covers (at most `grid.cols`); the full row without it.
    #[must_use]
    pub fn span(mut self, span: u8) -> Self {
        self.span = Some(span);
        self
    }

    /// JSON props, already filtered for the actor.
    #[must_use]
    pub fn props(mut self, props: serde_json::Map<String, serde_json::Value>) -> Self {
        self.props = Some(props);
        self
    }

    /// The prop at `path` only looks like a secret (such as `token_count`, or
    /// `usage.token_count` inside an object; array items are not part of the path): send it.
    /// Only that path is cleared, never the same key elsewhere in the props.
    #[must_use]
    pub fn not_secret(mut self, path: impl Into<String>) -> Self {
        self.not_secret.insert(path.into());
        self
    }

    /// The path of a prop key that looks like a secret or a handle and is not cleared
    /// (XIT-154; D77: props carry no secret, handle or token).
    pub(crate) fn secret_key(&self) -> Option<String> {
        fn find(
            map: &serde_json::Map<String, serde_json::Value>,
            prefix: &str,
            cleared: &BTreeSet<String>,
        ) -> Option<String> {
            map.iter().find_map(|(key, value)| {
                let path = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                if is_secret_prop(key) && !cleared.contains(&path) {
                    return Some(path);
                }
                walk(value, &path, cleared)
            })
        }
        fn walk(
            value: &serde_json::Value,
            path: &str,
            cleared: &BTreeSet<String>,
        ) -> Option<String> {
            match value {
                serde_json::Value::Object(map) => find(map, path, cleared),
                serde_json::Value::Array(items) => {
                    items.iter().find_map(|item| walk(item, path, cleared))
                }
                _ => None,
            }
        }
        find(self.props.as_ref()?, "", &self.not_secret)
    }

    fn check(&self) -> Result<(), InvalidDetail> {
        check_head(
            "component block",
            &self.id,
            self.title.as_ref(),
            self.description.as_ref(),
        )?;
        if !is_component_name(&self.component) {
            return Err(invalid(format!(
                "component block `{}`: `{}` is not a component name",
                self.id,
                self.component.escape_debug()
            )));
        }
        if let Some(props) = &self.props {
            props
                .values()
                .try_for_each(crate::number::check_json)
                .map_err(|error| invalid(format!("component block `{}`: {error}", self.id)))?;
        }
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FieldsOut<'a> {
    #[serde(rename = "type")]
    block_type: &'static str,
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    span: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    columns: Option<u8>,
    items: &'a [&'a DetailItem],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MediaOut<'a> {
    #[serde(rename = "type")]
    block_type: &'static str,
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    span: Option<u8>,
    items: &'a [Media],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ActivityOut<'a> {
    #[serde(rename = "type")]
    block_type: &'static str,
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    span: Option<u8>,
    items: &'a [&'a ActivityEntry],
    #[serde(skip_serializing_if = "Option::is_none")]
    href: Option<&'a LocalHref>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ComponentOut<'a> {
    #[serde(rename = "type")]
    block_type: &'static str,
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    span: Option<u8>,
    component: &'a str,
    // Checked by `ComponentBlock::check` before it goes out.
    #[serde(skip_serializing_if = "Option::is_none")]
    props: Option<&'a serde_json::Map<String, serde_json::Value>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FieldsWire {
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    span: Option<u8>,
    #[serde(default)]
    columns: Option<u8>,
    items: Vec<DetailItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MediaWire {
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    span: Option<u8>,
    items: Vec<Media>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ActivityWire {
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    span: Option<u8>,
    items: Vec<ActivityEntry>,
    #[serde(default)]
    href: Option<LocalHref>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ComponentWire {
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    span: Option<u8>,
    component: String,
    #[serde(default)]
    props: Option<serde_json::Map<String, serde_json::Value>>,
}

impl<'de> Deserialize<'de> for DetailBlock {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        fn body<T: serde::de::DeserializeOwned, E: serde::de::Error>(
            map: serde_json::Map<String, serde_json::Value>,
        ) -> Result<T, E> {
            serde_json::from_value(serde_json::Value::Object(map)).map_err(E::custom)
        }

        let mut map = serde_json::Map::deserialize(deserializer)?;
        // No block key is nullable but a typed stat's `value` (checked by `Widget`).
        if let Some((key, _)) = map
            .iter()
            .find(|(key, value)| value.is_null() && key.as_str() != "value")
        {
            return Err(D::Error::custom(format!(
                "block key `{key}` may not be null"
            )));
        }
        if let Some(serde_json::Value::Array(items)) = map.get("items")
            && map.get("type").and_then(serde_json::Value::as_str) == Some("activity")
            && items.iter().any(|entry| {
                entry
                    .as_object()
                    .is_some_and(|entry| entry.values().any(serde_json::Value::is_null))
            })
        {
            return Err(D::Error::custom("an activity entry key may not be null"));
        }
        let block_type = match map.get("type") {
            Some(serde_json::Value::String(block_type)) => block_type.clone(),
            Some(_) => return Err(D::Error::custom("block `type` is not a string")),
            None => return Err(D::Error::missing_field("type")),
        };
        let block = match block_type.as_str() {
            "stat" | "table" | "chart" => {
                Self::Widget(body::<Widget, D::Error>(map).map_err(D::Error::custom)?)
            }
            "flow" => {
                map.remove("type");
                // No key of a flow block is nullable, at any depth.
                if map.values().any(has_null) {
                    return Err(D::Error::custom("a flow block key may not be null"));
                }
                Self::Flow(
                    body::<FlowWire, D::Error>(map)?
                        .into_block()
                        .map_err(D::Error::custom)?,
                )
            }
            "changes" => {
                map.remove("type");
                Self::Changes(
                    body::<ChangesWire, D::Error>(map)?
                        .into_block()
                        .map_err(D::Error::custom)?,
                )
            }
            "fields" | "media" | "activity" | "component" => {
                map.remove("type");
                match block_type.as_str() {
                    "fields" => {
                        let wire: FieldsWire = body(map)?;
                        let mut section = DetailSection::new(wire.id);
                        section.title = wire.title;
                        section.description = wire.description;
                        section.columns = wire.columns;
                        section.items = wire.items;
                        Self::Fields(FieldsBlock {
                            section,
                            span: wire.span,
                            gate: Gate::default(),
                        })
                    }
                    "media" => {
                        let wire: MediaWire = body(map)?;
                        Self::Media(MediaBlock {
                            id: wire.id,
                            title: wire.title,
                            description: wire.description,
                            span: wire.span,
                            items: wire.items,
                            gate: Gate::default(),
                        })
                    }
                    "activity" => {
                        let wire: ActivityWire = body(map)?;
                        Self::Activity(ActivityBlock {
                            id: wire.id,
                            title: wire.title,
                            description: wire.description,
                            span: wire.span,
                            items: wire.items,
                            href: wire.href,
                            more: match (wire.url, wire.cursor) {
                                (None, None) => None,
                                (Some(url), Some(cursor)) => Some(ActivityMore { url, cursor }),
                                _ => {
                                    return Err(D::Error::custom(
                                        "activity block `url` and `cursor` go together",
                                    ));
                                }
                            },
                            gate: Gate::default(),
                        })
                    }
                    _ => {
                        let wire: ComponentWire = body(map)?;
                        Self::Component(ComponentBlock {
                            id: wire.id,
                            title: wire.title,
                            description: wire.description,
                            span: wire.span,
                            component: wire.component,
                            props: wire.props,
                            not_secret: BTreeSet::new(),
                            gate: Gate::default(),
                        })
                    }
                }
            }
            other => {
                return Err(D::Error::unknown_variant(
                    other,
                    &[
                        "fields",
                        "stat",
                        "table",
                        "chart",
                        "media",
                        "activity",
                        "component",
                        "flow",
                        "changes",
                    ],
                ));
            }
        };
        check_span(block.id(), block.span()).map_err(D::Error::custom)?;
        Ok(block)
    }
}

fn has_null(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => true,
        serde_json::Value::Array(items) => items.iter().any(has_null),
        serde_json::Value::Object(map) => map.values().any(has_null),
        _ => false,
    }
}

/// The answer of `GET {url}?cursor=` of an activity block (`detail.schema.json#/$defs/activityPage`,
/// D99): up to [`MAX_ACTIVITY_ENTRIES`] older entries, newest first, and the cursor after them,
/// `None` at the end. Hidden entries are absent; an unresolved `.can(..)` fails the
/// serialization. Build it with the adapter's activity paging, which seals the cursor.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct ActivityPage {
    /// Older entries, newest first.
    pub items: Vec<ActivityEntry>,
    /// The position after the last entry, `None` when there are no more.
    pub cursor: Option<String>,
}

impl ActivityPage {
    /// The end of the list: `{items: [], cursor: null}`, also the lenient answer to a missing,
    /// malformed, expired or foreign cursor.
    #[must_use]
    pub fn end() -> Self {
        Self::default()
    }

    /// `items` and the cursor after them.
    #[must_use]
    pub fn new(items: Vec<ActivityEntry>, cursor: Option<String>) -> Self {
        Self { items, cursor }
    }

    fn sent(&self) -> Result<Vec<&ActivityEntry>, InvalidDetail> {
        let mut entries = Vec::new();
        for entry in &self.items {
            if entry
                .is_sent()
                .map_err(|error| invalid(error.to_string()))?
            {
                entry.check("activity page")?;
                entries.push(entry);
            }
        }
        if entries.len() > MAX_ACTIVITY_ENTRIES {
            return Err(invalid(format!(
                "activity page has {} entries, more than {MAX_ACTIVITY_ENTRIES}",
                entries.len()
            )));
        }
        if self
            .cursor
            .as_deref()
            .is_some_and(|c| !is_activity_cursor(c))
        {
            return Err(invalid(
                "activity page cursor is not 1 to 512 characters of [A-Za-z0-9._~-]",
            ));
        }
        Ok(entries)
    }
}

#[derive(Serialize)]
struct ActivityPageOut<'a> {
    items: Vec<&'a ActivityEntry>,
    cursor: Option<&'a str>,
}

impl Serialize for ActivityPage {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::Error as _;
        let items = self.sent().map_err(|error| S::Error::custom(error.0))?;
        ActivityPageOut {
            items,
            cursor: self.cursor.as_deref(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ActivityPage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            items: Vec<serde_json::Value>,
            cursor: Option<String>,
        }
        let map = serde_json::Map::deserialize(deserializer)?;
        if !map.contains_key("cursor") {
            return Err(D::Error::missing_field("cursor"));
        }
        let wire: Wire =
            serde_json::from_value(serde_json::Value::Object(map)).map_err(D::Error::custom)?;
        let mut items = Vec::with_capacity(wire.items.len());
        for entry in wire.items {
            if entry
                .as_object()
                .is_some_and(|entry| entry.values().any(serde_json::Value::is_null))
            {
                return Err(D::Error::custom("an activity entry key may not be null"));
            }
            items.push(serde_json::from_value(entry).map_err(D::Error::custom)?);
        }
        let page = Self::new(items, wire.cursor);
        page.sent().map_err(|error| D::Error::custom(error.0))?;
        Ok(page)
    }
}

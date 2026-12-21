//! Table columns (`column.schema.json`).
//!
//! Covered primitives: `text` (with formats), `badge`, `link`, `actions`, `checkbox`,
//! `drag_handle`. Deferred: `relation`, `media`, `stack`, `component` (deserializing them fails).

use crate::ColumnRef;
use serde::{Deserialize, Serialize};

use crate::access::{Gate, gate_builders};
use crate::common::{FormRef, Mask, Target};
use crate::serde_util::wire_enum;

wire_enum! {
    /// Column `type` (covered primitives only).
    pub enum ColumnType {
        /// Text with an optional format.
        Text = "text",
        /// Colored label.
        Badge = "badge",
        /// Link or button-styled link.
        Link = "link",
        /// Row commands.
        Actions = "actions",
        /// Row selection.
        Checkbox = "checkbox",
        /// Drag-sort handle.
        DragHandle = "drag_handle",
        /// Related record(s): `cell.v` + `cell.href`, or `cell.items` when `many`.
        Relation = "relation",
        /// Image, gallery or file: `cell.media`.
        Media = "media",
        /// Several child columns in one cell; child cells are keyed by child name.
        Stack = "stack",
        /// A registered client component with JSON props (`cell.props`).
        Component = "component",
    }
}

wire_enum! {
    /// `display` of a `media` column (`image`, `gallery`, `file`) or of a many `relation`
    /// column (`chips`, `text`; D90). Each type takes only its own values.
    pub enum MediaDisplay {
        /// One image.
        Image = "image",
        /// Several images.
        Gallery = "gallery",
        /// A downloadable file.
        File = "file",
        /// Many relation: chips (the default).
        Chips = "chips",
        /// Many relation: comma-separated text.
        Text = "text",
    }
}

wire_enum! {
    /// How a badge or a relation chip is drawn (`column.schema.json#/$defs/badgeVariant`,
    /// D90). The color stays `cell.color` (or an item's `color`); the text is always there
    /// unless `hideText`, so meaning never rests on color alone.
    pub enum BadgeVariant {
        /// Tinted background (the default).
        Soft = "soft",
        /// Filled.
        Solid = "solid",
        /// Outline.
        Outline = "outline",
        /// Text color only.
        Subtle = "subtle",
        /// A colored dot before plain text (a status).
        Dot = "dot",
    }
}

/// `count` of a column: a flag on a `relation` column (show only the number), the number of
/// items shown on a `media` column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum ColumnCount {
    /// `relation`: show only the number of related records.
    Only(bool),
    /// `media`: items shown, at least 1.
    Items(u32),
}

wire_enum! {
    /// `format` of a `text` column.
    pub enum TextFormat {
        /// Plain.
        Plain = "plain",
        /// Id.
        Id = "id",
        /// Number.
        Number = "number",
        /// Percent.
        Percent = "percent",
        /// Money; cells carry `formatted`.
        Money = "money",
        /// Phone.
        Phone = "phone",
        /// Email.
        Email = "email",
        /// UUID.
        Uuid = "uuid",
        /// Date.
        Date = "date",
        /// Date and time.
        Datetime = "datetime",
        /// Time.
        Time = "time",
        /// Boolean.
        Boolean = "boolean",
        /// Enum.
        Enum = "enum",
    }
}

/// `formatOptions` of a `text` column.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct TextFormatOptions {
    /// CLDR date/time pattern.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// Decimal places.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub precision: Option<u8>,
    /// Money: hide the symbol.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_symbol: Option<bool>,
    /// Money: hide zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_zero: Option<bool>,
    /// Money: show the sign.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_sign: Option<bool>,
    /// Phone / email as a link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_link: Option<bool>,
}

wire_enum! {
    /// Position of an icon decoration.
    pub enum DecorationPosition {
        /// Before the value.
        Start = "start",
        /// After the value.
        End = "end",
    }
}

/// Composable column decoration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum Decoration {
    /// Copy to clipboard.
    Copy,
    /// Tooltip from the cell.
    Tooltip,
    /// Popover from the cell.
    Popover,
    /// Link from the cell.
    Link,
    /// Icon.
    Icon {
        /// Icon token.
        icon: String,
        /// Position.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        position: Option<DecorationPosition>,
    },
    /// Quick filter from the cell.
    QuickFilter {
        /// Filter name.
        filter: String,
    },
    /// Text before the value.
    Prefix {
        /// Text.
        text: String,
    },
    /// Text after the value.
    Suffix {
        /// Text.
        text: String,
    },
}

wire_enum! {
    /// `appearance` of a `link` column.
    pub enum LinkAppearance {
        /// Link.
        Link = "link",
        /// Button.
        Button = "button",
    }
}

/// A table column.
///
/// A masked column (`masked: true`, [`Column::masked`]) needs a `mask`, is never sortable,
/// filterable or searchable, and takes no `copy`, `link` or `quick_filter` decoration; a
/// `revealable` column is masked (`column.schema.json`, columns.md). Serializing or reading a
/// column that breaks these rules fails ([`Column::problem`]); [`crate::Table`] also refuses to
/// sort, search or send unmasked cells for a masked column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
// `remote = "Self"` turns the derives into inherent `Column::serialize` /
// `Column::deserialize`, which the checked trait impls below wrap.
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Column {
    /// `type`.
    #[serde(rename = "type")]
    pub column_type: ColumnType,
    /// Name; also the cell key.
    pub name: String,
    /// Header.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Header icon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_icon: Option<String>,
    /// `true` (by name) or the sort key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sortable: Option<serde_json::Value>,
    /// `true` or the filter name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filterable: Option<serde_json::Value>,
    /// Searchable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub searchable: Option<bool>,
    /// Relative width (1..=12).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u8>,
    /// CSS classes.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::common::ser_css_class",
        deserialize_with = "crate::common::de_css_class"
    )]
    pub class: Option<String>,
    /// Centered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub center: Option<bool>,
    /// No wrapping.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_wrap: Option<bool>,
    /// Bold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    /// Small.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub small: Option<bool>,
    /// Decorations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decorations: Option<Vec<Decoration>>,
    /// Cells arrive masked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub masked: Option<bool>,
    /// Mask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<Mask>,
    /// The actor may reveal cells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revealable: Option<bool>,
    /// Sensitive columns this one derives from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depends_on_sensitive: Option<Vec<String>>,
    /// Server-side marker ([`Column::sensitive`]): the column holds a sensitive value, also for
    /// an actor who may see it unmasked. Never on the wire.
    #[serde(skip)]
    pub sensitive: bool,
    /// D245: the mask a `sensitive` column carries in every export file, also for an actor who
    /// sees it unmasked ([`Column::sensitive_mask`]). Never on the wire.
    #[serde(skip)]
    pub sensitive_mask: Option<Mask>,
    /// D247: NULL values sort first in both directions ([`Column::sort_nulls_first`]); by
    /// default they sort last. Never on the wire.
    #[serde(skip)]
    pub sort_nulls_first: bool,
    /// `text`: format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<TextFormat>,
    /// `text`: format options.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format_options: Option<TextFormatOptions>,
    /// `badge`: paint over the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paint_over_text: Option<bool>,
    /// `badge`: hide the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_text: Option<bool>,
    /// `link`: target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    /// `link`: appearance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<LinkAppearance>,
    /// `link`: color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// `link`: outline button.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<bool>,
    /// `link`, `relation`: open a form.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "crate::common::plain_form_ref"
    )]
    pub modal: Option<FormRef>,
    /// `relation`: several related records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub many: Option<bool>,
    /// `relation`: most related records shown, at least 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// `relation`: only the number (a flag); `media`: items shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<ColumnCount>,
    /// `relation`: icon token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// `media`: image, gallery or file; many `relation`: chips or text (D90).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<MediaDisplay>,
    /// `badge`, `relation`: how the badge or the many-relation chips are drawn (D90).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<BadgeVariant>,
    /// `media`: collection name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<String>,
    /// `media`: thumbnail conversion name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
    /// `media`: CSS classes of each item.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::common::ser_css_class",
        deserialize_with = "crate::common::de_css_class"
    )]
    pub inner_class: Option<String>,
    /// `stack`: the child columns; hidden ones are left out.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "visible_children"
    )]
    pub columns: Option<Vec<Column>>,
    /// `stack`: children side by side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_row: Option<bool>,
    /// `component`: registered component name (`^[A-Z][A-Za-z0-9]*$`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component: Option<String>,
    /// `component`: props shared by every row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub props: Option<serde_json::Map<String, serde_json::Value>>,

    #[serde(skip)]
    gate: Gate,
    /// Set by `.not_secret()`: the name only looks like a secret (XIT-154).
    #[serde(skip)]
    pub(crate) not_secret: bool,
}

gate_builders!(Column);

impl Column {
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

#[allow(clippy::ref_option)]
fn visible_children<S: serde::Serializer>(
    columns: &Option<Vec<Column>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    crate::access::visible(columns.as_deref().unwrap_or_default(), serializer)
}

/// `sortable` / `filterable` set to anything but `false`.
#[allow(clippy::ref_option)]
fn enabled(value: &Option<serde_json::Value>) -> bool {
    !matches!(value, None | Some(serde_json::Value::Bool(false)))
}

impl Column {
    /// Why this column may not be sent, if it may not: a masked column without a `mask`, or
    /// one that is sortable, filterable, searchable or has a `copy`, `link` or `quick_filter`
    /// decoration (each would make it an oracle for the raw value); a `revealable` column that
    /// is not masked.
    ///
    /// Also any name the client puts in a query (`sort=`, `filter[..]`, `search[..]`) or in a
    /// cell key that is not a plain name: the column `name`, a `filterable` or quick filter
    /// name, a `sortable` key (a dotted path) and the `dependsOnSensitive` names, and a
    /// `dependsOnSensitive` name listed twice.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let name = &self.name;
        if self.modal.as_ref().is_some_and(crate::FormRef::is_keyless) {
            return Some(format!(
                "column `{}`: `keyless` is only for the modal ref of a global command (D95)",
                name.escape_debug()
            ));
        }
        if let Some(problem) = self
            .depends_on_sensitive
            .as_deref()
            .and_then(|names| crate::serde_util::duplicate("`dependsOnSensitive`", names))
        {
            return Some(format!("column `{}`: {problem}", self.name.escape_debug()));
        }
        if let Some(bad) = self.bad_name() {
            return Some(format!(
                "column `{}`: `{}` is not a name (`^[A-Za-z_][A-Za-z0-9_]*$`, dotted for a sort \
                 key)",
                name.escape_debug(),
                bad.escape_debug()
            ));
        }
        if let Some(precision) = self.format_options.as_ref().and_then(|o| o.precision)
            && precision > 8
        {
            return Some(format!(
                "column `{name}`: `formatOptions.precision` {precision} is above 8"
            ));
        }
        if let Some(problem) = self.type_problem() {
            return Some(format!("column `{}`: {problem}", name.escape_debug()));
        }
        if self.revealable == Some(true) && !self.is_masked() {
            return Some(format!("column `{name}` is revealable but not masked"));
        }
        if !self.is_masked() {
            return None;
        }
        if self.mask.is_none() {
            return Some(format!("masked column `{name}` needs a `mask`"));
        }
        let oracle = [
            ("sortable", enabled(&self.sortable)),
            ("filterable", enabled(&self.filterable)),
            ("searchable", self.searchable == Some(true)),
        ];
        if let Some((key, _)) = oracle.iter().find(|(_, on)| *on) {
            return Some(format!("masked column `{name}` must not be {key}"));
        }
        let decoration =
            self.decorations
                .iter()
                .flatten()
                .find_map(|decoration| match decoration {
                    Decoration::Copy => Some("copy"),
                    Decoration::Link => Some("link"),
                    Decoration::QuickFilter { .. } => Some("quick_filter"),
                    _ => None,
                });
        decoration
            .map(|kind| format!("masked column `{name}` must not have the `{kind}` decoration"))
    }

    /// The first name of this column that is not a plain name, if any.
    fn bad_name(&self) -> Option<&str> {
        fn named(value: Option<&serde_json::Value>) -> Option<&str> {
            value.and_then(serde_json::Value::as_str)
        }
        let names =
            std::iter::once(self.name.as_str())
                .chain(named(self.filterable.as_ref()))
                .chain(
                    self.depends_on_sensitive
                        .iter()
                        .flatten()
                        .map(String::as_str),
                )
                .chain(self.decorations.iter().flatten().filter_map(
                    |decoration| match decoration {
                        Decoration::QuickFilter { filter } => Some(filter.as_str()),
                        _ => None,
                    },
                ));
        let mut bad = names.filter(|name| !crate::common::is_name(name));
        bad.next()
            .or_else(|| named(self.sortable.as_ref()).filter(|key| !crate::common::is_path(key)))
    }

    /// Whether the column is masked (`masked: true`).
    #[must_use]
    pub fn is_masked(&self) -> bool {
        self.masked == Some(true)
    }

    /// The rules of the column's own type: `count` per type, a `relation` `limit` of at least
    /// 1, plain `media` names, a `stack` with children, a `component` name.
    fn type_problem(&self) -> Option<String> {
        match (self.column_type, self.count) {
            (ColumnType::Relation, Some(ColumnCount::Items(_))) => {
                return Some("a relation `count` is a flag".into());
            }
            (ColumnType::Media, Some(ColumnCount::Only(_))) => {
                return Some("a media `count` is a number of items".into());
            }
            (_, Some(ColumnCount::Items(0))) => return Some("`count` is at least 1".into()),
            _ => {}
        }
        if self.limit == Some(0) {
            return Some("`limit` is at least 1".into());
        }
        match (self.column_type, self.display) {
            (_, None)
            | (
                ColumnType::Media,
                Some(MediaDisplay::Image | MediaDisplay::Gallery | MediaDisplay::File),
            )
            | (ColumnType::Relation, Some(MediaDisplay::Chips | MediaDisplay::Text)) => {}
            (column_type, Some(display)) => {
                return Some(format!(
                    "`display: {}` does not fit a {} column",
                    display.as_str(),
                    column_type.as_str()
                ));
            }
        }
        if self.variant.is_some()
            && !matches!(self.column_type, ColumnType::Badge | ColumnType::Relation)
        {
            return Some("`variant` is for badge and relation columns (D90)".into());
        }
        if self.as_row.is_some() && self.column_type != ColumnType::Stack {
            return Some("`asRow` is for stack columns".into());
        }
        if let Some(bad) = [&self.collection, &self.thumbnail]
            .into_iter()
            .flatten()
            .find(|name| !crate::is_name(name))
        {
            return Some(format!("`{}` is not a name", bad.escape_debug()));
        }
        if self.column_type == ColumnType::Stack && self.columns.as_ref().is_none_or(Vec::is_empty)
        {
            return Some("a stack needs child `columns`".into());
        }
        // D90 item 2: a stack draws text, badge, relation, media, link and component children.
        if let Some(child) = self.columns.iter().flatten().find(|child| {
            matches!(
                child.column_type,
                ColumnType::Actions
                    | ColumnType::Checkbox
                    | ColumnType::DragHandle
                    | ColumnType::Stack
            )
        }) {
            return Some(format!(
                "a stack child cannot be a {} column (D90)",
                child.column_type.as_str()
            ));
        }
        match (&self.component, self.column_type) {
            (None, ColumnType::Component) => Some("a component column needs `component`".into()),
            (Some(name), _) if !crate::common::is_component_name(name) => Some(format!(
                "`{}` is not a component name (`^[A-Z][A-Za-z0-9]*$`)",
                name.escape_debug()
            )),
            _ => None,
        }
    }

    /// The child columns of a `stack` the actor is sent, with this column for any other type.
    pub(crate) fn cell_columns(&self) -> Vec<&Column> {
        match &self.columns {
            Some(children) => children
                .iter()
                .filter(|child| child.gate.is_visible())
                .flat_map(Column::cell_columns)
                .collect(),
            None => vec![self],
        }
    }
}

impl Serialize for Column {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        // XIT-154: cells under a secret-looking name go out masked, or the column stays out.
        if self.is_secret_name() && !self.is_masked() {
            return Err(serde::ser::Error::custom(crate::secret::refused(
                "column", &self.name,
            )));
        }
        Column::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Column {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let column = Column::deserialize(deserializer)?;
        match column.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(column),
        }
    }
}

impl Column {
    /// A column of `column_type` named `name`.
    pub fn new(column_type: ColumnType, name: impl ColumnRef) -> Self {
        Self {
            column_type,
            name: name.into_column_name(),
            title: None,
            title_icon: None,
            sortable: None,
            filterable: None,
            searchable: None,
            width: None,
            class: None,
            center: None,
            no_wrap: None,
            bold: None,
            small: None,
            decorations: None,
            masked: None,
            mask: None,
            revealable: None,
            depends_on_sensitive: None,
            sensitive: false,
            sensitive_mask: None,
            sort_nulls_first: false,
            format: None,
            format_options: None,
            paint_over_text: None,
            hide_text: None,
            target: None,
            appearance: None,
            color: None,
            outline: None,
            modal: None,
            many: None,
            limit: None,
            count: None,
            icon: None,
            display: None,
            collection: None,
            thumbnail: None,
            inner_class: None,
            columns: None,
            as_row: None,
            variant: None,
            component: None,
            props: None,
            gate: Gate::default(),
            not_secret: false,
        }
    }

    /// `text` column.
    pub fn text(name: impl ColumnRef) -> Self {
        Self::new(ColumnType::Text, name)
    }

    /// `text` column with a format.
    pub fn formatted(name: impl ColumnRef, format: TextFormat) -> Self {
        Self::text(name).format(format)
    }

    /// `badge` column.
    pub fn badge(name: impl ColumnRef) -> Self {
        Self::new(ColumnType::Badge, name)
    }

    /// `link` column.
    pub fn link(name: impl ColumnRef) -> Self {
        Self::new(ColumnType::Link, name)
    }

    /// `actions` column (row commands).
    pub fn actions(name: impl ColumnRef) -> Self {
        Self::new(ColumnType::Actions, name)
    }

    /// `drag_handle` column: the handle of row reordering (`sortableRows`, D34; widgets D92).
    pub fn drag_handle(name: impl ColumnRef) -> Self {
        Self::new(ColumnType::DragHandle, name)
    }

    /// `checkbox` column (row selection).
    pub fn checkbox(name: impl ColumnRef) -> Self {
        Self::new(ColumnType::Checkbox, name)
    }

    /// Header text.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sortable by its name.
    #[must_use]
    pub fn sortable(mut self) -> Self {
        self.sortable = Some(true.into());
        self
    }

    /// Sortable by another key.
    #[must_use]
    pub fn sortable_by(mut self, key: impl ColumnRef) -> Self {
        self.sortable = Some(key.into_column_name().into());
        self
    }

    /// Filterable by the table filter with the column's name (`filterable: true`). Declare
    /// the filter with [`Table::filter`](crate::Table::filter); while that filter is not sent
    /// (hidden, or not declared), the column goes out without `filterable`.
    #[must_use]
    pub fn filterable(mut self) -> Self {
        self.filterable = Some(true.into());
        self
    }

    /// Filterable by the table filter named `filter` (`filterable: "brand_id"`), such as a
    /// relation column filtered by its foreign key. That filter is hidden with this column.
    #[must_use]
    pub fn filterable_by(mut self, filter: impl ColumnRef) -> Self {
        self.filterable = Some(filter.into_column_name().into());
        self
    }

    /// Searchable (`searchable: true`); list the column in the table's SearchSpec too.
    #[must_use]
    pub fn searchable(mut self) -> Self {
        self.searchable = Some(true);
        self
    }

    /// The name of the filter this column is filterable by: its own name for
    /// `filterable: true`, the given name for `filterable: "name"`, `None` otherwise.
    #[must_use]
    pub fn filter_name(&self) -> Option<&str> {
        match &self.filterable {
            Some(serde_json::Value::Bool(true)) => Some(&self.name),
            Some(serde_json::Value::String(name)) => Some(name),
            _ => None,
        }
    }

    /// Relative width.
    #[must_use]
    pub fn width(mut self, width: u8) -> Self {
        self.width = Some(width);
        self
    }

    /// CSS classes.
    #[must_use]
    pub fn class(mut self, class: impl Into<String>) -> Self {
        self.class = Some(class.into());
        self
    }

    /// `text` format.
    #[must_use]
    pub fn format(mut self, format: TextFormat) -> Self {
        self.format = Some(format);
        self
    }

    /// `text` format options.
    #[must_use]
    pub fn format_options(mut self, options: TextFormatOptions) -> Self {
        self.format_options = Some(options);
        self
    }

    /// Cells arrive masked with `mask` (§6a.3): every cell of this column is `{v: null}` or a
    /// [`Cell::masked`](crate::Cell::masked) with a string of the mask's shape; build it with
    /// [`Mask::cell`]. Not sortable, filterable or searchable.
    #[must_use]
    pub fn masked(mut self, mask: Mask) -> Self {
        self.masked = Some(true);
        self.mask = Some(mask);
        self
    }

    /// Mark the column as holding a sensitive value whoever the table is built for: build it
    /// so for every actor, also one who may unmask it. Never sent; an `engine` search refuses
    /// the column (D124 item 4), because one index serves every actor and a match would prove
    /// the value to actors who see it masked.
    #[must_use]
    pub fn sensitive(mut self) -> Self {
        self.sensitive = true;
        self
    }

    /// [`sensitive`](Self::sensitive), with the mask every export file carries for this column
    /// (D245 item 5): a file leaves the application's access control, so a sensitive value is
    /// never in it in clear, also for an actor who sees it unmasked on screen. A table with an
    /// export needs it on every sensitive column that is not [`masked`](Self::masked).
    #[must_use]
    pub fn sensitive_mask(mut self, mask: Mask) -> Self {
        self.sensitive = true;
        self.sensitive_mask = Some(mask);
        self
    }

    /// D247: rows whose value is NULL sort first in both directions (`sortNulls: "first"`,
    /// server only); see [`TableQuery::order`](crate::TableQuery::order).
    #[must_use]
    pub fn sort_nulls_first(mut self) -> Self {
        self.sort_nulls_first = true;
        self
    }

    /// The actor may reveal cells (`POST {endpoint}/reveal`); only on a masked column.
    #[must_use]
    pub fn revealable(mut self) -> Self {
        self.revealable = Some(true);
        self
    }

    /// Add a decoration.
    #[must_use]
    pub fn decoration(mut self, decoration: Decoration) -> Self {
        self.decorations
            .get_or_insert_with(Vec::new)
            .push(decoration);
        self
    }

    pub(crate) fn authorize<P: crate::Permissions + ?Sized>(&mut self, permissions: &P) {
        self.gate.authorize(permissions);
        for child in self.columns.iter_mut().flatten() {
            child.authorize(permissions);
        }
        // `columns` has `minItems: 1`: a stack the actor sees no child of is hidden whole.
        if let Some(children) = &self.columns
            && !children.is_empty()
            && !children.iter().any(|child| child.gate.is_visible())
        {
            self.gate.visible_if(false);
        }
    }

    /// The relation a `relation` column reads (its name), for D120 eager loading.
    pub(crate) fn relation_name(&self) -> Option<&str> {
        (self.column_type == ColumnType::Relation).then_some(self.name.as_str())
    }

    /// `relation` column: one related record (`cell.v`, `cell.href`).
    pub fn relation(name: impl ColumnRef) -> Self {
        Self::new(ColumnType::Relation, name)
    }

    /// `relation` column with several related records (`cell.items`), at most `limit` shown.
    pub fn relation_many(name: impl ColumnRef, limit: u32) -> Self {
        let mut column = Self::relation(name);
        column.many = Some(true);
        column.limit = Some(limit);
        column
    }

    /// `relation` counter (`count: true`, D90): `cell.v` is the number of related records the
    /// actor may see, linked by `cell.href` to the related table filtered by this record
    /// ([`Table::related_href`](crate::Table::related_href)). Count inside the actor's scope of
    /// the related resource: a count over rows the actor cannot see reveals that they exist.
    pub fn relation_count(name: impl ColumnRef) -> Self {
        let mut column = Self::relation(name);
        column.count = Some(ColumnCount::Only(true));
        column
    }

    /// `badge`, `relation`: how the badge or the many-relation chips are drawn (D90).
    #[must_use]
    pub fn variant(mut self, variant: BadgeVariant) -> Self {
        self.variant = Some(variant);
        self
    }

    /// Many `relation`: chips (default) or comma-separated text (D90).
    #[must_use]
    pub fn relation_display(mut self, display: MediaDisplay) -> Self {
        self.display = Some(display);
        self
    }

    /// `stack`: children side by side instead of top to bottom (D90).
    #[must_use]
    pub fn as_row(mut self) -> Self {
        self.as_row = Some(true);
        self
    }

    /// `media` column.
    pub fn media(name: impl ColumnRef, display: MediaDisplay) -> Self {
        let mut column = Self::new(ColumnType::Media, name);
        column.display = Some(display);
        column
    }

    /// `stack` column of `columns`, whose cells are keyed by child name.
    pub fn stack(name: impl ColumnRef, columns: impl IntoIterator<Item = Column>) -> Self {
        let mut column = Self::new(ColumnType::Stack, name);
        column.columns = Some(columns.into_iter().collect());
        column
    }

    /// `component` column rendering the registered client component `component`.
    pub fn component(name: impl ColumnRef, component: impl Into<String>) -> Self {
        let mut column = Self::new(ColumnType::Component, name);
        column.component = Some(component.into());
        column
    }

    /// `media`: thumbnail conversion name.
    #[must_use]
    pub fn thumbnail(mut self, thumbnail: impl Into<String>) -> Self {
        self.thumbnail = Some(thumbnail.into());
        self
    }

    /// `component`: props shared by every row.
    #[must_use]
    pub fn props(mut self, props: serde_json::Map<String, serde_json::Value>) -> Self {
        self.props = Some(props);
        self
    }
}

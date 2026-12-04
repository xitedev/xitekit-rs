//! Table columns (`column.schema.json`).
//!
//! Covered primitives: `text` (with formats), `badge`, `link`, `actions`, `checkbox`,
//! `drag_handle`. Deferred: `relation`, `media`, `stack`, `component` (deserializing them fails).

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
    }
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    /// `link`: open a form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modal: Option<FormRef>,

    #[serde(skip)]
    gate: Gate,
}

gate_builders!(Column);

impl Column {
    /// A column of `column_type` named `name`.
    pub fn new(column_type: ColumnType, name: impl Into<String>) -> Self {
        Self {
            column_type,
            name: name.into(),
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
            format: None,
            format_options: None,
            paint_over_text: None,
            hide_text: None,
            target: None,
            appearance: None,
            color: None,
            outline: None,
            modal: None,
            gate: Gate::default(),
        }
    }

    /// `text` column.
    pub fn text(name: impl Into<String>) -> Self {
        Self::new(ColumnType::Text, name)
    }

    /// `text` column with a format.
    pub fn formatted(name: impl Into<String>, format: TextFormat) -> Self {
        Self::text(name).format(format)
    }

    /// `badge` column.
    pub fn badge(name: impl Into<String>) -> Self {
        Self::new(ColumnType::Badge, name)
    }

    /// `link` column.
    pub fn link(name: impl Into<String>) -> Self {
        Self::new(ColumnType::Link, name)
    }

    /// `actions` column (row commands).
    pub fn actions(name: impl Into<String>) -> Self {
        Self::new(ColumnType::Actions, name)
    }

    /// `checkbox` column (row selection).
    pub fn checkbox(name: impl Into<String>) -> Self {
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
    pub fn sortable_by(mut self, key: impl Into<String>) -> Self {
        self.sortable = Some(key.into().into());
        self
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
    }
}

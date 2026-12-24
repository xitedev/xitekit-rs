//! Form fields (`field.schema.json`).
//!
//! Covered field types: `text` (all input types), `textarea`, `boolean`, `select`, `checkbox`,
//! `radio`, `async_select`, `datetime`, `time`, `money` and `phone`. Other types (`rich_text`,
//! `markdown`, `key_value`, `file`, `media_gallery`, `tags`, `text_list`, `component`) are
//! deferred: deserializing them fails instead of dropping keys.

use crate::ColumnRef;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::access::{Gate, gate_builders};
use crate::common::FormRef;
use crate::common::{Can, Mask, Media, SelectOption};
use crate::filter::OptionsSource;
use crate::money::{Currency, Money, parse_amount};
use crate::number::{Figure, checked};
use crate::query::Date;
use crate::search::SearchSpec;
use crate::serde_util::{present, wire_enum};

wire_enum! {
    /// Field `type`. Only the covered types are listed.
    pub enum FieldType {
        /// Text input; see [`InputType`].
        Text = "text",
        /// Multi-line text.
        Textarea = "textarea",
        /// Single on/off value.
        Boolean = "boolean",
        /// Select.
        Select = "select",
        /// Checkbox group.
        Checkbox = "checkbox",
        /// Radio group.
        Radio = "radio",
        /// Select whose options load from `GET {endpoint}/options/{source.options}`.
        AsyncSelect = "async_select",
        /// Date or date-time picker.
        Datetime = "datetime",
        /// Time of day.
        Time = "time",
        /// Money `{amount, currency}`.
        Money = "money",
        /// Phone `{number, country}`.
        Phone = "phone",
        /// Rich text; the server sanitizes the stored value.
        RichText = "rich_text",
        /// Markdown editor.
        Markdown = "markdown",
        /// Object of string keys to string values.
        KeyValue = "key_value",
        /// Upload via `POST {endpoint}/upload/{name}`; the value holds tokens and kept media ids.
        File = "file",
        /// Sortable image gallery.
        MediaGallery = "media_gallery",
        /// A registered client component with JSON props.
        Component = "component",
        /// Labels: an array of unique strings (D60).
        Tags = "tags",
        /// Ordered short texts: an array of strings (D60).
        TextList = "text_list",
        /// D121: a named group of fields; the value is an object keyed by the child names.
        Group = "group",
        /// D122: a list of rows built from the template fields; the value is a list of objects.
        Repeater = "repeater",
    }
}

wire_enum! {
    /// `initialEditType` of a `markdown` field.
    pub enum MarkdownEditType {
        /// Markdown source.
        Markdown = "markdown",
        /// WYSIWYG.
        Wysiwyg = "wysiwyg",
    }
}

wire_enum! {
    /// `previewStyle` of a `markdown` field.
    pub enum MarkdownPreview {
        /// Preview in a tab.
        Tab = "tab",
        /// Preview side by side.
        Vertical = "vertical",
    }
}

wire_enum! {
    /// `mode` of a `datetime` field.
    pub enum DateMode {
        /// One date (or instant).
        Single = "single",
        /// `{from, to}`.
        Range = "range",
    }
}

/// A `min`, `max` or `step` of a field, in the encoding of its type: a safe integer or a
/// canonical decimal string (`"0.01"`, D68) for a `text` number input, a money amount string
/// (`"0.00"`) for `money`, a date (`"2026-01-31"`) for `datetime`. [`Field::problem`] checks the
/// encoding against the field's type; the bounds exist on those three types only.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Bound {
    /// A number (`text`).
    Number(Figure),
    /// A string: a `text` decimal, a money amount or a date. A decimal read from JSON lands
    /// here too.
    Text(String),
}

impl Serialize for Bound {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Number(figure) => figure.serialize(serializer),
            Self::Text(text) => serializer.serialize_str(text),
        }
    }
}

impl<'de> Deserialize<'de> for Bound {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::String(text) => Ok(Self::Text(text)),
            number => serde_json::from_value(number)
                .map(Self::Number)
                .map_err(serde::de::Error::custom),
        }
    }
}

macro_rules! bound_from_int {
    ($($t:ty),*) => {$(
        impl From<$t> for Bound {
            fn from(value: $t) -> Self {
                Self::Number(Figure::from(value))
            }
        }
    )*};
}
bound_from_int!(i8, i16, i32, u8, u16, u32);

impl From<Figure> for Bound {
    fn from(value: Figure) -> Self {
        Self::Number(value)
    }
}

/// A money bound: its amount string (`"0.00"`); the currency is the field's.
impl From<Money> for Bound {
    fn from(value: Money) -> Self {
        Self::Text(value.amount_string())
    }
}

/// A `text` bound or step (D68): an integral value is a JSON number, a fraction a canonical
/// decimal string (`Decimal::new(1, 2)` is `"0.01"`). An integer beyond ±(2^53 − 1) has no
/// encoding and fails when the field is serialized.
impl From<rust_decimal::Decimal> for Bound {
    fn from(value: rust_decimal::Decimal) -> Self {
        crate::number::figure(value).map_or_else(|_| Self::Text(value.to_string()), Self::Number)
    }
}

/// A `datetime` bound.
impl From<Date> for Bound {
    fn from(value: Date) -> Self {
        Self::Text(value.to_string())
    }
}

wire_enum! {
    /// `inputType` of a `text` field.
    pub enum InputType {
        /// Plain text.
        Text = "text",
        /// Email.
        Email = "email",
        /// URL.
        Url = "url",
        /// Telephone.
        Tel = "tel",
        /// Number.
        Number = "number",
        /// Password; never trimmed.
        Password = "password",
        /// Hidden.
        Hidden = "hidden",
        /// Search.
        Search = "search",
    }
}

wire_enum! {
    /// `variant` of a `boolean` field.
    pub enum BooleanVariant {
        /// Switch.
        Switch = "switch",
        /// Single checkbox.
        Checkbox = "checkbox",
    }
}

/// One form field (FieldSpec, §8.15).
///
/// The struct is flat: type-specific keys are `None` unless set. The type-specific builder
/// methods document which `type` they belong to; the golden tests validate the output against
/// the schema.
///
/// A password input (`inputType: password`) is never trimmed: `trim` is absent or `false`.
/// Serializing or reading a password input with `trim: true` fails.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
// `remote = "Self"` turns the derives into inherent `Field::serialize` / `Field::deserialize`,
// which the checked trait impls below wrap.
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Field {
    /// `type`.
    #[serde(rename = "type")]
    pub field_type: FieldType,
    /// Field name, also the key in `values` (`^[A-Za-z_][A-Za-z0-9_]*$`; checked when
    /// serialized).
    #[serde(
        serialize_with = "crate::common::ser_name",
        deserialize_with = "crate::common::de_name"
    )]
    pub name: String,
    /// Label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Help text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    /// Placeholder; `Some(None)` is an explicit `null`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub placeholder: Option<Option<String>>,
    /// Required.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required: Option<bool>,
    /// Disabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,
    /// Read-only (view-only access, §6a.6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readonly: Option<bool>,
    /// Result of displayIf; `false` means not rendered, validated or saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<bool>,
    /// Width on the 12-column grid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u8>,
    /// CSS utility classes.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::common::ser_css_class",
        deserialize_with = "crate::common::de_css_class"
    )]
    pub class: Option<String>,
    /// Extra input attributes.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "checked"
    )]
    pub attrs: Option<BTreeMap<String, serde_json::Value>>,
    /// Client-side rule hints (D84 vocabulary; a rule that reveals data fails serialization,
    /// see [`client_rule_problem`](crate::client_rule_problem)).
    #[serde(
        default,
        skip_serializing_if = "crate::rules::sends_no_rule",
        serialize_with = "crate::rules::checked_rules"
    )]
    pub rules: Option<Vec<String>>,
    /// Fields whose change triggers resolve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depends_on: Option<Vec<String>>,
    /// Disable until every `dependsOn` field has a value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disable_until_dependencies_set: Option<bool>,
    /// Per-field `can` hints.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can: Option<Can>,
    /// The underlying value is sensitive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensitive: Option<bool>,
    /// The value is already masked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub masked: Option<bool>,
    /// Mask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<Mask>,
    /// The actor may reveal the value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revealable: Option<bool>,
    /// Locales of a translatable value; `Some(None)` is `null`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub translatable: Option<Option<Vec<String>>>,
    /// Text before the input; `Some(None)` is `null`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub prepend: Option<Option<String>>,
    /// Text after the input; `Some(None)` is `null`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub append: Option<Option<String>>,
    /// HTML autocomplete token, required on password and email inputs of preset forms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autocomplete: Option<String>,

    /// `text`: input type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_type: Option<InputType>,
    /// `text`: number minimum, a safe integer or a canonical decimal string (D68); `money`: an
    /// amount string; `datetime`: a date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<Bound>,
    /// Maximum; encoded like [`min`](Self::min).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<Bound>,
    /// `text`, `money`: step, greater than zero; encoded like [`min`](Self::min).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<Bound>,
    /// `text`: minimum length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_length: Option<u32>,
    /// `text`, `textarea`: maximum length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_length: Option<u32>,
    /// `text`: server-side value generator.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generator: Option<String>,
    /// `text`, `textarea`: trim the value. Always `false` for passwords.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim: Option<bool>,
    /// `text`: expects `<name>_confirmation`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmation: Option<bool>,
    /// `text`: current-password check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_password: Option<bool>,
    /// `textarea`: visible rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u32>,
    /// `boolean`: switch or checkbox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<BooleanVariant>,
    /// `select`, `checkbox`, `radio`: options.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<SelectOption>>,
    /// `select`, `checkbox`, `async_select`: several values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiple: Option<bool>,
    /// `select`: searchable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub searchable: Option<bool>,
    /// `select`: may be empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nullable: Option<bool>,
    /// `radio`: inline layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline: Option<bool>,

    /// `async_select`: where the options come from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<OptionsSource>,
    /// `async_select`: options form a tree (`depth`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<bool>,
    /// `async_select`: characters typed before options load.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_input_length: Option<u32>,
    /// `async_select`: options per page, 1 to 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// `async_select`: labels of the current value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected: Option<Vec<SelectOption>>,
    /// `async_select`: how the options endpoint searches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<SearchSpec>,
    /// `async_select`: form that creates an option; `Some(None)` is `null`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub create: Option<Option<FormRef>>,
    /// `async_select`: form that edits the chosen option; `Some(None)` is `null`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub edit: Option<Option<FormRef>>,
    /// `datetime`: values are UTC instants, not dates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<bool>,
    /// `datetime`: display pattern (CLDR), at most 64 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// `datetime`: time display pattern, at most 64 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_format: Option<String>,
    /// `datetime`: one value or `{from, to}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<DateMode>,
    /// `datetime`, `time`: a clear control.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_clear: Option<bool>,
    /// `time`: with seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<bool>,
    /// `money`: the currency (fixed unless `currencies` is set).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<Currency>,
    /// `money`: currencies the user may pick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currencies: Option<Vec<Currency>>,
    /// `money`: scale above the currency exponent, 0 to 8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub precision: Option<u8>,
    /// `money`: update the value on blur, not on every keystroke.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lazy: Option<bool>,
    /// `phone`: default region for national input (ISO 3166-1 alpha-2), not the value's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// `phone`: regions offered in the picker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub countries: Option<Vec<String>>,
    /// `phone`: accept non-geographic numbers, sent with `country: null` (D114).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub non_geographic: Option<bool>,
    /// `rich_text`: toolbar item names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolbar: Option<Vec<String>>,
    /// `rich_text`: minimum height in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_height: Option<u32>,
    /// `markdown`: initial editor mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_edit_type: Option<MarkdownEditType>,
    /// `markdown`: where the preview shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_style: Option<MarkdownPreview>,
    /// `markdown`: height in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// `markdown`: toolbar groups of item names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolbar_items: Option<Vec<Vec<String>>>,
    /// `key_value`: key column label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_label: Option<String>,
    /// `key_value`: value column label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_label: Option<String>,
    /// `key_value`: key placeholder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_placeholder: Option<String>,
    /// `key_value`: value placeholder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_placeholder: Option<String>,
    /// `key_value`: add-row button label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add_label: Option<String>,
    /// `file`: accepted MIME types (`image/*`) and extensions (`.csv`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accept: Option<Vec<String>>,
    /// `file`: largest upload in bytes, at least 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_size: Option<u64>,
    /// `file`, `media_gallery`: stored media already attached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub existing: Option<Vec<Media>>,
    /// `media_gallery`: collection name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<String>,
    /// `media_gallery`: items can be reordered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sortable: Option<bool>,
    /// `file` with `multiple`, `media_gallery`: most items, kept and new together, at least 1
    /// (D69).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_files: Option<u32>,
    /// `component`: registered component name (`^[A-Z][A-Za-z0-9]*$`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component: Option<String>,
    /// `component`: JSON props.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub props: Option<serde_json::Map<String, serde_json::Value>>,
    /// `tags`: labels offered; with `allowCreate: false` the only ones accepted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestions: Option<Vec<String>>,
    /// `tags`: whether labels outside `suggestions` are accepted (default `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_create: Option<bool>,
    /// `tags`, `text_list`: most items, at least 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_items: Option<u32>,
    /// `group`, `repeater` (D121, D122): the child fields, 1 to 50. Children the actor may not
    /// see are left out when sent.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::nested::visible_children"
    )]
    pub fields: Option<Vec<Field>>,

    #[serde(skip)]
    gate: Gate,
    /// Set by `.not_secret()`: the name only looks like a secret (XIT-154).
    #[serde(skip)]
    pub(crate) not_secret: bool,
}

gate_builders!(Field);

impl Field {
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

    /// Whether a save writes this field: sent to the actor (its `.can` gates resolved and
    /// held), visible, and neither readonly, disabled nor masked
    /// ([`SaveRequest::values_to_write`](crate::SaveRequest::values_to_write)).
    #[must_use]
    pub fn is_written(&self) -> bool {
        crate::validate::writes(self)
    }
}

macro_rules! num_setters {
    ($( $(#[$meta:meta])* $name:ident: $ty:ty ),+ $(,)?) => {
        $(
            $(#[$meta])*
            #[must_use]
            pub fn $name(mut self, value: $ty) -> Self {
                self.$name = Some(value);
                self
            }
        )+
    };
}

macro_rules! setters {
    ($( $(#[$meta:meta])* $name:ident: $field:ident = $ty:ty ),+ $(,)?) => {
        $(
            $(#[$meta])*
            #[must_use]
            pub fn $name(mut self, value: impl Into<$ty>) -> Self {
                self.$field = Some(value.into());
                self
            }
        )+
    };
}

impl Field {
    /// Why this field may not be sent, if it may not:
    ///
    /// - a password input with `trim: true`;
    /// - an `attrs` key that is an event handler (`on*`) or `style`, or not an attribute name
    ///   ([`is_attr_name`](crate::is_attr_name)), or an `attrs` value that is not a string,
    ///   number or boolean (`common.schema.json#/$defs/attrs`);
    /// - a `value` attribute on a password input, which would pre-fill it (D20);
    /// - a `min`, `max` or `step` that is not a safe integer or a canonical decimal string (D68),
    ///   or a `step` that is not positive;
    /// - a masked field without a `mask` or `readonly: true`;
    /// - a `size` outside 1 to 12, or a `dependsOn` entry that is not a name or is listed twice;
    /// - an empty `translatable` list, or one that lists a locale twice;
    /// - `translatable` on a type D71 does not translate ([`translates`](crate::translates)).
    /// - a `generator` that is not a name, or on a type other than `text` (D81);
    /// - `tags` `suggestions` that are empty, longer than 255 characters or listed twice (D60,
    ///   D112 item 10).
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let password = self.input_type == Some(InputType::Password);
        if let Some(suggestions) = &self.suggestions {
            if let Some(bad) = suggestions
                .iter()
                .find(|label| label.is_empty() || label.chars().count() > 255)
            {
                return Some(format!(
                    "field {:?}: tag suggestion `{}` is empty or longer than 255 characters \
                     (D112)",
                    self.name,
                    bad.escape_debug()
                ));
            }
            if let Some(problem) = crate::serde_util::duplicate("`suggestions`", suggestions) {
                return Some(format!("field {:?}: {problem} (D112)", self.name));
            }
        }
        if let Some(size) = self.size.filter(|size| !(1..=12).contains(size)) {
            return Some(format!(
                "field {:?}: size {size} is not 1 to 12 grid columns",
                self.name
            ));
        }
        if let Some(depends_on) = &self.depends_on {
            if let Some(name) = depends_on.iter().find(|name| !crate::is_name(name)) {
                return Some(format!(
                    "field {:?}: `dependsOn` entry `{}` is not a field name",
                    self.name,
                    name.escape_debug()
                ));
            }
            if let Some(problem) = crate::serde_util::duplicate("`dependsOn`", depends_on) {
                return Some(format!("field {:?}: {problem}", self.name));
            }
        }
        if let Some(Some(locales)) = &self.translatable {
            if locales.is_empty() {
                return Some(format!(
                    "field {:?}: `translatable` lists no locale (minItems 1; `null` for none)",
                    self.name
                ));
            }
            if let Some(problem) = crate::serde_util::duplicate("`translatable`", locales) {
                return Some(format!("field {:?}: {problem}", self.name));
            }
            if !crate::translates(self) {
                return Some(format!(
                    "field {:?}: this type has no translatable value (D71)",
                    self.name
                ));
            }
        }
        if let Some(generator) = &self.generator {
            let well_formed = generator
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_lowercase())
                && generator
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
            if !well_formed || self.field_type != FieldType::Text {
                return Some(format!(
                    "field {:?}: `generator` is a name (`^[a-z][a-z0-9_]*$`) on a text field (D81)",
                    self.name
                ));
            }
        }
        if password && self.trim == Some(true) {
            return Some(format!(
                "password input {:?} must not be trimmed (trim must be false or absent)",
                self.name
            ));
        }
        // A masked field shows the mask string read-only; any submitted value is ignored.
        if self.masked == Some(true) && (self.mask.is_none() || self.readonly != Some(true)) {
            return Some(format!(
                "masked field {:?} needs a `mask` and `readonly: true`",
                self.name
            ));
        }
        if let Some(problem) = self.type_problem() {
            return Some(format!("field {:?}: {problem}", self.name));
        }
        if let Some(problem) = crate::nested::field_problem(self) {
            return Some(format!("field {:?}: {problem}", self.name));
        }
        if [&self.create, &self.edit]
            .into_iter()
            .filter_map(|form_ref| form_ref.as_ref()?.as_ref())
            .any(FormRef::is_keyless)
        {
            return Some(format!(
                "field {:?}: `keyless` is only for the modal ref of a global command (D95)",
                self.name
            ));
        }
        if self.field_type != FieldType::AsyncSelect && self.child_refs().next().is_some() {
            return Some(format!(
                "field {:?}: `fillFrom` and `parent` are only for the create / edit refs of an \
                 async_select field (D73)",
                self.name
            ));
        }
        for (key, value) in self.attrs.iter().flatten() {
            if !crate::common::is_attr_name(key) {
                return Some(format!(
                    "field {:?}: `attrs` key `{}` is not allowed (no `on*` event handler, no \
                     `style`)",
                    self.name,
                    key.escape_debug()
                ));
            }
            if value.is_null() || value.is_array() || value.is_object() {
                return Some(format!(
                    "field {:?}: `attrs.{key}` must be a string, number or boolean",
                    self.name
                ));
            }
            if password && key.eq_ignore_ascii_case("value") {
                return Some(format!(
                    "password input {:?} must not carry a value, also not in `attrs` (D20)",
                    self.name
                ));
            }
        }
        None
    }
}

impl Field {
    /// The `create` and `edit` refs that carry `fillFrom` or `parent` (D73), with `"create"` or
    /// `"edit"`.
    pub(crate) fn child_refs(&self) -> impl Iterator<Item = (&'static str, &FormRef)> {
        [("create", &self.create), ("edit", &self.edit)]
            .into_iter()
            .filter_map(|(which, form_ref)| Some((which, form_ref.as_ref()?.as_ref()?)))
            .filter(|(_, form_ref)| form_ref.is_child_ref())
    }

    /// The rules of the field's own type: the encoding of `min`, `max` and `step`, the
    /// `async_select` source and limit, money currencies and precision, phone regions.
    fn type_problem(&self) -> Option<String> {
        let bounds = [("min", &self.min), ("max", &self.max), ("step", &self.step)];
        for (key, bound) in bounds {
            let Some(bound) = bound else { continue };
            // D122: a repeater's row bounds are checked with its other rules.
            if self.field_type == FieldType::Repeater && key != "step" {
                continue;
            }
            let problem = match (self.field_type, bound) {
                (FieldType::Money, Bound::Text(amount)) => match parse_amount(amount) {
                    Err(error) => Some(format!("`{key}` `{amount}` is not an amount: {error}")),
                    Ok(value) if key == "step" && value <= rust_decimal::Decimal::ZERO => {
                        Some("a `step` must be greater than zero".to_owned())
                    }
                    Ok(_) => None,
                },
                (FieldType::Money, Bound::Number(_)) => {
                    Some(format!("a money `{key}` is an amount string (\"0.00\")"))
                }
                (FieldType::Datetime, Bound::Text(date)) if key != "step" => Date::parse(date)
                    .is_none()
                    .then(|| format!("`{key}` `{date}` is not a date `YYYY-MM-DD`")),
                (FieldType::Datetime, _) => Some(format!("a datetime `{key}` is a date string")),
                (FieldType::Text, Bound::Number(Figure::Int(int))) => (key == "step"
                    && i64::from(*int) <= 0)
                    .then(|| "a `step` must be greater than zero".to_owned()),
                // D68: a fraction is a canonical decimal string; a step is positive.
                (FieldType::Text, Bound::Number(Figure::Decimal(text)) | Bound::Text(text)) => {
                    match crate::number::parse_canonical_decimal(text) {
                        Err(_) => Some(format!(
                            "`{key}` `{}` is not a safe integer or a canonical decimal string",
                            text.escape_debug()
                        )),
                        Ok(value) if key == "step" && value.is_sign_negative() => {
                            Some("a `step` must be greater than zero".to_owned())
                        }
                        Ok(_) => None,
                    }
                }
                (_, _) => Some(format!(
                    "`{key}` is only on `text`, `money` and `datetime` fields"
                )),
            };
            if problem.is_some() {
                return problem;
            }
        }
        if self.field_type == FieldType::AsyncSelect {
            match &self.source {
                None => return Some("an `async_select` needs a `source`".into()),
                Some(source) if !crate::is_name(&source.options) => {
                    return Some(format!(
                        "options name `{}` is not a plain name",
                        source.options.escape_debug()
                    ));
                }
                Some(_) => {}
            }
        }
        if let Some(limit) = self.limit.filter(|limit| !(1..=100).contains(limit)) {
            return Some(format!("`limit` {limit} is outside 1..=100"));
        }
        if let Some(precision) = self.precision.filter(|precision| *precision > 8) {
            return Some(format!("`precision` {precision} is outside 0..=8"));
        }
        if let Some(currencies) = &self.currencies {
            if currencies.is_empty() {
                return Some("`currencies` lists no currency".into());
            }
            let codes: Vec<String> = currencies.iter().map(ToString::to_string).collect();
            if let Some(problem) = crate::serde_util::duplicate("`currencies`", &codes) {
                return Some(problem);
            }
        }
        if self.masked == Some(true) && self.confirmation == Some(true) {
            return Some("a masked field has no `_confirmation` input (D113)".into());
        }
        if self.non_geographic.is_some() && self.field_type != FieldType::Phone {
            return Some("`nonGeographic` is only on `phone` fields (D114)".into());
        }
        let region =
            |code: &String| code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase());
        if let Some(country) = self.country.as_ref().filter(|code| !region(code)) {
            return Some(format!(
                "`country` `{}` is not a region code",
                country.escape_debug()
            ));
        }
        if let Some(countries) = &self.countries {
            if countries.is_empty() || !countries.iter().all(region) {
                return Some("`countries` lists region codes (`UA`), at least one".into());
            }
            if let Some(problem) = crate::serde_util::duplicate("`countries`", countries) {
                return Some(problem);
            }
        }
        let long =
            |text: &Option<String>| text.as_ref().is_some_and(|text| text.chars().count() > 64);
        if long(&self.format) || long(&self.time_format) {
            return Some("a display pattern has at most 64 characters".into());
        }
        self.editor_problem()
    }

    /// Rules of the editor, upload and component types.
    fn editor_problem(&self) -> Option<String> {
        let items = self.toolbar.iter().flatten();
        let groups = self.toolbar_items.iter().flatten().flatten();
        if let Some(item) = items.chain(groups).find(|item| !is_toolbar_item(item)) {
            return Some(format!(
                "toolbar item `{}` is not `^[a-z][a-zA-Z0-9_-]*$`",
                item.escape_debug()
            ));
        }
        if let Some(accept) = self
            .accept
            .iter()
            .flatten()
            .find(|accept| !is_accept(accept))
        {
            return Some(format!(
                "`accept` `{}` is not a MIME type or an extension",
                accept.escape_debug()
            ));
        }
        let tags = self.field_type == FieldType::Tags;
        if !tags && (self.suggestions.is_some() || self.allow_create.is_some()) {
            return Some("`suggestions` and `allowCreate` belong to a `tags` field".into());
        }
        if self.add_label.is_some()
            && !matches!(
                self.field_type,
                FieldType::KeyValue | FieldType::TextList | FieldType::Repeater
            )
        {
            return Some(
                "`addLabel` belongs to a `key_value`, `text_list` or `repeater` field".into(),
            );
        }
        if self.max_items.is_some() && !tags && self.field_type != FieldType::TextList {
            return Some("`maxItems` belongs to a `tags` or `text_list` field".into());
        }
        let upload = matches!(self.field_type, FieldType::File | FieldType::MediaGallery);
        if self.max_files.is_some() && !upload {
            return Some("`maxFiles` belongs to a `file` or `media_gallery` field".into());
        }
        // D69 item 10: an upload field has no masked value.
        if upload && (self.masked.is_some() || self.mask.is_some()) {
            return Some("`masked` and `mask` are not defined for upload fields (D69)".into());
        }
        // D69 item 7: a single file keeps at most one stored media.
        if self.field_type == FieldType::File
            && self.multiple != Some(true)
            && self
                .existing
                .as_ref()
                .is_some_and(|existing| existing.len() > 1)
        {
            return Some("a `file` without `multiple` has at most one `existing` media".into());
        }
        if self.max_size == Some(0) || self.max_files == Some(0) || self.max_items == Some(0) {
            return Some("`maxSize`, `maxFiles` and `maxItems` are at least 1".into());
        }
        if let Some(collection) = self
            .collection
            .as_ref()
            .filter(|name| !crate::is_name(name))
        {
            return Some(format!(
                "collection `{}` is not a name",
                collection.escape_debug()
            ));
        }
        let labels = [
            &self.key_label,
            &self.value_label,
            &self.key_placeholder,
            &self.value_placeholder,
            &self.add_label,
        ];
        if labels
            .into_iter()
            .flatten()
            .any(|text| text.chars().count() > crate::common::MAX_PLAIN_TEXT)
        {
            return Some("a `key_value` label is longer than 4000 characters".into());
        }
        match (&self.component, self.field_type) {
            (None, FieldType::Component) => Some("a component field needs `component`".into()),
            (Some(name), _) if !crate::common::is_component_name(name) => Some(format!(
                "`{}` is not a component name (`^[A-Z][A-Za-z0-9]*$`)",
                name.escape_debug()
            )),
            _ => None,
        }
    }
}

impl Serialize for Field {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        // D121, D122: a group or repeater goes out as this actor gets it, wherever it is sent.
        if self.is_nested() {
            let settled = crate::nested::settle(self)
                .map_err(serde::ser::Error::custom)?
                .ok_or_else(|| {
                    serde::ser::Error::custom(format!(
                        "{} {:?} has no child left to send; leave it out (D121)",
                        self.field_type, self.name
                    ))
                })?;
            return Field::serialize(&settled, serializer);
        }
        Field::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Field {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let field = Field::deserialize(deserializer)?;
        match field.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(field),
        }
    }
}

impl Field {
    /// A field of `field_type` named `name`.
    pub fn new(field_type: FieldType, name: impl ColumnRef) -> Self {
        Self {
            field_type,
            name: name.into_column_name(),
            label: None,
            help: None,
            placeholder: None,
            required: None,
            disabled: None,
            readonly: None,
            visible: None,
            size: None,
            class: None,
            attrs: None,
            rules: None,
            depends_on: None,
            disable_until_dependencies_set: None,
            can: None,
            sensitive: None,
            masked: None,
            mask: None,
            revealable: None,
            translatable: None,
            prepend: None,
            append: None,
            autocomplete: None,
            input_type: None,
            min: None,
            max: None,
            step: None,
            min_length: None,
            max_length: None,
            generator: None,
            trim: None,
            confirmation: None,
            current_password: None,
            rows: None,
            variant: None,
            options: None,
            multiple: None,
            searchable: None,
            nullable: None,
            inline: None,
            source: None,
            tree: None,
            min_input_length: None,
            limit: None,
            selected: None,
            search: None,
            create: None,
            edit: None,
            time: None,
            format: None,
            time_format: None,
            mode: None,
            allow_clear: None,
            seconds: None,
            currency: None,
            currencies: None,
            precision: None,
            lazy: None,
            country: None,
            countries: None,
            non_geographic: None,
            toolbar: None,
            min_height: None,
            initial_edit_type: None,
            preview_style: None,
            height: None,
            toolbar_items: None,
            key_label: None,
            value_label: None,
            key_placeholder: None,
            value_placeholder: None,
            add_label: None,
            fields: None,
            accept: None,
            max_size: None,
            existing: None,
            collection: None,
            sortable: None,
            max_files: None,
            component: None,
            props: None,
            suggestions: None,
            allow_create: None,
            max_items: None,
            gate: Gate::default(),
            not_secret: false,
        }
    }

    /// `text` field without an `inputType`.
    pub fn text(name: impl ColumnRef) -> Self {
        Self::new(FieldType::Text, name)
    }

    /// `text` field with `inputType`.
    pub fn input(input_type: InputType, name: impl ColumnRef) -> Self {
        Self::text(name).input_type(input_type)
    }

    /// `text` field with `inputType: email`.
    pub fn email(name: impl ColumnRef) -> Self {
        Self::input(InputType::Email, name)
    }

    /// `text` field with `inputType: password` and `trim: false` (passwords are never trimmed).
    /// Named `current_password`, it also sends `autocomplete: "current-password"`, which that
    /// input must (D51, D112 item 4).
    pub fn password(name: impl ColumnRef) -> Self {
        let field = Self::input(InputType::Password, name).trim(false);
        if field.name == "current_password" {
            field.autocomplete("current-password")
        } else {
            field
        }
    }

    /// `text` field with `inputType: hidden`.
    pub fn hidden(name: impl ColumnRef) -> Self {
        Self::input(InputType::Hidden, name)
    }

    /// `text` field with `inputType: number`.
    pub fn number(name: impl ColumnRef) -> Self {
        Self::input(InputType::Number, name)
    }

    /// `textarea` field.
    pub fn textarea(name: impl ColumnRef) -> Self {
        Self::new(FieldType::Textarea, name)
    }

    /// `boolean` field (switch by default in the renderer).
    pub fn boolean(name: impl ColumnRef) -> Self {
        Self::new(FieldType::Boolean, name)
    }

    /// Single checkbox: `boolean` with `variant: checkbox` (§8.12).
    pub fn checkbox(name: impl ColumnRef) -> Self {
        Self::boolean(name).variant(BooleanVariant::Checkbox)
    }

    /// Checkbox group with options.
    pub fn checkbox_group(
        name: impl ColumnRef,
        options: impl IntoIterator<Item = SelectOption>,
    ) -> Self {
        Self::new(FieldType::Checkbox, name).options(options)
    }

    /// `select` field with options.
    pub fn select(name: impl ColumnRef, options: impl IntoIterator<Item = SelectOption>) -> Self {
        Self::new(FieldType::Select, name).options(options)
    }

    /// `radio` field with options.
    pub fn radio(name: impl ColumnRef, options: impl IntoIterator<Item = SelectOption>) -> Self {
        Self::new(FieldType::Radio, name).options(options)
    }

    setters! {
        /// Label.
        label: label = String,
        /// Help text.
        help: help = String,
        /// CSS utility classes.
        class: class = String,
        /// HTML autocomplete token, e.g. `username`, `current-password`, `new-password`.
        autocomplete: autocomplete = String,
        /// `text`: input type.
        input_type: input_type = InputType,
        /// `boolean`: variant.
        variant: variant = BooleanVariant,
        /// `datetime`: display pattern (CLDR).
        format: format = String,
        /// `datetime`: time display pattern.
        time_format: time_format = String,
        /// `text`: the name of a server-side value generator (D81), never code or a template.
        /// The form answers `POST {endpoint}/generate/{name}` for it
        /// ([`GenerateRequest`](crate::GenerateRequest)); allowlist generators per field and form.
        generator: generator = String,
    }

    num_setters! {
        /// Width on the 12-column grid (1..=12).
        size: u8,
        /// `text`: minimum length.
        min_length: u32,
        /// `text`, `textarea`: maximum length.
        max_length: u32,
        /// `textarea`: rows.
        rows: u32,
        /// `text`, `textarea`: trim the value (never `true` for passwords).
        trim: bool,
        /// `async_select`: characters typed before options load.
        min_input_length: u32,
        /// `async_select`: options per page, 1 to 100.
        limit: u32,
        /// `async_select`: options form a tree.
        tree: bool,
        /// `datetime`, `time`: a clear control.
        allow_clear: bool,
        /// `time`: with seconds.
        seconds: bool,
        /// `money`: scale above the currency exponent, 0 to 8.
        precision: u8,
        /// `money`: update the value on blur.
        lazy: bool,
    }

    /// Minimum: an integer for a `text` number input, a [`Money`] for `money` (its amount),
    /// a [`Date`] for `datetime`.
    #[must_use]
    pub fn min(mut self, min: impl Into<Bound>) -> Self {
        self.min = Some(min.into());
        self
    }

    /// Maximum, as [`min`](Self::min).
    #[must_use]
    pub fn max(mut self, max: impl Into<Bound>) -> Self {
        self.max = Some(max.into());
        self
    }

    /// Step, greater than zero, as [`min`](Self::min) (`text` and `money`).
    #[must_use]
    pub fn step(mut self, step: impl Into<Bound>) -> Self {
        self.step = Some(step.into());
        self
    }

    /// `async_select` field whose options come from `GET {endpoint}/options/{options}`.
    pub fn async_select(name: impl ColumnRef, options: impl Into<String>) -> Self {
        let mut field = Self::new(FieldType::AsyncSelect, name);
        field.source = Some(OptionsSource::new(options));
        field
    }

    /// `datetime` field holding a date (`YYYY-MM-DD`); [`with_time`](Self::with_time) makes it
    /// hold UTC instants.
    pub fn date(name: impl ColumnRef) -> Self {
        Self::new(FieldType::Datetime, name)
    }

    /// `time` field.
    pub fn time(name: impl ColumnRef) -> Self {
        Self::new(FieldType::Time, name)
    }

    /// `money` field in `currency`.
    pub fn money(name: impl ColumnRef, currency: Currency) -> Self {
        let mut field = Self::new(FieldType::Money, name);
        field.currency = Some(currency);
        field
    }

    /// `phone` field.
    pub fn phone(name: impl ColumnRef) -> Self {
        Self::new(FieldType::Phone, name)
    }

    /// `rich_text` field.
    pub fn rich_text(name: impl ColumnRef) -> Self {
        Self::new(FieldType::RichText, name)
    }

    /// `markdown` field.
    pub fn markdown(name: impl ColumnRef) -> Self {
        Self::new(FieldType::Markdown, name)
    }

    /// `key_value` field.
    pub fn key_value(name: impl ColumnRef) -> Self {
        Self::new(FieldType::KeyValue, name)
    }

    /// `file` field accepting `accept` (MIME types such as `image/*`, or `.csv` extensions).
    pub fn file<I, S>(name: impl ColumnRef, accept: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut field = Self::new(FieldType::File, name);
        let accept: Vec<String> = accept.into_iter().map(Into::into).collect();
        field.accept = (!accept.is_empty()).then_some(accept);
        field
    }

    /// `media_gallery` field of the `collection`.
    pub fn media_gallery(name: impl ColumnRef, collection: impl Into<String>) -> Self {
        let mut field = Self::new(FieldType::MediaGallery, name);
        field.collection = Some(collection.into());
        field
    }

    /// `component` field rendering the registered client component `component`.
    pub fn component(name: impl ColumnRef, component: impl Into<String>) -> Self {
        let mut field = Self::new(FieldType::Component, name);
        field.component = Some(component.into());
        field
    }

    /// `file`, `media_gallery`: stored media already attached.
    #[must_use]
    pub fn existing(mut self, existing: impl IntoIterator<Item = Media>) -> Self {
        self.existing = Some(existing.into_iter().collect());
        self
    }

    /// `file` with `multiple`, `media_gallery`: most items, kept and new together (D69).
    #[must_use]
    pub fn max_files(mut self, max_files: u32) -> Self {
        self.max_files = Some(max_files);
        self
    }

    /// `file`: largest upload in bytes.
    #[must_use]
    pub fn max_size(mut self, bytes: u64) -> Self {
        self.max_size = Some(bytes);
        self
    }

    /// `media_gallery`: the user can reorder the items; the list order is stored (D69).
    #[must_use]
    pub fn sortable(mut self) -> Self {
        self.sortable = Some(true);
        self
    }

    /// `tags` field; any label is accepted unless [`Field::only_suggestions`].
    pub fn tags(name: impl ColumnRef) -> Self {
        Self::new(FieldType::Tags, name)
    }

    /// `text_list` field.
    pub fn text_list(name: impl ColumnRef) -> Self {
        Self::new(FieldType::TextList, name)
    }

    /// `tags`: labels offered.
    #[must_use]
    pub fn suggestions<I, S>(mut self, suggestions: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.suggestions = Some(suggestions.into_iter().map(Into::into).collect());
        self
    }

    /// `tags`: accept only labels in `suggestions` (`allowCreate: false`).
    #[must_use]
    pub fn only_suggestions(mut self) -> Self {
        self.allow_create = Some(false);
        self
    }

    /// `tags`, `text_list`: most items.
    #[must_use]
    pub fn max_items(mut self, max_items: u32) -> Self {
        self.max_items = Some(max_items);
        self
    }

    /// Cleans the submitted value of a `tags` or `text_list` field as D60 says, or gives the
    /// 422 errors: `null` or absent is `[]`; each item is trimmed of Unicode White_Space,
    /// empty items are dropped, and `tags` drops exact duplicates (the first wins). Under
    /// `<name>`: a value that is not an array, more than [`MAX_STRING_LIST_ITEMS`] items as sent,
    /// more than `maxItems` after cleaning. Under `<name>.<index>` (the index as sent): an item
    /// that is not a string, holds a control character, is longer than 255 code points after
    /// the trim, or is not a suggestion of a `tags` field with `allowCreate: false` (compared
    /// exactly and case-sensitively with the trimmed item). Meant for `tags` and `text_list`
    /// fields: on another type it cleans as `text_list` does.
    ///
    /// ```
    /// use serde_json::json;
    /// use xitekit_core::Field;
    ///
    /// let tags = Field::tags("labels");
    /// let value = json!([" new ", "", "sale", "new"]);
    /// assert_eq!(tags.string_list(Some(&value)).unwrap(), ["new", "sale"]);
    /// let closed = Field::tags("labels").suggestions(["vip"]).only_suggestions();
    /// let errors = closed.string_list(Some(&json!(["vip", "x"]))).unwrap_err();
    /// assert!(errors.errors.contains_key("labels.1"));
    /// ```
    ///
    /// # Errors
    ///
    /// The [`ValidationError`](crate::ValidationError) to answer as a 422.
    pub fn string_list(
        &self,
        value: Option<&serde_json::Value>,
    ) -> Result<Vec<String>, crate::ValidationError> {
        let name = &self.name;
        let items = match value {
            None | Some(serde_json::Value::Null) => return Ok(vec![]),
            Some(serde_json::Value::Array(items)) => items,
            Some(_) => {
                return Err(crate::validation_error(
                    name.clone(),
                    crate::lang::text("Must be a list of texts.", &[]),
                ));
            }
        };
        if items.len() > MAX_STRING_LIST_ITEMS {
            return Err(crate::validation_error(
                name.clone(),
                crate::lang::text("At most :max items.", &[("max", &MAX_STRING_LIST_ITEMS)]),
            ));
        }
        let closed = self.field_type == FieldType::Tags && self.allow_create == Some(false);
        let suggested = |item: &str| {
            self.suggestions
                .iter()
                .flatten()
                .any(|suggestion| suggestion == item)
        };
        let mut errors = crate::ValidationError::new();
        let mut cleaned: Vec<String> = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let key = format!("{name}.{index}");
            let Some(text) = item.as_str() else {
                errors = errors.error(key, crate::lang::text("Must be a text.", &[]));
                continue;
            };
            let text = text.trim();
            if text.chars().any(char::is_control) {
                errors = errors.error(
                    key,
                    crate::lang::text("Must not hold control characters.", &[]),
                );
            } else if text.chars().count() > MAX_STRING_LIST_ITEM {
                errors = errors.error(
                    key,
                    crate::lang::text(
                        "At most :max characters.",
                        &[("max", &MAX_STRING_LIST_ITEM)],
                    ),
                );
            } else if text.is_empty() {
            } else if closed && !suggested(text) {
                errors = errors.error(
                    key,
                    crate::lang::text("Is not one of the offered labels.", &[]),
                );
            } else if self.field_type != FieldType::Tags || !cleaned.iter().any(|seen| seen == text)
            {
                cleaned.push(text.to_owned());
            }
        }
        if let Some(max) = self.max_items
            && cleaned.len() > usize::try_from(max).unwrap_or(usize::MAX)
        {
            errors = errors.error(
                name.clone(),
                crate::lang::choice(max, "At most :count item.", "At most :count items.", &[]),
            );
        }
        if errors.is_empty() {
            Ok(cleaned)
        } else {
            Err(errors)
        }
    }

    /// `component`: JSON props.
    #[must_use]
    pub fn props(mut self, props: serde_json::Map<String, serde_json::Value>) -> Self {
        self.props = Some(props);
        self
    }

    /// `async_select`: labels of the current value, resolved through the field's options scope
    /// ([`selected`](crate::selected)), so a label shows only for a value the actor could
    /// pick (XIT-158).
    #[must_use]
    pub fn selected(mut self, selected: crate::Selected) -> Self {
        self.selected = Some(selected.into_options());
        self
    }

    /// `async_select`: the form that creates an option.
    #[must_use]
    pub fn create(mut self, form: FormRef) -> Self {
        self.create = Some(Some(form));
        self
    }

    /// `async_select`: the form that edits the chosen option.
    #[must_use]
    pub fn edit(mut self, form: FormRef) -> Self {
        self.edit = Some(Some(form));
        self
    }

    /// `async_select`: how the options endpoint searches.
    #[must_use]
    pub fn search(mut self, search: SearchSpec) -> Self {
        self.search = Some(search);
        self
    }

    /// `datetime`: hold UTC instants (`time: true`).
    #[must_use]
    pub fn with_time(mut self) -> Self {
        self.time = Some(true);
        self
    }

    /// `datetime`: `{from, to}` values.
    #[must_use]
    pub fn range(mut self) -> Self {
        self.mode = Some(DateMode::Range);
        self
    }

    /// `money`: currencies the user may pick.
    #[must_use]
    pub fn currencies(mut self, currencies: impl IntoIterator<Item = Currency>) -> Self {
        self.currencies = Some(currencies.into_iter().collect());
        self
    }

    /// `phone`: default region for national input.
    #[must_use]
    pub fn country(mut self, country: impl Into<String>) -> Self {
        self.country = Some(country.into());
        self
    }

    /// `phone`: accept non-geographic numbers (+800, +808, +870, +878, +881, +882, +883, +888,
    /// +979), sent as [`Phone::non_geographic`](crate::Phone::non_geographic) with
    /// `country: null` (D114). Never on an `auth.*` or `profile.*` form: a phone account needs a
    /// number with a region. Such a number is no SMS or call destination unless the application
    /// has its own sender policy for these codes (+979 is premium-rate). Set it only once every
    /// renderer you serve is on spec 0.7.0-alpha.2 or later.
    #[must_use]
    pub fn non_geographic(mut self) -> Self {
        self.non_geographic = Some(true);
        self
    }

    /// Whether the field accepts non-geographic numbers (`nonGeographic: true`, D114).
    #[must_use]
    pub fn accepts_non_geographic(&self) -> bool {
        self.field_type == FieldType::Phone && self.non_geographic == Some(true)
    }

    /// D114 item 2: `Some("non_geographic")` when `value` (a submitted or stored value of this
    /// `phone` field) holds a non-geographic number although the field does not accept one, so
    /// a save handler refuses it like typed input (a `422` under the field). Lists are read item
    /// by item. On a group or repeater it reports a stray child value at any depth without its
    /// path; [`Field::nested_errors`] reports it under the child's own key. A stored value that
    /// fails here is sent as `null` ([`Field::sendable_phone_value`]).
    #[must_use]
    pub fn phone_value_problem(&self, value: &serde_json::Value) -> Option<&'static str> {
        self.stray_non_geographic(value).then_some("non_geographic")
    }

    /// D114 item 2: `value` as this field may send it: `null` when it holds a non-geographic
    /// number the field does not accept (the option was dropped while stored values remain),
    /// else `value` unchanged. On a group or repeater, only the stray child values become
    /// `null`.
    #[must_use]
    pub fn sendable_phone_value(&self, value: serde_json::Value) -> serde_json::Value {
        if self.is_nested() {
            return self.sendable_nested_phones(value);
        }
        if self.stray_non_geographic(&value) {
            serde_json::Value::Null
        } else {
            value
        }
    }

    /// A group or repeater value with every stray phone child value set to `null`.
    fn sendable_nested_phones(&self, value: serde_json::Value) -> serde_json::Value {
        let row = |object: serde_json::Map<String, serde_json::Value>| {
            serde_json::Value::Object(
                object
                    .into_iter()
                    .map(|(name, inner)| {
                        let inner = match self.children().iter().find(|child| child.name == name) {
                            Some(child) => child.sendable_phone_value(inner),
                            None => inner,
                        };
                        (name, inner)
                    })
                    .collect(),
            )
        };
        match value {
            serde_json::Value::Object(object) if self.field_type == FieldType::Group => row(object),
            serde_json::Value::Array(rows) if self.field_type == FieldType::Repeater => {
                serde_json::Value::Array(
                    rows.into_iter()
                        .map(|item| match item {
                            serde_json::Value::Object(object) => row(object),
                            other => other,
                        })
                        .collect(),
                )
            }
            other => other,
        }
    }

    /// Whether this field, or any child of a group or repeater at any depth, accepts
    /// non-geographic numbers (D114).
    pub(crate) fn any_accepts_non_geographic(&self) -> bool {
        self.accepts_non_geographic()
            || self.children().iter().any(Self::any_accepts_non_geographic)
    }

    /// D114: a value of this `phone` field holds a non-geographic number (`country: null`, or a
    /// non-geographic calling code) although the field does not accept one. Lists are read
    /// item by item.
    pub(crate) fn stray_non_geographic(&self, value: &serde_json::Value) -> bool {
        if self.is_nested() {
            return self.stray_nested_phone(value);
        }
        if self.field_type != FieldType::Phone || self.accepts_non_geographic() {
            return false;
        }
        let stray = |value: &serde_json::Value| {
            value.as_object().is_some_and(|phone| {
                phone.get("country").is_some_and(serde_json::Value::is_null)
                    || phone
                        .get("number")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(crate::is_non_geographic)
            })
        };
        match value {
            serde_json::Value::Array(items) => items.iter().any(stray),
            other => stray(other),
        }
    }

    /// D114 inside a group or repeater: a child phone value, at any depth, that the child
    /// does not accept. Keys that name no child are left to the shape check (D121).
    fn stray_nested_phone(&self, value: &serde_json::Value) -> bool {
        let row = |object: &serde_json::Map<String, serde_json::Value>| {
            object.iter().any(|(name, inner)| {
                self.children()
                    .iter()
                    .find(|child| child.name == *name)
                    .is_some_and(|child| child.stray_non_geographic(inner))
            })
        };
        match value {
            serde_json::Value::Object(object) if self.field_type == FieldType::Group => row(object),
            serde_json::Value::Array(rows) if self.field_type == FieldType::Repeater => {
                rows.iter().any(|item| item.as_object().is_some_and(row))
            }
            _ => false,
        }
    }

    /// `phone`: regions offered in the picker.
    #[must_use]
    pub fn countries(mut self, countries: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.countries = Some(countries.into_iter().map(Into::into).collect());
        self
    }

    /// Placeholder.
    #[must_use]
    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(Some(placeholder.into()));
        self
    }

    /// Mark required.
    #[must_use]
    pub fn required(mut self) -> Self {
        self.required = Some(true);
        self
    }

    /// Send `disabled: true` unless `enabled` holds (for example a permission check).
    #[must_use]
    pub fn disabled_unless(mut self, enabled: bool) -> Self {
        if !enabled {
            self.disabled = Some(true);
        }
        self
    }

    /// A translatable value in `locales` (D71: `{locale: value}`, each a value of the field
    /// type; errors under `name.locale`); send it with
    /// [`translations_value`](crate::translations_value) and read the saved value with
    /// [`sent_translations`](crate::sent_translations). Only the types of
    /// [`translates`](crate::translates) can be translatable.
    #[must_use]
    pub fn translatable(mut self, locales: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.translatable = Some(Some(locales.into_iter().map(Into::into).collect()));
        self
    }

    /// The value in `values` is already masked with `mask` for this actor (§6a.6): the field
    /// is read-only, and the form's value for it is `null` or a string of the mask's shape
    /// ([`Mask::apply`]).
    #[must_use]
    pub fn masked(mut self, mask: Mask) -> Self {
        self.masked = Some(true);
        self.mask = Some(mask);
        self.readonly = Some(true);
        self
    }

    /// Send `readonly: true` unless `editable` holds (view-only access, §6a.6).
    #[must_use]
    pub fn readonly_unless(mut self, editable: bool) -> Self {
        if !editable {
            self.readonly = Some(true);
        }
        self
    }

    /// An extra input attribute (`attrs`), such as `inputmode` or `maxlength`. Event handlers
    /// (`on*`) and `style` fail serialization, as does `value` on a password input.
    #[must_use]
    pub fn attr(mut self, name: impl Into<String>, value: impl Into<serde_json::Value>) -> Self {
        self.attrs
            .get_or_insert_with(BTreeMap::new)
            .insert(name.into(), value.into());
        self
    }

    /// Client-side rule hints such as `required` or `max:120`.
    #[must_use]
    pub fn rules(mut self, rules: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.rules = Some(rules.into_iter().map(Into::into).collect());
        self
    }

    /// `select`, `checkbox`, `radio`: options.
    #[must_use]
    pub fn options(mut self, options: impl IntoIterator<Item = SelectOption>) -> Self {
        self.options = Some(options.into_iter().collect());
        self
    }

    /// `select`, `checkbox`, `async_select`, `file`: allow several values.
    #[must_use]
    pub fn multiple(mut self) -> Self {
        self.multiple = Some(true);
        self
    }

    /// `radio`: inline layout.
    #[must_use]
    pub fn inline(mut self) -> Self {
        self.inline = Some(true);
        self
    }

    /// `text` password: expects a `<name>_confirmation` value.
    #[must_use]
    pub fn confirmation(mut self) -> Self {
        self.confirmation = Some(true);
        self
    }

    /// `text` password: checked against the current password.
    #[must_use]
    pub fn current_password(mut self) -> Self {
        self.current_password = Some(true);
        self
    }

    /// The value this field starts with when the form has no value for it.
    #[must_use]
    pub fn empty_value(&self) -> serde_json::Value {
        match self.field_type {
            FieldType::Boolean => serde_json::Value::Bool(false),
            FieldType::Checkbox | FieldType::Select if self.multiple == Some(true) => {
                serde_json::Value::Array(vec![])
            }
            FieldType::Checkbox => serde_json::Value::Array(vec![]),
            FieldType::AsyncSelect | FieldType::File if self.multiple == Some(true) => {
                serde_json::Value::Array(vec![])
            }
            FieldType::MediaGallery | FieldType::Tags | FieldType::TextList => {
                serde_json::Value::Array(vec![])
            }
            FieldType::KeyValue => serde_json::Value::Object(serde_json::Map::new()),
            // D121: a group starts with its children's empty values.
            FieldType::Group => serde_json::Value::Object(
                self.children()
                    .iter()
                    .map(|child| (child.name.clone(), child.empty_value()))
                    .collect(),
            ),
            FieldType::Repeater => serde_json::Value::Array(vec![]),
            FieldType::Select
            | FieldType::Radio
            | FieldType::AsyncSelect
            | FieldType::Datetime
            | FieldType::Time
            | FieldType::Money
            | FieldType::Phone
            | FieldType::File
            | FieldType::Component => serde_json::Value::Null,
            FieldType::Text | FieldType::Textarea | FieldType::RichText | FieldType::Markdown => {
                serde_json::Value::String(String::new())
            }
        }
    }

    pub(crate) fn authorize<P: crate::Permissions + ?Sized>(&mut self, permissions: &P) {
        self.gate.authorize(permissions);
        for child in self.fields.iter_mut().flatten() {
            child.authorize(permissions);
        }
    }
}

/// The names of the fields of one form (or one command's parameter form) that are not sent,
/// so the fields that are sent never name them (§6a.6): not in `dependsOn`, not as a rule
/// parameter (`same:secret`), not as a `rulesClient` key or rule.
pub(crate) struct HiddenFields<'a>(Vec<&'a str>);

impl<'a> HiddenFields<'a> {
    /// The fields of `fields` that are not visible (unresolved ones included; serializing them
    /// fails anyway).
    pub(crate) fn of(fields: &'a [Field]) -> Self {
        Self(
            fields
                .iter()
                .filter(|field| !field.is_visible())
                .map(|field| field.name.as_str())
                .collect(),
        )
    }

    /// [`of`](Self::of) for the top-level fields of a form: a group or repeater left without a
    /// child for this actor counts as not sent too (D121), so nothing names it.
    pub(crate) fn of_form(fields: &'a [Field]) -> Self {
        let mut hidden = Self::of(fields);
        for field in fields {
            if field.is_visible() && !crate::nested::sent_at_all(field) {
                hidden.0.push(&field.name);
            }
        }
        hidden
    }

    /// Whether `name` is sent: not a hidden field nor the `_confirmation` input of one.
    pub(crate) fn sends(&self, name: &str) -> bool {
        !self.0.contains(&name)
            && !name
                .strip_suffix("_confirmation")
                .is_some_and(|base| self.0.contains(&base))
    }

    /// Whether `rule` (`name` or `name:p1,p2`) names no hidden field among its parameters.
    pub(crate) fn sends_rule(&self, rule: &str) -> bool {
        rule.split_once(':')
            .is_none_or(|(_, params)| params.split(',').all(|param| self.sends(param.trim())))
    }

    /// `field` as sent next to the others: without hidden names in `dependsOn` and `rules`.
    pub(crate) fn strip(&self, field: &Field) -> Field {
        let mut field = field.clone();
        if let Some(depends_on) = &mut field.depends_on {
            let sent = depends_on.len();
            depends_on.retain(|name| self.sends(name));
            // A list emptied here would still tell a hidden dependency from none.
            if depends_on.is_empty() && sent > 0 {
                field.depends_on = None;
                field.disable_until_dependencies_set = None;
            }
        }
        if let Some(rules) = &mut field.rules {
            let sent = rules.len();
            rules.retain(|rule| self.sends_rule(rule));
            // Like `dependsOn`: an emptied list would tell a dropped rule from none.
            if rules.is_empty() && sent > 0 {
                field.rules = None;
            }
        }
        // D73: a `fillFrom` source that is not sent is not named either.
        drop_fill_sources(&mut field, |source| !self.sends(source));
        field
    }
}

/// Remove the `fillFrom` entries of `field`'s `create` / `edit` refs whose source `drop` names,
/// and a `fillFrom` left empty.
pub(crate) fn drop_fill_sources(field: &mut Field, drop: impl Fn(&str) -> bool) {
    for form_ref in [&mut field.create, &mut field.edit]
        .into_iter()
        .filter_map(|form_ref| form_ref.as_mut()?.as_mut())
    {
        if let Some(fill_from) = &mut form_ref.fill_from {
            fill_from.retain(|_, source| !drop(source));
            if fill_from.is_empty() {
                form_ref.fill_from = None;
            }
        }
    }
}

/// Most items a `tags` or `text_list` value may have as sent (D60).
pub const MAX_STRING_LIST_ITEMS: usize = 1000;

/// Most code points of one `tags` or `text_list` item after the trim (D60).
pub const MAX_STRING_LIST_ITEM: usize = 255;

/// `^[a-z][a-zA-Z0-9_-]*$`.
fn is_toolbar_item(item: &str) -> bool {
    item.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && item
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `^([a-z]+/[a-z0-9.+*-]+|\.[a-z0-9]+)$`.
fn is_accept(accept: &str) -> bool {
    let lower_digit = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    match accept.split_once('/') {
        Some((kind, subtype)) => {
            !kind.is_empty()
                && kind.bytes().all(|b| b.is_ascii_lowercase())
                && !subtype.is_empty()
                && subtype
                    .bytes()
                    .all(|b| lower_digit(b) || b"._+*-".contains(&b))
        }
        None => accept
            .strip_prefix('.')
            .is_some_and(|ext| !ext.is_empty() && ext.bytes().all(lower_digit)),
    }
}

/// D51, D112 item 4: the password input named `current_password` of a form or of a command's
/// `fields` sends `autocomplete: "current-password"`. A `/resolve` patch and a bare field are
/// not checked.
pub(crate) fn current_password_problem(fields: &[Field]) -> Option<String> {
    fields
        .iter()
        .find(|field| {
            field.field_type == FieldType::Text
                && field.input_type == Some(InputType::Password)
                && field.name == "current_password"
                && field.autocomplete.as_deref() != Some("current-password")
        })
        .map(|_| {
            "the password input `current_password` sends `autocomplete: \"current-password\"` \
             (D51, D112)"
                .to_owned()
        })
}

//! Form fields (`field.schema.json`).
//!
//! Covered field types: `text` (all input types), `textarea`, `boolean`, `select`, `checkbox`,
//! `radio`. Other types (`async_select`, `datetime`, `time`, `money`, `phone`, `rich_text`,
//! `markdown`, `key_value`, `file`, `media_gallery`, `tags`, `text_list`, `component`) are
//! deferred: deserializing them fails instead of dropping keys.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::access::{Gate, gate_builders};
use crate::common::{Can, Mask, SelectOption};
use crate::number::{Figure, checked, positive_figure};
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
    /// Client-side rule hints.
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    /// `text`: number minimum, an integer (a JSON number). A fraction ([`Figure::Decimal`])
    /// fails to serialize and to read for now: the owner chose canonical decimal strings, but
    /// `field.schema.json` at the pinned spec still types the bounds `number` (spec open
    /// question 10), so neither encoding of a fraction is valid on both sides yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<Figure>,
    /// `text`: number maximum; encoded like [`min`](Self::min).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<Figure>,
    /// `text`: number step, greater than zero; encoded like [`min`](Self::min).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "positive_figure"
    )]
    pub step: Option<Figure>,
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
    /// `select`, `checkbox`: several values.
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

    #[serde(skip)]
    gate: Gate,
}

gate_builders!(Field);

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
    /// - a fractional `min`, `max` or `step`: the pinned schema has no encoding for it yet;
    /// - a masked field without a `mask` or `readonly: true`;
    /// - a `size` outside 1 to 12, or a `dependsOn` entry that is not a name or is listed twice;
    /// - an empty `translatable` list, or one that lists a locale twice.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let password = self.input_type == Some(InputType::Password);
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
        // The pinned `field.schema.json` types the bounds `number`, and D19 sends fractions as
        // decimal strings only for dashboard stats (spec open question 10): until the schema
        // takes a decimal here, a fractional bound has no valid encoding, so it fails closed.
        let bounds = [("min", &self.min), ("max", &self.max), ("step", &self.step)];
        if let Some((key, _)) = bounds
            .iter()
            .find(|(_, bound)| matches!(bound, Some(Figure::Decimal(_))))
        {
            return Some(format!(
                "field {:?}: a fractional `{key}` is not in the pinned spec yet (open question \
                 10); use an integer bound",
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

impl Serialize for Field {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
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
    pub fn new(field_type: FieldType, name: impl Into<String>) -> Self {
        Self {
            field_type,
            name: name.into(),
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
            gate: Gate::default(),
        }
    }

    /// `text` field without an `inputType`.
    pub fn text(name: impl Into<String>) -> Self {
        Self::new(FieldType::Text, name)
    }

    /// `text` field with `inputType`.
    pub fn input(input_type: InputType, name: impl Into<String>) -> Self {
        Self::text(name).input_type(input_type)
    }

    /// `text` field with `inputType: email`.
    pub fn email(name: impl Into<String>) -> Self {
        Self::input(InputType::Email, name)
    }

    /// `text` field with `inputType: password` and `trim: false` (passwords are never trimmed).
    pub fn password(name: impl Into<String>) -> Self {
        Self::input(InputType::Password, name).trim(false)
    }

    /// `text` field with `inputType: hidden`.
    pub fn hidden(name: impl Into<String>) -> Self {
        Self::input(InputType::Hidden, name)
    }

    /// `text` field with `inputType: number`.
    pub fn number(name: impl Into<String>) -> Self {
        Self::input(InputType::Number, name)
    }

    /// `textarea` field.
    pub fn textarea(name: impl Into<String>) -> Self {
        Self::new(FieldType::Textarea, name)
    }

    /// `boolean` field (switch by default in the renderer).
    pub fn boolean(name: impl Into<String>) -> Self {
        Self::new(FieldType::Boolean, name)
    }

    /// Single checkbox: `boolean` with `variant: checkbox` (§8.12).
    pub fn checkbox(name: impl Into<String>) -> Self {
        Self::boolean(name).variant(BooleanVariant::Checkbox)
    }

    /// Checkbox group with options.
    pub fn checkbox_group(
        name: impl Into<String>,
        options: impl IntoIterator<Item = SelectOption>,
    ) -> Self {
        Self::new(FieldType::Checkbox, name).options(options)
    }

    /// `select` field with options.
    pub fn select(
        name: impl Into<String>,
        options: impl IntoIterator<Item = SelectOption>,
    ) -> Self {
        Self::new(FieldType::Select, name).options(options)
    }

    /// `radio` field with options.
    pub fn radio(name: impl Into<String>, options: impl IntoIterator<Item = SelectOption>) -> Self {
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
    }

    /// `text`: number minimum, an integer. A fractional [`Figure`] fails to serialize until
    /// the spec takes decimal bounds (spec open question 10).
    #[must_use]
    pub fn min(mut self, min: impl Into<Figure>) -> Self {
        self.min = Some(min.into());
        self
    }

    /// `text`: number maximum.
    #[must_use]
    pub fn max(mut self, max: impl Into<Figure>) -> Self {
        self.max = Some(max.into());
        self
    }

    /// `text`: number step, greater than zero; see [`min`](Self::min).
    #[must_use]
    pub fn step(mut self, step: impl Into<Figure>) -> Self {
        self.step = Some(step.into());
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

    /// The value in `values` is already masked with `mask` for this actor (§6a.6): the field
    /// is read-only, and the form's value for it must be the mask string.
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

    /// `select`, `checkbox`: allow several values.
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
            FieldType::Select | FieldType::Radio => serde_json::Value::Null,
            FieldType::Text | FieldType::Textarea => serde_json::Value::String(String::new()),
        }
    }

    pub(crate) fn authorize<P: crate::Permissions + ?Sized>(&mut self, permissions: &P) {
        self.gate.authorize(permissions);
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
            depends_on.retain(|name| self.sends(name));
        }
        if let Some(rules) = &mut field.rules {
            rules.retain(|rule| self.sends_rule(rule));
        }
        field
    }
}

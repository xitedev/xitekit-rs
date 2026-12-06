//! Table filters (`filter.schema.json`).
//!
//! A [`Filter`] is declared on a [`crate::Table`] with [`crate::Table::filter`]. It belongs to
//! the column whose `name` (or whose `filterable` filter name, [`crate::Column::filterable_by`])
//! equals the filter's name: a filter of a hidden column is absent like the column (§6a.2), and
//! a filter of a masked column is refused (§6a.3). A filter can also be gated on its own with
//! `.can(..)` / `.visible_if(..)`.
//!
//! The URL form of a filter value (Spatie style, §8.1) is read by [`crate::TableQuery`].

use serde::{Deserialize, Serialize};

use crate::access::{Gate, gate_builders};
use crate::common::{SelectOption, is_name};
use crate::serde_util::wire_enum;
use crate::table_data::{FilterValue, Scalar};

/// A Rust enum whose variants are the options of a `select` filter
/// ([`Filter::select_enum`]), read back from the applied value with
/// [`crate::TableQuery::choice`] / [`crate::TableQuery::choices`]. One definition feeds both, so
/// the options and the query mapping cannot drift.
///
/// Implement it for a fieldless (`Copy`) enum. Values are [`Scalar`]s, so they are always option values
/// the spec allows (a string, a safe integer or a boolean); labels are plain text.
pub trait FilterEnum: Copy + 'static {
    /// Every variant, in the order the options are shown.
    const VARIANTS: &'static [Self];

    /// The option's `value`: what `filter[name]=..` carries and `meta.filters` echoes.
    fn value(&self) -> Scalar;

    /// The option's `label`.
    fn label(&self) -> String;

    /// The option; override it to add a description, an icon or a color.
    fn option(&self) -> SelectOption {
        SelectOption::new(self.value(), self.label())
    }
}

wire_enum! {
    /// Filter `type`.
    pub enum FilterType {
        /// Free text (`filter[x]=v`).
        Text = "text",
        /// A number (`filter[x]=12.5`).
        Number = "number",
        /// Yes / no: `filter[x]=1` or `filter[x]=0` without `options` (D32).
        Boolean = "boolean",
        /// One of the declared `options` (or several with `multiple`).
        Select = "select",
        /// Options loaded from `GET {endpoint}/options/{source.options}`.
        AsyncSelect = "async_select",
        /// A calendar date `YYYY-MM-DD`.
        Date = "date",
        /// A range of dates (`filter[x][from]`, `filter[x][to]`).
        DateRange = "date_range",
        /// A range of numbers.
        NumberRange = "number_range",
    }
}

wire_enum! {
    /// Shape of a filter value (`state`).
    pub enum FilterState {
        /// One value.
        Scalar = "scalar",
        /// A list (`filter[x][]=a&filter[x][]=b`).
        List = "list",
        /// `from` / `to`.
        Range = "range",
    }
}

wire_enum! {
    /// Server comparison (`strategy`).
    pub enum FilterStrategy {
        /// `=`.
        Exact = "exact",
        /// `v%`.
        Prefix = "prefix",
        /// `IN (...)`.
        In = "in",
        /// `>= from AND <= to`.
        Range = "range",
        /// A named server scope.
        Custom = "custom",
    }
}

/// Where async options come from: `GET {endpoint}/options/{options}` (`filter.schema.json#/$defs/source`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct OptionsSource {
    /// The options name, a plain name (`^[A-Za-z_][A-Za-z0-9_]*$`).
    pub options: String,
}

impl OptionsSource {
    /// Options named `options`.
    pub fn new(options: impl Into<String>) -> Self {
        Self {
            options: options.into(),
        }
    }
}

/// A table filter (`filter.schema.json`).
///
/// Checked when serialized and read ([`Filter::problem`]): a plain `name`, `size` 1 to 12, an
/// `async_select` with a `source` whose options name is a plain name, a range type
/// (`date_range`, `number_range`) with `state` `range` and without `multiple`, option values
/// that are strings, safe integers or booleans, `resetOnChange` names that are plain names and
/// listed once, and a valid `default` ([`FilterValue`]).
///
/// ```
/// use xitekit_core::{Filter, SelectOption};
///
/// let status = Filter::select("status")
///     .title("Status")
///     .options([SelectOption::new("draft", "Draft"), SelectOption::new("published", "Published")])
///     .multiple();
/// let json = serde_json::to_value(&status).unwrap();
/// assert_eq!(json["state"], "list");
/// assert_eq!(json["strategy"], "in");
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
// `remote = "Self"`: the derives become inherent functions wrapped by the checked impls below.
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Filter {
    /// `type`.
    #[serde(rename = "type")]
    pub filter_type: FilterType,
    /// Name; the key of `filter[name]` and of `meta.filters`.
    pub name: String,
    /// Label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Placeholder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    /// Shape of the value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<FilterState>,
    /// Server comparison.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategy: Option<FilterStrategy>,
    /// Width on a 12-column grid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u8>,
    /// Several values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiple: Option<bool>,
    /// Options can be searched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub searchable: Option<bool>,
    /// The underlying value can be NULL (D61). No wire value and no option: the `exact`,
    /// `prefix`, `in` and `range` strategies never match NULL, and a "not set" choice is a declared option handled with
    /// `strategy: "custom"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nullable: Option<bool>,
    /// While applied, every `global` `modal` command of the table loads its form with
    /// `fill[<name>]` set to the applied value (D80); the form's fill allowlist still applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill_on_create: Option<bool>,
    /// Static options.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<SelectOption>>,
    /// Async options.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<OptionsSource>,
    /// Filters cleared when this one changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_on_change: Option<Vec<String>>,
    /// Default value shown by the client. [`crate::TableQuery`] does not apply it: the query
    /// string is the state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<FilterValue>,

    #[serde(skip)]
    gate: Gate,
    /// Set by `.not_secret()`: the name only looks like a secret (XIT-154).
    #[serde(skip)]
    not_secret: bool,
}

gate_builders!(Filter);

impl Filter {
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

/// The shape a filter value takes in the URL and in `meta.filters`.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterShape {
    /// `filter[x]=v`.
    Scalar,
    /// `filter[x][]=a&filter[x][]=b` (a single `filter[x]=a` is read as a one-item list).
    List,
    /// `filter[x][from]=..&filter[x][to]=..`.
    Range,
}

impl Filter {
    /// A filter of `filter_type` named `name`.
    pub fn new(filter_type: FilterType, name: impl Into<String>) -> Self {
        Self {
            filter_type,
            name: name.into(),
            title: None,
            placeholder: None,
            state: None,
            strategy: None,
            size: None,
            multiple: None,
            searchable: None,
            nullable: None,
            fill_on_create: None,
            options: None,
            source: None,
            reset_on_change: None,
            default: None,
            gate: Gate::default(),
            not_secret: false,
        }
    }

    /// `text` filter.
    pub fn text(name: impl Into<String>) -> Self {
        Self::new(FilterType::Text, name)
    }

    /// `number` filter.
    pub fn number(name: impl Into<String>) -> Self {
        Self::new(FilterType::Number, name)
    }

    /// `boolean` filter: `filter[x]=1` / `filter[x]=0` (D32), or one of its
    /// `options` if it declares any.
    pub fn boolean(name: impl Into<String>) -> Self {
        Self::new(FilterType::Boolean, name)
    }

    /// `select` filter; give it [`options`](Self::options).
    pub fn select(name: impl Into<String>) -> Self {
        Self::new(FilterType::Select, name)
    }

    /// `select` filter whose options are the variants of `E`, in [`FilterEnum::VARIANTS`] order.
    /// Read the applied value back with [`crate::TableQuery::choice`] (or
    /// [`crate::TableQuery::choices`] with [`multiple`](Self::multiple)).
    ///
    /// ```
    /// use xitekit_core::{Filter, FilterEnum, Scalar};
    ///
    /// #[derive(Clone, Copy, PartialEq, Debug)]
    /// enum Status { Active, Draft }
    ///
    /// impl FilterEnum for Status {
    ///     const VARIANTS: &'static [Self] = &[Self::Active, Self::Draft];
    ///     fn value(&self) -> Scalar {
    ///         match self { Self::Active => "active", Self::Draft => "draft" }.into()
    ///     }
    ///     fn label(&self) -> String {
    ///         match self { Self::Active => "Active", Self::Draft => "Draft" }.to_owned()
    ///     }
    /// }
    ///
    /// let by_enum = Filter::select_enum::<Status>("status");
    /// let by_hand = Filter::select("status").option("active", "Active").option("draft", "Draft");
    /// assert_eq!(by_enum, by_hand);
    /// ```
    ///
    /// # Panics
    ///
    /// When `E` has no variants, or two variants share a value in the URL (`"1"`, `1` and
    /// `true` are the same `filter[x]=1`): the filter could not tell them apart. This is a
    /// programming error in the enum, so it fails at the declaration instead of reaching a
    /// client.
    #[track_caller]
    pub fn select_enum<E: FilterEnum>(name: impl Into<String>) -> Self {
        let name = name.into();
        assert!(
            !E::VARIANTS.is_empty(),
            "Filter::select_enum: `{}` has no variants",
            name.escape_debug()
        );
        let mut seen = std::collections::BTreeSet::new();
        for variant in E::VARIANTS {
            let wire = variant.value().to_query();
            assert!(
                seen.insert(wire.clone()),
                "Filter::select_enum: `{}` has two variants with the value `{}`",
                name.escape_debug(),
                wire.escape_debug()
            );
        }
        Self::select(name).options(E::VARIANTS.iter().map(FilterEnum::option))
    }

    /// `async_select` filter whose options come from `GET {endpoint}/options/{options}`.
    pub fn async_select(name: impl Into<String>, options: impl Into<String>) -> Self {
        Self::new(FilterType::AsyncSelect, name).source(options)
    }

    /// `date` filter (`YYYY-MM-DD`).
    pub fn date(name: impl Into<String>) -> Self {
        Self::new(FilterType::Date, name)
    }

    /// `date_range` filter (`state: range`, `strategy: range`).
    pub fn date_range(name: impl Into<String>) -> Self {
        let mut filter = Self::new(FilterType::DateRange, name);
        filter.state = Some(FilterState::Range);
        filter.strategy = Some(FilterStrategy::Range);
        filter
    }

    /// `number_range` filter (`state: range`, `strategy: range`).
    pub fn number_range(name: impl Into<String>) -> Self {
        let mut filter = Self::new(FilterType::NumberRange, name);
        filter.state = Some(FilterState::Range);
        filter.strategy = Some(FilterStrategy::Range);
        filter
    }

    /// Label.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Placeholder.
    #[must_use]
    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    /// Static options (replaces earlier ones).
    #[must_use]
    pub fn options(mut self, options: impl IntoIterator<Item = SelectOption>) -> Self {
        self.options = Some(options.into_iter().collect());
        self
    }

    /// Add one static option.
    #[must_use]
    pub fn option(mut self, value: impl Into<serde_json::Value>, label: impl Into<String>) -> Self {
        self.options
            .get_or_insert_with(Vec::new)
            .push(SelectOption::new(value, label));
        self
    }

    /// Several values (`multiple: true`, `state: list`, `strategy: in`).
    #[must_use]
    pub fn multiple(mut self) -> Self {
        self.multiple = Some(true);
        self.state = Some(FilterState::List);
        self.strategy = Some(FilterStrategy::In);
        self
    }

    /// Server comparison.
    #[must_use]
    pub fn strategy(mut self, strategy: FilterStrategy) -> Self {
        self.strategy = Some(strategy);
        self
    }

    /// Shape of the value.
    #[must_use]
    pub fn state(mut self, state: FilterState) -> Self {
        self.state = Some(state);
        self
    }

    /// Width on a 12-column grid (1..=12).
    #[must_use]
    pub fn size(mut self, size: u8) -> Self {
        self.size = Some(size);
        self
    }

    /// Options can be searched.
    #[must_use]
    pub fn searchable(mut self) -> Self {
        self.searchable = Some(true);
        self
    }

    /// The underlying value can be NULL (`nullable: true`, D61). It adds no value or option: the
    /// `exact`, `prefix`, `in` and `range` strategies never match a NULL row, which appears only
    /// while the filter is not applied. For a "not set" choice declare an option (for example
    /// `none`) and use `strategy: "custom"`. On a `boolean` filter it also turns off the
    /// two-state switch (D35).
    #[must_use]
    pub fn nullable(mut self) -> Self {
        self.nullable = Some(true);
        self
    }

    /// While this filter is applied, the table's `global` `modal` commands load their forms
    /// with `fill[<name>]` set to its value (D80); a field of the same name takes it through the
    /// form's fill allowlist ([`LoadRequest`](crate::LoadRequest)). Never on a filter over a
    /// masked, `sensitive` or secret value (D74): the fill carries the value into another
    /// request.
    #[must_use]
    pub fn fill_on_create(mut self) -> Self {
        self.fill_on_create = Some(true);
        self
    }

    /// Async options named `options` (`source: {options}`).
    #[must_use]
    pub fn source(mut self, options: impl Into<String>) -> Self {
        self.source = Some(OptionsSource::new(options));
        self
    }

    /// Filters cleared when this one changes.
    #[must_use]
    pub fn reset_on_change(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.reset_on_change = Some(names.into_iter().map(Into::into).collect());
        self
    }

    /// Default value (D36): applied by [`crate::TableQuery`] when the query has no
    /// `filter[name]` parameter of any shape, and reported in `meta.filters`; a blank
    /// `filter[name]=` clears it. It must be a valid value of the filter, exactly as typed (one
    /// of the option values, `true` / `false` for a boolean without options, a non-empty list
    /// for a list filter, a range with a bound for a range): a table with an invalid default
    /// fails to serialize.
    #[must_use]
    pub fn default_value(mut self, value: FilterValue) -> Self {
        self.default = Some(value);
        self
    }

    /// The shape of this filter's value: a range for `date_range`, `number_range` and
    /// `state: range`; a list for `state: list` or `multiple: true` on a `select` or
    /// `async_select`; one value otherwise, a `boolean` always (the same reading as the Vue
    /// renderer, which never lists a boolean, text, date or number control).
    #[must_use]
    pub fn shape(&self) -> FilterShape {
        let range = matches!(
            self.filter_type,
            FilterType::DateRange | FilterType::NumberRange
        ) || self.state == Some(FilterState::Range);
        if range {
            return FilterShape::Range;
        }
        let list = self.state == Some(FilterState::List) || self.multiple == Some(true);
        let can_list = matches!(
            self.filter_type,
            FilterType::Select | FilterType::AsyncSelect
        );
        if list && can_list {
            FilterShape::List
        } else {
            FilterShape::Scalar
        }
    }

    /// Whether the filter declares at least one static option.
    #[must_use]
    pub fn has_options(&self) -> bool {
        self.options
            .as_ref()
            .is_some_and(|options| !options.is_empty())
    }

    /// The name of its async options (`source.options`), if any.
    #[must_use]
    pub fn options_name(&self) -> Option<&str> {
        self.source.as_ref().map(|source| source.options.as_str())
    }

    /// Why this filter may not be sent or read, if it may not (see [`Filter`]).
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let name = &self.name;
        if !is_name(name) {
            return Some(format!(
                "filter name `{}` is not a name (`^[A-Za-z_][A-Za-z0-9_]*$`)",
                name.escape_debug()
            ));
        }
        if let Some(size) = self.size.filter(|size| !(1..=12).contains(size)) {
            return Some(format!("filter `{name}`: `size` {size} is not 1 to 12"));
        }
        if self.filter_type == FilterType::AsyncSelect && self.source.is_none() {
            return Some(format!("async_select filter `{name}` needs a `source`"));
        }
        if let Some(options) = self.options_name().filter(|options| !is_name(options)) {
            return Some(format!(
                "filter `{name}`: options name `{}` is not a name",
                options.escape_debug()
            ));
        }
        if matches!(
            self.filter_type,
            FilterType::DateRange | FilterType::NumberRange
        ) {
            if self.state.is_some_and(|state| state != FilterState::Range) {
                return Some(format!("range filter `{name}` must have `state: range`"));
            }
            if self.multiple == Some(true) {
                return Some(format!("range filter `{name}` cannot be `multiple`"));
            }
        }
        if let Some(value) = self.options.iter().flatten().find_map(|option| {
            let ok = match &option.value {
                serde_json::Value::String(_) | serde_json::Value::Bool(_) => true,
                serde_json::Value::Number(number) => number
                    .as_i64()
                    .is_some_and(|int| crate::number::SafeInt::new(int).is_some()),
                _ => false,
            };
            (!ok).then_some(&option.value)
        }) {
            return Some(format!(
                "filter `{name}`: option value `{value}` is not a string, safe integer or boolean"
            ));
        }
        if let Some(names) = &self.reset_on_change {
            if let Some(bad) = names.iter().find(|other| !is_name(other)) {
                return Some(format!(
                    "filter `{name}`: `resetOnChange` entry `{}` is not a name",
                    bad.escape_debug()
                ));
            }
            if let Some(problem) = crate::serde_util::duplicate("`resetOnChange`", names) {
                return Some(format!("filter `{name}`: {problem}"));
            }
        }
        if let Some(problem) = self.default.as_ref().and_then(FilterValue::problem) {
            return Some(format!("filter `{name}`: `default`: {problem}"));
        }
        self.default_problem()
            .map(|problem| format!("filter `{name}`: `default` {problem} (D36, D68)"))
    }

    /// Whether the filter takes one value or a list (not a range or `boolean` filter): the
    /// filters a D90 quick filter or related-table link may set.
    #[must_use]
    pub fn takes_one_value(&self) -> bool {
        self.state != Some(FilterState::Range)
            && !matches!(
                self.filter_type,
                FilterType::Boolean | FilterType::DateRange | FilterType::NumberRange
            )
    }

    /// Whether the filter takes a list (`filter[name][]=`).
    #[must_use]
    pub fn takes_list(&self) -> bool {
        self.multiple == Some(true) || self.state == Some(FilterState::List)
    }

    /// Whether `key` is a valid value of this filter as the query string would carry it.
    #[must_use]
    pub fn accepts(&self, key: &crate::Key) -> bool {
        let value = match key {
            crate::Key::Int(int) => int.get().to_string(),
            crate::Key::Str(text) => text.clone(),
        };
        crate::query::accepts_value(self, &value, self.takes_list())
    }

    /// D36, machine-checked since D68: a `default` fits the filter. A present `options` list is
    /// authoritative whatever the type (outside ranges): the default is one of its values, or a
    /// non-empty list of them. Otherwise it must read back as the filter would read it from the
    /// query string.
    fn default_problem(&self) -> Option<&'static str> {
        let default = self.default.as_ref()?;
        let range = self.state == Some(FilterState::Range)
            || matches!(
                self.filter_type,
                FilterType::DateRange | FilterType::NumberRange
            );
        let list = self.multiple == Some(true) || self.state == Some(FilterState::List);
        if let (Some(options), false) = (&self.options, range) {
            let is_option = |scalar: &Scalar| {
                serde_json::to_value(scalar)
                    .is_ok_and(|value| options.iter().any(|option| option.value == value))
            };
            let fits = match default {
                FilterValue::List(items) if list => {
                    !items.is_empty() && items.iter().all(is_option)
                }
                FilterValue::Scalar(scalar) if !list => is_option(scalar),
                _ => false,
            };
            if !fits {
                return Some("is not one of the option values");
            }
        }
        crate::query::default_input(self)
            .is_none()
            .then_some("is not a valid value of this filter")
    }
}

impl Serialize for Filter {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        // XIT-154: filter values travel in GET queries (server logs, history, shared links), so
        // a secret is never a filter.
        if self.is_secret_name() {
            return Err(serde::ser::Error::custom(crate::secret::refused(
                "filter", &self.name,
            )));
        }
        Filter::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Filter {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let filter = Filter::deserialize(deserializer)?;
        match filter.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(filter),
        }
    }
}

impl Filter {
    pub(crate) fn authorize<P: crate::Permissions + ?Sized>(&mut self, permissions: &P) {
        self.gate.authorize(permissions);
    }
}

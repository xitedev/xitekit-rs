//! The table query string (§8.1, §8.14, S9, Q7, Q13), read against a [`Table`].
//!
//! [`TableQuery::parse`] reads `page`, `perPage`, `sort`, `search`, `search[key]`, `strict` and
//! `filter[...]` in the Spatie style the Vue renderer sends:
//!
//! - `filter[x]=v` (one value), `filter[x][]=a&filter[x][]=b` (a list),
//!   `filter[x][from]=..&filter[x][to]=..` (a range);
//! - a `boolean` filter without options takes `1` (true) or `0` (false) (D32);
//! - `sort=-a,b`, `page=2`, `perPage=50`, `search=term`, `search[field]=term`, `strict=1`.
//!
//! What it applies is limited to what the actor is sent: sort keys in `sort.allowed`, the
//! SearchSpec allowlist, the declared filters, never a hidden or masked column. A parameter it
//! drops goes to `ignored` with the spec's reason (Q13): `unknown` (no such visible column,
//! filter or key; a hidden column is reported exactly like a missing one), `masked` (a masked
//! column), `not_allowed` (a visible column that is not sortable, filterable or searchable),
//! `disabled` (a switched-off feature: `strict` without `strictToggle`, search without a
//! SearchSpec, `perPage` on a table without page-size choices, and every control a dashboard
//! widget does not enable). The legacy `filter=a:1;b:2` string is `unknown` with its value (S9).
//!
//! An invalid VALUE of a declared filter is not dropped: [`TableQuery::parse`] fails with
//! [`InvalidFilters`], answered `422` with the keys `filter.x`, `filter.x.from`, `filter.x.to`
//! (Q7, S9): a bad date or number, a value that is not one of the options, `true` for a boolean
//! filter, a list for a one-value filter, a range whose `from` is after its `to`, a text or
//! async value with a control character.
//!
//! An empty value, or one of only whitespace, is no value: `filter[x]=`, `filter[x][from]=`,
//! `filter[x][]=` apply nothing and report nothing (the renderer sends them for cleared
//! controls). Text values (a `text` filter, the bounds of a text range) are trimmed; other
//! values are read as sent (`filter[qty]=%205` is a 422).
//!
//! Values are handed to the application typed ([`FilterInput`]); the library never builds SQL.
//!
//! # Caps
//!
//! A query cannot make the parser (or the application's SQL) grow without bound:
//!
//! - at most [`MAX_QUERY_PAIRS`] `name=value` pairs are read; later ones are not looked at;
//! - search terms and text filter values are at most [`MAX_VALUE_CHARS`] characters (a longer
//!   search term is cut; a longer filter value is a 422);
//! - no value handed to the application holds a control character (`char::is_control`:
//!   U+0000 to U+001F, U+007F to U+009F; PostgreSQL rejects U+0000 in a text parameter): in a
//!   text, async-select or text-range filter value it is a 422; in a `search` or `search[key]`
//!   term it becomes a space before the term is trimmed and cut;
//! - a list filter takes at most [`MAX_LIST_ITEMS`] values (more is a 422);
//! - `ignored` keeps at most [`MAX_IGNORED`] entries, and an echoed value at most
//!   [`MAX_VALUE_CHARS`] characters;
//! - `page` is 1 to 2^53 − 1 (anything else is page 1), `perPage` one of the table's sizes
//!   (1..=500).
//!
//! No input makes it panic: percent-escapes that are not UTF-8 become U+FFFD, malformed escapes
//! stay literal, repeated keys follow fixed rules (the last `page`, `perPage`, `sort`, `search`,
//! `strict`, `search[key]` and one-value filter wins; list items add up).

use std::collections::BTreeMap;
use std::fmt;

use rust_decimal::Decimal;

use crate::dashboard::TableFeatures;
use crate::error::ValidationError;
use crate::filter::{Filter, FilterEnum, FilterShape, FilterType};
use crate::table::{QueryScope, Table};
use crate::table_data::{
    FilterValue, IgnoreReason, IgnoredParam, Range, Scalar, SearchState, TableMeta,
};

/// Most `name=value` pairs read from one query string.
pub const MAX_QUERY_PAIRS: usize = 1000;
/// Most characters of a search term, a `search[key]` term, a text or async filter value, and an
/// echoed `ignored` value.
pub const MAX_VALUE_CHARS: usize = 255;
/// Most values of one list filter.
pub const MAX_LIST_ITEMS: usize = 100;
/// Most `ignored` entries reported.
pub const MAX_IGNORED: usize = 50;
/// Rows per page when the table declares no `pagination`.
pub const DEFAULT_PER_PAGE: u32 = 25;

/// A calendar date `YYYY-MM-DD` (proleptic Gregorian, years 1 to 9999).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    year: u16,
    month: u8,
    day: u8,
}

impl Date {
    /// A date, if it exists.
    #[must_use]
    pub fn new(year: u16, month: u8, day: u8) -> Option<Self> {
        let leap =
            (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return None,
        };
        ((1..=9999).contains(&year) && (1..=days).contains(&day)).then_some(Self {
            year,
            month,
            day,
        })
    }

    /// Reads exactly `YYYY-MM-DD`.
    ///
    /// ```
    /// use xitekit_core::Date;
    ///
    /// assert!(Date::parse("2026-02-28").is_some());
    /// for bad in ["2026-13-45", "2026-02-29", "26-01-01", "2026-1-1", "2026-01-01T00:00:00Z", " 2026-01-01"] {
    ///     assert!(Date::parse(bad).is_none(), "{bad}");
    /// }
    /// ```
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
            return None;
        }
        let digits = |range: std::ops::Range<usize>| -> Option<u16> {
            bytes[range].iter().try_fold(0u16, |acc, byte| {
                byte.is_ascii_digit()
                    .then(|| acc * 10 + u16::from(byte - b'0'))
            })
        };
        let year = digits(0..4)?;
        let month = u8::try_from(digits(5..7)?).ok()?;
        let day = u8::try_from(digits(8..10)?).ok()?;
        Self::new(year, month, day)
    }

    /// Year.
    #[must_use]
    pub const fn year(self) -> u16 {
        self.year
    }

    /// Month, 1 to 12.
    #[must_use]
    pub const fn month(self) -> u8 {
        self.month
    }

    /// Day of the month.
    #[must_use]
    pub const fn day(self) -> u8 {
        self.day
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// The typed value of an applied filter.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum FilterInput {
    /// `text`: the trimmed value, 1 to [`MAX_VALUE_CHARS`] characters, without control
    /// characters. Compare it with bound parameters only (and escape `%`, `_` for a `prefix`
    /// strategy).
    Text(String),
    /// `number`.
    Number(Decimal),
    /// `boolean` without options.
    Bool(bool),
    /// `date`.
    Date(Date),
    /// One value of a `select`, `async_select` or `boolean` with options. With static options
    /// it is the option's own typed `value`; with async options (`source`) it is the string as
    /// sent (at most [`MAX_VALUE_CHARS`] characters, without control characters), which the
    /// application must look up within the actor's scope.
    Choice(Scalar),
    /// Several values (`multiple`), each as for [`FilterInput::Choice`], in order, each once.
    Choices(Vec<Scalar>),
    /// `number_range` (or a `number` filter with `state: range`); at least one bound.
    NumberRange {
        /// Lower bound, inclusive.
        from: Option<Decimal>,
        /// Upper bound, inclusive.
        to: Option<Decimal>,
    },
    /// `date_range` (or a `date` filter with `state: range`); at least one bound.
    DateRange {
        /// First day, inclusive.
        from: Option<Date>,
        /// Last day, inclusive.
        to: Option<Date>,
    },
    /// A range on another filter type (`state: range`): the bounds trimmed, each at most
    /// [`MAX_VALUE_CHARS`] characters, without control characters.
    TextRange {
        /// Lower bound.
        from: Option<String>,
        /// Upper bound.
        to: Option<String>,
    },
}

impl FilterInput {
    /// The state reported in `meta.filters` (`filter.schema.json#/$defs/value`): numbers in
    /// their one encoding (D19), dates as `YYYY-MM-DD`, a boolean as `true` / `false` (the
    /// pinned spec does not say whether `true` or `"1"`; both validate and the Vue renderer
    /// reads both).
    #[must_use]
    pub fn to_value(&self) -> FilterValue {
        fn json(scalar: Scalar) -> serde_json::Value {
            match scalar {
                Scalar::Bool(value) => value.into(),
                Scalar::Int(value) => serde_json::Value::from(value.get()),
                Scalar::String(value) => value.into(),
            }
        }
        match self {
            Self::Text(text) => FilterValue::Scalar(Scalar::String(text.clone())),
            Self::Number(number) => FilterValue::Scalar(Scalar::from(*number)),
            Self::Bool(value) => FilterValue::Scalar(Scalar::Bool(*value)),
            Self::Date(date) => FilterValue::Scalar(Scalar::String(date.to_string())),
            Self::Choice(choice) => FilterValue::Scalar(choice.clone()),
            Self::Choices(choices) => FilterValue::List(choices.clone()),
            Self::NumberRange { from, to } => FilterValue::Range(Range::new(
                from.map(|n| json(Scalar::from(n))),
                to.map(|n| json(Scalar::from(n))),
            )),
            Self::DateRange { from, to } => FilterValue::Range(Range::new(
                from.map(|d| d.to_string().into()),
                to.map(|d| d.to_string().into()),
            )),
            Self::TextRange { from, to } => FilterValue::Range(Range::new(
                from.clone().map(Into::into),
                to.clone().map(Into::into),
            )),
        }
    }
}

/// One applied sort key.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SortKey {
    /// A key of `sort.allowed`.
    pub key: String,
    /// `-key`.
    pub descending: bool,
}

impl SortKey {
    /// `key`, descending when `descending`.
    pub fn new(key: impl Into<String>, descending: bool) -> Self {
        Self {
            key: key.into(),
            descending,
        }
    }
}

impl fmt::Display for SortKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.descending {
            f.write_str("-")?;
        }
        f.write_str(&self.key)
    }
}

/// One invalid filter value: the Q7 key (`filter.status`, `filter.createdAt.from`), the
/// filter's name and its label (title, else the column's title, else the name).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct InvalidFilter {
    /// Error key.
    pub key: String,
    /// Filter name.
    pub filter: String,
    /// Label for the message.
    pub label: String,
}

/// Invalid filter values of a query (S9).
///
/// How to answer them depends on the client (D48): a plain-JSON client (`X-Xitekit: 1`) gets
/// `422` with [`InvalidFilters::validation_error`]; an Inertia visit or a document request of a
/// table page gets the page (200) built from [`InvalidFilters::query`], the same query with
/// each invalid filter dropped, and its errors in `props.errors`
/// ([`TableQuery::page_errors`]).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct InvalidFilters {
    /// Every invalid value, in the table's filter order, each key once.
    pub errors: Vec<InvalidFilter>,
    /// The query with every invalid filter dropped as if it were blank (its `default` does not
    /// come back, D36), and [`TableQuery::invalid`] set to [`errors`](Self::errors).
    pub query: Box<TableQuery>,
}

impl InvalidFilters {
    /// The 422 body with the English message of `table.filter.invalid`, `"{label}: invalid value."`.
    #[must_use]
    pub fn validation_error(&self) -> ValidationError {
        self.validation_error_with(|error| {
            crate::lang::text(":label: invalid value.", &[("label", &error.label)])
        })
    }

    /// The 422 body with messages from `message` (a translated `table.filter.invalid`). Never
    /// put the submitted value in a message.
    #[must_use]
    pub fn validation_error_with(
        &self,
        message: impl Fn(&InvalidFilter) -> String,
    ) -> ValidationError {
        self.errors
            .iter()
            .fold(ValidationError::new(), |body, error| {
                body.error(error.key.clone(), message(error))
            })
    }
}

impl fmt::Display for InvalidFilters {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid filter values:")?;
        for error in &self.errors {
            write!(f, " {}", error.key)?;
        }
        Ok(())
    }
}

impl std::error::Error for InvalidFilters {}

/// What a table applies from its query string: page, page size, sort, search and filters, and
/// what it dropped (see the module docs).
///
/// ```
/// use xitekit_core::{Column, Filter, FilterInput, IgnoreReason, Scalar, SearchSpec, Table, TableQuery};
///
/// let table = Table::new("items")
///     .column(Column::text("name").sortable())
///     .column(Column::badge("status").filterable())
///     .filter(Filter::select("status").option("draft", "Draft").option("published", "Published"))
///     .sort("name", ["name"])
///     .search(SearchSpec::fields(["name"]).allowlist(["name"]))
///     .per_page(25)
///     .per_page_options([25, 100]);
///
/// let query = TableQuery::parse(&table, "page=2&perPage=100&sort=-name,nope&filter[status]=draft&search=acme").unwrap();
/// assert_eq!((query.page, query.per_page), (2, 100));
/// assert_eq!(query.sort_expression(), "-name");
/// assert_eq!(query.filters["status"], FilterInput::Choice(Scalar::from("draft")));
/// assert_eq!(query.ignored[0].reason, IgnoreReason::Unknown);
///
/// // An invalid value is a 422 with the key `filter.status`.
/// let error = TableQuery::parse(&table, "filter[status]=bogus").unwrap_err();
/// assert_eq!(error.validation_error().errors["filter.status"], ["status: invalid value."]);
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TableQuery {
    /// Page, from 1 (at most 2^53 − 1).
    pub page: u64,
    /// Rows per page: the table's `perPage` or one of its `perPageOptions`.
    pub per_page: u64,
    /// Applied sort keys, in order; the table's default sort when the query has none.
    pub sort: Vec<SortKey>,
    /// Search term, `search[key]` terms and strict mode.
    pub search: SearchState,
    /// Applied filters by name.
    pub filters: BTreeMap<String, FilterInput>,
    /// Dropped parameters, in query-string order.
    pub ignored: Vec<IgnoredParam>,
    /// Invalid filter values that were dropped: empty unless this query comes from
    /// [`InvalidFilters::query`] (D48).
    pub invalid: Vec<InvalidFilter>,
    /// D120: the relations to answer in `included`, in the order asked; empty unless the call
    /// reads `include` ([`parse_json`](Self::parse_json), a lazy widget) and the table offers
    /// them ([`Table::include`](crate::Table::include)).
    pub includes: Vec<String>,
    /// Whether the call chose the sort (`sort=` with a usable key, or a pinned widget sort)
    /// rather than falling back to the table's default. D124: an engine search keeps its rank
    /// order only without one ([`rank_order`](Self::rank_order)).
    pub sort_chosen: bool,
}

/// The raw parts of one `filter[x]..` parameter family.
#[derive(Default)]
struct RawFilter {
    scalar: Option<String>,
    items: Vec<String>,
    too_many: bool,
    from: Option<String>,
    to: Option<String>,
    bad_shape: bool,
}

/// Which controls are on (a dashboard widget's `features`, all on for a table page).
#[derive(Clone, Copy)]
struct Features {
    pagination: bool,
    sort: bool,
    filters: bool,
    search: bool,
    /// D120: `include` is read (a plain-JSON call or a lazy widget URL).
    includes: bool,
}

impl Features {
    /// Every control of a table page; `include` only on a plain-JSON call.
    fn page(includes: bool) -> Self {
        Self {
            pagination: true,
            sort: true,
            filters: true,
            search: true,
            includes,
        }
    }
}

impl TableQuery {
    /// The first page in the table's default sort, default page size, no search or filters.
    #[must_use]
    pub fn first_page(table: &Table) -> Self {
        Self::defaults(table, &table.query_scope())
    }

    fn defaults(table: &Table, scope: &QueryScope<'_>) -> Self {
        Self {
            page: 1,
            per_page: u64::from(
                table
                    .pagination
                    .as_ref()
                    .map_or(DEFAULT_PER_PAGE, |pagination| pagination.per_page),
            ),
            sort: scope.sort_default.map(parse_sort).unwrap_or_default(),
            search: SearchState::default(),
            filters: BTreeMap::new(),
            ignored: Vec::new(),
            invalid: Vec::new(),
            includes: Vec::new(),
            sort_chosen: false,
        }
    }

    /// D124: whether the rows of an engine search are answered in the engine's rank order (then
    /// key): a `search=` term is applied and the call did not choose a sort. An explicit
    /// `sort=` wins. While ranked, the applied sort is empty, so `meta.sort` is `""` and no
    /// column claims the order; the rank itself is never sent.
    #[must_use]
    pub fn rank_order(&self, table: &Table) -> bool {
        !self.sort_chosen
            && table
                .search
                .as_ref()
                .is_some_and(|search| search.is_engine() && search.applies(&self.search.term))
    }

    /// Reads the raw query string (without `?`, as in `Uri::query`) of a table page.
    ///
    /// # Errors
    ///
    /// [`InvalidFilters`] when a declared filter has an invalid value (answer `422`).
    pub fn parse(table: &Table, query: &str) -> Result<Self, InvalidFilters> {
        Self::from_pairs(table, split_query(query))
    }

    /// Reads decoded `(name, value)` pairs (such as axum's `Query<Vec<(String, String)>>`).
    ///
    /// # Errors
    ///
    /// As [`parse`](Self::parse).
    pub fn from_pairs<K: AsRef<str>, V: AsRef<str>>(
        table: &Table,
        pairs: impl IntoIterator<Item = (K, V)>,
    ) -> Result<Self, InvalidFilters> {
        Self::read(table, pairs, Features::page(false))
    }

    /// [`parse`](Self::parse) for a plain-JSON data call (D48: not an Inertia visit, not a
    /// document request), which also reads `include=a,b` when the table offers
    /// [`includes`](crate::Table::include) (D120): names are comma-separated and trimmed, blank
    /// ones skipped, duplicates collapsed, the last `include` parameter counts, `include[]` is
    /// not read. Of the first [`MAX_INCLUDES`](crate::MAX_INCLUDES) distinct names, those the
    /// actor is offered go to [`includes`](Self::includes) and the rest to `ignored` as
    /// `unknown`; later names are `not_allowed`.
    ///
    /// ```
    /// use xitekit_core::{Column, IgnoreReason, Table, TableQuery};
    ///
    /// let table = Table::new("parts").column(Column::text("name")).include("brand");
    /// let query = TableQuery::parse_json(&table, "include=brand,%20seller,brand").unwrap();
    /// assert_eq!(query.includes, ["brand"]);
    /// assert_eq!(query.ignored[0].reason, IgnoreReason::Unknown);
    /// assert_eq!(query.ignored[0].value.as_deref(), Some("seller"));
    ///
    /// // An Inertia visit never reads it.
    /// assert!(TableQuery::parse(&table, "include=brand").unwrap().includes.is_empty());
    /// ```
    ///
    /// # Errors
    ///
    /// As [`parse`](Self::parse).
    pub fn parse_json(table: &Table, query: &str) -> Result<Self, InvalidFilters> {
        Self::from_json_pairs(table, split_query(query))
    }

    /// [`from_pairs`](Self::from_pairs) for a plain-JSON data call: reads `include` as
    /// [`parse_json`](Self::parse_json) does.
    ///
    /// # Errors
    ///
    /// As [`parse`](Self::parse).
    pub fn from_json_pairs<K: AsRef<str>, V: AsRef<str>>(
        table: &Table,
        pairs: impl IntoIterator<Item = (K, V)>,
    ) -> Result<Self, InvalidFilters> {
        Self::read(table, pairs, Features::page(true))
    }

    /// Reads the query of a lazy dashboard table widget: controls its `features` do not enable
    /// are `disabled` (D14, D17). A lazy widget URL is a plain-JSON call, so `include` is read
    /// as in [`parse_json`](Self::parse_json) (D120).
    ///
    /// # Errors
    ///
    /// As [`parse`](Self::parse).
    pub fn parse_widget(
        table: &Table,
        features: Option<&TableFeatures>,
        query: &str,
    ) -> Result<Self, InvalidFilters> {
        let on = |flag: Option<bool>| flag == Some(true);
        let features = features.map_or(
            Features {
                pagination: false,
                sort: false,
                filters: false,
                search: false,
                includes: true,
            },
            |f| Features {
                pagination: on(f.pagination),
                sort: on(f.sort),
                filters: on(f.filters),
                search: on(f.search),
                includes: true,
            },
        );
        Self::read(table, split_query(query), features)
    }

    /// [`parse_widget`](Self::parse_widget) for a widget with a fixed sort: the applied sort
    /// (and `meta.sort`) is `sort`, a sort expression such as `-qty,name`, whatever the
    /// table's own default. The client cannot sort a pinned widget: a `sort` parameter is ignored
    /// as `disabled` even if `features.sort` is on.
    ///
    /// The keys of `sort` follow the rule of the table's default sort: each one is in the
    /// table's `sort.allowed`, or a key the application sorts by that is not the key of a hidden
    /// or masked column (a hidden column's key fails the same way for an actor who cannot see
    /// it).
    ///
    /// ```
    /// use xitekit_core::{Column, Table, TableQuery};
    ///
    /// let table = Table::new("top-items")
    ///     .column(Column::text("name"))
    ///     .column(Column::text("qty"))
    ///     .sort("name", ["name"]);
    /// let query = TableQuery::parse_widget_sorted(&table, None, "-qty", "sort=name").unwrap();
    /// assert_eq!(query.sort_expression(), "-qty");
    /// assert_eq!(query.ignored[0].reason, xitekit_core::IgnoreReason::Disabled);
    /// ```
    ///
    /// A pinned sort and D92 reorder are exclusive: the renderer offers reordering only on the
    /// table's default order, so a widget answered here must not set `features.reorder`.
    ///
    /// # Errors
    ///
    /// [`WidgetQueryError::Sort`] when `sort` is not a sort expression or names a key that may
    /// not be sorted by (a server error: nothing is sorted by it), else as
    /// [`parse`](Self::parse) ([`WidgetQueryError::Filters`]).
    pub fn parse_widget_sorted(
        table: &Table,
        features: Option<&TableFeatures>,
        sort: &str,
        query: &str,
    ) -> Result<Self, WidgetQueryError> {
        if !table.query_scope().sort_usable(sort) {
            return Err(WidgetQueryError::Sort(InvalidSort {
                sort: sort.to_owned(),
            }));
        }
        let fixed = features.map(|features| TableFeatures {
            sort: Some(false),
            ..*features
        });
        let mut query =
            Self::parse_widget(table, fixed.as_ref(), query).map_err(WidgetQueryError::Filters)?;
        query.sort = parse_sort(sort);
        query.sort_chosen = true;
        Ok(query)
    }

    #[allow(clippy::too_many_lines)]
    fn read<K: AsRef<str>, V: AsRef<str>>(
        table: &Table,
        pairs: impl IntoIterator<Item = (K, V)>,
        features: Features,
    ) -> Result<Self, InvalidFilters> {
        let scope = table.query_scope();
        let mut read = Self::defaults(table, &scope);
        let mut raw: BTreeMap<&str, RawFilter> = BTreeMap::new();
        // Why a key that is not applied is dropped (Q13).
        let reason = |key: &str| {
            if crate::table::masks_key(&scope.masked, key) {
                IgnoreReason::Masked
            } else if scope.column_keys.contains(key) {
                IgnoreReason::NotAllowed
            } else {
                IgnoreReason::Unknown
            }
        };
        let ignore = |ignored: &mut Vec<IgnoredParam>, param: &str, value: Option<&str>, why| {
            if ignored.len() < MAX_IGNORED {
                let entry = IgnoredParam::new(truncate(param), why);
                ignored.push(match value {
                    Some(value) => entry.value(truncate(value)),
                    None => entry,
                });
            }
        };
        // Relation keys searched (`search[brand.name]`) and where their `ignored` entry goes
        // if `strict` turns out on (S5); `strict` may come before or after them.
        let mut relation_searches: Vec<(usize, usize, String)> = Vec::new();
        // D120: the last `include` parameter, where its `ignored` entries go, and its value.
        let mut include: Option<(usize, usize, String)> = None;
        for (at, (name, value)) in pairs.into_iter().take(MAX_QUERY_PAIRS).enumerate() {
            let (name, value) = (name.as_ref(), value.as_ref());
            let ignored = &mut read.ignored;
            match name {
                "include" if features.includes && !scope.includes.is_empty() => {
                    include = Some((ignored.len(), at, value.to_owned()));
                }
                "page" if !features.pagination => {
                    ignore(ignored, name, Some(value), IgnoreReason::Disabled);
                }
                "page" => read.page = page_number(value).unwrap_or(1),
                "perPage" if !features.pagination => {
                    ignore(ignored, name, Some(value), IgnoreReason::Disabled);
                }
                "perPage" => {
                    let pagination = table.pagination.as_ref();
                    let offers_choices = pagination
                        .and_then(|p| p.per_page_options.as_ref())
                        .is_some_and(|options| !options.is_empty());
                    let size = page_number(value).and_then(|n| u32::try_from(n).ok());
                    let default = pagination.map_or(DEFAULT_PER_PAGE, |p| p.per_page);
                    match size {
                        // Without page-size choices, picking one is switched off, the table's
                        // own size included (D42).
                        _ if !offers_choices => {
                            ignore(ignored, name, Some(value), IgnoreReason::Disabled);
                        }
                        Some(size) if pagination.is_some_and(|p| p.offers(size)) => {
                            read.per_page = u64::from(size);
                        }
                        // A size the table does not offer: the table's size, and the value
                        // reported as `not_allowed` (D42).
                        _ => {
                            read.per_page = u64::from(default);
                            ignore(ignored, name, Some(value), IgnoreReason::NotAllowed);
                        }
                    }
                }
                "sort" if !features.sort => {
                    ignore(ignored, name, Some(value), IgnoreReason::Disabled);
                }
                "sort" => {
                    let mut keys: Vec<SortKey> = Vec::new();
                    for part in value.split(',').filter(|part| !part.is_empty()) {
                        let key = part.strip_prefix('-').unwrap_or(part);
                        if !scope.sort_allowed.contains(&key) {
                            ignore(ignored, name, Some(part), reason(key));
                        } else if !keys.iter().any(|seen| seen.key == key) {
                            keys.push(SortKey {
                                key: key.to_owned(),
                                descending: part.starts_with('-'),
                            });
                        }
                    }
                    // The last `sort` wins; one without a usable key leaves the default.
                    read.sort_chosen = !keys.is_empty();
                    read.sort = if keys.is_empty() {
                        scope.sort_default.map(parse_sort).unwrap_or_default()
                    } else {
                        keys
                    };
                }
                "search" => match &scope.search {
                    Some(_) if features.search => read.search.term = search_term(value),
                    _ => ignore(ignored, name, Some(value), IgnoreReason::Disabled),
                },
                "strict" => {
                    if features.search && scope.search.is_some() && scope.strict_toggle {
                        read.search.strict = value == "1";
                    } else {
                        ignore(ignored, name, Some(value), IgnoreReason::Disabled);
                    }
                }
                // The legacy `filter=a:1;b:2` string is not parsed (S9).
                "filter" => ignore(ignored, name, Some(value), IgnoreReason::Unknown),
                _ => {
                    let Some((base, key, rest)) = bracketed(name) else {
                        // `page[]`, `sort[x]`, ...: a table parameter in no known shape.
                        if is_table_base(name) {
                            ignore(ignored, name, None, IgnoreReason::Unknown);
                        }
                        continue;
                    };
                    match base {
                        "search" => match &scope.search {
                            _ if !features.search => {
                                ignore(ignored, name, None, IgnoreReason::Disabled);
                            }
                            None => ignore(ignored, name, None, IgnoreReason::Disabled),
                            Some(allowlist) if rest.is_empty() && allowlist.contains(&key) => {
                                let term = search_term(value);
                                if term.is_empty() {
                                    read.search.fields.remove(key);
                                } else {
                                    if key.contains('.') {
                                        relation_searches.push((ignored.len(), at, truncate(name)));
                                    }
                                    read.search.fields.insert(key.to_owned(), term);
                                }
                            }
                            Some(_) if rest.is_empty() => ignore(ignored, name, None, reason(key)),
                            Some(_) => ignore(ignored, name, None, IgnoreReason::Unknown),
                        },
                        "filter" => {
                            if !features.filters {
                                ignore(ignored, name, None, IgnoreReason::Disabled);
                                continue;
                            }
                            let Some(filter) = scope.filters.iter().find(|f| f.name == key) else {
                                ignore(ignored, name, None, reason(key));
                                continue;
                            };
                            // The parameter is there (a default does not apply, D36) even
                            // when its value is blank. A blank value is no value in any shape,
                            // also one the filter does not take (D37): only the one-value form
                            // is kept, so a later blank `filter[x]=` still clears an earlier one.
                            let entry = raw.entry(filter.name.as_str()).or_default();
                            match rest {
                                "" => entry.scalar = Some(value.to_owned()),
                                _ if blank(value) => {}
                                "[]" if entry.items.len() < MAX_LIST_ITEMS => {
                                    entry.items.push(value.to_owned());
                                }
                                "[]" => entry.too_many = true,
                                "[from]" => entry.from = Some(value.to_owned()),
                                "[to]" => entry.to = Some(value.to_owned()),
                                _ => entry.bad_shape = true,
                            }
                        }
                        _ => ignore(ignored, name, None, IgnoreReason::Unknown),
                    }
                }
            }
        }

        // Entries known only once the whole query is read go in their place in query-string
        // order: (position in `ignored`, pair index, entry).
        let mut late: Vec<(usize, usize, IgnoredParam)> = Vec::new();
        // S5: strict searches root fields only; a relation key is dropped as `disabled` (it is
        // in the allowlist, so not `unknown`).
        if read.search.strict {
            read.search.fields.retain(|key, _| !key.contains('.'));
            for (position, at, param) in relation_searches {
                late.push((
                    position,
                    at,
                    IgnoredParam::new(param, IgnoreReason::Disabled),
                ));
            }
        }
        if let Some((position, at, value)) = include {
            let (applied, dropped) = read_includes(&scope.includes, &value);
            read.includes = applied;
            late.extend(dropped.into_iter().map(|entry| (position, at, entry)));
        }
        late.sort_by_key(|(position, at, _)| (*position, *at));
        for (offset, (position, _, entry)) in late.into_iter().enumerate() {
            read.ignored.insert(position + offset, entry);
        }
        read.ignored.truncate(MAX_IGNORED);
        // D124: rank order is not a sort expression, so `meta.sort` is empty ("unsorted").
        if read.rank_order(table) {
            read.sort.clear();
        }

        let mut errors = Vec::new();
        for filter in &scope.filters {
            let Some(raw) = raw.remove(filter.name.as_str()) else {
                // No parameter of any shape: the filter's `default` applies (D36), where
                // filters are read at all.
                if let Some(input) = features.filters.then(|| default_input(filter)).flatten() {
                    read.filters.insert(filter.name.clone(), input);
                }
                continue;
            };
            match apply(filter, raw) {
                Ok(Some(input)) => {
                    read.filters.insert(filter.name.clone(), input);
                }
                Ok(None) => {}
                Err(suffixes) => {
                    let label = label(filter, &scope);
                    errors.extend(suffixes.into_iter().map(|suffix| InvalidFilter {
                        key: format!("filter.{}{suffix}", filter.name),
                        filter: filter.name.clone(),
                        label: label.clone(),
                    }));
                }
            }
        }
        if errors.is_empty() {
            Ok(read)
        } else {
            read.invalid = errors.clone();
            Err(InvalidFilters {
                errors,
                query: Box::new(read),
            })
        }
    }

    /// The error bag of a table page whose query had invalid filter values (D48): the Q7 keys
    /// of [`invalid`](Self::invalid) with the English message of `table.filter.invalid`,
    /// `"{label}: invalid value."`; `None` when there are none. Pass it to
    /// [`Page::errors`](crate::Page::errors).
    #[must_use]
    pub fn page_errors(&self) -> Option<crate::PageErrors> {
        self.page_errors_with(|error| format!("{}: invalid value.", error.label))
    }

    /// [`page_errors`](Self::page_errors) with messages from `message` (a translated
    /// `table.filter.invalid`). Never put the submitted value in a message.
    #[must_use]
    pub fn page_errors_with(
        &self,
        message: impl Fn(&InvalidFilter) -> String,
    ) -> Option<crate::PageErrors> {
        (!self.invalid.is_empty()).then(|| {
            self.invalid
                .iter()
                .map(|error| (error.key.clone(), message(error)))
                .collect()
        })
    }

    /// The sort as an expression (`-createdAt,name`); empty when unsorted.
    #[must_use]
    pub fn sort_expression(&self) -> String {
        self.sort
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",")
    }

    /// D247: the full order of the rows: the applied [`sort`](Self::sort) keys, each with NULLs
    /// last in both directions (first for a column built with
    /// [`Column::sort_nulls_first`](crate::Column::sort_nulls_first)), then the resource key
    /// `key` ascending unless the sort already ends with it, so equal values keep one order and
    /// pages neither repeat nor skip a row. Order the data call, a widget table and an export by
    /// it; [`OrderKey::sql`] writes each key for a database.
    #[must_use]
    pub fn order(&self, table: &Table, key: &str) -> Vec<OrderKey> {
        let nulls_first = |sort_key: &str| {
            table
                .columns
                .iter()
                .flat_map(|column| std::iter::once(column).chain(column.columns.iter().flatten()))
                .find(|column| {
                    column.name == sort_key
                        || column.sortable.as_ref().and_then(serde_json::Value::as_str)
                            == Some(sort_key)
                })
                .is_some_and(|column| column.sort_nulls_first)
        };
        let mut order: Vec<OrderKey> = self
            .sort
            .iter()
            .map(|sort| OrderKey {
                key: sort.key.clone(),
                descending: sort.descending,
                nulls_first: nulls_first(&sort.key),
            })
            .collect();
        if order.last().is_none_or(|last| last.key != key) {
            order.push(OrderKey {
                key: key.to_owned(),
                descending: false,
                nulls_first: false,
            });
        }
        order
    }

    /// Rows to skip: `(page − 1) × per_page`, saturating.
    #[must_use]
    pub fn offset(&self) -> u64 {
        self.page.saturating_sub(1).saturating_mul(self.per_page)
    }

    /// The applied value of filter `name`, if any.
    #[must_use]
    pub fn filter(&self, name: &str) -> Option<&FilterInput> {
        self.filters.get(name)
    }

    /// The applied value of a filter built with [`Filter::select_enum`], as a variant of `E`;
    /// `Ok(None)` when the filter has no value.
    ///
    /// # Errors
    ///
    /// When the applied value is not a single value of a variant of `E` (the filter was not
    /// built from `E`, or is `multiple`): a server-side mismatch, never a reason to drop the
    /// filter and return more rows.
    pub fn choice<E: FilterEnum>(&self, name: &str) -> Result<Option<E>, UnknownChoice> {
        match self.filter(name) {
            None => Ok(None),
            Some(FilterInput::Choice(value)) => variant(name, value).map(Some),
            Some(_) => Err(UnknownChoice {
                filter: name.to_owned(),
            }),
        }
    }

    /// The applied values of a `multiple` filter built with [`Filter::select_enum`], in order;
    /// empty when the filter has no value. A single value is a one-item list.
    ///
    /// # Errors
    ///
    /// As [`TableQuery::choice`]: when a value is not a variant of `E`.
    pub fn choices<E: FilterEnum>(&self, name: &str) -> Result<Vec<E>, UnknownChoice> {
        match self.filter(name) {
            None => Ok(Vec::new()),
            Some(FilterInput::Choice(value)) => Ok(vec![variant(name, value)?]),
            Some(FilterInput::Choices(values)) => {
                values.iter().map(|value| variant(name, value)).collect()
            }
            Some(_) => Err(UnknownChoice {
                filter: name.to_owned(),
            }),
        }
    }

    /// `meta` for `total` rows in the actor's scope: page, page size, last page, sort, search,
    /// applied filters and `ignored` (see [`TableMeta::paginate`]).
    #[must_use]
    pub fn meta(&self, total: u64) -> TableMeta {
        let mut meta =
            TableMeta::paginate(self.page, self.per_page, total).sort(self.sort_expression());
        meta.search = self.search.clone();
        meta.filters = self
            .filters
            .iter()
            .map(|(name, input)| (name.clone(), input.to_value()))
            .collect();
        meta.ignored = self.ignored.clone();
        meta.applied_includes = Some(self.includes.clone());
        meta
    }
}

/// A widget's fixed sort ([`TableQuery::parse_widget_sorted`]) that the table may not be
/// sorted by.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct InvalidSort {
    /// The sort expression.
    pub sort: String,
}

impl fmt::Display for InvalidSort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "sort `{}` is not a sort the table allows",
            self.sort.escape_debug()
        )
    }
}

impl std::error::Error for InvalidSort {}

/// Why [`TableQuery::parse_widget_sorted`] failed.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum WidgetQueryError {
    /// Invalid filter values: answer `422` ([`InvalidFilters::validation_error`]).
    Filters(InvalidFilters),
    /// The fixed sort is not allowed: a server error.
    Sort(InvalidSort),
}

impl fmt::Display for WidgetQueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Filters(error) => write!(f, "{} invalid filter values", error.errors.len()),
            Self::Sort(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for WidgetQueryError {}

/// An applied filter value that is not a variant of the enum it is read as
/// ([`TableQuery::choice`]): the table's options and the enum are out of sync. Answer a server
/// error; the value is not shown.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct UnknownChoice {
    /// Filter name.
    pub filter: String,
}

impl fmt::Display for UnknownChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "filter `{}`: the applied value is not a variant of its enum",
            self.filter.escape_debug()
        )
    }
}

impl std::error::Error for UnknownChoice {}

fn variant<E: FilterEnum>(name: &str, value: &Scalar) -> Result<E, UnknownChoice> {
    E::VARIANTS
        .iter()
        .find(|variant| variant.value() == *value)
        .copied()
        .ok_or_else(|| UnknownChoice {
            filter: name.to_owned(),
        })
}

fn parse_sort(expression: &str) -> Vec<SortKey> {
    expression
        .split(',')
        .map(|part| SortKey {
            key: part.strip_prefix('-').unwrap_or(part).to_owned(),
            descending: part.starts_with('-'),
        })
        .collect()
}

/// The label of a filter in its error message.
fn label(filter: &Filter, scope: &QueryScope<'_>) -> String {
    filter
        .title
        .clone()
        .filter(|title| !title.is_empty())
        .or_else(|| {
            scope
                .columns
                .get(filter.name.as_str())
                .copied()
                .flatten()
                .filter(|title| !title.is_empty())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| filter.name.clone())
}

/// The typed value of one filter: `Ok(None)` when nothing usable was sent (empty values), or
/// the error key suffixes (`""`, `".from"`, `".to"`).
fn apply(filter: &Filter, raw: RawFilter) -> Result<Option<FilterInput>, Vec<&'static str>> {
    let whole = || Err(vec![""]);
    match filter.shape() {
        FilterShape::Range => {
            // An empty `filter[x]=` is no filter, as for the other shapes; a value is a 422.
            let scalar = raw.scalar.as_deref().is_some_and(|v| !blank(v));
            if scalar || !raw.items.is_empty() || raw.too_many || raw.bad_shape {
                return whole();
            }
            let bound = |text: Option<String>| text.filter(|text| !blank(text));
            let (from, to) = (bound(raw.from), bound(raw.to));
            if from.is_none() && to.is_none() {
                return Ok(None);
            }
            let kind = match filter.filter_type {
                FilterType::Date | FilterType::DateRange => 0,
                FilterType::Number | FilterType::NumberRange => 1,
                _ => 2,
            };
            match kind {
                0 => {
                    let (a, b) = (
                        from.as_deref().map(Date::parse),
                        to.as_deref().map(Date::parse),
                    );
                    bounds(a, b).and_then(|(from, to)| {
                        ordered(from, to).map(|()| Some(FilterInput::DateRange { from, to }))
                    })
                }
                1 => {
                    let (a, b) = (from.as_deref().map(number), to.as_deref().map(number));
                    bounds(a, b).and_then(|(from, to)| {
                        ordered(from, to).map(|()| Some(FilterInput::NumberRange { from, to }))
                    })
                }
                _ => {
                    // Text bounds are trimmed, as a text filter's value is.
                    let (from, to) = (
                        from.map(|t| t.trim().to_owned()),
                        to.map(|t| t.trim().to_owned()),
                    );
                    let short = |t: &Option<String>| t.as_deref().is_none_or(text_value);
                    let (a, b) = (short(&from), short(&to));
                    let mut suffixes = Vec::new();
                    if !a {
                        suffixes.push(".from");
                    }
                    if !b {
                        suffixes.push(".to");
                    }
                    if suffixes.is_empty() {
                        Ok(Some(FilterInput::TextRange { from, to }))
                    } else {
                        Err(suffixes)
                    }
                }
            }
        }
        FilterShape::List => {
            if raw.from.is_some() || raw.to.is_some() || raw.bad_shape || raw.too_many {
                return whole();
            }
            let mut choices: Vec<Scalar> = Vec::new();
            for value in raw.scalar.into_iter().chain(raw.items) {
                if blank(&value) {
                    continue;
                }
                let Some(choice) = choice(filter, &value) else {
                    return whole();
                };
                if !choices.contains(&choice) {
                    choices.push(choice);
                }
            }
            Ok((!choices.is_empty()).then_some(FilterInput::Choices(choices)))
        }
        FilterShape::Scalar => {
            if raw.from.is_some()
                || raw.to.is_some()
                || !raw.items.is_empty()
                || raw.too_many
                || raw.bad_shape
            {
                return whole();
            }
            let Some(value) = raw.scalar.filter(|value| !blank(value)) else {
                return Ok(None);
            };
            let input = match filter.filter_type {
                FilterType::Text => {
                    let text = value.trim();
                    text_value(text).then(|| FilterInput::Text(text.to_owned()))
                }
                FilterType::Number => number(&value).map(FilterInput::Number),
                FilterType::Date => Date::parse(&value).map(FilterInput::Date),
                FilterType::Boolean if !filter.has_options() => match value.as_str() {
                    "1" => Some(FilterInput::Bool(true)),
                    "0" => Some(FilterInput::Bool(false)),
                    _ => None,
                },
                _ => choice(filter, &value).map(FilterInput::Choice),
            };
            input.map(Some).ok_or_else(|| vec![""])
        }
    }
}

/// The value of `filter`'s `default` as if the client had sent it (D36): `None` without a
/// default, or when the default is not a valid value for the filter ([`Filter`] refuses to
/// serialize such a filter, so the table is never sent).
/// Whether `value` in the query string (`filter[name]=value`, or one `filter[name][]=value`
/// for a list filter) is a valid value of `filter` (D90 related-table links).
pub(crate) fn accepts_value(filter: &Filter, value: &str, list: bool) -> bool {
    let mut raw = RawFilter::default();
    if list {
        raw.items = vec![value.to_owned()];
    } else {
        raw.scalar = Some(value.to_owned());
    }
    matches!(apply(filter, raw), Ok(Some(_)))
}

pub(crate) fn default_input(filter: &Filter) -> Option<FilterInput> {
    let value = filter.default.as_ref()?;
    let mut raw = RawFilter::default();
    match value {
        FilterValue::Scalar(scalar) => raw.scalar = Some(scalar.to_query()),
        FilterValue::List(items) => raw.items = items.iter().map(Scalar::to_query).collect(),
        FilterValue::Range(range) => {
            let bound = |bound: &Option<serde_json::Value>| match bound {
                Some(serde_json::Value::String(text)) => Some(text.clone()),
                Some(serde_json::Value::Number(number)) => Some(number.to_string()),
                _ => None,
            };
            raw.from = bound(&range.from);
            raw.to = bound(&range.to);
        }
    }
    // Valid means it reads back as exactly the declared value: an option value of another
    // type (`"3"` for `3`), text with surrounding whitespace, or a repeated list item is not.
    apply(filter, raw)
        .ok()
        .flatten()
        .filter(|input| input.to_value() == *value)
}

/// Both bounds parsed, or the suffixes of those that failed.
#[allow(clippy::type_complexity)]
fn bounds<T>(
    from: Option<Option<T>>,
    to: Option<Option<T>>,
) -> Result<(Option<T>, Option<T>), Vec<&'static str>> {
    let mut suffixes = Vec::new();
    if matches!(from, Some(None)) {
        suffixes.push(".from");
    }
    if matches!(to, Some(None)) {
        suffixes.push(".to");
    }
    if suffixes.is_empty() {
        Ok((from.flatten(), to.flatten()))
    } else {
        Err(suffixes)
    }
}

/// `from` after `to` is an error on the range as a whole (Q7).
fn ordered<T: PartialOrd>(from: Option<T>, to: Option<T>) -> Result<(), Vec<&'static str>> {
    match (from, to) {
        (Some(from), Some(to)) if from > to => Err(vec![""]),
        _ => Ok(()),
    }
}

/// A value of a choice filter: one of the static options (as the option's typed value), or,
/// with async options, the value as sent.
fn choice(filter: &Filter, value: &str) -> Option<Scalar> {
    if filter.has_options() {
        return filter.options.iter().flatten().find_map(|option| {
            let scalar = match &option.value {
                serde_json::Value::String(text) => Scalar::String(text.clone()),
                serde_json::Value::Bool(flag) => Scalar::Bool(*flag),
                serde_json::Value::Number(number) => {
                    Scalar::Int(number.as_i64().and_then(crate::number::SafeInt::new)?)
                }
                _ => return None,
            };
            (scalar.to_query() == value).then_some(scalar)
        });
    }
    (filter.source.is_some() && text_value(value)).then(|| Scalar::String(value.to_owned()))
}

/// A decimal number: `-?digits(.digits)?`, at most 40 characters and 28 significant digits.
/// An integral value must be a safe integer, |n| <= 2^53 − 1: it is echoed as a JSON number,
/// and D19 has no other encoding for an integer (`"9007199254740993"` would be one).
fn number(text: &str) -> Option<Decimal> {
    let body = text.strip_prefix('-').unwrap_or(text);
    let (int, fraction) = body.split_once('.').unwrap_or((body, "1"));
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if text.len() > 40 || !digits(int) || !digits(fraction) {
        return None;
    }
    Decimal::from_str_exact(text).ok().filter(|value| {
        !value.fract().is_zero() || value.abs() <= Decimal::from(crate::number::MAX_SAFE_INTEGER)
    })
}

/// Empty, or only whitespace: no value (the renderer sends empty values for cleared controls).
fn blank(text: &str) -> bool {
    text.trim().is_empty()
}

/// A text or async filter value the application can bind as a parameter: at most
/// [`MAX_VALUE_CHARS`] characters and no control character (`char::is_control`: U+0000 to
/// U+001F, U+007F to U+009F). PostgreSQL, for one, rejects U+0000 in a text parameter, and an
/// invalid filter value is a 422, never a 500 (`filter.schema.json`).
fn text_value(text: &str) -> bool {
    text.chars().count() <= MAX_VALUE_CHARS && !text.chars().any(char::is_control)
}

/// A search term as the application gets it: every control character (see [`text_value`])
/// becomes a space, the term is trimmed and cut to `max` characters. Search has no 422, so a
/// term is cleaned rather than refused.
pub(crate) fn clean_term(value: &str, max: usize) -> String {
    let spaced: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    spaced.trim().chars().take(max).collect()
}

fn search_term(value: &str) -> String {
    clean_term(value, MAX_VALUE_CHARS)
}

/// At most [`MAX_VALUE_CHARS`] characters.
fn truncate(text: &str) -> String {
    text.chars().take(MAX_VALUE_CHARS).collect()
}

/// D120 item 5: the names of one `include` value the actor is offered, in order, and the
/// `ignored` entries of the rest.
fn read_includes(offered: &[&str], value: &str) -> (Vec<String>, Vec<IgnoredParam>) {
    // Past this many distinct names nothing more can be reported (`MAX_IGNORED`).
    let most = crate::MAX_INCLUDES + MAX_IGNORED;
    let mut seen = std::collections::BTreeSet::new();
    let mut distinct: Vec<&str> = Vec::new();
    // Blank is D37's: Unicode White_Space, as `str::trim`.
    for name in value.split(',').map(str::trim) {
        if distinct.len() == most {
            break;
        }
        if !name.is_empty() && seen.insert(name) {
            distinct.push(name);
        }
    }
    let mut applied = Vec::new();
    let mut dropped = Vec::new();
    for (index, name) in distinct.into_iter().enumerate() {
        let reason = if index >= crate::MAX_INCLUDES {
            IgnoreReason::NotAllowed
        } else if offered.contains(&name) {
            applied.push(name.to_owned());
            continue;
        } else {
            IgnoreReason::Unknown
        };
        let entry = IgnoredParam::new("include", reason);
        dropped.push(if crate::common::is_name(name) {
            entry.value(truncate(name))
        } else {
            entry
        });
    }
    (applied, dropped)
}

/// A page number or page size: decimal digits only, 1 to 2^53 − 1.
fn page_number(value: &str) -> Option<u64> {
    if value.is_empty() || value.len() > 20 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value
        .parse::<u64>()
        .ok()
        .filter(|number| (1..=crate::number::MAX_SAFE_INTEGER.unsigned_abs()).contains(number))
}

/// The table parameters by base name (`page`, `filter`, ...).
fn is_table_base(name: &str) -> bool {
    let base = name.split('[').next().unwrap_or(name);
    ["page", "perPage", "sort", "search", "strict", "filter"].contains(&base)
}

/// `base[key]rest` with a non-empty key without brackets: `filter[status][]` gives
/// `("filter", "status", "[]")`.
fn bracketed(name: &str) -> Option<(&str, &str, &str)> {
    let (base, rest) = name.split_once('[')?;
    let (key, rest) = rest.split_once(']')?;
    if key.is_empty() || key.contains('[') || !matches!(base, "filter" | "search") {
        return None;
    }
    Some((base, key, rest))
}

/// Splits a raw query string into decoded pairs (`+` is a space, `%XX` a byte, invalid
/// UTF-8 becomes U+FFFD, a malformed escape stays as it is).
pub(crate) fn split_query(query: &str) -> impl Iterator<Item = (String, String)> + '_ {
    query
        .strip_prefix('?')
        .unwrap_or(query)
        .split('&')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (name, value) = part.split_once('=').unwrap_or((part, ""));
            (decode(name), decode(value))
        })
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let hex = |byte: u8| {
        (byte as char)
            .to_digit(16)
            .and_then(|d| u8::try_from(d).ok())
    };
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                (Some(high), Some(low)) => {
                    out.push(high * 16 + low);
                    i += 3;
                    continue;
                }
                _ => out.push(b'%'),
            },
            byte => out.push(byte),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One key of the rows' order (D247, [`TableQuery::order`]).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct OrderKey {
    /// The sort key (a column's sort key, or the resource key).
    pub key: String,
    /// Descending.
    pub descending: bool,
    /// NULLs come first (in both directions); else last.
    pub nulls_first: bool,
}

/// A database for [`OrderKey::sql`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SqlDialect {
    /// PostgreSQL: `NULLS LAST` / `NULLS FIRST`.
    Postgres,
    /// MySQL and MariaDB: `x IS NULL` as the key before `x`.
    MySql,
    /// SQLite: `x IS NULL` as the key before `x`.
    Sqlite,
}

impl OrderKey {
    /// The `ORDER BY` terms of this key for `expression`, the application's own SQL for the
    /// column (never text from the request): PostgreSQL `x ASC NULLS LAST`, MySQL, MariaDB and
    /// SQLite `x IS NULL ASC, x ASC`.
    #[must_use]
    pub fn sql(&self, expression: &str, dialect: SqlDialect) -> String {
        let direction = if self.descending { "DESC" } else { "ASC" };
        match dialect {
            SqlDialect::Postgres => {
                let nulls = if self.nulls_first { "FIRST" } else { "LAST" };
                format!("{expression} {direction} NULLS {nulls}")
            }
            SqlDialect::MySql | SqlDialect::Sqlite => {
                let nulls = if self.nulls_first { "DESC" } else { "ASC" };
                format!("{expression} IS NULL {nulls}, {expression} {direction}")
            }
        }
    }

    /// Compare two values of this key in memory, NULL (`None`) placed as the key says.
    #[must_use]
    pub fn compare<T: Ord>(&self, a: Option<T>, b: Option<T>) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        match (a, b) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) if self.nulls_first => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) if self.nulls_first => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) if self.descending => b.cmp(&a),
            (Some(a), Some(b)) => a.cmp(&b),
        }
    }
}

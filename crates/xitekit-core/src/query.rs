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
//! widget does not enable), and `not_allowed` for a `perPage` the table does not offer. The legacy `filter=a:1;b:2` string is `unknown` with its value (S9).
//!
//! An invalid VALUE of a declared filter is not dropped: [`TableQuery::parse`] fails with
//! [`InvalidFilters`], answered `422` with the keys `filter.x`, `filter.x.from`, `filter.x.to`
//! (Q7, S9) to a plain-JSON client: a bad date or number, a value that is not one of the
//! options, `true` for a boolean filter, a list for a one-value filter, a range whose `from` is
//! after its `to`, a text or async value with a control character. An Inertia visit or a
//! document request gets the page instead (D48): [`TableQuery::parse_visit`] drops the invalid
//! filter and lists it in [`TableQuery::invalid`].
//!
//! A blank value (empty, or only Unicode White_Space) is no value, whatever the shape of its
//! parameter (D37): `filter[x]=`, `filter[x][from]=`, `filter[x][]=`, also `filter[x][]=` on a
//! filter that takes one value, apply nothing and report nothing (the renderer sends them for
//! cleared controls). The blank test runs on the value as sent; then text values (a `text`
//! filter, the bounds of a text range) are trimmed; then the control-character test runs. Other
//! values are read as sent (`filter[qty]=%205` is a 422).
//!
//! A filter's `default` applies when the query has no `filter[x]` parameter of any shape
//! (D36), where filters are read at all; a blank parameter clears it.
//!
//! A `perPage` the table does not offer falls back to its `perPage` and is reported
//! `not_allowed` with its value; on a table without `perPageOptions` any `perPage` is
//! `disabled` (D42).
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
    /// their one encoding (D19), dates as `YYYY-MM-DD`, a boolean as `true` / `false`, an
    /// option's value with its type, an async value as the string sent (D38).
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

/// Invalid filter values of a query (S9): answer `422` with [`InvalidFilters::validation_error`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct InvalidFilters {
    /// Every invalid value, in the table's filter order, each key once.
    pub errors: Vec<InvalidFilter>,
}

impl InvalidFilters {
    /// The 422 body with the English message of `table.filter.invalid`, `"{label}: invalid value."`.
    #[must_use]
    pub fn validation_error(&self) -> ValidationError {
        self.validation_error_with(|error| format!("{}: invalid value.", error.label))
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

impl InvalidFilters {
    /// The errors for the page's `props.errors` (D48, D23: one string per key), with the
    /// English message of `table.filter.invalid`.
    #[must_use]
    pub fn page_errors(&self) -> crate::PageErrors {
        self.page_errors_with(|error| format!("{}: invalid value.", error.label))
    }

    /// [`page_errors`](Self::page_errors) with messages from `message`. Never put the
    /// submitted value in a message.
    #[must_use]
    pub fn page_errors_with(
        &self,
        message: impl Fn(&InvalidFilter) -> String,
    ) -> crate::PageErrors {
        self.errors
            .iter()
            .map(|error| (error.key.clone(), message(error)))
            .collect()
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
/// what it dropped (see the [module docs](self)).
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
    /// Filters dropped for an invalid value on a page visit (D48, [`TableQuery::parse_visit`]);
    /// `None` from the other parsers, which fail instead. Send them with the page
    /// ([`Page::filter_errors`](crate::Page::filter_errors)).
    pub invalid: Option<InvalidFilters>,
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
            invalid: None,
        }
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
        let all = Features {
            pagination: true,
            sort: true,
            filters: true,
            search: true,
        };
        strict(Self::read(table, pairs, all))
    }

    /// Reads the query string of a table page requested by an Inertia visit (full or partial)
    /// or a document request (D48): never a 422. Each filter with an invalid value is dropped as
    /// if it had been blank (its `default` does not come back), and listed in
    /// [`TableQuery::invalid`] for the page's `props.errors`. Plain-JSON clients
    /// (`X-Xitekit: 1`) keep the 422 of [`parse`](Self::parse).
    ///
    /// ```
    /// use xitekit_core::{Column, Filter, Table, TableQuery};
    ///
    /// let table = Table::new("items")
    ///     .column(Column::text("updatedAt").title("Updated"))
    ///     .filter(Filter::date_range("updatedAt"));
    /// let query = TableQuery::parse_visit(&table, "filter[updatedAt][from]=2026-13-45");
    /// assert!(query.filters.is_empty());
    /// let errors = query.invalid.unwrap().page_errors();
    /// assert_eq!(errors["filter.updatedAt.from"], "Updated: invalid value.");
    /// ```
    #[must_use]
    pub fn parse_visit(table: &Table, query: &str) -> Self {
        let all = Features {
            pagination: true,
            sort: true,
            filters: true,
            search: true,
        };
        let (mut read, invalid) = Self::read(table, split_query(query), all);
        read.invalid = invalid;
        read
    }

    /// Reads the query of a lazy dashboard table widget: controls its `features` do not enable
    /// are `disabled` (D14, D17).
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
            },
            |f| Features {
                pagination: on(f.pagination),
                sort: on(f.sort),
                filters: on(f.filters),
                search: on(f.search),
            },
        );
        strict(Self::read(table, split_query(query), features))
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
        Ok(query)
    }

    #[allow(clippy::too_many_lines)]
    fn read<K: AsRef<str>, V: AsRef<str>>(
        table: &Table,
        pairs: impl IntoIterator<Item = (K, V)>,
        features: Features,
    ) -> (Self, Option<InvalidFilters>) {
        let scope = table.query_scope();
        let mut read = Self::defaults(table, &scope);
        let mut raw: BTreeMap<&str, RawFilter> = BTreeMap::new();
        // Why a key that is not applied is dropped (Q13).
        let reason = |key: &str| {
            if scope.masked.contains(key) {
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
        let mut relation_searches: Vec<(usize, String)> = Vec::new();
        for (name, value) in pairs.into_iter().take(MAX_QUERY_PAIRS) {
            let (name, value) = (name.as_ref(), value.as_ref());
            let ignored = &mut read.ignored;
            match name {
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
                        // A size the table does not offer: its own size, reported (D42).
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
                                        relation_searches.push((ignored.len(), truncate(name)));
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
                            let entry = raw.entry(filter.name.as_str()).or_default();
                            // D37: the blank test runs first, on the value as sent, whatever
                            // the shape; the parameter still counts as sent (no `default`).
                            if blank(value) {
                                continue;
                            }
                            match rest {
                                "" => entry.scalar = Some(value.to_owned()),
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

        // S5: strict searches root fields only; a relation key is dropped as `disabled` (it is
        // in the allowlist, so not `unknown`), in its place in query-string order.
        if read.search.strict {
            read.search.fields.retain(|key, _| !key.contains('.'));
            for (at, param) in relation_searches.into_iter().rev() {
                if read.ignored.len() < MAX_IGNORED {
                    let entry = IgnoredParam::new(param, IgnoreReason::Disabled);
                    read.ignored.insert(at, entry);
                }
            }
        }

        let mut errors = Vec::new();
        for filter in &scope.filters {
            let Some(raw) = raw.remove(filter.name.as_str()) else {
                // D36: no parameter of any shape applies the filter's `default`, where filters
                // are read at all.
                let default = filter.default.as_ref().filter(|_| features.filters);
                if let Some(input) = default.and_then(|value| value_input(filter, value)) {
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
        (
            read,
            (!errors.is_empty()).then_some(InvalidFilters { errors }),
        )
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
#[derive(Debug, Clone, PartialEq, Eq)]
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

fn strict(
    (read, invalid): (TableQuery, Option<InvalidFilters>),
) -> Result<TableQuery, InvalidFilters> {
    invalid.map_or(Ok(read), Err)
}

/// A filter value (a `default`) read as if it had been sent in the query string: the typed
/// input when it is a valid value for `filter`, the same JSON value reported back, type
/// included (D36). `None` when it is not.
pub(crate) fn value_input(filter: &Filter, value: &FilterValue) -> Option<FilterInput> {
    let bound = |bound: &Option<serde_json::Value>| match bound {
        None => None,
        Some(serde_json::Value::String(text)) => Some(text.clone()),
        Some(other) => Some(other.to_string()),
    };
    let raw = match value {
        FilterValue::Scalar(scalar) => RawFilter {
            scalar: Some(scalar.to_query()),
            ..RawFilter::default()
        },
        FilterValue::List(items) => RawFilter {
            items: items.iter().map(Scalar::to_query).collect(),
            too_many: items.len() > MAX_LIST_ITEMS,
            ..RawFilter::default()
        },
        FilterValue::Range(range) => RawFilter {
            from: bound(&range.from),
            to: bound(&range.to),
            ..RawFilter::default()
        },
    };
    apply(filter, raw)
        .ok()
        .flatten()
        .filter(|input| input.to_value() == *value)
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

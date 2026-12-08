//! [`ModelOptions`]: an [`OptionsScope`] over a database table, written once with the actor's
//! scope as a required input (XIT-162, `docs/security.md`).
//!
//! Every `async_select` field or async filter needs a source that lists options for a search,
//! a page cursor and the `dependsOn` values, and labels a stored value. Written by hand, each
//! copy is a chance to forget the tenant filter, escape a `LIKE` wrongly, page without a stable
//! order or label a foreign key. `ModelOptions` writes those queries once:
//!
//! - **Scope first.** The only constructors are [`ModelOptions::scoped`] (a closure that builds
//!   the actor's base query and never sees the request) and [`ModelOptions::unscoped`] (global
//!   reference data: every actor sees every row). Every query it runs starts from that base:
//!   the page, the labels, and the subqueries of [`ModelOptions::depends_on_scoped`].
//! - **No SQL from the request.** The search term, the cursor and the dependency values are
//!   bound values, typed before binding. Column names come from the application and are
//!   checked as plain identifiers when the source is used.
//! - **Bounded work.** At most `limit + 1` rows per page (`limit` ≤ 100), an offset cursor of at
//!   most [`MAX_OPTIONS_OFFSET`], labels for at most [`MAX_SELECTED`](xitekit_core::MAX_SELECTED)
//!   values.
//! - **Only declared data leaves.** An option carries its value, label, description, icon,
//!   color and `disabled`, read from declared columns or computed by closures that only see the
//!   declared columns ([`OptionRow`]).
//!
//! ```no_run
//! use laravel::db::{self, col};
//! use laravel::prelude::*;
//! use xitekit_core::{Field, OptionsResponse, SearchSpec};
//! use xitekit_laravel_rust::options::ModelOptions;
//!
//! /// The customers of the actor's tenant: one source for the options and the labels.
//! fn customers(tenant: i64) -> ModelOptions {
//!     ModelOptions::scoped(move || {
//!         db::table("customers")
//!             .filter(col("tenant_id").eq(tenant) & col("deleted_at").is_null())
//!     })
//!     .label("name")
//!     .description("city")
//!     .search_spec(&SearchSpec::fields(["name", "city"]))
//! }
//!
//! async fn options(request: Request) -> laravel::Result<Json<OptionsResponse>> {
//!     let form = xitekit_core::Form::new("orders", "/orders"); // the form as the actor sees it
//!     let (_field, query) = xitekit_laravel_rust::field_options(&request, &form, "customers")?;
//!     // the ability check (403) goes here, before any query
//!     xitekit_laravel_rust::options_answer(&customers(1), &query).await
//! }
//! ```
//!
//! **Search.** The source follows the field's `SearchSpec` (`search.schema.json`), `hybrid`
//! subset: the term (control characters already spaces, trimmed and cut to 255 characters by
//! [`OptionsRequest::parse`]) is split on Unicode White_Space; every token must match (AND),
//! the columns are OR-ed; `fields` match with `LIKE ? ESCAPE '\'` as `%token%` (strategy
//! `like`, and `full_text` for now) or `token%` (`prefix`), with `%`, `_` and `\` literal;
//! `exact` columns compare with `=`. A term shorter than `minLength` code points adds no
//! constraint; `enabled: false` ignores the term. Case folding is the driver's case-insensitive
//! `LIKE` (`ILIKE` on PostgreSQL, the column collation on MySQL, ASCII only on SQLite): give
//! PostgreSQL a UTF-8 ctype and MySQL `utf8mb4` columns with a `_ci` collation
//! (`docs/ci.md`, database matrix).
//!
//! **Paging.** The cursor is a decimal offset into the ordered rows, never row data. A cursor
//! that is not one, or above [`MAX_OPTIONS_OFFSET`], is the first page, and the source never
//! issues a cursor past it: rows further down are reached by searching. The offset applies
//! inside the scoped query, so a forged cursor only moves within the actor's own rows. A NULL
//! label or order value sorts as the engine sorts it (smallest on SQLite and MySQL, largest on
//! PostgreSQL); the value breaks ties, so paging is stable on each.
//!
//! **Trees.** [`ModelOptions::tree`] sends a nested set in pre-order with in-scope `depth`,
//! context ancestors for a search, [`exclude_subtree`](ModelOptions::exclude_subtree) and
//! [`label_path`](ModelOptions::label_path); every subquery limits its aliased copy of the
//! table by the scope's own values.
//!
//! **Writes still check.** Options are a hint: the save reaches the chosen value through the
//! same scope (`reach` / `reach_all`) and checks `exclude` again.

use std::collections::BTreeSet;
use std::sync::Arc;

use laravel::db::{self, AnyRow, Builder, Condition, Decode, Direction, col};
use serde_json::Value;
use xitekit_core::{OptionsRequest, OptionsResponse, OptionsScope, SearchSpec, SelectOption};

/// The highest offset a cursor may carry; a larger or malformed cursor is the first page, and no
/// cursor past it is ever issued.
pub const MAX_OPTIONS_OFFSET: u64 = 5000;

/// The most engine candidates [`ModelOptions::engine_hits`] takes for one term (D152).
pub const MAX_ENGINE_HITS: usize = 1000;

/// The longest label or description, in characters; longer ones are cut.
const MAX_TEXT: usize = 255;

/// The type of an option value on the wire: `10` and `"10"` are different values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ValueType {
    /// A safe integer (`common.schema.json#/$defs/safeInteger`).
    Int,
    /// A string of 1 to 255 characters without control characters.
    Str,
}

type BaseFn = Arc<dyn Fn() -> Builder + Send + Sync>;
type TextFn = Arc<dyn Fn(&OptionRow<'_>) -> laravel::Result<Option<String>> + Send + Sync>;
type FlagFn = Arc<dyn Fn(&OptionRow<'_>) -> laravel::Result<bool> + Send + Sync>;
type DependsFn = Arc<dyn Fn(Builder, &Dependency<'_>) -> Option<Builder> + Send + Sync>;
type SearchFn = Arc<dyn Fn(Builder, &str) -> Builder + Send + Sync>;

#[derive(Clone)]
enum Base {
    Scoped(BaseFn),
    Unscoped(String),
}

impl Base {
    fn query(&self) -> Builder {
        match self {
            // A base's own order would change the paging: the source orders.
            Base::Scoped(base) => base().unordered(),
            Base::Unscoped(table) => db::table(table.as_str()),
        }
    }
}

#[derive(Clone)]
enum Rule {
    With(DependsFn),
    Scoped { column: String, parent: Parent },
}

#[derive(Clone)]
struct Parent {
    base: Base,
    value: String,
    value_type: ValueType,
}

#[derive(Clone)]
struct Depends {
    name: String,
    optional: bool,
    rule: Rule,
}

/// One `dependsOn` value of an options request, as [`ModelOptions::depends_on`] sees it.
#[derive(Debug, Clone, Copy)]
pub struct Dependency<'a> {
    request: &'a OptionsRequest,
    name: &'a str,
}

impl<'a> Dependency<'a> {
    /// The dependency's name (the field it depends on).
    #[must_use]
    pub fn name(&self) -> &'a str {
        self.name
    }

    /// The single value ([`OptionsRequest::value`]).
    #[must_use]
    pub fn value(&self) -> Option<&'a str> {
        self.request.value(self.name)
    }

    /// The list value ([`OptionsRequest::list`]); a single value reads as a list of one.
    #[must_use]
    pub fn list(&self) -> Vec<&'a str> {
        self.request.list(self.name)
    }

    /// The boolean value ([`OptionsRequest::flag`]).
    #[must_use]
    pub fn flag(&self) -> Option<bool> {
        self.request.flag(self.name)
    }

    fn is_empty(&self) -> bool {
        self.value().is_none() && self.list().is_empty()
    }
}

/// The declared columns of one row, for the closures of [`ModelOptions`] (`label_with`,
/// `description_with`, `icon_with`, `color_with`, `disabled_when`). Only the value column, the
/// label and description columns and the [`ModelOptions::columns`] are read; asking for any
/// other column is an error.
pub struct OptionRow<'a> {
    row: &'a AnyRow,
    names: &'a [String],
}

impl OptionRow<'_> {
    /// The value of the declared column `column` (`Option<T>` for a nullable one).
    ///
    /// # Errors
    ///
    /// A column that was not declared, or a value that does not decode as `T`.
    pub fn get<T: Decode>(&self, column: &str) -> laravel::Result<T> {
        let index = self
            .names
            .iter()
            .position(|name| name == column)
            .ok_or_else(|| {
                laravel::Error::msg(format!(
                    "model options: column `{column}` is not declared; add it with `.columns([..])`"
                ))
            })?;
        self.row.try_get::<T>(index + 1)
    }

    /// The text of the declared column `column`; `None` for `NULL`.
    ///
    /// # Errors
    ///
    /// As [`get`](Self::get).
    pub fn text(&self, column: &str) -> laravel::Result<Option<String>> {
        self.get::<Option<String>>(column)
    }
}

/// A customisable, scoped [`OptionsScope`] over one table: see the [module docs](self).
///
/// A misconfigured source (a column that is not a plain identifier, a secret-looking label,
/// search or order column without [`not_secret`](Self::not_secret), a `SearchSpec` feature
/// this source does not implement) fails every query with a server error, never answers
/// options; [`problem`](Self::problem) names the first mistake for a test.
#[derive(Clone)]
#[must_use]
pub struct ModelOptions {
    base: Base,
    value: String,
    value_type: ValueType,
    label: Option<String>,
    label_with: Option<TextFn>,
    description: Option<String>,
    description_with: Option<TextFn>,
    icon_with: Option<TextFn>,
    color_with: Option<TextFn>,
    disabled_when: Option<FlagFn>,
    columns: Vec<String>,
    search: Option<SearchSpec>,
    search_with: Option<SearchFn>,
    /// The engine's candidates for the term (D152).
    engine_hits: Option<Vec<Value>>,
    integers: Vec<String>,
    min_search: usize,
    order: Vec<(String, Direction)>,
    depends: Vec<Depends>,
    exclude: Vec<Value>,
    not_secret: Vec<String>,
    tree: Option<NestedSet>,
    depth_column: Option<String>,
    context: Context,
    exclude_subtree: Vec<Value>,
    label_path: Option<String>,
    problems: Vec<String>,
}

impl ModelOptions {
    /// Options from the actor's base query, built by `base` from the actor alone (tenant,
    /// owner, soft-deleted rows out, ability-specific filters). `base` takes no request: the
    /// options and the labels always share one scope. Select from the table itself (no alias;
    /// a join needs qualified columns); the source replaces `select` and drops any `order_by`. Do not set a `limit` or
    /// `offset`, and keep joins one row per value (a repeated value is a server error).
    pub fn scoped(base: impl Fn() -> Builder + Send + Sync + 'static) -> Self {
        Self::new(Base::Scoped(Arc::new(base)))
    }

    /// Options from every row of `table`: **every actor sees every row**. Only for global
    /// reference data (countries, currencies); anything owned by a tenant or a user is
    /// [`scoped`](Self::scoped).
    pub fn unscoped(table: impl Into<String>) -> Self {
        let table = table.into();
        let mut options = Self::new(Base::Unscoped(table.clone()));
        options.identifier("table", &table);
        options
    }

    fn new(base: Base) -> Self {
        Self {
            base,
            value: "id".into(),
            value_type: ValueType::Int,
            label: None,
            label_with: None,
            description: None,
            description_with: None,
            icon_with: None,
            color_with: None,
            disabled_when: None,
            columns: Vec::new(),
            search: None,
            search_with: None,
            engine_hits: None,
            integers: Vec::new(),
            min_search: 0,
            order: Vec::new(),
            depends: Vec::new(),
            exclude: Vec::new(),
            not_secret: Vec::new(),
            tree: None,
            depth_column: None,
            context: Context::Selectable,
            exclude_subtree: Vec::new(),
            label_path: None,
            problems: Vec::new(),
        }
    }

    fn identifier(&mut self, what: &str, name: &str) {
        if !is_identifier(name) {
            self.problems.push(format!(
                "model options: {what} `{name}` is not a plain identifier (`column` or `table.column`, lowercase)"
            ));
        }
    }

    /// The option value: `column` of type `value_type` (default: `id` as [`ValueType::Int`]).
    /// The column must be unique and non-null within the scope (the primary key or a unique
    /// code); a page or a label lookup that finds one value twice is a server error.
    pub fn value(mut self, column: impl Into<String>, value_type: ValueType) -> Self {
        self.value = column.into();
        self.identifier("value column", &self.value.clone());
        self.value_type = value_type;
        self
    }

    /// The label column. A `NULL` or empty label shows the value as text; a label is cut at 255
    /// characters. Also the default order.
    pub fn label(mut self, column: impl Into<String>) -> Self {
        let column = column.into();
        self.identifier("label column", &column);
        self.label = Some(column);
        self
    }

    /// The label computed from the declared columns ([`columns`](Self::columns)). An empty
    /// label shows the value as text.
    pub fn label_with(
        mut self,
        label: impl Fn(&OptionRow<'_>) -> laravel::Result<String> + Send + Sync + 'static,
    ) -> Self {
        self.label_with = Some(Arc::new(move |row| label(row).map(Some)));
        self
    }

    /// The description column (cut at 255 characters; `NULL` or empty sends none).
    pub fn description(mut self, column: impl Into<String>) -> Self {
        let column = column.into();
        self.identifier("description column", &column);
        self.description = Some(column);
        self
    }

    /// The description computed from the declared columns.
    pub fn description_with(
        mut self,
        description: impl Fn(&OptionRow<'_>) -> laravel::Result<Option<String>> + Send + Sync + 'static,
    ) -> Self {
        self.description_with = Some(Arc::new(description));
        self
    }

    /// An icon token per row (`heroicon-o-tag`); a value that is not an icon token is dropped.
    pub fn icon_with(
        mut self,
        icon: impl Fn(&OptionRow<'_>) -> laravel::Result<Option<String>> + Send + Sync + 'static,
    ) -> Self {
        self.icon_with = Some(Arc::new(icon));
        self
    }

    /// A color token per row (`success`); a value that is not a color token is dropped.
    pub fn color_with(
        mut self,
        color: impl Fn(&OptionRow<'_>) -> laravel::Result<Option<String>> + Send + Sync + 'static,
    ) -> Self {
        self.color_with = Some(Arc::new(color));
        self
    }

    /// Send the row as `disabled: true` when `disabled` holds (shown, not selectable). Applies
    /// to the labels too.
    pub fn disabled_when(
        mut self,
        disabled: impl Fn(&OptionRow<'_>) -> laravel::Result<bool> + Send + Sync + 'static,
    ) -> Self {
        self.disabled_when = Some(Arc::new(disabled));
        self
    }

    /// More columns the closures read through [`OptionRow`]. They are selected, never sent as
    /// they are, and are checked like label columns (a secret-looking name needs
    /// [`not_secret`](Self::not_secret)).
    pub fn columns(mut self, columns: impl IntoIterator<Item = impl Into<String>>) -> Self {
        for column in columns {
            let column = column.into();
            self.identifier("column", &column);
            if !self.columns.contains(&column) {
                self.columns.push(column);
            }
        }
        self
    }

    /// Search as the field's `SearchSpec` says: pass the `search` of the field that
    /// [`field_options`](crate::field_options) returned, so the source and the field agree
    /// (`testing::assert_field_source` checks it). Implemented: the `hybrid` mode with `fields`,
    /// `exact`, `strategy` (`like`, `prefix`; `full_text` as `like`) and `minLength`; any other
    /// feature (`strict`, `exact` mode, `relations`, `splitByComma`, `keyExact`, `normalize`,
    /// `allowlist`) makes the source fail closed.
    pub fn search_spec(mut self, spec: &SearchSpec) -> Self {
        self.search = Some(spec.clone());
        self
    }

    /// Search the `columns` with `LIKE` (`%token%`), as `SearchSpec::fields(columns)`: for an
    /// async filter, which has no `SearchSpec`.
    pub fn search(self, columns: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.search_spec(&SearchSpec::fields(columns))
    }

    /// A custom search condition instead of the column match: `search(query, term)` adds bound
    /// conditions for the (non-empty) term. It replaces the `fields` / `exact` match of
    /// [`search_spec`](Self::search_spec), while `min_search` and the spec's `minLength` and
    /// `enabled` still apply. Never format the term into SQL.
    pub fn search_with(
        mut self,
        search: impl Fn(Builder, &str) -> Builder + Send + Sync + 'static,
    ) -> Self {
        self.search_with = Some(Arc::new(search));
        self
    }

    /// Back the search with a search engine (D152): `keys` are the engine's candidates for this
    /// request's term (build the source per request, never reuse it for another term). A
    /// non-empty term (at least [`min_search`](Self::min_search) characters) matches exactly
    /// those keys whose current row is inside this source's scope, dependencies and
    /// exclusions, labelled from the row, never from the engine document, in this source's
    /// order (the engine's relevance is not kept); `enabled` and `minLength` of a
    /// [`search_spec`](Self::search_spec) and a [`search_with`](Self::search_with) closure do
    /// not apply. Without a term, or with a blank one, the options are the SQL ones; a `key`
    /// is reached through the scope before (D94). Ask the engine for the label column only,
    /// filtered by the actor's scope attributes, and pass every candidate (at most
    /// [`MAX_ENGINE_HITS`], each of the source's [`ValueType`], or the source is a
    /// [`problem`](Self::problem)): a stale, deleted or out-of-scope one drops out here.
    pub fn engine_hits(mut self, keys: impl IntoIterator<Item = impl Into<Value>>) -> Self {
        self.engine_hits = Some(keys.into_iter().map(Into::into).collect());
        self
    }

    /// Integer columns among the `exact` search columns (the value column of a
    /// [`ValueType::Int`] source is one already): a token that is not an integer matches nothing
    /// there, and is never compared with an integer column as text.
    pub fn integers(mut self, columns: impl IntoIterator<Item = impl Into<String>>) -> Self {
        for column in columns {
            let column = column.into();
            self.identifier("integer column", &column);
            self.integers.push(column);
        }
        self
    }

    /// A server guard: a non-empty term shorter than `chars` characters answers empty items,
    /// whatever the client's `min_input_length` says, even when the search is disabled.
    pub fn min_search(mut self, chars: usize) -> Self {
        self.min_search = chars;
        self
    }

    /// Order by `column` (repeatable). The default is the label column, or the value. The
    /// value column is always the last order, so ties page stably.
    pub fn order(mut self, column: impl Into<String>, direction: Direction) -> Self {
        let column = column.into();
        self.identifier("order column", &column);
        self.order.push((column, direction));
        self
    }

    /// Options depend on the field `name` (its `dependsOn`): `rule` maps the value to a
    /// condition, or answers `None` to reject it (empty items, D58). A missing or empty value
    /// answers empty items unless the dependency is [`optional`](Self::optional). For values
    /// that are not keys (a flag, an enum); a key of another record goes through
    /// [`depends_on_scoped`](Self::depends_on_scoped).
    pub fn depends_on(
        mut self,
        name: impl Into<String>,
        rule: impl Fn(Builder, &Dependency<'_>) -> Option<Builder> + Send + Sync + 'static,
    ) -> Self {
        self.depends.push(Depends {
            name: name.into(),
            optional: false,
            rule: Rule::With(Arc::new(rule)),
        });
        self
    }

    /// Options depend on the field `name`, whose value is a key of `parent` (another source):
    /// `column IN (parent's scope WHERE parent.value IN (values))`. The value is typed as the
    /// parent's value before binding (the wrong type answers empty items), so a parent the
    /// actor cannot reach gives empty items even when this source is wider or `unscoped`. A
    /// list value (`values[name][]`) binds as a list.
    pub fn depends_on_scoped(
        mut self,
        name: impl Into<String>,
        column: impl Into<String>,
        parent: &ModelOptions,
    ) -> Self {
        let column = column.into();
        self.identifier("dependency column", &column);
        self.problems.extend(parent.problems.iter().cloned());
        self.depends.push(Depends {
            name: name.into(),
            optional: false,
            rule: Rule::Scoped {
                column,
                parent: Parent {
                    base: parent.base.clone(),
                    value: parent.value.clone(),
                    value_type: parent.value_type,
                },
            },
        });
        self
    }

    /// The last dependency may be missing or empty: then it adds no condition.
    pub fn optional(mut self) -> Self {
        match self.depends.last_mut() {
            Some(depends) => depends.optional = true,
            None => self
                .problems
                .push("model options: `optional()` without a dependency before it".into()),
        }
        self
    }

    /// Values never offered (the record being edited, so it cannot pick itself). Take them from
    /// the server (a `Reached` record), never from the options request. The labels still name
    /// them: a stored value that is excluded keeps its label. Each value must have the source's
    /// [`ValueType`] (`10` for `Int`, `"10"` for `Str`); another type is a [`problem`](Self::problem),
    /// never a silently ignored exclusion. On a [`tree`](Self::tree) an excluded row with an
    /// offered descendant is still sent as a disabled ancestor: use
    /// [`exclude_subtree`](Self::exclude_subtree) where the record must not appear at all
    /// (D149 `excludeSelf`).
    pub fn exclude(mut self, values: impl IntoIterator<Item = impl Into<Value>>) -> Self {
        self.exclude.extend(values.into_iter().map(Into::into));
        self
    }

    /// A column whose name looks secret (`xitekit_core::looks_secret`) but is not one, allowed
    /// as a label, description, search, order or closure column.
    pub fn not_secret(mut self, column: impl Into<String>) -> Self {
        self.not_secret.push(column.into());
        self
    }

    /// Options form a nested-set tree (the field is built with `tree: true`): pre-order
    /// (tree scope columns, `lft`, value), each with `depth`, the number of its **in-scope**
    /// ancestors, so the actor's visible roots are `0` even when the scope starts inside a
    /// bigger tree. A search answers the rows that match or have a matching in-scope
    /// descendant, each once, ancestors before their descendants, and `limit` counts them all.
    /// [`order`](Self::order) is not allowed with a tree. The scoped base must select from
    /// `set`'s table itself (no alias; a join needs qualified columns), since the tree's
    /// subqueries compare its rows with aliased copies of that table, limited to the scope by
    /// [`NestedSet::key`].
    pub fn tree(mut self, set: NestedSet) -> Self {
        for (what, name) in std::iter::once(("tree table", &set.table))
            .chain([
                ("tree `lft` column", &set.lft),
                ("tree `rgt` column", &set.rgt),
            ])
            .chain(set.scope.iter().map(|column| ("tree scope column", column)))
        {
            let name = name.clone();
            self.identifier(what, &name);
        }
        let key = set.key.clone();
        self.identifier("tree key column", &key);
        for name in std::iter::once(&set.table)
            .chain(std::iter::once(&set.lft))
            .chain(std::iter::once(&set.rgt))
            .chain(std::iter::once(&set.key))
            .chain(set.scope.iter())
        {
            if name.contains('.') {
                self.problems.push(format!(
                    "model options: tree name `{name}` must be bare (a table name, or a column of the tree table)"
                ));
            }
        }
        self.tree = Some(set);
        self
    }

    /// Read `depth` from a stored column instead of counting in-scope ancestors. Wrong for a
    /// scope that starts inside a tree (its roots are not `0`); only for scopes that see whole
    /// trees.
    pub fn depth_column(mut self, column: impl Into<String>) -> Self {
        let column = column.into();
        self.identifier("depth column", &column);
        self.depth_column = Some(column);
        self
    }

    /// How rows shown only because a descendant matches the search are sent: selectable
    /// ([`Context::Selectable`], the default) or `disabled` ([`Context::Disabled`]). A context
    /// row that fails a dependency or an exclusion is always `disabled`.
    pub fn ancestors(mut self, context: Context) -> Self {
        self.context = context;
        self
    }

    /// Drop these nodes and all their descendants (a "parent" picker on a node's own edit form,
    /// so it cannot become its own descendant). Take the values from a `Reached` record, and
    /// check the save again. Typed as the value column.
    pub fn exclude_subtree(mut self, values: impl IntoIterator<Item = impl Into<Value>>) -> Self {
        self.exclude_subtree
            .extend(values.into_iter().map(Into::into));
        self
    }

    /// Put the in-scope ancestor path (`Vehicles / Cars`) into `description`, in the options
    /// and in the labels, so the chips of a `multiple` field stay readable outside the tree.
    /// Replaces the description column. At most [`MAX_TREE_DEPTH`] ancestors, cut at 255
    /// characters.
    pub fn label_path(mut self, separator: impl Into<String>) -> Self {
        self.label_path = Some(separator.into());
        self
    }

    /// The first mistake in this source, if any: every query fails closed while there is one.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if let Some(problem) = self.problems.first() {
            return Some(problem.clone());
        }
        // With engine hits the SearchSpec only documents the field: it is not run in SQL.
        if self.engine_hits.is_none()
            && let Some(problem) = self.search.as_ref().and_then(search_problem)
        {
            return Some(problem);
        }
        if let Some(problem) = self.tree_problem() {
            return Some(problem);
        }
        let searched = self.search.iter().flat_map(|spec| {
            spec.fields
                .iter()
                .chain(spec.exact.iter())
                .flatten()
                .map(String::as_str)
        });
        let read = std::iter::once(&self.value)
            .chain(self.label.iter())
            .chain(self.description.iter())
            .chain(self.columns.iter())
            .map(String::as_str)
            .chain(self.order.iter().map(|(column, _)| column.as_str()));
        if let Some(hits) = &self.engine_hits {
            if hits.len() > MAX_ENGINE_HITS {
                return Some(format!(
                    "model options: {} engine hits, more than {MAX_ENGINE_HITS}",
                    hits.len()
                ));
            }
            if let Some(value) = hits
                .iter()
                .find(|value| Typed::of(self.value_type, std::slice::from_ref(value)).is_empty())
            {
                return Some(format!(
                    "model options: engine hit `{value}` is not a {:?} value like the value column `{}`",
                    self.value_type, self.value
                ));
            }
        }
        if let Some(value) = self
            .exclude
            .iter()
            .chain(self.exclude_subtree.iter())
            .find(|value| Typed::of(self.value_type, std::slice::from_ref(value)).is_empty())
        {
            return Some(format!(
                "model options: excluded value `{value}` is not a {:?} value like the value column `{}`, so it would not be excluded",
                self.value_type, self.value
            ));
        }
        for column in searched.clone() {
            if !is_identifier(column) {
                return Some(format!(
                    "model options: search column `{column}` is not a plain identifier"
                ));
            }
        }
        read.chain(searched)
            .find(|column| {
                let name = column.rsplit('.').next().unwrap_or(column);
                xitekit_core::looks_secret(name)
                    && !self.not_secret.iter().any(|allowed| allowed == column)
            })
            .map(|column| {
                format!(
                    "model options: column `{column}` looks secret; it must not be a label, search or order column (`.not_secret(\"{column}\")` if it is not one)"
                )
            })
    }

    fn check(&self) -> laravel::Result<()> {
        match self.problem() {
            Some(problem) => Err(laravel::Error::msg(problem)),
            None => Ok(()),
        }
    }

    /// The `dependsOn` names this source reads, in order.
    pub(crate) fn dependency_names(&self) -> Vec<&str> {
        self.depends
            .iter()
            .map(|depends| depends.name.as_str())
            .collect()
    }

    fn tree_problem(&self) -> Option<String> {
        let Some(set) = &self.tree else {
            let tree_only = [
                (self.depth_column.is_some(), "depth_column"),
                (self.context != Context::Selectable, "ancestors"),
                (!self.exclude_subtree.is_empty(), "exclude_subtree"),
                (self.label_path.is_some(), "label_path"),
            ];
            return tree_only.iter().find(|(used, _)| *used).map(|(_, method)| {
                format!("model options: `{method}` needs a tree (`.tree(NestedSet::new(..))`)")
            });
        };
        if !self.order.is_empty() {
            return Some("model options: `order` is not allowed with a tree (pre-order)".into());
        }
        if self.label_path.is_some()
            && (self.description.is_some() || self.description_with.is_some())
        {
            return Some(
                "model options: `label_path` fills the description; drop `description` / `description_with`".into(),
            );
        }
        if let Base::Unscoped(table) = &self.base
            && table != &set.table
        {
            return Some(format!(
                "model options: the tree table `{}` is not the source's table `{table}`",
                set.table
            ));
        }
        std::iter::once(&self.value)
            .chain(self.read_columns().iter())
            .chain(self.depth_column.iter())
            .find(|column| {
                column
                    .split_once('.')
                    .is_some_and(|(table, _)| table != set.table)
            })
            .map(|column| {
                format!(
                    "model options: column `{column}` is not a column of the tree table `{}`",
                    set.table
                )
            })
    }

    /// Why this tree source would answer wrongly on the current data, if it would: a tree
    /// scope column that is `NULL` in a scoped row, a row key that is not unique in the whole
    /// table, or a first page that fails (an aliased base, a column of another table).
    pub(crate) async fn tree_integrity(&self) -> laravel::Result<Option<String>> {
        let Some(set) = &self.tree else {
            return Ok(Some("the source is not a tree".into()));
        };
        let table = set.table.as_str();
        // The tree queries on the base alone (dependencies would answer empty before any
        // query), so an aliased base or a column of another table fails here.
        let names = self.read_columns();
        let probe = self
            .tree_select(self.base.query(), &names)
            .limit(1)
            .into_query()
            .select()
            .await
            .and_then(|rows| self.page_keys(&rows, names.len() + 1));
        let probe = match probe {
            Ok(keys) => self.paths_of(&keys, &names).await.map(|_| ()),
            Err(error) => Err(error),
        };
        if let Err(error) = probe {
            return Ok(Some(format!("the first page fails: {error}")));
        }
        let blank = col(set.column(table, &set.key)).is_null() | col(self.value.as_str()).is_null();
        if self.base.query().filter(blank).exists().await? {
            return Ok(Some(format!(
                "the tree key `{}` or the value `{}` is NULL in a scoped row",
                set.key, self.value
            )));
        }
        let repeated_value = self
            .base
            .query()
            .select([col(self.value.as_str())])
            .group_by([col(self.value.as_str())])
            .having(col("*").count().gt(1));
        if repeated_value.exists().await? {
            return Ok(Some(format!(
                "the value `{}` is not unique within the scope",
                self.value
            )));
        }
        if !set.scope.is_empty() {
            let nulls = db::any(
                set.scope
                    .iter()
                    .map(|column| col(set.column(table, column)).is_null()),
            );
            if self.base.query().filter(nulls).exists().await? {
                return Ok(Some(format!(
                    "a tree scope column ({}) is NULL in a scoped row",
                    set.scope.join(", ")
                )));
            }
        }
        let repeated = db::table(table)
            .select([col(set.key.as_str())])
            .group_by([col(set.key.as_str())])
            .having(col("*").count().gt(1));
        if repeated.exists().await? {
            return Ok(Some(format!(
                "the tree key `{}` is not unique in `{table}`",
                set.key
            )));
        }
        Ok(None)
    }

    /// Whether this source is a tree.
    pub(crate) fn is_tree(&self) -> bool {
        self.tree.is_some()
    }

    /// Whether the search is a [`search_with`](Self::search_with) closure.
    pub(crate) fn has_custom_search(&self) -> bool {
        self.search_with.is_some()
    }

    /// The `SearchSpec` this source follows, if any.
    pub(crate) fn search_declaration(&self) -> Option<&SearchSpec> {
        self.search.as_ref()
    }

    /// The columns read into an [`OptionRow`], after the value.
    fn read_columns(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for column in self
            .label
            .iter()
            .chain(self.description.iter())
            .chain(self.columns.iter())
        {
            if !names.contains(column) {
                names.push(column.clone());
            }
        }
        names
    }

    fn select(&self, query: Builder, names: &[String]) -> Builder {
        let mut selections = vec![col(self.value.as_str()).alias("xk_value")];
        selections.extend(
            names
                .iter()
                .enumerate()
                .map(|(index, name)| col(name.as_str()).alias(format!("xk_{index}"))),
        );
        query.select(selections)
    }

    /// The matching rows for `request`, or `None` when the answer is empty items.
    fn matching(&self, request: &OptionsRequest, search: bool) -> Option<Builder> {
        let mut query = self.base.query();
        let term = request.search.as_deref().unwrap_or_default();
        if search && !term.is_empty() {
            let length = term.chars().count();
            if length < self.min_search {
                return None;
            }
            let spec = self.search.as_ref();
            let enabled = spec.is_none_or(|spec| spec.enabled);
            let long_enough = spec
                .and_then(|spec| spec.min_length)
                .is_none_or(|min| length >= usize::try_from(min).unwrap_or(usize::MAX));
            if let Some(hits) = &self.engine_hits {
                // D152: the engine's candidates, re-checked by this scoped query.
                query = query.filter(Typed::of(self.value_type, hits).is_in(&self.value));
            } else if enabled && long_enough {
                if let Some(search) = &self.search_with {
                    query = search(query, term);
                } else if let Some(spec) = spec {
                    let integer = |column: &str| {
                        self.integers.iter().any(|int| same_column(int, column))
                            || (same_column(column, &self.value)
                                && self.value_type == ValueType::Int)
                    };
                    // `problem` refused what the condition does not implement, so an error here
                    // is unreachable; it answers no row rather than every row.
                    query = query.filter(crate::search::sql_condition(spec, term, integer).ok()?);
                }
            }
        }
        for depends in &self.depends {
            let dependency = Dependency {
                request,
                name: &depends.name,
            };
            if dependency.is_empty() {
                if depends.optional {
                    continue;
                }
                return None;
            }
            query = match &depends.rule {
                Rule::With(rule) => rule(query, &dependency)?,
                Rule::Scoped { column, parent } => {
                    let values = typed_strings(parent.value_type, &dependency.list())?;
                    let reached = values.within(parent.base.query(), &parent.value);
                    query.filter(col(column.as_str()).is_in(reached))
                }
            };
        }
        let excluded = Typed::of(self.value_type, &self.exclude);
        if !excluded.is_empty() {
            query = query.filter(excluded.not_in(&self.value));
        }
        if let Some(outside) = self.outside_excluded_subtrees() {
            query = query.filter(outside);
        }
        Some(query)
    }

    fn order_by(&self, mut query: Builder) -> Builder {
        if self.order.is_empty()
            && let Some(label) = &self.label
        {
            query = query.order_by(col(label.as_str()).asc());
        }
        for (column, direction) in &self.order {
            query = query.order_by(col(column.as_str()).order(*direction));
        }
        query.order_by(col(self.value.as_str()).asc())
    }

    /// The option of one selected row, `None` for a row whose value cannot be sent.
    fn option(&self, row: &AnyRow, names: &[String]) -> laravel::Result<Option<SelectOption>> {
        let value = match self.value_type {
            ValueType::Int => match row.try_get::<Option<i64>>(0)? {
                Some(int) if is_safe(int) => Value::from(int),
                Some(_) => {
                    tracing::warn!(
                        column = %self.value,
                        "model options: an option value is outside the safe integer range; the row is skipped"
                    );
                    return Ok(None);
                }
                None => return Ok(None),
            },
            ValueType::Str => match row.try_get::<Option<String>>(0)? {
                Some(text) if is_string_value(&text) => Value::from(text),
                Some(_) => {
                    tracing::warn!(
                        column = %self.value,
                        "model options: an option value is not 1 to 255 characters without control characters; the row is skipped"
                    );
                    return Ok(None);
                }
                None => return Ok(None),
            },
        };
        let view = OptionRow { row, names };
        let label = match (&self.label_with, &self.label) {
            (Some(label), _) => label(&view)?,
            (None, Some(column)) => view.text(column)?,
            (None, None) => None,
        };
        let label = label
            .map(|label| cut(&label))
            .filter(|label| !label.trim().is_empty())
            .unwrap_or_else(|| match &value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            });
        let mut option = SelectOption::new(value, label);
        let description = match (&self.description_with, &self.description) {
            (Some(description), _) => description(&view)?,
            (None, Some(column)) => view.text(column)?,
            (None, None) => None,
        };
        option.description = description
            .map(|text| cut(&text))
            .filter(|text| !text.trim().is_empty());
        if let Some(icon) = &self.icon_with {
            option.icon = icon(&view)?.filter(|icon| is_icon(icon));
        }
        if let Some(color) = &self.color_with {
            option.color = color(&view)?.filter(|color| is_color(color));
        }
        if let Some(disabled) = &self.disabled_when
            && disabled(&view)?
        {
            option.disabled = Some(true);
        }
        Ok(Some(option))
    }

    fn options_of(&self, rows: &[AnyRow], names: &[String]) -> laravel::Result<Vec<SelectOption>> {
        let mut seen = BTreeSet::new();
        let mut options = Vec::with_capacity(rows.len());
        for row in rows {
            let Some(option) = self.option(row, names)? else {
                continue;
            };
            if !seen.insert(option.value.to_string()) {
                return Err(laravel::Error::msg(format!(
                    "model options: the value column `{}` is not unique within the scope (a join that repeats rows?)",
                    self.value
                )));
            }
            options.push(option);
        }
        Ok(options)
    }
}

impl OptionsScope for ModelOptions {
    type Error = laravel::Error;

    async fn options(&self, request: &OptionsRequest) -> laravel::Result<OptionsResponse> {
        self.check()?;
        if self.tree.is_some() {
            return self.tree_options(request).await;
        }
        let Some(query) = self.matching(request, true) else {
            return Ok(OptionsResponse::last([]));
        };
        let limit = u64::from(request.limit().min(xitekit_core::MAX_OPTIONS_LIMIT));
        let offset = offset(request.cursor.as_deref());
        let names = self.read_columns();
        let rows = self
            .order_by(self.select(query, &names))
            .offset(offset)
            .limit(limit + 1)
            .into_query()
            .select()
            .await?;
        let has_more = rows.len() as u64 > limit;
        let page = &rows[..rows.len().min(usize::try_from(limit).unwrap_or(usize::MAX))];
        let items = self.options_of(page, &names)?;
        let next = offset + limit;
        Ok(if has_more && next <= MAX_OPTIONS_OFFSET {
            OptionsResponse::page(items, next.to_string())
        } else {
            OptionsResponse::last(items)
        })
    }

    async fn labels(&self, values: &[Value]) -> laravel::Result<Vec<SelectOption>> {
        self.check()?;
        let values = Typed::of(self.value_type, values);
        if values.is_empty() {
            return Ok(Vec::new());
        }
        let names = self.read_columns();
        let query = self.base.query().filter(values.is_in(&self.value));
        if self.label_path.is_none() {
            let rows = self.select(query, &names).into_query().select().await?;
            return self.options_of(&rows, &names);
        }
        let rows = self
            .tree_select(query, &names)
            .into_query()
            .select()
            .await?;
        let mut options = self.options_of(&rows, &names)?;
        let keys = self.page_keys(&rows, names.len() + 1)?;
        let paths = self.paths_of(&keys, &names).await?;
        self.apply_paths(&mut options, &paths);
        Ok(options)
    }
}

/// The most in-scope ancestors counted for a tree option's `depth` (larger depths are clamped)
/// and named in a [`ModelOptions::label_path`].
pub const MAX_TREE_DEPTH: u32 = 32;

/// A nested-set tree ([`ModelOptions::tree`]): its table, `lft` and `rgt` columns, and the
/// columns that tell its trees apart in a table that holds several.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use]
pub struct NestedSet {
    table: String,
    lft: String,
    rgt: String,
    scope: Vec<String>,
    key: String,
    key_type: ValueType,
}

impl NestedSet {
    /// The tree of `table`, bounded by `lft` and `rgt` (bare column names).
    pub fn new(table: impl Into<String>, lft: impl Into<String>, rgt: impl Into<String>) -> Self {
        Self {
            table: table.into(),
            lft: lft.into(),
            rgt: rgt.into(),
            scope: Vec::new(),
            key: "id".into(),
            key_type: ValueType::Int,
        }
    }

    /// The table's row key (default `id` as [`ValueType::Int`]): unique in the **whole**
    /// table, not only within the scope. Every aliased copy of the table is limited to the
    /// scope's rows by this key, so the option value may be a code unique per tenant.
    pub fn key(mut self, column: impl Into<String>, key_type: ValueType) -> Self {
        self.key = column.into();
        self.key_type = key_type;
        self
    }

    /// The tree scope columns (`["menu_id"]`, the trees' partition; not the actor's scope):
    /// rows of one tree share them. They must be non-null, since "same tree" compares them with
    /// `=` (`testing::assert_tree_source` checks it). Index (scope columns, `lft`) and (scope
    /// columns, `rgt`).
    pub fn scope(mut self, columns: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.scope = columns.into_iter().map(Into::into).collect();
        self
    }

    fn column(&self, alias: &str, column: &str) -> String {
        format!("{alias}.{}", column.rsplit('.').next().unwrap_or(column))
    }

    /// Rows `a` and `b` (aliases or the table name) are in the same tree.
    fn same_tree(&self, a: &str, b: &str) -> Condition {
        db::all(
            self.scope
                .iter()
                .map(|column| col(self.column(a, column)).eq(col(self.column(b, column)))),
        )
    }
}

/// How a tree sends the rows shown only because a descendant matches ([`ModelOptions::ancestors`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Context {
    /// Ordinary options (a nested-set select usually lets you pick a parent).
    #[default]
    Selectable,
    /// `disabled: true`.
    Disabled,
}

impl ModelOptions {
    fn set(&self) -> &NestedSet {
        self.tree.as_ref().expect("a tree source")
    }

    /// The scope's row keys: what limits every aliased copy of the tree table.
    fn scope_keys(&self) -> Builder {
        let set = self.set();
        self.base
            .query()
            .select([col(set.column(&set.table, &set.key))])
    }

    /// `NOT EXISTS` an excluded subtree root (in scope) above or at the row of the plain tree
    /// table.
    fn outside_excluded_subtrees(&self) -> Option<Condition> {
        let set = self.tree.as_ref()?;
        let roots = Typed::of(self.value_type, &self.exclude_subtree);
        if roots.is_empty() {
            return None;
        }
        let table = set.table.as_str();
        let root = db::table(format!("{table} as xk_x"))
            .filter(roots.is_in(&set.column("xk_x", &self.value)))
            .filter(col(set.column("xk_x", &set.key)).is_in(self.scope_keys()))
            .filter(
                col(set.column("xk_x", &set.lft)).le(col(set.column(table, &set.lft)))
                    & col(set.column("xk_x", &set.rgt)).ge(col(set.column(table, &set.rgt))),
            )
            .filter(set.same_tree("xk_x", table));
        Some(!db::exists(root))
    }

    async fn tree_options(&self, request: &OptionsRequest) -> laravel::Result<OptionsResponse> {
        let set = self.set();
        let table = set.table.as_str();
        let Some(matches) = self.matching(request, true) else {
            return Ok(OptionsResponse::last([]));
        };
        let searching = request
            .search
            .as_deref()
            .is_some_and(|term| !term.is_empty());
        let allowed = if searching {
            let Some(allowed) = self.matching(request, false) else {
                return Ok(OptionsResponse::last([]));
            };
            Some(allowed)
        } else {
            None
        };
        // Rows that match, or have a matching in-scope descendant (the row itself included).
        let has_match = db::table(format!("{table} as xk_d"))
            .filter(col(set.column("xk_d", &set.lft)).between(
                col(set.column(table, &set.lft)),
                col(set.column(table, &set.rgt)),
            ))
            .filter(set.same_tree("xk_d", table))
            .filter(
                col(set.column("xk_d", &set.key))
                    .is_in(matches.clone().select([col(set.column(table, &set.key))])),
            );
        let mut visible = self.base.query().filter(db::exists(has_match));
        if let Some(outside) = self.outside_excluded_subtrees() {
            visible = visible.filter(outside);
        }
        for column in &set.scope {
            visible = visible.order_by(col(set.column(table, column)).asc());
        }
        visible = visible
            .order_by(col(set.column(table, &set.lft)).asc())
            .order_by(col(self.value.as_str()).asc());

        let limit = u64::from(request.limit().min(xitekit_core::MAX_OPTIONS_LIMIT));
        let offset = offset(request.cursor.as_deref());
        let names = self.read_columns();
        let rows = self
            .tree_select(visible, &names)
            .offset(offset)
            .limit(limit + 1)
            .into_query()
            .select()
            .await?;
        let has_more = rows.len() as u64 > limit;
        let page = &rows[..rows.len().min(usize::try_from(limit).unwrap_or(usize::MAX))];
        let mut items = self.options_of(page, &names)?;

        let values: Vec<Value> = items.iter().map(|option| option.value.clone()).collect();
        let matched = self.values_within(matches, &values).await?;
        let passing = match allowed {
            Some(allowed) => self.values_within(allowed, &values).await?,
            None => matched.clone(),
        };
        let keys = self.page_keys(page, names.len() + 1)?;
        let depths: Vec<(String, u32)> = match &self.depth_column {
            Some(_) => page
                .iter()
                .filter_map(|row| {
                    let value = self.value_key(row).ok().flatten()?;
                    let depth = row.try_get::<Option<i64>>(names.len() + 2).ok().flatten()?;
                    Some((value, clamp_depth(depth)))
                })
                .collect(),
            None => self.depths_of(&keys).await?,
        };
        for option in &mut items {
            let key = option.value.to_string();
            option.depth = Some(
                depths
                    .iter()
                    .find(|(value, _)| value == &key)
                    .map_or(0, |(_, depth)| *depth),
            );
            if !matched.contains(&key)
                && (!passing.contains(&key) || self.context == Context::Disabled)
            {
                option.disabled = Some(true);
            }
        }
        if self.label_path.is_some() {
            let paths = self.paths_of(&keys, &names).await?;
            self.apply_paths(&mut items, &paths);
        }
        let next = offset + limit;
        Ok(if has_more && next <= MAX_OPTIONS_OFFSET {
            OptionsResponse::page(items, next.to_string())
        } else {
            OptionsResponse::last(items)
        })
    }

    /// The value and declared columns, then the row key (`names.len() + 1`) and a stored depth
    /// (`names.len() + 2`).
    fn tree_select(&self, query: Builder, names: &[String]) -> Builder {
        let set = self.set();
        let mut query = self
            .select(query, names)
            .add_select([col(set.column(&set.table, &set.key)).alias("xk_key")]);
        if let Some(depth) = &self.depth_column {
            query = query.add_select([col(depth.as_str()).alias("xk_depth")]);
        }
        query
    }

    /// The row keys of `rows` (column `index`), typed, each with the JSON text of its row's
    /// value. Rows without a key or a sendable value are left out.
    fn page_keys(&self, rows: &[AnyRow], index: usize) -> laravel::Result<PageKeys> {
        let mut keys = PageKeys {
            typed: match self.set().key_type {
                ValueType::Int => Typed::Int(Vec::new()),
                ValueType::Str => Typed::Str(Vec::new()),
            },
            values: Vec::new(),
        };
        for row in rows {
            let Some(value) = self.value_key(row)? else {
                continue;
            };
            let key = match &mut keys.typed {
                Typed::Int(ints) => row.try_get::<Option<i64>>(index)?.map(|int| {
                    ints.push(int);
                    int.to_string()
                }),
                Typed::Str(texts) => row.try_get::<Option<String>>(index)?.inspect(|text| {
                    texts.push(text.clone());
                }),
            };
            if let Some(key) = key {
                keys.values.push((key, value));
            }
        }
        Ok(keys)
    }

    /// The JSON text of the value of a selected row (index 0), if it can be sent.
    fn value_key(&self, row: &AnyRow) -> laravel::Result<Option<String>> {
        Ok(match self.value_type {
            ValueType::Int => row
                .try_get::<Option<i64>>(0)?
                .filter(|int| is_safe(*int))
                .map(|int| Value::from(int).to_string()),
            ValueType::Str => row
                .try_get::<Option<String>>(0)?
                .filter(|text| is_string_value(text))
                .map(|text| Value::from(text).to_string()),
        })
    }

    /// The JSON texts of `values` that `query` keeps.
    async fn values_within(
        &self,
        query: Builder,
        values: &[Value],
    ) -> laravel::Result<BTreeSet<String>> {
        let typed = Typed::of(self.value_type, values);
        if typed.is_empty() {
            return Ok(BTreeSet::new());
        }
        let query = query.filter(typed.is_in(&self.value));
        Ok(match self.value_type {
            ValueType::Int => query
                .pluck::<i64>(self.value.as_str())
                .await?
                .into_iter()
                .map(|int| Value::from(int).to_string())
                .collect(),
            ValueType::Str => query
                .pluck::<String>(self.value.as_str())
                .await?
                .into_iter()
                .map(|text| Value::from(text).to_string())
                .collect(),
        })
    }

    /// The page rows (`xk_p`, by row key) joined with their in-scope ancestors (`xk_a`).
    fn with_ancestors(&self, keys: &Typed) -> Builder {
        let set = self.set();
        let table = set.table.as_str();
        db::table(format!("{table} as xk_p"))
            .join(
                format!("{table} as xk_a"),
                col(set.column("xk_a", &set.lft)).lt(col(set.column("xk_p", &set.lft)))
                    & col(set.column("xk_a", &set.rgt)).gt(col(set.column("xk_p", &set.rgt)))
                    & set.same_tree("xk_a", "xk_p"),
            )
            .filter(keys.is_in(&set.column("xk_p", &set.key)))
            .filter(col(set.column("xk_a", &set.key)).is_in(self.scope_keys()))
    }

    /// The in-scope depth of each page row (by its value's JSON text): one count grouped by
    /// the row key.
    async fn depths_of(&self, keys: &PageKeys) -> laravel::Result<Vec<(String, u32)>> {
        if keys.typed.is_empty() {
            return Ok(Vec::new());
        }
        let set = self.set();
        let page_key = col(set.column("xk_p", &set.key));
        let rows = self
            .with_ancestors(&keys.typed)
            .select((
                page_key.clone().alias("xk_page"),
                col("*").count().alias("xk_count"),
            ))
            .group_by([page_key])
            .into_query()
            .select()
            .await?;
        let mut depths = Vec::with_capacity(rows.len());
        for row in &rows {
            if let Some(value) = keys.value_of(&self.key_text(row, 0)?) {
                depths.push((value.to_owned(), clamp_depth(row.try_get::<i64>(1)?)));
            }
        }
        Ok(depths)
    }

    /// The text of the row key at `index` of a row.
    fn key_text(&self, row: &AnyRow, index: usize) -> laravel::Result<String> {
        Ok(match self.set().key_type {
            ValueType::Int => row.try_get::<i64>(index)?.to_string(),
            ValueType::Str => row.try_get::<String>(index)?,
        })
    }

    /// The in-scope ancestor labels of each page row (by its value's JSON text), nearest root
    /// first: one query for the whole page. Reads every in-scope ancestor of the page rows (a
    /// page times the tree's height); only the last [`MAX_TREE_DEPTH`] go into a path.
    async fn paths_of(
        &self,
        keys: &PageKeys,
        names: &[String],
    ) -> laravel::Result<Vec<(String, String)>> {
        if keys.typed.is_empty() {
            return Ok(Vec::new());
        }
        let set = self.set();
        let mut selections = vec![col(set.column("xk_a", &self.value)).alias("xk_value")];
        selections.extend(
            names
                .iter()
                .enumerate()
                .map(|(index, name)| col(set.column("xk_a", name)).alias(format!("xk_{index}"))),
        );
        selections.push(col(set.column("xk_p", &set.key)).alias("xk_page"));
        let rows = self
            .with_ancestors(&keys.typed)
            .select(selections)
            .order_by(col(set.column("xk_a", &set.lft)).asc())
            .into_query()
            .select()
            .await?;
        let mut paths = Vec::with_capacity(rows.len());
        for row in &rows {
            if let Some(page) = keys.value_of(&self.key_text(row, names.len() + 1)?) {
                paths.push((page.to_owned(), self.label_of(row, names)?));
            }
        }
        Ok(paths)
    }

    /// The label of a row as an option would show it, without the other closures.
    fn label_of(&self, row: &AnyRow, names: &[String]) -> laravel::Result<String> {
        let view = OptionRow { row, names };
        let label = match (&self.label_with, &self.label) {
            (Some(label), _) => label(&view)?,
            (None, Some(column)) => view.text(column)?,
            (None, None) => None,
        };
        Ok(match label.map(|label| cut(&label)) {
            Some(label) if !label.trim().is_empty() => label,
            _ => match self.value_type {
                ValueType::Int => row
                    .try_get::<Option<i64>>(0)?
                    .map(|int| int.to_string())
                    .unwrap_or_default(),
                ValueType::Str => row.try_get::<Option<String>>(0)?.unwrap_or_default(),
            },
        })
    }

    fn apply_paths(&self, options: &mut [SelectOption], paths: &[(String, String)]) {
        let Some(separator) = &self.label_path else {
            return;
        };
        let keep = usize::try_from(MAX_TREE_DEPTH).unwrap_or(usize::MAX);
        for option in options {
            let key = option.value.to_string();
            let path: Vec<&str> = paths
                .iter()
                .filter(|(of, _)| of == &key)
                .map(|(_, label)| label.as_str())
                .collect();
            let path = &path[path.len().saturating_sub(keep)..];
            option.description = (!path.is_empty()).then(|| cut(&path.join(separator)));
        }
    }
}

/// The row keys of a page (or a label set), and the value of each key's row.
struct PageKeys {
    typed: Typed,
    values: Vec<(String, String)>,
}

impl PageKeys {
    fn value_of(&self, key: &str) -> Option<&str> {
        self.values
            .iter()
            .find(|(of, _)| of == key)
            .map(|(_, value)| value.as_str())
    }
}

fn clamp_depth(depth: i64) -> u32 {
    u32::try_from(depth.clamp(0, i64::from(MAX_TREE_DEPTH))).unwrap_or(0)
}

/// Values of one [`ValueType`], ready to bind.
enum Typed {
    Int(Vec<i64>),
    Str(Vec<String>),
}

impl Typed {
    /// The values of `value_type` among `values`; others are dropped.
    fn of(value_type: ValueType, values: &[Value]) -> Self {
        match value_type {
            ValueType::Int => Typed::Int(
                values
                    .iter()
                    .filter_map(Value::as_i64)
                    .filter(|int| is_safe(*int))
                    .collect(),
            ),
            ValueType::Str => Typed::Str(
                values
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|text| is_string_value(text))
                    .map(str::to_owned)
                    .collect(),
            ),
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            Typed::Int(values) => values.is_empty(),
            Typed::Str(values) => values.is_empty(),
        }
    }

    fn is_in(&self, column: &str) -> Condition {
        match self {
            Typed::Int(values) => col(column).is_in(values),
            Typed::Str(values) => col(column).is_in(values),
        }
    }

    fn not_in(&self, column: &str) -> Condition {
        match self {
            Typed::Int(values) => col(column).is_not_in(values),
            Typed::Str(values) => col(column).is_not_in(values),
        }
    }

    /// `base` narrowed to these values of `column`, selecting `column`: a subquery.
    fn within(&self, base: Builder, column: &str) -> Builder {
        base.filter(self.is_in(column)).select([col(column)])
    }
}

/// Dependency strings typed as `value_type`; `None` when one does not parse.
fn typed_strings(value_type: ValueType, values: &[&str]) -> Option<Typed> {
    match value_type {
        ValueType::Int => values
            .iter()
            .map(|value| canonical_int(value))
            .collect::<Option<Vec<_>>>()
            .map(Typed::Int),
        ValueType::Str => values
            .iter()
            .map(|value| is_string_value(value).then(|| (*value).to_owned()))
            .collect::<Option<Vec<_>>>()
            .map(Typed::Str),
    }
}

/// The offset a cursor carries: `0` for no cursor, a malformed one, or one past
/// [`MAX_OPTIONS_OFFSET`].
fn offset(cursor: Option<&str>) -> u64 {
    let Some(cursor) = cursor else { return 0 };
    let digits = cursor.len() <= 6
        && !cursor.is_empty()
        && cursor.bytes().all(|byte| byte.is_ascii_digit())
        && (cursor == "0" || !cursor.starts_with('0'));
    if !digits {
        return 0;
    }
    cursor
        .parse::<u64>()
        .ok()
        .filter(|offset| *offset <= MAX_OPTIONS_OFFSET)
        .unwrap_or(0)
}

/// A safe integer written in canonical decimal (`10`, `-3`; not `010`, `+3`, `1e3`).
fn canonical_int(text: &str) -> Option<i64> {
    let int = text.parse::<i64>().ok()?;
    (int.to_string() == text && is_safe(int)).then_some(int)
}

fn is_safe(int: i64) -> bool {
    const MAX_SAFE: i64 = 9_007_199_254_740_991;
    (-MAX_SAFE..=MAX_SAFE).contains(&int)
}

fn is_string_value(text: &str) -> bool {
    !text.is_empty() && text.chars().count() <= MAX_TEXT && !text.chars().any(char::is_control)
}

fn cut(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_TEXT)
        .collect()
}

/// Whether `a` and `b` name the same column, one of them perhaps qualified by its table.
fn same_column(a: &str, b: &str) -> bool {
    let bare = |name: &str| name.rsplit('.').next().unwrap_or(name).to_owned();
    a == b || (bare(a) == bare(b) && (!a.contains('.') || !b.contains('.')))
}

/// `column` or `table.column`, each part `^[a-z_][a-z0-9_]*$`.
pub(crate) fn is_identifier(name: &str) -> bool {
    let part = |part: &str| {
        let mut bytes = part.bytes();
        bytes
            .next()
            .is_some_and(|first| first.is_ascii_lowercase() || first == b'_')
            && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
    };
    match name.split_once('.') {
        Some((table, column)) => part(table) && part(column),
        None => part(name),
    }
}

/// `common.schema.json#/$defs/icon`.
fn is_icon(icon: &str) -> bool {
    icon.len() <= 128
        && icon.split([':', '-']).all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// `common.schema.json#/$defs/color`.
fn is_color(color: &str) -> bool {
    let mut bytes = color.bytes();
    color.len() <= 32
        && bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Why this source cannot follow `spec`, if it cannot.
fn search_problem(spec: &SearchSpec) -> Option<String> {
    crate::search::sql_problem(spec).map(|feature| {
        format!(
            "model options: the SearchSpec uses {feature}, which model options do not implement yet"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursors_are_short_decimal_offsets() {
        assert_eq!(offset(None), 0);
        assert_eq!(offset(Some("20")), 20);
        assert_eq!(offset(Some("5000")), 5000);
        for bad in ["5001", "020", "-1", "+5", "1e3", "abc", "1234567", "", " 5"] {
            assert_eq!(offset(Some(bad)), 0, "{bad}");
        }
    }

    #[test]
    fn identifiers_are_plain() {
        for good in ["id", "name", "brands.name", "_x1"] {
            assert!(is_identifier(good), "{good}");
        }
        for bad in [
            "Name", "1a", "a.b.c", "a b", "a;b", "a\"", "", "a.", "lower(a)",
        ] {
            assert!(!is_identifier(bad), "{bad}");
        }
    }

    #[test]
    fn integers_are_canonical_and_safe() {
        assert_eq!(canonical_int("10"), Some(10));
        assert_eq!(canonical_int("-3"), Some(-3));
        for bad in ["010", "+3", "1e3", "", "9007199254740992", "abc"] {
            assert_eq!(canonical_int(bad), None, "{bad}");
        }
    }

    #[test]
    fn tokens_icons_and_colors() {
        assert!(is_icon("heroicon-o-tag"));
        assert!(is_icon("i-heroicons:tag"));
        assert!(!is_icon("Bad Icon"));
        assert!(is_color("success"));
        assert!(!is_color("#fff"));
        assert_eq!(cut("a\u{0007}b"), "a b");
        assert_eq!(cut(&"x".repeat(300)).chars().count(), 255);
    }
}

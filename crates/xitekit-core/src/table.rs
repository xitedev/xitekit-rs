//! Table schema (`table.schema.json`).
//!
//! The `relation`, `media`, `stack` and `component` columns are deferred.

use crate::ColumnRef;
use std::collections::{BTreeMap, BTreeSet};

use serde::ser::Error as _;
use serde::{Deserialize, Serialize, Serializer};

use crate::access::{Gated, Permissions, UnresolvedPermission, visible};
use crate::column::{Column, Decoration};
use crate::command::{Command, CommandKind, CommandScope};
use crate::common::{Breadcrumb, Can, Key, LocalHref, Mask, SchemaVersion, is_endpoint};
use crate::export::TableExport;
use crate::filter::Filter;
use crate::include::TableInclude;
use crate::search::SearchSpec;
use crate::serde_util::wire_enum;
use crate::table_data::{IgnoreReason, IgnoredParam, Row, RowConfirm, TableData};
use crate::views::TableViews;

wire_enum! {
    /// The table `kind`, always `table`.
    pub enum TableKind {
        /// `table`.
        Table = "table",
    }
}

/// Sorting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct TableSort {
    /// Default sort expression, e.g. `-id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// Keys accepted in `sort=`.
    pub allowed: Vec<String>,
}

wire_enum! {
    /// Pagination mode.
    pub enum PaginationMode {
        /// Page numbers.
        Numbered = "numbered",
        /// Previous / next.
        Simple = "simple",
    }
}

/// Pagination: `perPage` and each of `perPageOptions` are 1 to 500 rows, and the options are
/// a non-empty list without repeats (checked with the table, both ways).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Pagination {
    /// Rows per page (1..=500).
    pub per_page: u32,
    /// Choices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_page_options: Option<Vec<u32>>,
    /// Mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<PaginationMode>,
}

/// Toolbar and row buttons.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct TableButtons {
    /// Toolbar (`scope: global`).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "some_visible"
    )]
    pub global: Option<Vec<Command>>,
    /// Per row (`scope: row`).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "some_visible"
    )]
    pub row: Option<Vec<Command>>,
}

#[allow(clippy::ref_option)]
fn some_visible<S: serde::Serializer>(
    items: &Option<Vec<Command>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    visible(items.as_deref().unwrap_or_default(), serializer)
}

/// A table schema (§2). Data travels separately as [`crate::TableData`].
///
/// A column hidden with `.can(..)` / `.visible_if(..)` is absent everywhere (§6a.2): from
/// `columns`, from `sort.allowed` and `sort.default`, from the SearchSpec, and from the cells of
/// the table's data when it is sent through [`crate::Page::table`], [`crate::Widget::table`] or
/// [`crate::TableWidgetResponse`] (see [`Table::visible_data`]). A table left without any
/// visible column fails to serialize (`columns` needs at least one entry).
///
/// The same rules are checked when a table is read: a plain endpoint path, at least one
/// column, names and paths in `sort` and `search`, no masked column there, declared search keys.
#[derive(Debug, Clone, PartialEq, Deserialize)]
// `remote = "Self"`: the derived `Deserialize` becomes an inherent function, wrapped by the
// checked impl.
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Table {
    /// `$v`.
    #[serde(rename = "$v")]
    pub v: SchemaVersion,
    /// Always `table`.
    pub kind: TableKind,
    /// Stable identifier.
    pub id: String,
    /// Title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Endpoint path.
    pub endpoint: String,
    /// Policy hints.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can: Option<Can>,
    /// Columns (at least one).
    #[serde(serialize_with = "visible")]
    pub columns: Vec<Column>,
    /// Filters ([`Table::filter`]). A filter of a hidden column, or one hidden itself, is
    /// absent; a filter of a masked column fails the table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filters: Option<Vec<Filter>>,
    /// Search.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<SearchSpec>,
    /// Sorting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<TableSort>,
    /// Pagination.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pagination: Option<Pagination>,
    /// Buttons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buttons: Option<TableButtons>,
    /// Bulk actions.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "some_visible"
    )]
    pub actions: Option<Vec<Command>>,
    /// Rows can be selected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selectable: Option<bool>,
    /// Rows can be reordered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sortable_rows: Option<bool>,
    /// D93: the order column named by [`Table::sortable_rows_by`] (never sent; a table read
    /// from JSON has none and takes its default sort as the order column).
    #[serde(skip)]
    pub order_column_name: Option<String>,
    /// D120: relations a plain-JSON client may ask for with `include=` ([`Table::include`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub includes: Option<Vec<TableInclude>>,
    /// Breadcrumbs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breadcrumbs: Option<Vec<Breadcrumb>>,
    /// i18n namespace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub i18n: Option<String>,
    /// D245: the export ([`Table::export`]), sent only while its gate passes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub export: Option<TableExport>,
    /// D246: saved views ([`Table::views`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub views: Option<TableViews>,
}

impl Pagination {
    /// The rows per page a table may offer (`table.schema.json#/$defs/pagination`).
    pub const PER_PAGE: std::ops::RangeInclusive<u32> = 1..=500;

    /// `per_page` rows per page (1..=500), no choices, the renderer's mode.
    #[must_use]
    pub fn new(per_page: u32) -> Self {
        Self {
            per_page,
            per_page_options: None,
            mode: None,
        }
    }

    /// Page sizes the client may pick (`perPageOptions`; each 1..=500, listed once).
    #[must_use]
    pub fn options(mut self, options: impl IntoIterator<Item = u32>) -> Self {
        self.per_page_options = Some(options.into_iter().collect());
        self
    }

    /// Pagination mode.
    #[must_use]
    pub fn mode(mut self, mode: PaginationMode) -> Self {
        self.mode = Some(mode);
        self
    }

    /// Whether `per_page` is a page size the client may ask for: the default `perPage` or one
    /// of `perPageOptions`.
    #[must_use]
    pub fn offers(&self, per_page: u32) -> bool {
        Self::PER_PAGE.contains(&per_page)
            && (per_page == self.per_page
                || self
                    .per_page_options
                    .as_deref()
                    .is_some_and(|options| options.contains(&per_page)))
    }

    fn problem(&self) -> Option<String> {
        if !Self::PER_PAGE.contains(&self.per_page) {
            return Some(format!("`perPage` {} is not 1 to 500 rows", self.per_page));
        }
        let options = self.per_page_options.as_deref()?;
        if options.is_empty() {
            return Some("`perPageOptions` is empty (minItems 1)".to_owned());
        }
        if let Some(option) = options
            .iter()
            .find(|option| !Self::PER_PAGE.contains(option))
        {
            return Some(format!(
                "`perPageOptions` entry {option} is not 1 to 500 rows"
            ));
        }
        let listed: Vec<String> = options.iter().map(u32::to_string).collect();
        crate::serde_util::duplicate("`perPageOptions`", &listed)
    }
}

impl Table {
    /// A table without columns yet. Its endpoint is `/_xk/table/{id}`.
    pub fn new(id: impl Into<String>) -> Self {
        let id = id.into();
        Self {
            v: SchemaVersion,
            kind: TableKind::Table,
            endpoint: format!("/_xk/table/{id}"),
            id,
            title: None,
            can: None,
            columns: Vec::new(),
            filters: None,
            search: None,
            sort: None,
            pagination: None,
            buttons: None,
            actions: None,
            selectable: None,
            sortable_rows: None,
            order_column_name: None,
            includes: None,
            breadcrumbs: None,
            i18n: None,
            export: None,
            views: None,
        }
    }

    /// D245: offer an export (`GET {endpoint}/export`). Gate it with the table's export
    /// ability, which `see` never implies: `TableExport::new(..).can("items.export")`.
    #[must_use]
    pub fn export(mut self, export: TableExport) -> Self {
        self.export = Some(export);
        self
    }

    /// D246: offer saved views (`{endpoint}/views`); fill
    /// [`TableViews::default_state`] with the actor's default view.
    #[must_use]
    pub fn views(mut self, views: TableViews) -> Self {
        self.views = Some(views);
        self
    }

    /// D245: the export the actor is sent: declared, with its gate resolved and held.
    #[must_use]
    pub fn sent_export(&self) -> Option<&TableExport> {
        self.export
            .as_ref()
            .filter(|export| export.sent().unwrap_or(false))
    }

    /// D120: offer the relation `include` to plain-JSON clients (`include=name`), at most
    /// [`MAX_INCLUDES`](crate::MAX_INCLUDES) per actor. Gate it like a column
    /// (`TableInclude::new("brand").can("brands.view")`) when the actor may not see every
    /// related record kind: a relation the actor may not see must not be offered.
    #[must_use]
    pub fn include(mut self, include: impl Into<TableInclude>) -> Self {
        self.includes
            .get_or_insert_with(Vec::new)
            .push(include.into());
        self
    }

    /// D120 item 1: the relations the visible columns of this authorized table read (relation
    /// cells and counts, stack children's), each once, in column order. The application eager-loads each of
    /// them for the whole page (one query per relation, keyed by the page's row keys) before it
    /// builds the rows, so the number of queries does not grow with the number of rows. A
    /// relation that only row links or confirms read is the application's to add.
    #[must_use]
    pub fn relations(&self) -> Vec<String> {
        let mut relations: Vec<String> = Vec::new();
        let mut pending: Vec<&Column> = self.columns.iter().rev().collect();
        while let Some(column) = pending.pop() {
            if !column.is_visible() {
                continue;
            }
            if let Some(children) = &column.columns {
                pending.extend(children.iter().rev());
            }
            if let Some(relation) = column.relation_name()
                && !relations.iter().any(|seen| seen == relation)
            {
                relations.push(relation.to_owned());
            }
        }
        relations
    }

    /// Endpoint path.
    #[must_use]
    pub fn endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.endpoint = endpoint.into();
        self
    }

    /// Title.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Add a column.
    #[must_use]
    pub fn column(mut self, column: Column) -> Self {
        self.columns.push(column);
        self
    }

    /// Search.
    #[must_use]
    pub fn search(mut self, search: SearchSpec) -> Self {
        self.search = Some(search);
        self
    }

    /// Sorting: default expression and allowed keys.
    #[must_use]
    pub fn sort(
        mut self,
        default: impl Into<String>,
        allowed: impl IntoIterator<Item = impl ColumnRef>,
    ) -> Self {
        self.sort = Some(TableSort {
            default: Some(default.into()),
            allowed: allowed
                .into_iter()
                .map(ColumnRef::into_column_name)
                .collect(),
        });
        self
    }

    /// Add a filter. It belongs to the column with the same name (or whose
    /// [`filterable_by`](Column::filterable_by) names it): hidden with that column, and refused
    /// on a masked one.
    ///
    /// ```
    /// use xitekit_core::{Column, Filter, Table};
    ///
    /// let table = Table::new("items")
    ///     .column(Column::badge("status").filterable())
    ///     .filter(Filter::select("status").option("draft", "Draft").option("published", "Published"));
    /// let json = serde_json::to_value(&table).unwrap();
    /// assert_eq!(json["filters"][0]["name"], "status");
    /// ```
    #[must_use]
    pub fn filter(mut self, filter: Filter) -> Self {
        self.filters.get_or_insert_with(Vec::new).push(filter);
        self
    }

    /// Rows per page. Keeps the page-size choices and mode set before.
    #[must_use]
    pub fn per_page(mut self, per_page: u32) -> Self {
        match &mut self.pagination {
            Some(pagination) => pagination.per_page = per_page,
            None => {
                self.pagination = Some(Pagination {
                    per_page,
                    per_page_options: None,
                    mode: None,
                });
            }
        }
        self
    }

    /// Page sizes the client may pick (`pagination.perPageOptions`, each 1 to 500, listed
    /// once). [`crate::TableQuery`] accepts `perPage` only from this list (or the default
    /// `perPage`). Without an earlier [`per_page`](Self::per_page), the default page size is the
    /// first option.
    ///
    /// ```
    /// use xitekit_core::{Column, Table};
    ///
    /// let table = Table::new("items").column(Column::text("name")).per_page(25).per_page_options([10, 25, 100]);
    /// let json = serde_json::to_value(&table).unwrap();
    /// assert_eq!(json["pagination"]["perPageOptions"], serde_json::json!([10, 25, 100]));
    /// ```
    #[must_use]
    pub fn per_page_options(mut self, options: impl IntoIterator<Item = u32>) -> Self {
        let options: Vec<u32> = options.into_iter().collect();
        let pagination = self.pagination.get_or_insert_with(|| Pagination {
            per_page: options.first().copied().unwrap_or(0),
            per_page_options: None,
            mode: None,
        });
        pagination.per_page_options = Some(options);
        self
    }

    /// Pagination: page size, choices and mode ([`Pagination::new`]).
    #[must_use]
    pub fn pagination(mut self, pagination: Pagination) -> Self {
        self.pagination = Some(pagination);
        self
    }

    /// Rows can be reordered (`sortableRows: true`) by `order_column`: the client posts a
    /// [`ReorderRequest`](crate::ReorderRequest) to `{endpoint}/reorder` (D34), so the table
    /// needs an endpoint whose reorder target is a `localHref` (D25). The reorder endpoint
    /// reads the table as declared for the resource: whether an actor may reorder is its `403`,
    /// not a table without `sortableRows` (see the adapter's `reorder_request`).
    ///
    /// D93: reordering happens only in the default order, so the table also declares
    /// `order_column` as its default sort, ascending and alone (`.sort("position", [..])`; the
    /// key tiebreak belongs in the query, a stricter rule than the spec's). Otherwise
    /// [`Table::order_column`] is `None`: `sortableRows` is not sent, no `reorder` target is
    /// checked, and `reorder_request` answers `404` to every actor. The application still lists
    /// the rows without a `sort` parameter by that column, then key, with distinct values among
    /// the actor's rows.
    #[must_use]
    pub fn sortable_rows_by(mut self, order_column: impl ColumnRef) -> Self {
        self.sortable_rows = Some(true);
        self.order_column_name = Some(order_column.into_column_name());
        self
    }

    /// Rows can be reordered, by whatever the default sort is: the order column is not checked.
    #[deprecated(note = "name the order column: `sortable_rows_by(\"position\")` (D93)")]
    #[must_use]
    pub fn sortable_rows(mut self) -> Self {
        self.sortable_rows = Some(true);
        self
    }

    /// D93: the order column of a reorderable table, `None` when rows cannot be reordered: the
    /// table sets `sortableRows` and declares a default sort that is one plain key, ascending,
    /// and that key is the order column named by [`Table::sortable_rows_by`] (a table read from
    /// JSON or built with the deprecated `sortable_rows()` names none and is taken at its
    /// word). This reads the table as declared for the resource, never per actor.
    #[must_use]
    pub fn order_column(&self) -> Option<&str> {
        if self.sortable_rows != Some(true) {
            return None;
        }
        self.sort
            .as_ref()
            .and_then(|sort| sort.default.as_deref())
            .filter(|default| crate::common::is_path(default))
            .filter(|default| {
                self.order_column_name
                    .as_deref()
                    .is_none_or(|named| named == *default)
            })
    }

    /// D92 item 2, the part a table declares: why a lazy widget of this table may not offer
    /// reordering by `order_column`, or `None` when it may. `order_column` is a plain sort key
    /// (no `-`, no `,`); the table needs `sortableRows`, a visible `drag_handle` column, a
    /// declared default sort that is exactly `order_column` (the key tiebreak belongs in the
    /// query, not in `sort.default`) and usable for this actor (an allowed key whose column is
    /// neither hidden nor masked), and no filter `default` (a default filter keeps reordering
    /// off on load, D92 item 3).
    #[must_use]
    pub fn reorder_problem(&self, order_column: &str) -> Option<String> {
        if !crate::common::is_path(order_column) {
            return Some(format!("`{order_column}` is not a plain sort key"));
        }
        if self.sortable_rows != Some(true) {
            return Some("the table has no sortableRows".into());
        }
        if self.order_column().is_none() {
            return Some(
                "the table's default sort is not its order column, one plain key ascending (D93)"
                    .into(),
            );
        }
        if !self.columns.iter().any(|column| {
            column.column_type == crate::column::ColumnType::DragHandle && column.is_visible()
        }) {
            return Some("the table has no visible drag_handle column".into());
        }
        if let Some(default) = self.order_column()
            && default != order_column
        {
            return Some(format!(
                "the default order `{default}` is not `{order_column}` ascending"
            ));
        }
        if self.query_scope().sort_default != Some(order_column) {
            return Some(format!(
                "the default order `{order_column}` is not usable for this actor (not allowed, hidden or masked)"
            ));
        }
        if self
            .filters
            .iter()
            .flatten()
            .any(|filter| filter.default.is_some())
        {
            return Some("a filter has a default".into());
        }
        None
    }

    /// Rows can be selected (`selectable: true`): the table has a selection target
    /// (`{endpoint}/selection`, see the adapter's `selection_request`), as it has with any bulk
    /// action.
    #[must_use]
    pub fn selectable(mut self) -> Self {
        self.selectable = Some(true);
        self
    }

    /// Add a command to `buttons.global`, `buttons.row` or `actions` by its scope.
    #[must_use]
    pub fn command(mut self, command: Command) -> Self {
        let list = match command.scope {
            CommandScope::Global => self
                .buttons
                .get_or_insert_with(TableButtons::default)
                .global
                .get_or_insert_with(Vec::new),
            CommandScope::Row => self
                .buttons
                .get_or_insert_with(TableButtons::default)
                .row
                .get_or_insert_with(Vec::new),
            CommandScope::Bulk => self.actions.get_or_insert_with(Vec::new),
        };
        list.push(command);
        self
    }

    /// A `can` hint.
    #[must_use]
    pub fn can(mut self, ability: impl Into<String>, allowed: bool) -> Self {
        self.can
            .get_or_insert_with(Can::new)
            .insert(ability.into(), allowed);
        self
    }

    /// Breadcrumbs.
    #[must_use]
    pub fn breadcrumbs(mut self, breadcrumbs: impl IntoIterator<Item = Breadcrumb>) -> Self {
        self.breadcrumbs = Some(breadcrumbs.into_iter().collect());
        self
    }

    /// Resolve the `.can(..)` permissions of columns and commands.
    #[must_use]
    pub fn authorize<P: Permissions + ?Sized>(mut self, permissions: &P) -> Self {
        for column in &mut self.columns {
            column.authorize(permissions);
        }
        for filter in self.filters.iter_mut().flatten() {
            filter.authorize(permissions);
        }
        for include in self.includes.iter_mut().flatten() {
            include.authorize(permissions);
        }
        if let Some(export) = &mut self.export {
            export.authorize(permissions);
        }
        let buttons = self
            .buttons
            .iter_mut()
            .flat_map(|b| b.global.iter_mut().chain(b.row.iter_mut()));
        for command in buttons.chain(self.actions.iter_mut()).flatten() {
            command.authorize_in_place(permissions);
        }
        self
    }

    /// Keys of the row commands that are sent, for [`crate::Row::buttons`].
    #[must_use]
    pub fn row_button_keys(&self) -> Vec<String> {
        self.buttons
            .iter()
            .flat_map(|buttons| buttons.row.iter().flatten())
            .filter(|command| command.is_visible())
            .map(|command| command.key.clone())
            .collect()
    }
}

/// Why table data may not be sent with its table ([`Table::visible_data`]): a `.can(..)` left
/// unresolved, or data that would reveal a masked column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidTableData(pub String);

impl std::fmt::Display for InvalidTableData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InvalidTableData {}

impl From<UnresolvedPermission> for InvalidTableData {
    fn from(error: UnresolvedPermission) -> Self {
        Self(error.to_string())
    }
}

/// What a table sends for the current actor: visible column names, the query keys of hidden
/// columns (name, sort key, filter name), the names of visible masked columns, the keys of
/// visible row commands and of those that are links.
struct Sent {
    columns: BTreeSet<String>,
    masked: BTreeSet<String>,
    /// The mask of each masked cell name.
    masks: BTreeMap<String, Mask>,
    /// Every query key of a visible column (name, sort key, filter name).
    visible_keys: BTreeSet<String>,
    /// Every query key of a shown masked column, stack children included; a dotted path
    /// under one (`brand.title` under a masked relation `brand`) is masked too.
    masked_keys: BTreeSet<String>,
    hidden_keys: BTreeSet<String>,
    row_commands: BTreeSet<String>,
    row_links: BTreeSet<String>,
    /// Names of the filters that are sent.
    filters: BTreeSet<String>,
    /// Names of filters that are not sent (hidden themselves, or of a hidden column) and that no
    /// sent filter uses.
    hidden_filters: BTreeSet<String>,
    /// Suffixes of the targets the client computes from the endpoint for what is sent (D25).
    targets: Vec<String>,
    /// D120: the relation names offered to the actor, in table order.
    includes: Vec<String>,
}

impl Sent {
    /// A key of a hidden column, or a dotted path under one (`brand.title` under a hidden
    /// relation `brand`), that no visible column uses itself.
    fn hides(&self, key: &str) -> bool {
        covered(&self.hidden_keys, key) && !self.visible_keys.contains(key)
    }

    /// A sort expression (`name` or `-name`) that names a hidden key.
    fn hides_sort(&self, sort: &str) -> bool {
        self.hides(sort.strip_prefix('-').unwrap_or(sort))
    }

    /// A key of a masked column, or a dotted path under one.
    fn masks(&self, key: &str) -> bool {
        covered(&self.masked_keys, key)
    }

    /// The masked column a sort expression (`name`, `-name` or a comma list) names, if any.
    fn masked_in_sort<'a>(&self, sort: &'a str) -> Option<&'a str> {
        sort.split(',')
            .map(|part| part.trim().strip_prefix('-').unwrap_or(part.trim()))
            .find(|key| self.masks(key))
    }
}

fn column_keys(column: &Column) -> impl Iterator<Item = String> + '_ {
    let named = |value: &Option<serde_json::Value>| match value {
        Some(serde_json::Value::String(key)) => Some(key.clone()),
        _ => None,
    };
    std::iter::once(column.name.clone())
        .chain(named(&column.sortable))
        .chain(named(&column.filterable))
}

/// A key of a masked column, or a dotted path under one ([`QueryScope::masked`]).
pub(crate) fn masks_key(masked: &BTreeSet<String>, key: &str) -> bool {
    covered(masked, key)
}

/// `key` itself or a dotted prefix of it (`brand` for `brand.title`) is in `keys`.
fn covered(keys: &BTreeSet<String>, key: &str) -> bool {
    keys.contains(key)
        || key
            .match_indices('.')
            .any(|(at, _)| keys.contains(&key[..at]))
}

/// The query keys of a column and all its descendants, split by what the actor sees: a child
/// is shown only when its parent is, so every key of a hidden stack, and of a gated child of a
/// shown one, is hidden.
#[derive(Default)]
struct ColumnKeys {
    visible: BTreeSet<String>,
    hidden: BTreeSet<String>,
    /// Keys of shown masked columns.
    masked: BTreeSet<String>,
}

impl ColumnKeys {
    fn add<E>(
        &mut self,
        column: &Column,
        parent_shown: bool,
        shown_alone: &mut impl FnMut(&Column) -> Result<bool, E>,
    ) -> Result<(), E> {
        let shown = parent_shown && shown_alone(column)?;
        if column.columns.is_some() {
            // A stack has no cell: its name is a query key only when it sorts or filters by
            // it, so a shown stack never keeps a hidden column's key of its name alive.
            if shown {
                let by_name = |value: &Option<serde_json::Value>| match value {
                    Some(serde_json::Value::Bool(true)) => true,
                    Some(serde_json::Value::String(key)) => *key == column.name,
                    _ => false,
                };
                self.visible.extend(column_keys(column).filter(|key| {
                    *key != column.name || by_name(&column.sortable) || by_name(&column.filterable)
                }));
            } else {
                self.hidden.extend(column_keys(column));
            }
        } else if shown {
            self.visible.extend(column_keys(column));
            if column.is_masked() {
                self.masked.extend(column_keys(column));
            }
        } else {
            self.hidden.extend(column_keys(column));
        }
        for child in column.columns.iter().flatten() {
            self.add(child, shown, shown_alone)?;
        }
        Ok(())
    }
}

impl Table {
    /// D90 item 2, D112 item 9: a column name names one column, visible or not, stack
    /// children and stacks themselves included, so a hidden column's cell cannot ride on a
    /// visible stack or stack child of the same name. Checked when the table is serialized
    /// and read, and again for its data ([`Table::visible_data`], [`Table::row_confirm`]).
    fn duplicate_column_name(&self) -> Option<String> {
        fn leaves<'c>(column: &'c Column, into: &mut Vec<&'c str>) {
            match &column.columns {
                Some(children) => children.iter().for_each(|child| leaves(child, into)),
                None => into.push(column.name.as_str()),
            }
        }
        let twice = |name: &str| {
            Some(format!(
                "table `{}`: column name `{name}` is used twice (names are unique, stacks and \
                 their children included)",
                self.id
            ))
        };
        let mut names = BTreeSet::new();
        for column in &self.columns {
            let mut own = Vec::new();
            leaves(column, &mut own);
            for name in own {
                if !names.insert(name) {
                    return twice(name);
                }
            }
        }
        // A stack may share its name with one of its own children (D90 item 2), never with a
        // column outside it or another stack.
        let mut stacks = BTreeSet::new();
        let mut pending: Vec<&Column> = self.columns.iter().collect();
        while let Some(column) = pending.pop() {
            if let Some(children) = &column.columns {
                let mut own = Vec::new();
                leaves(column, &mut own);
                if !stacks.insert(column.name.as_str())
                    || (names.contains(column.name.as_str())
                        && !own.contains(&column.name.as_str()))
                {
                    return twice(&column.name);
                }
                pending.extend(children);
            }
        }
        None
    }

    fn sent(&self) -> Result<Sent, UnresolvedPermission> {
        let mut columns = BTreeSet::new();
        let mut masked = BTreeSet::new();
        let mut masks = BTreeMap::new();
        let mut keys = ColumnKeys::default();
        for column in &self.columns {
            keys.add(column, true, &mut |column: &Column| column.gate().check())?;
        }
        let ColumnKeys {
            visible: visible_keys,
            hidden: mut hidden_keys,
            masked: masked_keys,
        } = keys;
        for column in &self.columns {
            if column.gate().check()? {
                // Cells are keyed by leaf columns only: a stack's by its children's names, never
                // by its own, so a hidden column cannot ride on a visible stack's name.
                for child in column.cell_columns() {
                    columns.insert(child.name.clone());
                    if child.is_masked() {
                        masked.insert(child.name.clone());
                        if let Some(mask) = &child.mask {
                            masks.insert(child.name.clone(), mask.clone());
                        }
                    }
                }
            }
        }
        // A key a visible column also uses stays.
        hidden_keys.retain(|key| !visible_keys.contains(key));

        let mut filters = BTreeSet::new();
        let mut hidden_filters = BTreeSet::new();
        let mut targets = Vec::new();
        let encode = crate::common::encode_uri_component;
        for filter in self.filters.iter().flatten() {
            if filter.gate().check()?
                && !(covered(&hidden_keys, &filter.name) && !visible_keys.contains(&filter.name))
            {
                filters.insert(filter.name.clone());
                if let Some(options) = filter.options_name() {
                    targets.push(format!("options/{}", encode(options)));
                }
            } else {
                hidden_filters.insert(filter.name.clone());
            }
        }
        hidden_filters.retain(|name| !filters.contains(name));

        let mut row_commands = BTreeSet::new();
        let mut row_links = BTreeSet::new();
        // Every gate is checked, so an unresolved one fails here as it does when serialized.
        for command in self
            .buttons
            .iter()
            .flat_map(|b| b.global.iter().chain(b.row.iter()))
            .flatten()
        {
            if command.gate().check()? && command.kind == CommandKind::Action {
                targets.push(format!("buttons/{}", encode(&command.key)));
            }
        }
        let mut bulk = false;
        for command in self.actions.iter().flatten() {
            if command.gate().check()? {
                bulk = true;
                targets.push(format!("actions/{}", encode(&command.key)));
            }
        }
        if bulk || self.selectable == Some(true) {
            targets.push("selection".into());
        }
        if self.order_column().is_some() {
            targets.push("reorder".into());
        }
        if self
            .columns
            .iter()
            .flat_map(Column::cell_columns)
            .any(|column| column.revealable == Some(true) && masked.contains(&column.name))
        {
            targets.push("reveal".into());
        }
        for command in self.buttons.iter().flat_map(|b| b.row.iter()).flatten() {
            if command.gate().check()? {
                row_commands.insert(command.key.clone());
                if command.kind == CommandKind::Link {
                    row_links.insert(command.key.clone());
                }
            }
        }
        let mut includes = Vec::new();
        for include in self.includes.iter().flatten() {
            if include.gate_check()? {
                includes.push(include.name.clone());
            }
        }
        Ok(Sent {
            includes,
            columns,
            masked,
            masks,
            visible_keys,
            masked_keys,
            hidden_keys,
            row_commands,
            row_links,
            filters,
            hidden_filters,
            targets,
        })
    }

    /// D96: reword the confirmation of row command `command` for `row`, with text built only
    /// from what this row sends unmasked: `confirm` gets the row's key and the display text of
    /// its cells in columns sent to this actor that are not masked ([`RowNames`]); return
    /// `None` to leave the command's own text. The closure is not called, and nothing is added,
    /// for a command this table does not send as a row command (unknown, hidden or not
    /// resolved) or one that shows no confirmation (`confirm: false`, an unconfirmed `link` or
    /// `modal`): an entry only rewords a confirmation the command shows anyway (its `confirm`,
    /// or D87's default for an `action`), and `danger` set by the command stays. The text is
    /// plain and is never filled by the renderer: no placeholders.
    ///
    /// What the closure read is recorded and checked again when the row is sent
    /// ([`Table::visible_data`]): an entry whose key or cells changed, are no longer sent, or
    /// are masked by then is dropped. Anything the closure captures from elsewhere is the
    /// application's to keep out (D96 item 4). Send `confirms` only to renderers on
    /// 0.6.0-alpha.18 or later: rows are closed objects, so an older renderer refuses the whole
    /// answer.
    ///
    /// ```
    /// use xitekit_core::{Cell, Column, Command, Row, Table};
    ///
    /// let table = Table::new("orders")
    ///     .column(Column::text("number"))
    ///     .command(Command::row_action("cancel", "Cancel").icon("i-lucide-ban").confirm("Cancel this order?"));
    /// let row = Row::new(1041).cell("number", Cell::new("A-1041"));
    /// let row = table
    ///     .row_confirm(row, "cancel", |row| Some(format!("Cancel order {}?", row.text("number")?).into()))
    ///     .unwrap();
    /// assert_eq!(
    ///     serde_json::to_value(row.confirms()).unwrap(),
    ///     serde_json::json!({"cancel": "Cancel order A-1041?"})
    /// );
    /// ```
    ///
    /// # Errors
    ///
    /// When the table cannot be sent (an unresolved permission or another contract problem),
    /// the entry breaks `rowConfirm` (blank or too long text), or the row would hold more than
    /// [`MAX_ROW_CONFIRMS`](crate::MAX_ROW_CONFIRMS) entries.
    pub fn row_confirm(
        &self,
        mut row: Row,
        command: &str,
        confirm: impl FnOnce(&RowNames<'_>) -> Option<RowConfirm>,
    ) -> Result<Row, InvalidTableData> {
        if let Some(problem) = self.duplicate_column_name() {
            return Err(InvalidTableData(problem));
        }
        let sent = self.sent()?;
        if !sent.row_commands.contains(command) || !self.row_confirms(command) {
            return Ok(row);
        }
        let names = RowNames {
            key: &row.key,
            cells: row
                .cells
                .iter()
                .filter(|(name, cell)| {
                    sent.columns.contains(*name)
                        && !sent.masked.contains(*name)
                        && !cell.is_masked()
                })
                .map(|(name, cell)| (name.as_str(), cell))
                .collect(),
            read: std::cell::RefCell::new(crate::table_data::ConfirmSources::default()),
        };
        let Some(entry) = confirm(&names) else {
            return Ok(row);
        };
        let sources = names.read.into_inner();
        if let Some(problem) = entry.problem() {
            return Err(InvalidTableData(format!("table `{}`: {problem}", self.id)));
        }
        let confirms = row.confirms.get_or_insert_with(BTreeMap::new);
        if !confirms.contains_key(command) && confirms.len() >= crate::MAX_ROW_CONFIRMS {
            return Err(InvalidTableData(format!(
                "table `{}`: a row has more than {} confirms (D96)",
                self.id,
                crate::MAX_ROW_CONFIRMS
            )));
        }
        confirms.insert(command.to_owned(), entry);
        row.confirm_sources.insert(command.to_owned(), sources);
        Ok(row)
    }

    /// Whether row command `command` shows a confirmation: its own `confirm` other than
    /// `false`, or D87's default for an `action` (D96 item 2).
    fn row_confirms(&self, command: &str) -> bool {
        self.buttons
            .iter()
            .flat_map(|buttons| buttons.row.iter().flatten())
            .find(|row_command| row_command.key == command)
            .is_some_and(|row_command| match &row_command.confirm {
                Some(crate::common::Confirm::Off(_)) => false,
                Some(_) => true,
                None => row_command.kind == CommandKind::Action,
            })
    }

    /// `data` as it may be sent with this table: cells only for visible columns, `buttons` only
    /// for visible row commands, `links` only for visible row commands of kind `link`, and no meta sort, filter or search key of a hidden
    /// column. [`crate::Page::table`], [`crate::Widget::table`] and
    /// [`crate::TableWidgetResponse`] apply it when they serialize, so a cell built for a column
    /// the actor may not see never reaches the wire.
    ///
    /// # Errors
    ///
    /// Fails while a `.can(..)` of a column or command is unresolved (call
    /// [`authorize`](Self::authorize) first), and when the data would reveal a masked column
    /// (§6a.3): a cell of a masked column that is not [`masked`](crate::Cell::masked), or a meta
    /// sort, filter or search key that names a masked column (the server sorted or filtered by
    /// the raw value). D120: `included` must answer exactly the names the query applied (its
    /// meta from [`TableQuery::meta`](crate::TableQuery::meta)); names not offered to the actor
    /// are dropped.
    pub fn visible_data(&self, data: &TableData) -> Result<TableData, InvalidTableData> {
        if let Some(problem) = self.duplicate_column_name() {
            return Err(InvalidTableData(problem));
        }
        let sent = self.sent()?;
        let quick_filters = self.quick_filters(&sent)?;
        let mut data = data.clone();
        for row in &mut data.rows {
            row.cells.retain(|name, _| sent.columns.contains(name));
            // D90: click to filter only for a filter the column decorates and the table sends.
            for (name, cell) in &mut row.cells {
                if cell.filter.as_ref().is_some_and(|filter| {
                    !quick_filters.contains(&(name.clone(), filter.name.clone()))
                        || !self.filter_accepts(&filter.name, &filter.value)
                }) {
                    cell.filter = None;
                }
            }
            // D113: a masked cell is `{v: null}` or a mask string its column's mask can produce.
            if let Some(name) = row
                .cells
                .iter()
                .find(|(name, cell)| {
                    sent.masked.contains(*name)
                        && **cell != crate::Cell::null()
                        && !sent
                            .masks
                            .get(*name)
                            .is_some_and(|mask| cell.fits_mask(mask))
                })
                .map(|(name, _)| name)
            {
                return Err(InvalidTableData(format!(
                    "table `{}`: the cell of masked column `{name}` is not masked by its mask",
                    self.id
                )));
            }
            if let Some(buttons) = &mut row.buttons {
                buttons.retain(|key| sent.row_commands.contains(key));
            }
            if let Some(links) = &mut row.links {
                links.retain(|key, _| sent.row_links.contains(key));
            }
            // D96: a confirm names only a row command this row shows, so a hidden command's
            // wording (and its key) never goes out.
            // D96: a confirm names only a row command this row shows and that confirms, so a
            // hidden command's wording (and its key) never goes out; and one built by
            // `row_confirm` still reads the same key and the same sent unmasked cells.
            if let Some(mut confirms) = row.confirms.take() {
                let buttons = row.buttons.as_ref();
                confirms.retain(|key, _| {
                    sent.row_commands.contains(key)
                        && self.row_confirms(key)
                        && buttons.is_none_or(|buttons| buttons.contains(key))
                        && row.confirm_sources.get(key).is_none_or(|sources| {
                            sources.key.as_ref().is_none_or(|key| *key == row.key)
                                && sources.cells.iter().all(|(column, text)| {
                                    !sent.masked.contains(column)
                                        && row.cells.get(column).is_some_and(|cell| {
                                            !cell.is_masked()
                                                && cell_text(cell).as_deref() == Some(text.as_str())
                                        })
                                })
                        })
                });
                row.confirms = Some(confirms).filter(|confirms| !confirms.is_empty());
            }
        }
        let meta = &mut data.meta;
        let masked_key = sent
            .masked_in_sort(&meta.sort)
            .or_else(|| {
                meta.filters
                    .keys()
                    .map(String::as_str)
                    .find(|k| sent.masks(k))
            })
            .or_else(|| {
                meta.search
                    .fields
                    .keys()
                    .map(String::as_str)
                    .find(|k| sent.masks(k))
            });
        if let Some(name) = masked_key {
            return Err(InvalidTableData(format!(
                "table `{}`: meta sorts, filters or searches by masked column `{name}`",
                self.id
            )));
        }
        if meta
            .sort
            .split(',')
            .any(|part| sent.hides_sort(part.trim()))
        {
            meta.sort.clear();
        }
        meta.filters
            .retain(|name, _| !sent.hides(name) && !sent.hidden_filters.contains(name));
        meta.search.fields.retain(|name, _| !sent.hides(name));
        // A dropped parameter that names a hidden column or filter is reported like one that
        // does not exist (spec Q13), whatever key-dependent reason the server gave. `disabled`
        // (the control is off) does not depend on the key, so it stays: rewriting it would tell
        // a hidden key from a missing one.
        for ignored in meta.ignored.iter_mut().filter(|ignored| {
            ignored.reason != IgnoreReason::Disabled && ignored.param != "include"
        }) {
            // A hidden filter named by a key of a visible column (its name or its
            // `filterable_by` key) keeps the reason of that key (`not_allowed`), as if the
            // filter did not exist.
            let hidden_filter = filter_key(ignored).is_some_and(|name| {
                sent.hidden_filters.contains(name) && !sent.visible_keys.contains(name)
            });
            if hidden_filter || ignored_keys(ignored).any(|key| sent.hides(key)) {
                ignored.reason = IgnoreReason::Unknown;
            }
        }
        // D120: `included` answers exactly the names the query applied (none for a query that
        // did not read `include`, or a meta not built by `TableQuery::meta`), and only names
        // offered to this actor go out.
        let applied = data.meta.applied_includes.as_deref().unwrap_or_default();
        let answered: Vec<&String> = data.included.iter().flat_map(BTreeMap::keys).collect();
        if let Some(name) = answered.iter().find(|name| !applied.contains(name)) {
            return Err(InvalidTableData(format!(
                "table `{}`: included `{name}` was not applied by the query (D120)",
                self.id
            )));
        }
        if let Some(name) = applied
            .iter()
            .find(|name| sent.includes.contains(name) && !answered.contains(name))
        {
            return Err(InvalidTableData(format!(
                "table `{}`: the query applied include `{name}`, which has no `included` entry (D120)",
                self.id
            )));
        }
        if let Some(included) = &mut data.included {
            included.retain(|name, _| sent.includes.contains(name));
            if included.is_empty() {
                data.included = None;
            }
        }
        Ok(data)
    }
}

impl Table {
    /// Whether the declared filter `name` takes `value` (a `cell.filter` value, D90 item 5).
    fn filter_accepts(&self, name: &str, value: &serde_json::Value) -> bool {
        let key = match value {
            serde_json::Value::String(text) => Key::Str(text.clone()),
            serde_json::Value::Number(number) => match number.as_i64() {
                Some(int) => Key::from(int),
                None => return false,
            },
            _ => return false,
        };
        self.filters
            .iter()
            .flatten()
            .find(|declared| declared.name == name)
            .is_some_and(|declared| declared.accepts(&key))
    }
}

/// Drops the `quick_filter` decorations of an unmasked column (and of its stack children)
/// that do not name a filter the cells may apply (D90): a decoration never names a filter the
/// actor is not sent. A masked column keeps its decoration and fails as before.
/// `dependsOnSensitive` names only sent columns, and a column is `filterable` only while its
/// filter is sent; stack children included.
fn clean_column(column: &mut Column, sent: &Sent) {
    for child in column.columns.iter_mut().flatten() {
        clean_column(child, sent);
    }
    if let Some(sources) = &mut column.depends_on_sensitive {
        sources.retain(|name| sent.columns.contains(name));
        if sources.is_empty() {
            column.depends_on_sensitive = None;
        }
    }
    // A column that breaks a rule (a masked one that is filterable) keeps it and fails when
    // serialized.
    if column.problem().is_none()
        && column
            .filter_name()
            .is_some_and(|filter| !sent.filters.contains(filter))
    {
        column.filterable = None;
    }
}

fn strip_quick_filters(column: &mut Column, allowed: &BTreeSet<(String, String)>) {
    if let Some(children) = &mut column.columns {
        for child in children {
            strip_quick_filters(child, allowed);
        }
    }
    if column.is_masked() {
        return;
    }
    if let Some(decorations) = &mut column.decorations {
        decorations.retain(|decoration| match decoration {
            Decoration::QuickFilter { filter } => {
                allowed.contains(&(column.name.clone(), filter.clone()))
            }
            _ => true,
        });
        if decorations.is_empty() {
            column.decorations = None;
        }
    }
}

impl Table {
    /// `(cell name, filter name)` pairs a cell may carry as `cell.filter` (D90 item 5): the
    /// column (or stack child) is visible, not masked, has a `quick_filter` decoration naming
    /// the filter, and the table sends that filter, which is neither a range nor a `boolean`.
    fn quick_filters(
        &self,
        sent: &Sent,
    ) -> Result<BTreeSet<(String, String)>, UnresolvedPermission> {
        let mut pairs = BTreeSet::new();
        for column in &self.columns {
            if !column.gate().check()? {
                continue;
            }
            for cell_column in column.cell_columns() {
                if cell_column.is_masked() {
                    continue;
                }
                for decoration in cell_column.decorations.iter().flatten() {
                    let Decoration::QuickFilter { filter } = decoration else {
                        continue;
                    };
                    let quick = sent.filters.contains(filter)
                        && self
                            .filters
                            .iter()
                            .flatten()
                            .find(|declared| &declared.name == filter)
                            .is_some_and(Filter::takes_one_value);
                    if quick {
                        pairs.insert((cell_column.name.clone(), filter.clone()));
                    }
                }
            }
        }
        Ok(pairs)
    }

    /// The link of a relation counter or a many relation to this related page table, filtered
    /// by one record (D90 item 4): `page?filter[<filter>]=<key>` (or `filter[<filter>][]=` for
    /// a list filter), plus the blank `filter[<name>]=` of every other sent filter with a
    /// `default`, so the page lists what the counter counted. Call it on the related page's
    /// table as built and authorized for the actor, and only when the actor may open that
    /// page; the link never depends on whether related rows exist.
    ///
    /// `page` is the related page's path, without a query or fragment (`None` otherwise).
    /// `None` also when the table does not send `filter` to this actor, the filter is a range or
    /// `boolean` filter, or `key` is not a valid value of it (a select without that option, a
    /// number filter with a string key).
    ///
    /// ```
    /// use xitekit_core::{Column, Filter, FilterValue, LocalHref, Table};
    ///
    /// let orders = Table::new("orders")
    ///     .endpoint("/_xk/table/orders")
    ///     .column(Column::text("number"))
    ///     .filter(Filter::async_select("customer", "customers"))
    ///     .filter(
    ///         Filter::select("status")
    ///             .option("open", "Open")
    ///             .default_value(FilterValue::Scalar("open".into())),
    ///     );
    /// let href = orders
    ///     .related_href(&LocalHref::new("/orders"), "customer", 42)
    ///     .unwrap()
    ///     .unwrap();
    /// assert_eq!(href.as_str(), "/orders?filter%5Bcustomer%5D=42&filter%5Bstatus%5D=");
    /// ```
    ///
    /// # Errors
    ///
    /// An unresolved `.can(..)` of a column or filter (call
    /// [`authorize`](Self::authorize) first).
    pub fn related_href(
        &self,
        page: &LocalHref,
        filter: &str,
        key: impl Into<Key>,
    ) -> Result<Option<LocalHref>, UnresolvedPermission> {
        let plain_page = crate::common::check_local_href(page.as_str()).is_ok()
            && !page.as_str().contains(['?', '#']);
        let sent = self.sent()?;
        if !plain_page {
            return Ok(None);
        }
        let key = key.into();
        let Some(target) = self
            .filters
            .iter()
            .flatten()
            .find(|declared| declared.name == filter && sent.filters.contains(filter))
        else {
            return Ok(None);
        };
        if !target.takes_one_value() || !target.accepts(&key) {
            return Ok(None);
        }
        let encode = crate::common::encode_uri_component;
        let value = match &key {
            Key::Int(int) => int.get().to_string(),
            Key::Str(text) => text.clone(),
        };
        let list = if target.takes_list() { "%5B%5D" } else { "" };
        let mut query = vec![format!(
            "filter%5B{}%5D{list}={}",
            encode(filter),
            encode(&value)
        )];
        for other in self.filters.iter().flatten() {
            if other.name != filter && other.default.is_some() && sent.filters.contains(&other.name)
            {
                query.push(format!("filter%5B{}%5D=", encode(&other.name)));
            }
        }
        Ok(Some(LocalHref::new(format!(
            "{}?{}",
            page.as_str(),
            query.join("&")
        ))))
    }

    /// The rules a table is checked against when it is serialized (with what the actor is
    /// sent) and read (everything): at least one column, a plain endpoint path, sort keys and
    /// search keys that are names or paths, each listed once, no masked column in `sort` or `search` (§6a.3), and
    /// every SearchSpec key declared.
    fn problem(
        &self,
        sent: &Sent,
        sort: Option<&TableSort>,
        search: Option<&SearchSpec>,
    ) -> Option<String> {
        use crate::common::{is_identifier, is_name, is_path, is_sort_expression};

        let id = &self.id;
        if !is_identifier(id) {
            return Some(format!(
                "table id `{}` is not an identifier (`^[a-z0-9][a-z0-9_.-]*$`)",
                id.escape_debug()
            ));
        }
        if let Some(problem) = self.export.as_ref().and_then(TableExport::problem) {
            return Some(format!("table `{id}`: {problem}"));
        }
        if let Some(problem) = self.views.as_ref().and_then(TableViews::problem) {
            return Some(format!("table `{id}`: {problem}"));
        }
        // Every command, sent or not, sits in the list of its scope, and checks itself (D95: a
        // keyless ref only in the toolbar).
        let lists = [
            (
                "buttons.global",
                CommandScope::Global,
                self.buttons.as_ref().and_then(|b| b.global.as_ref()),
            ),
            (
                "buttons.row",
                CommandScope::Row,
                self.buttons.as_ref().and_then(|b| b.row.as_ref()),
            ),
            ("actions", CommandScope::Bulk, self.actions.as_ref()),
        ];
        for (list, scope, commands) in lists {
            for command in commands.into_iter().flatten() {
                if command.scope != scope {
                    return Some(format!(
                        "table `{id}`: command `{}` in `{list}` is `{}`, not `{scope}`",
                        command.key, command.scope
                    ));
                }
                if let Some(problem) = command.problem() {
                    return Some(format!("table `{id}`: {problem}"));
                }
            }
        }
        if sent.columns.is_empty() {
            return Some(format!(
                "table `{id}` has no visible column; `columns` needs at least one"
            ));
        }
        if let Some(includes) = &self.includes {
            let names: Vec<String> = includes
                .iter()
                .map(|include| include.name.clone())
                .collect();
            if names.is_empty() {
                return Some(format!("table `{id}`: `includes` is empty (D120)"));
            }
            if let Some(name) = names.iter().find(|name| !is_name(name)) {
                return Some(format!(
                    "table `{id}`: include `{}` is not a name (D120)",
                    name.escape_debug()
                ));
            }
            if let Some(problem) = crate::serde_util::duplicate("`includes`", &names) {
                return Some(format!("table `{id}`: {problem} (D120)"));
            }
            if sent.includes.len() > crate::MAX_INCLUDES {
                return Some(format!(
                    "table `{id}` offers more than {} includes to one actor (D120)",
                    crate::MAX_INCLUDES
                ));
            }
        }
        if let Some(problem) = self.duplicate_column_name() {
            return Some(problem);
        }
        if !is_endpoint(&self.endpoint) {
            return Some(format!(
                "table `{id}`: endpoint `{}` is not a plain path",
                self.endpoint.escape_debug()
            ));
        }
        if let Some(problem) = self.pagination.as_ref().and_then(Pagination::problem) {
            return Some(format!("table `{id}`: {problem}"));
        }
        // D25: every target computed from the endpoint is a same-origin target.
        if let Some(problem) = sent
            .targets
            .iter()
            .find_map(|suffix| crate::common::target_problem(&self.endpoint, suffix))
        {
            return Some(format!("table `{id}`: {problem}"));
        }
        if let Some(problem) = self.filters_problem(sent) {
            return Some(format!("table `{id}`: {problem}"));
        }
        // D39: command keys are unique within each of `buttons.global`, `buttons.row` and
        // `actions` (the same key may appear in two of them).
        let buttons = self.buttons.as_ref();
        for (what, list) in [
            ("`buttons.global`", buttons.and_then(|b| b.global.as_ref())),
            ("`buttons.row`", buttons.and_then(|b| b.row.as_ref())),
            ("`actions`", self.actions.as_ref()),
        ] {
            let keys: Vec<String> = list
                .into_iter()
                .flatten()
                .filter(|command| command.is_visible())
                .map(|command| command.key.clone())
                .collect();
            if let Some(problem) = crate::serde_util::duplicate(what, &keys) {
                return Some(format!("table `{id}`: {problem}"));
            }
        }
        let bad_sort = sort.and_then(|sort| {
            sort.allowed
                .iter()
                .find(|key| !is_path(key))
                .or(sort.default.as_ref().filter(|d| !is_sort_expression(d)))
        });
        let bad_search = search.and_then(|search| {
            let names = search.fields.iter().chain(search.exact.iter()).flatten();
            let relations = search.relations.iter().flatten();
            names
                .clone()
                .find(|name| !is_name(name))
                .or_else(|| {
                    relations
                        .clone()
                        .flat_map(|relation| &relation.fields)
                        .find(|name| !is_name(name))
                })
                .or_else(|| relations.map(|r| &r.path).find(|path| !is_path(path)))
                .or_else(|| {
                    search
                        .allowlist
                        .iter()
                        .flatten()
                        .chain(search.normalize.iter().flat_map(BTreeMap::keys))
                        .chain(search.strategy.iter().flat_map(BTreeMap::keys))
                        .find(|key| !is_path(key))
                })
        });
        if let Some(key) = bad_sort.or(bad_search) {
            return Some(format!(
                "table `{id}`: sort or search key `{}` is not a name or path",
                key.escape_debug()
            ));
        }
        // `uniqueItems` on every list of sort and search keys; a relation names at least one
        // field.
        use crate::serde_util::duplicate;
        let lists = sort
            .map(|sort| ("sort.allowed", &sort.allowed))
            .into_iter()
            .chain(search.into_iter().flat_map(|search| {
                [
                    ("search.fields", &search.fields),
                    ("search.exact", &search.exact),
                    ("search.allowlist", &search.allowlist),
                ]
                .into_iter()
                .filter_map(|(what, list)| list.as_ref().map(|list| (what, list)))
            }))
            .chain(
                search
                    .and_then(|search| search.relations.as_ref())
                    .into_iter()
                    .flatten()
                    .map(|relation| ("a search relation's fields", &relation.fields)),
            );
        for (what, list) in lists {
            if let Some(problem) = duplicate(what, list) {
                return Some(format!("table `{id}`: {problem}"));
            }
        }
        if let Some(relation) = search
            .and_then(|search| search.relations.as_ref())
            .into_iter()
            .flatten()
            .find(|relation| relation.fields.is_empty())
        {
            return Some(format!(
                "table `{id}`: search relation `{}` names no field",
                relation.path.escape_debug()
            ));
        }
        // A masked column is never sorted or searched by (§6a.3).
        let masked_sort = sort.and_then(|sort| {
            sort.allowed
                .iter()
                .find_map(|key| sent.masked_in_sort(key))
                .or_else(|| sort.default.as_deref().and_then(|d| sent.masked_in_sort(d)))
        });
        let masked_search = search.and_then(|search| {
            [&search.fields, &search.exact, &search.allowlist]
                .into_iter()
                .flatten()
                .flatten()
                .cloned()
                .chain(search.relations.iter().flatten().flat_map(|relation| {
                    std::iter::once(relation.path.clone()).chain(
                        relation
                            .fields
                            .iter()
                            .map(|field| format!("{}.{field}", relation.path)),
                    )
                }))
                .chain(search.normalize.iter().flat_map(|map| map.keys().cloned()))
                .chain(search.strategy.iter().flat_map(|map| map.keys().cloned()))
                .find(|key| sent.masks(key))
        });
        if let Some(name) = masked_sort.or(masked_search.as_deref()) {
            return Some(format!(
                "table `{id}`: masked column `{name}` is in `sort` or `search`"
            ));
        }
        if let Some(key) = search.and_then(SearchSpec::undeclared_key) {
            return Some(format!(
                "table `{id}`: search key `{key}` is not in fields, exact or relations"
            ));
        }
        if let Some(problem) = self
            .search
            .as_ref()
            .and_then(|search| self.engine_problem(search))
        {
            return Some(format!("table `{id}`: {problem}"));
        }
        None
    }

    /// D124 item 4: an engine indexes only what every actor of the table may search, so neither
    /// a match nor the rank proves a value an actor cannot see. Checked on the declared table
    /// (whatever this actor resolved to): every searched field and relation path names a
    /// declared column, which is never gated (itself or through its stack), masked, revealable,
    /// marked [`Column::sensitive`] or derived from sensitive columns. A mask alone is per actor:
    /// mark sensitive columns with `.sensitive()` for every actor, or an actor who may unmask
    /// one passes this check. The related fields themselves are the related
    /// resource's: the re-check reaches them through its scope (`EXISTS`).
    fn engine_problem(&self, search: &SearchSpec) -> Option<String> {
        if !search.is_engine() {
            return None;
        }
        let mut columns: Vec<(&Column, bool)> = Vec::new();
        let mut pending: Vec<(&Column, bool)> =
            self.columns.iter().map(|column| (column, false)).collect();
        while let Some((column, inherited)) = pending.pop() {
            let gated = inherited || column.gate().is_conditional();
            if let Some(children) = &column.columns {
                pending.extend(children.iter().map(|child| (child, gated)));
            }
            columns.push((column, gated));
        }
        let refusal = |name: &str| {
            let mut named = columns
                .iter()
                .filter(|(column, _)| column.name == name)
                .peekable();
            if named.peek().is_none() {
                return Some("is not a column of the table");
            }
            named.find_map(|(column, gated)| {
                if *gated {
                    Some("is gated (`.can` or `visible_if`)")
                } else if column.is_masked() || column.revealable == Some(true) {
                    Some("is masked")
                } else if column.sensitive {
                    Some("is sensitive")
                } else if column
                    .depends_on_sensitive
                    .as_ref()
                    .is_some_and(|sources| !sources.is_empty())
                {
                    Some("is derived from sensitive columns")
                } else {
                    None
                }
            })
        };
        let fields = search.fields.iter().flatten().map(String::as_str);
        let relations = search
            .relations
            .iter()
            .flatten()
            .map(|relation| relation.path.as_str());
        fields.chain(relations).find_map(|name| {
            refusal(name).map(|why| {
                format!(
                    "engine search over `{name}`, which {why}: an engine indexes only what every actor of the table may search"
                )
            })
        })
    }
}

impl Table {
    /// The sent filters: each valid ([`Filter::problem`]), listed once, and none of a masked
    /// column (§6a.3).
    fn filters_problem(&self, sent: &Sent) -> Option<String> {
        let mut seen = BTreeSet::new();
        for filter in self.sent_filters(sent) {
            if let Some(problem) = filter.problem() {
                return Some(problem);
            }
            if !seen.insert(filter.name.as_str()) {
                return Some(format!(
                    "filter `{}` is declared twice (filter names must be unique)",
                    filter.name
                ));
            }
            if sent.masks(&filter.name) {
                return Some(format!(
                    "masked column `{}` cannot have a filter",
                    filter.name
                ));
            }
        }
        None
    }

    /// The filters that are sent, in order.
    fn sent_filters<'a>(&'a self, sent: &'a Sent) -> impl Iterator<Item = &'a Filter> + 'a {
        self.filters
            .iter()
            .flatten()
            .filter(|filter| filter.is_visible() && sent.filters.contains(&filter.name))
    }
}

impl<'de> Deserialize<'de> for Table {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let table = Table::deserialize(deserializer)?;
        let sent = table.sent().map_err(serde::de::Error::custom)?;
        match table.problem(&sent, table.sort.as_ref(), table.search.as_ref()) {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(table),
        }
    }
}

/// The filter an ignored `filter[name]..` parameter names.
fn filter_key(ignored: &IgnoredParam) -> Option<&str> {
    ignored
        .param
        .strip_prefix("filter[")
        .and_then(|rest| rest.split_once(']'))
        .map(|(name, _)| name)
}

/// The column, sort, filter or search keys an ignored parameter names: the parts of a `sort`
/// value (`-cost,name`), the bracketed key of `filter[cost]` / `search[cost]`, and the
/// parameter itself.
fn ignored_keys(ignored: &IgnoredParam) -> impl Iterator<Item = &str> {
    let bracketed = ignored
        .param
        .split_once('[')
        .and_then(|(_, rest)| rest.split_once(']'))
        .map(|(key, _)| key);
    let sort = (ignored.param == "sort")
        .then_some(ignored.value.as_deref())
        .flatten()
        .into_iter()
        .flat_map(|value| value.split(','))
        .map(|part| part.trim().strip_prefix('-').unwrap_or(part.trim()));
    std::iter::once(ignored.param.as_str())
        .chain(bracketed)
        .chain(sort)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TableWire<'a> {
    #[serde(rename = "$v")]
    v: SchemaVersion,
    kind: TableKind,
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a String>,
    endpoint: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    can: Option<&'a Can>,
    #[serde(serialize_with = "visible")]
    columns: &'a [Column],
    #[serde(skip_serializing_if = "Option::is_none")]
    filters: Option<Vec<Filter>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    search: Option<SearchSpec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sort: Option<TableSort>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pagination: Option<&'a Pagination>,
    #[serde(skip_serializing_if = "Option::is_none")]
    buttons: Option<&'a TableButtons>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "some_visible_ref"
    )]
    actions: Option<&'a Vec<Command>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    selectable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sortable_rows: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    includes: Option<&'a [String]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    breadcrumbs: Option<&'a Vec<Breadcrumb>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    i18n: Option<&'a String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    export: Option<&'a TableExport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    views: Option<&'a TableViews>,
}

#[allow(clippy::ref_option)]
fn some_visible_ref<S: Serializer>(
    items: &Option<&Vec<Command>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    visible(items.map(Vec::as_slice).unwrap_or_default(), serializer)
}

fn without_hidden(list: &mut Option<Vec<String>>, sent: &Sent) {
    if let Some(items) = list {
        items.retain(|item| !sent.hides(item));
    }
}

impl Table {
    /// Whether `key` is the name of a column whose name is no secret, or the name or sort key of
    /// a column marked `.not_secret()`.
    fn cleared_key(&self, key: &str) -> bool {
        self.columns
            .iter()
            .flat_map(|column| std::iter::once(column).chain(column.cell_columns()))
            .any(|column| {
                (column.name == key && !column.is_secret_name())
                    || (column.not_secret
                        && column.sortable.as_ref().and_then(serde_json::Value::as_str)
                            == Some(key))
            })
    }

    /// A sort key whose name looks like a secret (XIT-154): sorting by a secret is an ordering
    /// oracle, and the key travels in GET queries. Checked over the visible columns' sort keys
    /// and `sort.allowed` / `sort.default` as sent.
    fn secret_sort_key(&self, sent: &Sent, sort: Option<&TableSort>) -> Option<String> {
        // Shown stacks and the leaves sent, stack children included.
        let column_sorts = self
            .columns
            .iter()
            .filter(|column| column.is_visible())
            .flat_map(|column| {
                let mut shown = vec![column];
                if column.columns.is_some() {
                    shown.extend(column.cell_columns());
                }
                shown
            })
            .filter(|column| column.columns.is_some() || sent.columns.contains(&column.name))
            .filter_map(|column| column.sortable.as_ref().and_then(serde_json::Value::as_str))
            .map(str::to_owned);
        let declared = sort.into_iter().flat_map(|sort| {
            sort.allowed.iter().cloned().chain(
                sort.default
                    .iter()
                    .flat_map(|default| default.split(','))
                    .map(|part| part.trim().trim_start_matches('-').to_owned()),
            )
        });
        column_sorts
            .chain(declared)
            .find(|key| crate::looks_secret(key) && !self.cleared_key(key))
    }

    /// A search key whose name looks like a secret (XIT-154): search terms travel in GET
    /// queries. A key of a column marked `.not_secret()` passes.
    fn secret_search_key(&self, search: &SearchSpec) -> Option<String> {
        let cleared = |key: &str| self.cleared_key(key);
        let relations = search.relations.iter().flatten().flat_map(|relation| {
            std::iter::once(relation.path.clone()).chain(
                relation
                    .fields
                    .iter()
                    .map(move |field| format!("{}.{field}", relation.path)),
            )
        });
        search
            .fields
            .iter()
            .chain(search.exact.iter())
            .chain(search.allowlist.iter())
            .flatten()
            .cloned()
            .chain(relations)
            .chain(search.normalize.iter().flat_map(|map| map.keys().cloned()))
            .chain(search.strategy.iter().flat_map(|map| map.keys().cloned()))
            .find(|key| crate::looks_secret(key) && !cleared(key))
    }
}

impl Serialize for Table {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let sent = self.sent().map_err(S::Error::custom)?;
        let sort = self.sort.clone().map(|mut sort| {
            sort.allowed.retain(|key| !sent.hides(key));
            sort.default = sort
                .default
                .filter(|default| !default.split(',').any(|part| sent.hides_sort(part.trim())));
            sort
        });
        // D93: rows reorder only in the default order, so a table whose order column is not
        // the default sort this actor gets (allowed, not hidden; a masked one fails above)
        // goes out without `sortableRows`.
        let sortable_rows = self.sortable_rows.filter(|&on| {
            !on || self
                .order_column()
                .is_some_and(|column| self.query_scope().sort_default == Some(column))
        });
        let search = self.search.clone().map(|mut search| {
            without_hidden(&mut search.fields, &sent);
            without_hidden(&mut search.exact, &sent);
            without_hidden(&mut search.allowlist, &sent);
            if let Some(relations) = &mut search.relations {
                relations.retain(|relation| !sent.hides(&relation.path));
                // A relation field whose dotted path is a hidden column's key goes too, and a
                // relation left without fields with it.
                for relation in relations.iter_mut() {
                    let path = relation.path.clone();
                    relation
                        .fields
                        .retain(|field| !sent.hides(&format!("{path}.{field}")));
                }
                relations.retain(|relation| !relation.fields.is_empty());
            }
            if let Some(normalize) = &mut search.normalize {
                normalize.retain(|key, _| !sent.hides(key));
            }
            if let Some(strategy) = &mut search.strategy {
                strategy.retain(|key, _| !sent.hides(key));
            }
            search
        });
        if let Some(problem) = self.problem(&sent, sort.as_ref(), search.as_ref()) {
            return Err(S::Error::custom(problem));
        }
        if let Some(key) = search
            .as_ref()
            .and_then(|search| self.secret_search_key(search))
        {
            return Err(S::Error::custom(crate::secret::refused("search key", &key)));
        }
        if let Some(key) = self.secret_sort_key(&sent, sort.as_ref()) {
            return Err(S::Error::custom(crate::secret::refused("sort key", &key)));
        }
        let quick_filters = self.quick_filters(&sent).map_err(S::Error::custom)?;
        // D245: absent, not disabled, for an actor without the export ability.
        let export = match &self.export {
            Some(export) if export.sent().map_err(S::Error::custom)? => Some(export),
            _ => None,
        };
        // A visible column never names a hidden one in `dependsOnSensitive` (§6a.2), and is
        // `filterable` only while its filter is sent.
        let columns: Vec<Column> = self
            .columns
            .iter()
            .map(|column| {
                let mut column = column.clone();
                clean_column(&mut column, &sent);
                strip_quick_filters(&mut column, &quick_filters);
                column
            })
            .collect();
        // `resetOnChange` names only filters that are sent. When every filter is hidden the key
        // is left out, so an empty list does not tell that some exist.
        let filters = self.filters.as_ref().and_then(|declared| {
            let sent_filters: Vec<Filter> = self
                .sent_filters(&sent)
                .map(|filter| {
                    let mut filter = filter.clone();
                    if let Some(names) = &mut filter.reset_on_change {
                        names.retain(|name| sent.filters.contains(name));
                    }
                    filter
                })
                .collect();
            (declared.is_empty() || !sent_filters.is_empty()).then_some(sent_filters)
        });
        TableWire {
            v: self.v,
            kind: self.kind,
            id: &self.id,
            title: self.title.as_ref(),
            endpoint: &self.endpoint,
            can: self.can.as_ref(),
            columns: &columns,
            filters,
            search,
            sort,
            pagination: self.pagination.as_ref(),
            buttons: self.buttons.as_ref(),
            actions: self.actions.as_ref(),
            selectable: self.selectable,
            sortable_rows,
            includes: Some(sent.includes.as_slice()).filter(|includes| !includes.is_empty()),
            breadcrumbs: self.breadcrumbs.as_ref(),
            i18n: self.i18n.as_ref(),
            export,
            views: self.views.as_ref(),
        }
        .serialize(serializer)
    }
}

/// What a query may name, for [`crate::TableQuery`]: the table as the actor sees it. An entry
/// whose `.can(..)` is unresolved counts as hidden, so nothing unresolved is ever applied.
pub(crate) struct QueryScope<'a> {
    /// Visible column names, with their title.
    pub(crate) columns: BTreeMap<&'a str, Option<&'a str>>,
    /// Every key of a visible column (name, sort key, filter name).
    pub(crate) column_keys: BTreeSet<String>,
    /// Keys of hidden columns: never a filter, sort or search key, nor a dotted path under one,
    /// unless a visible column uses that exact key.
    hidden: BTreeSet<String>,
    /// Names and keys of visible masked columns.
    pub(crate) masked: BTreeSet<String>,
    /// Filters that may be applied, in table order, each name once.
    pub(crate) filters: Vec<&'a Filter>,
    /// Sort keys that may be applied.
    pub(crate) sort_allowed: Vec<&'a str>,
    /// The default sort, when it names only keys that may be applied.
    pub(crate) sort_default: Option<&'a str>,
    /// `search[key]` keys that may be applied; `None` when search is off.
    pub(crate) search: Option<Vec<&'a str>>,
    /// `strict=1` is offered.
    pub(crate) strict_toggle: bool,
    /// D120: relation names offered to the actor (`include=`); empty when none.
    pub(crate) includes: Vec<&'a str>,
}

impl QueryScope<'_> {
    /// Whether the server may sort by `expression` (the table's default, or a widget's pinned
    /// sort): a sort expression whose keys are allowed, or are not the key of a hidden or masked
    /// column.
    pub(crate) fn sort_usable(&self, expression: &str) -> bool {
        sort_usable(
            expression,
            &self.sort_allowed,
            &self.hidden,
            &self.masked,
            &self.column_keys,
        )
    }
}

fn sort_usable(
    expression: &str,
    allowed: &[&str],
    hidden: &BTreeSet<String>,
    masked: &BTreeSet<String>,
    visible: &BTreeSet<String>,
) -> bool {
    crate::common::is_sort_expression(expression)
        && expression.split(',').all(|part| {
            let key = part.strip_prefix('-').unwrap_or(part);
            allowed.contains(&key)
                || !((covered(hidden, key) && !visible.contains(key)) || covered(masked, key))
        })
}

impl Table {
    pub(crate) fn query_scope(&self) -> QueryScope<'_> {
        let mut columns = BTreeMap::new();
        let mut keys = ColumnKeys::default();
        for column in &self.columns {
            if column.is_visible() {
                columns.insert(column.name.as_str(), column.title.as_deref());
            }
            let _ = keys.add(column, true, &mut |column: &Column| {
                Ok::<_, std::convert::Infallible>(column.is_visible())
            });
        }
        let ColumnKeys {
            visible: column_keys_visible,
            mut hidden,
            masked,
        } = keys;
        hidden.retain(|key| !column_keys_visible.contains(key));
        // A key of a hidden column, or a dotted path under one, unless a visible column uses it.
        let usable = |key: &str| {
            !(covered(&hidden, key) && !column_keys_visible.contains(key)) && !covered(&masked, key)
        };
        let mut filters: Vec<&Filter> = Vec::new();
        for filter in self.filters.iter().flatten() {
            if filter.is_visible()
                && usable(&filter.name)
                && filter.problem().is_none()
                && !filters.iter().any(|seen| seen.name == filter.name)
            {
                filters.push(filter);
            }
        }
        let sort_allowed = self
            .sort
            .iter()
            .flat_map(|sort| &sort.allowed)
            .map(String::as_str)
            .filter(|key| usable(key) && crate::common::is_path(key))
            .collect::<Vec<_>>();
        let sort_default = self
            .sort
            .as_ref()
            .and_then(|sort| sort.default.as_deref())
            .filter(|default| {
                sort_usable(
                    default,
                    &sort_allowed,
                    &hidden,
                    &masked,
                    &column_keys_visible,
                )
            });
        let enabled = self.search.as_ref().filter(|search| search.enabled);
        let search = enabled.map(|search| {
            search
                .allowlist
                .iter()
                .flatten()
                .map(String::as_str)
                .filter(|key| usable(key) && crate::common::is_path(key))
                .collect()
        });
        QueryScope {
            columns,
            column_keys: column_keys_visible,
            hidden,
            masked,
            filters,
            sort_allowed,
            sort_default,
            search,
            strict_toggle: enabled.is_some_and(|search| search.strict_toggle == Some(true)),
            includes: self
                .includes
                .iter()
                .flatten()
                .filter(|include| include.is_visible() && crate::common::is_name(&include.name))
                .map(|include| include.name.as_str())
                .collect(),
        }
    }
}

impl Table {
    /// The command `POST {endpoint}/buttons/{key}` runs (D39) for a body with a `rowKey`
    /// (`with_row_key`) or without one, among the `action` commands sent
    /// to the actor (an entry gated with `.can(..)` that is not granted, or not resolved, is
    /// not there):
    ///
    /// 1. with a `rowKey`: the row `action` of `key`; otherwise the global one (the `rowKey` is
    ///    ignored); otherwise [`ButtonRefusal::NotFound`](crate::ButtonRefusal::NotFound);
    /// 2. without one: the global `action` of `key`; otherwise
    ///    [`ButtonRefusal::RowKeyMissing`](crate::ButtonRefusal::RowKeyMissing) when a row `action` of `key` exists; otherwise
    ///    [`ButtonRefusal::NotFound`](crate::ButtonRefusal::NotFound).
    ///
    /// Bulk commands (`actions/{key}`) are never run here.
    ///
    /// ```
    /// use xitekit_core::{ButtonCall, ButtonRefusal, Column, Command, CommandKind, CommandScope, Table};
    ///
    /// let table = Table::new("items")
    ///     .column(Column::text("name"))
    ///     .command(Command::row_action("archive", "Archive").icon("i-lucide-archive"))
    ///     .command(Command::new("archive", CommandScope::Global, CommandKind::Action).icon("i-lucide-archive"));
    /// assert!(matches!(table.button_call("archive", true), Ok(ButtonCall::Row(..))));
    /// assert!(matches!(table.button_call("archive", false), Ok(ButtonCall::Global(..))));
    /// assert_eq!(table.button_call("nope", false), Err(ButtonRefusal::NotFound));
    /// ```
    ///
    /// # Errors
    ///
    /// [`ButtonRefusal`](crate::ButtonRefusal) when no command of `key` runs for this body.
    pub fn button_call<'t>(
        &'t self,
        key: &str,
        with_row_key: bool,
    ) -> Result<crate::ButtonCall<'t>, crate::ButtonRefusal> {
        use crate::{ButtonCall, ButtonRefusal, CommandKind};

        let find = |commands: Option<&'t Vec<Command>>| {
            commands.into_iter().flatten().find(|command| {
                command.key == key && command.kind == CommandKind::Action && command.is_visible()
            })
        };
        let buttons = self.buttons.as_ref();
        let row = find(buttons.and_then(|buttons| buttons.row.as_ref()));
        let global = find(buttons.and_then(|buttons| buttons.global.as_ref()));
        match (row, global, with_row_key) {
            (Some(command), _, true) => Ok(ButtonCall::Row(command)),
            (_, Some(command), _) => Ok(ButtonCall::Global(command)),
            (Some(_), None, false) => Err(ButtonRefusal::RowKeyMissing),
            (None, None, _) => Err(ButtonRefusal::NotFound),
        }
    }
}

/// D96: what a row-specific confirmation may name ([`Table::row_confirm`]): the row's key and
/// the display text of its cells in columns sent to the actor that are not masked. What it hands
/// out is recorded and checked again when the row is sent.
#[derive(Debug)]
pub struct RowNames<'a> {
    key: &'a Key,
    cells: BTreeMap<&'a str, &'a crate::table_data::Cell>,
    read: std::cell::RefCell<crate::table_data::ConfirmSources>,
}

impl RowNames<'_> {
    /// The row's key.
    #[must_use]
    pub fn key(&self) -> &Key {
        self.read.borrow_mut().key = Some(self.key.clone());
        self.key
    }

    /// The display text of the cell in `column`: its `text`, else its `formatted` string, else
    /// its string or integer value; `None` for a column not sent to the actor, a masked one, or
    /// a cell without a non-blank plain value.
    #[must_use]
    pub fn text(&self, column: &str) -> Option<String> {
        let text = cell_text(self.cells.get(column)?)?;
        self.read
            .borrow_mut()
            .cells
            .push((column.to_owned(), text.clone()));
        Some(text)
    }
}

/// The display text of `cell` a row confirm may use ([`RowNames::text`]).
fn cell_text(cell: &crate::table_data::Cell) -> Option<String> {
    use crate::table_data::{CellValue, Scalar};
    let text = match (
        cell.text.as_ref().or(cell.formatted.as_ref()),
        cell.v.as_ref(),
    ) {
        (Some(text), _) => text.clone(),
        (None, Some(CellValue::Scalar(Scalar::String(text)))) => text.clone(),
        (None, Some(CellValue::Scalar(Scalar::Int(int)))) => int.get().to_string(),
        _ => return None,
    };
    Some(text).filter(|text| !text.trim().is_empty())
}

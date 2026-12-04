//! Table schema (`table.schema.json`).
//!
//! Filters and the `relation`, `media`, `stack` and `component` columns are deferred.

use serde::{Deserialize, Serialize};

use crate::access::{Permissions, visible};
use crate::column::Column;
use crate::command::{Command, CommandScope};
use crate::common::{Breadcrumb, Can, FormRef, SchemaVersion};
use crate::search::SearchSpec;
use crate::serde_util::wire_enum;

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

/// Pagination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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
    /// Create form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub create_form: Option<FormRef>,
    /// Edit form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit_form: Option<FormRef>,
    /// Columns (at least one).
    #[serde(serialize_with = "visible")]
    pub columns: Vec<Column>,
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
    /// Breadcrumbs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breadcrumbs: Option<Vec<Breadcrumb>>,
    /// i18n namespace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub i18n: Option<String>,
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
            create_form: None,
            edit_form: None,
            columns: Vec::new(),
            search: None,
            sort: None,
            pagination: None,
            buttons: None,
            actions: None,
            selectable: None,
            sortable_rows: None,
            breadcrumbs: None,
            i18n: None,
        }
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
        allowed: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.sort = Some(TableSort {
            default: Some(default.into()),
            allowed: allowed.into_iter().map(Into::into).collect(),
        });
        self
    }

    /// Rows per page.
    #[must_use]
    pub fn per_page(mut self, per_page: u32) -> Self {
        self.pagination = Some(Pagination {
            per_page,
            per_page_options: None,
            mode: None,
        });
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
        let buttons = self
            .buttons
            .iter_mut()
            .flat_map(|b| b.global.iter_mut().chain(b.row.iter_mut()));
        for command in buttons.chain(self.actions.iter_mut()).flatten() {
            command.authorize(permissions);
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

//! The declared elements of a page, for a development server's `describe-page` (D248 item 4).
//!
//! [`describe`] walks a page's builders after `authorize`: every column, field, filter, command,
//! widget, block, export and views store it declares, the first ability its declaration checks
//! and whether this actor receives it. An element the actor does not receive carries no flags,
//! and no element carries a label, option or value.

use serde::Serialize;

use crate::access::{Gate, Gated};
use crate::column::Column;
use crate::command::Command;
use crate::dashboard::{TableSource, Widget, WidgetKind};
use crate::detail::{Detail, DetailItem};
use crate::detail_block::DetailBlock;
use crate::field::{Field, InputType};
use crate::form::Form;
use crate::page::PageSchema;
use crate::secret::looks_secret;
use crate::table::Table;

/// What an element is (`dev-mcp.schema.json#/$defs/pageDescription`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum ElementKind {
    /// A form field or a nested child.
    Field,
    /// A table column or a stack child.
    Column,
    /// A table filter.
    Filter,
    /// A page, row or bulk command.
    Command,
    /// A dashboard or detail widget.
    Widget,
    /// A detail section or a detail item.
    Section,
    /// A detail block other than a widget.
    Block,
    /// A page tab.
    Tab,
    /// A table export.
    Export,
    /// A table's saved views.
    Views,
}

/// A flag of a received element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum ElementFlag {
    /// A password input, or a name that looks like a secret.
    Secret,
    /// Sent masked.
    Masked,
    /// Masked for actors without the unmask permission.
    Sensitive,
    /// Can be revealed one value at a time.
    Revealable,
    /// Read-only.
    Readonly,
    /// Sent with `visible: false`.
    Hidden,
    /// Required.
    Required,
}

/// One declared element.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct Element {
    /// What it is.
    pub kind: ElementKind,
    /// Where it is declared: `columns.price`, `buttons.row.publish`.
    pub path: String,
    /// Its name, key or id.
    pub name: String,
    /// The first ability its declaration checks.
    pub ability: Option<String>,
    /// Whether the actor receives it.
    pub seen: bool,
    /// Its flags, only when the actor receives it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flags: Option<Vec<ElementFlag>>,
}

/// Every element `schema` declares, in declaration order.
#[must_use]
pub fn describe(schema: &PageSchema) -> Vec<Element> {
    let mut out = Elements {
        list: Vec::new(),
        under_unseen: false,
    };
    match schema {
        PageSchema::Table(table) => out.table("", table),
        PageSchema::Form(form) => out.form(form),
        PageSchema::Dashboard(dashboard) => {
            out.widgets("widgets", &dashboard.widgets);
            out.commands("buttons", &dashboard.buttons);
        }
        PageSchema::Detail(detail) => out.detail(detail),
    }
    out.list
}

struct Elements {
    list: Vec<Element>,
    /// Set while walking the contents of an element the actor does not receive.
    under_unseen: bool,
}

impl Elements {
    fn push(
        &mut self,
        kind: ElementKind,
        path: String,
        name: &str,
        gate: &Gate,
        flags: Vec<ElementFlag>,
    ) {
        let seen = !self.under_unseen && gate.is_visible();
        self.list.push(Element {
            kind,
            path,
            name: name.to_owned(),
            ability: gate.ability().map(str::to_owned),
            seen,
            flags: seen.then_some(flags),
        });
    }

    fn table(&mut self, prefix: &str, table: &Table) {
        self.columns(&format!("{prefix}columns"), &table.columns, true);
        for filter in table.filters.iter().flatten() {
            let path = format!("{prefix}filters.{}", filter.name);
            self.push(
                ElementKind::Filter,
                path,
                &filter.name,
                filter.gate(),
                Vec::new(),
            );
        }
        if let Some(buttons) = &table.buttons {
            self.commands(
                &format!("{prefix}buttons.global"),
                buttons.global.iter().flatten(),
            );
            self.commands(
                &format!("{prefix}buttons.row"),
                buttons.row.iter().flatten(),
            );
        }
        self.commands(&format!("{prefix}actions"), table.actions.iter().flatten());
        if let Some(export) = &table.export {
            self.push(
                ElementKind::Export,
                format!("{prefix}export"),
                "export",
                export.gate(),
                Vec::new(),
            );
        }
        if table.views.is_some() {
            self.push(
                ElementKind::Views,
                format!("{prefix}views"),
                "views",
                &Gate::default(),
                Vec::new(),
            );
        }
    }

    fn columns(&mut self, prefix: &str, columns: &[Column], parent_seen: bool) {
        for column in columns {
            let path = format!("{prefix}.{}", column.name);
            let seen = parent_seen && column.gate().is_visible();
            let mut flags = Vec::new();
            if looks_secret(&column.name) && !column.not_secret {
                flags.push(ElementFlag::Secret);
            }
            if column.masked == Some(true) {
                flags.push(ElementFlag::Masked);
            }
            if column.sensitive {
                flags.push(ElementFlag::Sensitive);
            }
            if column.revealable == Some(true) {
                flags.push(ElementFlag::Revealable);
            }
            self.push_seen(
                ElementKind::Column,
                path.clone(),
                &column.name,
                column.gate(),
                seen,
                flags,
            );
            if let Some(children) = &column.columns {
                self.columns(&format!("{path}.columns"), children, seen);
            }
        }
    }

    fn form(&mut self, form: &Form) {
        self.fields("fields", &form.fields, true);
    }

    fn fields(&mut self, prefix: &str, fields: &[Field], parent_seen: bool) {
        for field in fields {
            let path = format!("{prefix}.{}", field.name);
            let seen = parent_seen && field.gate().is_visible();
            let mut flags = Vec::new();
            if field.input_type == Some(InputType::Password)
                || (looks_secret(&field.name) && !field.not_secret)
            {
                flags.push(ElementFlag::Secret);
            }
            if field.masked == Some(true) {
                flags.push(ElementFlag::Masked);
            }
            if field.sensitive == Some(true) {
                flags.push(ElementFlag::Sensitive);
            }
            if field.revealable == Some(true) {
                flags.push(ElementFlag::Revealable);
            }
            if field.readonly == Some(true) {
                flags.push(ElementFlag::Readonly);
            }
            if field.visible == Some(false) {
                flags.push(ElementFlag::Hidden);
            }
            if field.required == Some(true) {
                flags.push(ElementFlag::Required);
            }
            self.push_seen(
                ElementKind::Field,
                path.clone(),
                &field.name,
                field.gate(),
                seen,
                flags,
            );
            if let Some(children) = &field.fields {
                self.fields(&format!("{path}.fields"), children, seen);
            }
        }
    }

    fn push_seen(
        &mut self,
        kind: ElementKind,
        path: String,
        name: &str,
        gate: &Gate,
        seen: bool,
        flags: Vec<ElementFlag>,
    ) {
        let seen = seen && !self.under_unseen;
        self.list.push(Element {
            kind,
            path,
            name: name.to_owned(),
            ability: gate.ability().map(str::to_owned),
            seen,
            flags: seen.then_some(flags),
        });
    }

    fn commands<'a>(&mut self, prefix: &str, commands: impl IntoIterator<Item = &'a Command>) {
        for command in commands {
            let path = format!("{prefix}.{}", command.key);
            self.push(
                ElementKind::Command,
                path,
                &command.key,
                command.gate(),
                Vec::new(),
            );
        }
    }

    fn widgets(&mut self, prefix: &str, widgets: &[Widget]) {
        for widget in widgets {
            self.widget(prefix, widget);
        }
    }

    fn widget(&mut self, prefix: &str, widget: &Widget) {
        let path = format!("{prefix}.{}", widget.id);
        self.push(
            ElementKind::Widget,
            path.clone(),
            &widget.id,
            widget.gate(),
            Vec::new(),
        );
        if let WidgetKind::Table {
            source: TableSource::Embedded { table, .. },
            ..
        } = &widget.kind
        {
            let outer = self.under_unseen;
            self.under_unseen = outer || !widget.gate().is_visible();
            self.table(&format!("{path}."), table);
            self.under_unseen = outer;
        }
    }

    fn detail(&mut self, detail: &Detail) {
        self.items("meta", &detail.meta, true);
        for section in &detail.sections {
            let path = format!("sections.{}", section.id);
            self.push(
                ElementKind::Section,
                path.clone(),
                &section.id,
                &Gate::default(),
                Vec::new(),
            );
            self.items(&format!("{path}.items"), &section.items, true);
        }
        for block in detail.blocks.iter().flatten() {
            let path = format!("blocks.{}", block.id());
            match block {
                DetailBlock::Fields(fields) => {
                    let seen = fields.gate().is_visible();
                    self.push_seen(
                        ElementKind::Block,
                        path.clone(),
                        block.id(),
                        fields.gate(),
                        seen,
                        Vec::new(),
                    );
                    self.items(&format!("{path}.items"), &fields.section().items, seen);
                }
                DetailBlock::Widget(widget) => self.widget("blocks", widget),
                DetailBlock::Media(media) => self.push(
                    ElementKind::Block,
                    path,
                    block.id(),
                    media.gate(),
                    Vec::new(),
                ),
                DetailBlock::Activity(activity) => {
                    self.push(
                        ElementKind::Block,
                        path,
                        block.id(),
                        activity.gate(),
                        Vec::new(),
                    );
                }
                DetailBlock::Component(component) => {
                    self.push(
                        ElementKind::Block,
                        path,
                        block.id(),
                        component.gate(),
                        Vec::new(),
                    );
                }
                DetailBlock::Flow(flow) => self.push(
                    ElementKind::Block,
                    path,
                    block.id(),
                    flow.gate(),
                    Vec::new(),
                ),
                DetailBlock::Changes(changes) => self.push(
                    ElementKind::Block,
                    path,
                    block.id(),
                    changes.gate(),
                    Vec::new(),
                ),
            }
        }
        self.commands("buttons", detail.buttons.iter().flatten());
        self.widgets("widgets", detail.widgets.as_deref().unwrap_or_default());
    }

    fn items(&mut self, prefix: &str, items: &[DetailItem], parent_seen: bool) {
        for item in items {
            let path = format!("{prefix}.{}", item.name);
            let seen = parent_seen && item.gate().is_visible();
            let mut flags = Vec::new();
            if item.value.is_masked() {
                flags.push(ElementFlag::Masked);
            }
            self.push_seen(
                ElementKind::Section,
                path,
                &item.name,
                item.gate(),
                seen,
                flags,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dashboard::Dashboard;
    use crate::table_data::{Cell, Row, TableData, TableMeta};

    #[test]
    fn contents_of_an_unseen_widget_are_unseen() {
        let table = Table::new("orders").column(Column::text("number"));
        let data = TableData::new(
            vec![Row::new(1).cell("number", Cell::new("A-1"))],
            TableMeta::paginate(1, 25, 1),
        );
        let none: &[&str] = &[];
        let page = Dashboard::new("home")
            .widget(Widget::table("orders", table, data).can("orders.see"))
            .authorize(none);
        let elements = describe(&PageSchema::Dashboard(page));
        assert!(elements.len() >= 2, "{elements:?}");
        for element in &elements {
            assert!(!element.seen, "{} is reported seen", element.path);
            assert_eq!(element.flags, None);
        }
    }
}

//! Buttons and actions (`command.schema.json`).

use serde::{Deserialize, Serialize};

use crate::access::{Gate, gate_builders, visible};
use crate::common::{Confirm, FormRef, LocalHref, Target};
use crate::field::{Field, HiddenFields};
use crate::serde_util::wire_enum;

wire_enum! {
    /// Where a command appears.
    pub enum CommandScope {
        /// Toolbar.
        Global = "global",
        /// Per row.
        Row = "row",
        /// On the selection.
        Bulk = "bulk",
    }
}

wire_enum! {
    /// What a command does.
    pub enum CommandKind {
        /// Navigates.
        Link = "link",
        /// Opens a form.
        Modal = "modal",
        /// Posts to the server.
        Action = "action",
    }
}

/// A button or bulk action (§2.3).
///
/// The spec has no hidden or disabled flag for commands: gate them with `.can(..)` or
/// `.visible_if(..)` so they are left out. The server re-checks the policy on every call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Command {
    /// Key, one path segment (`^[a-z][a-zA-Z0-9_-]*$`; checked when serialized).
    #[serde(
        serialize_with = "crate::common::ser_command_key",
        deserialize_with = "crate::common::de_command_key"
    )]
    pub key: String,
    /// Scope.
    pub scope: CommandScope,
    /// Kind.
    pub kind: CommandKind,
    /// Title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Icon token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Color token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// CSS classes.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::common::ser_css_class",
        deserialize_with = "crate::common::de_css_class"
    )]
    pub class: Option<String>,
    /// `link`: fixed URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<LocalHref>,
    /// `link`: target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    /// `modal`: form to open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modal: Option<FormRef>,
    /// Confirmation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<Confirm>,
    /// Bulk parameters. A field gated with `.can(..)` / `.visible_if(..)` is left out like any
    /// other form field, and the fields that are sent do not name it (`dependsOn`, rule
    /// parameters); an unresolved `.can(..)` fails serialization.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "some_visible"
    )]
    pub fields: Option<Vec<Field>>,
    /// Width of the parameter form, 1 to 12 grid columns (checked when serialized and read).
    #[serde(default, skip_serializing_if = "Option::is_none", with = "grid_size")]
    pub size: Option<u8>,
    /// Runs only in the background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_only: Option<bool>,
    /// Progress is pushed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub realtime: Option<bool>,

    #[serde(skip)]
    gate: Gate,
}

gate_builders!(Command);

impl Command {
    /// A command.
    pub fn new(key: impl Into<String>, scope: CommandScope, kind: CommandKind) -> Self {
        Self {
            key: key.into(),
            scope,
            kind,
            title: None,
            icon: None,
            description: None,
            color: None,
            class: None,
            href: None,
            target: None,
            modal: None,
            confirm: None,
            fields: None,
            size: None,
            background_only: None,
            realtime: None,
            gate: Gate::default(),
        }
    }

    /// Toolbar link.
    pub fn link(
        key: impl Into<String>,
        title: impl Into<String>,
        href: impl Into<LocalHref>,
    ) -> Self {
        let mut command = Self::new(key, CommandScope::Global, CommandKind::Link).title(title);
        command.href = Some(href.into());
        command
    }

    /// Row command that posts to `{endpoint}/buttons/{key}`.
    pub fn row_action(key: impl Into<String>, title: impl Into<String>) -> Self {
        Self::new(key, CommandScope::Row, CommandKind::Action).title(title)
    }

    /// Row command that navigates to each row's own target, set with
    /// [`Row::link`](crate::Row::link).
    pub fn row_link(key: impl Into<String>, title: impl Into<String>) -> Self {
        Self::new(key, CommandScope::Row, CommandKind::Link).title(title)
    }

    /// Row command that opens a form.
    pub fn row_modal(key: impl Into<String>, title: impl Into<String>, form: FormRef) -> Self {
        let mut command = Self::new(key, CommandScope::Row, CommandKind::Modal).title(title);
        command.modal = Some(form);
        command
    }

    /// Title.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Icon token.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Confirmation.
    #[must_use]
    pub fn confirm(mut self, confirm: impl Into<Confirm>) -> Self {
        self.confirm = Some(confirm.into());
        self
    }

    /// Bulk parameters (fields of the parameter form).
    #[must_use]
    pub fn fields(mut self, fields: impl IntoIterator<Item = Field>) -> Self {
        self.fields = Some(fields.into_iter().collect());
        self
    }

    /// Resolve the `.can(..)` permissions of the command and of its fields.
    #[must_use]
    pub fn authorize<P: crate::Permissions + ?Sized>(mut self, permissions: &P) -> Self {
        self.authorize_in_place(permissions);
        self
    }

    pub(crate) fn authorize_in_place<P: crate::Permissions + ?Sized>(&mut self, permissions: &P) {
        self.gate.authorize(permissions);
        for field in self.fields.iter_mut().flatten() {
            field.authorize(permissions);
        }
    }
}

#[allow(clippy::ref_option)]
fn some_visible<S: serde::Serializer>(
    fields: &Option<Vec<Field>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let fields = fields.as_deref().unwrap_or_default();
    let hidden = HiddenFields::of(fields);
    let fields: Vec<Field> = fields.iter().map(|field| hidden.strip(field)).collect();
    visible(&fields, serializer)
}

/// Answer of a row or global command call (`command.schema.json#/$defs/buttonResponse`):
/// where to go next (a same-origin [`LocalHref`]) and toasts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct CommandResponse {
    /// Same-origin target to visit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect: Option<LocalHref>,
    /// Toasts to show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify: Option<Vec<crate::Toast>>,
}

impl CommandResponse {
    /// An empty answer.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Visit `href` next.
    #[must_use]
    pub fn redirect(mut self, href: impl Into<LocalHref>) -> Self {
        self.redirect = Some(href.into());
        self
    }

    /// Add a toast.
    #[must_use]
    pub fn toast(mut self, toast: crate::Toast) -> Self {
        self.notify.get_or_insert_with(Vec::new).push(toast);
        self
    }
}

crate::serde_util::checked_with! {
    /// `common.schema.json#/$defs/size`: 1 to 12 grid columns.
    mod grid_size: Option<u8> = |size| {
        size.filter(|size| !(1..=12).contains(size))
            .map(|size| format!("size {size} is not 1 to 12 grid columns"))
    };
}

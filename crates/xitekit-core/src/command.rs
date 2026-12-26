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
// `remote = "Self"`: the derives become inherent functions wrapped by the checked impls below.
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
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
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "crate::common::plain_form_ref"
    )]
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
    /// Read from a payload (conformance rebuilds): exempt from the icon rule (D251 item 1).
    #[serde(skip)]
    from_wire: FromWire,
}

/// Where a command came from; never part of equality.
#[derive(Debug, Clone, Copy, Default)]
struct FromWire(bool);

impl PartialEq for FromWire {
    fn eq(&self, _: &Self) -> bool {
        true
    }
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
            from_wire: FromWire(false),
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

    /// Global command that opens a form: a toolbar or detail page button. On a detail page the
    /// client sends the page's `model.key` with the load (D59 item 2), so the form opens that
    /// record for edit; a create form under the page's record takes [`FormRef::keyless`] with
    /// the owner in its `endpoint` instead (D95).
    pub fn global_modal(key: impl Into<String>, title: impl Into<String>, form: FormRef) -> Self {
        let mut command = Self::new(key, CommandScope::Global, CommandKind::Modal).title(title);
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

    /// The icon exactly as a spec payload or a case `input.json` gives it, for conformance
    /// adapters that rebuild a command from one: without an icon the command is exempt from
    /// the icon rule, as read payloads are (D251 item 1). Applications use [`Command::icon`].
    #[doc(hidden)]
    #[must_use]
    pub fn icon_from_payload(mut self, icon: Option<&str>) -> Self {
        self.icon = icon.map(str::to_owned);
        self.from_wire = FromWire(icon.is_none());
        self
    }

    /// Confirmation. Without one, an `action` that runs without a form is confirmed with the
    /// renderer's default dialog (D87); send an explicit message on destructive actions.
    #[must_use]
    pub fn confirm(mut self, confirm: impl Into<Confirm>) -> Self {
        self.confirm = Some(confirm.into());
        self
    }

    /// `confirm: false` (D87): run this action in one click. Only for harmless, easily
    /// undone actions (star, mark read, refresh). Send it only to renderers on spec
    /// 0.6.0-alpha.11 or later: an older renderer drops a command carrying it (D43).
    #[must_use]
    pub fn no_confirm(mut self) -> Self {
        self.confirm = Some(Confirm::Off(crate::common::NoConfirm));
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
    // D121, D122: no group or repeater among bulk parameters.
    if fields.iter().any(crate::Field::is_nested) {
        return Err(serde::ser::Error::custom(
            "a command's parameter `fields` have no group or repeater (D121, D122)",
        ));
    }
    // D69 item 12: bulk parameters have no upload endpoint.
    if fields.iter().any(|field| {
        matches!(
            field.field_type,
            crate::FieldType::File | crate::FieldType::MediaGallery
        )
    }) {
        return Err(serde::ser::Error::custom(
            "a command's parameter `fields` have no upload field (D69)",
        ));
    }
    let hidden = HiddenFields::of(fields);
    if let Some(problem) =
        crate::secret::secret_dependency(fields, |name| hidden.sends(name), |_| false)
    {
        return Err(serde::ser::Error::custom(format!(
            "a command's parameter {problem}"
        )));
    }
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

/// The body of a call to a row `action` command, `POST {endpoint}/buttons/{key}`
/// (`command.schema.json#/$defs/buttonRequest`, title `RowCommandRequest`, D39): the row's key
/// and, from an Inertia visit of a page table, the page URL the `303` lands on (D40).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct CommandRequest {
    /// Key of the row.
    pub row_key: crate::common::Key,
    /// The table page URL the client is on, query included (D40).
    #[serde(default, rename = "return", skip_serializing_if = "Option::is_none")]
    pub return_to: Option<LocalHref>,
}

impl CommandRequest {
    /// A call for row `row_key`.
    pub fn new(row_key: impl Into<crate::common::Key>) -> Self {
        Self {
            row_key: row_key.into(),
            return_to: None,
        }
    }
}

/// The body of a call to a global `action` command, `POST {endpoint}/buttons/{key}` without
/// `rowKey` (`command.schema.json#/$defs/globalButtonRequest`, D39).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct GlobalCommandRequest {
    /// The table page URL the client is on, query included (D40).
    #[serde(default, rename = "return", skip_serializing_if = "Option::is_none")]
    pub return_to: Option<LocalHref>,
}

/// The command a call to `POST {endpoint}/buttons/{key}` runs (D39), resolved by
/// [`Table::button_call`](crate::Table::button_call).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ButtonCall<'t> {
    /// The row `action` command of the key, for the row the body names. Load the row through
    /// the actor scope (404 outside it) and check the command's ability for it (403).
    Row(&'t Command),
    /// The global `action` command of the key (any `rowKey` was ignored). Check its ability
    /// (403); the table scope applies to everything it touches.
    Global(&'t Command),
}

impl ButtonCall<'_> {
    /// The command that runs.
    #[must_use]
    pub fn command(&self) -> &Command {
        match self {
            Self::Row(command) | Self::Global(command) => command,
        }
    }
}

/// Why `POST {endpoint}/buttons/{key}` resolves to no command (D39).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ButtonRefusal {
    /// No row or global `action` command of this key is sent to the actor: `404`.
    NotFound,
    /// No `rowKey`, and the key has only a row command: `422` with the key `rowKey`.
    RowKeyMissing,
}

/// Where the `303` of an Inertia visit of a row or global action lands (D40): `return` when it
/// is a `localHref` whose path is the table page's path (query and fragment kept), else the
/// table page's path without a query. Never the `Referer`.
///
/// ```
/// use xitekit_core::{LocalHref, landing};
///
/// let page = LocalHref::parse("/admin/items").unwrap();
/// assert_eq!(landing(&page, Some("/admin/items?page=2")).as_str(), "/admin/items?page=2");
/// for ignored in [None, Some("/admin/other?page=2"), Some("https://evil.test/admin/items"), Some("//evil.test/x")] {
///     assert_eq!(landing(&page, ignored).as_str(), "/admin/items");
/// }
/// ```
#[must_use]
pub fn landing(page: &LocalHref, return_to: Option<&str>) -> LocalHref {
    fn path(href: &str) -> &str {
        &href[..href.find(['?', '#']).unwrap_or(href.len())]
    }
    let page_path = path(page.as_str());
    return_to
        .and_then(|href| LocalHref::parse(href).ok())
        .filter(|href| path(href.as_str()) == page_path)
        .unwrap_or_else(|| LocalHref::parse(page_path).unwrap_or_else(|_| page.clone()))
}

impl Command {
    /// Why this command breaks the contract, if it does, when written and when read: a
    /// `keyless` ref anywhere but the `modal` ref of a global `modal` command (D95: one
    /// table-level ref cannot name a per-row owner); parameter `fields` with a secret
    /// `dependsOn` source or a `current_password` input without its `autocomplete` token
    /// (D112 items 1 and 4); a built command without an icon (D251 item 1; a command read
    /// from a payload is exempt, also after later changes).
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let key = self.key.escape_debug();
        if !self.from_wire.0 && self.icon.as_deref().is_none_or(str::is_empty) {
            return Some(format!(
                "command `{key}`: every command needs an icon, set it with `.icon(..)` (D251)"
            ));
        }
        let placed = self.scope == CommandScope::Global && self.kind == CommandKind::Modal;
        if !placed && self.modal.as_ref().is_some_and(FormRef::is_keyless) {
            return Some(format!(
                "command `{key}`: `keyless` is only for the modal ref of a global command (D95)"
            ));
        }
        let fields = self.fields.as_deref().unwrap_or_default();
        if fields.iter().any(crate::Field::is_nested) {
            return Some(format!(
                "command `{key}`: parameter `fields` have no group or repeater (D121, D122)"
            ));
        }
        let hidden = HiddenFields::of(fields);
        crate::field::current_password_problem(fields)
            .or_else(|| {
                crate::secret::secret_dependency(fields, |name| hidden.sends(name), |_| false)
            })
            .map(|problem| format!("command `{key}`: parameter {problem}"))
    }
}

impl Serialize for Command {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        Command::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Command {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut command = Command::deserialize(deserializer)?;
        command.from_wire = FromWire(true);
        match command.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(command),
        }
    }
}

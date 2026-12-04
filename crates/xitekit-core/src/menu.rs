//! `xk.menu` (`menu.schema.json`).

use serde::{Deserialize, Serialize, Serializer};

use crate::access::{Gate, Gated, Permissions, UnresolvedPermission, gate_builders};
use crate::common::{Badge, Href};
use crate::serde_util::{present, wire_enum};

wire_enum! {
    /// HTTP method of a menu item.
    pub enum MenuMethod {
        /// GET.
        Get = "get",
        /// POST (e.g. logout).
        Post = "post",
    }
}

/// A link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct MenuItem {
    /// Identifier ([`is_identifier`](crate::is_identifier); checked when serialized and read).
    #[serde(
        serialize_with = "crate::common::ser_identifier",
        deserialize_with = "crate::common::de_identifier"
    )]
    pub id: String,
    /// Title.
    pub title: String,
    /// Icon token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// URL.
    pub href: Href,
    /// External link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external: Option<bool>,
    /// Method.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<MenuMethod>,
    /// Target; `Some(None)` is `null`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub target: Option<Option<crate::Target>>,
    /// Badge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<Badge>,
    /// Current page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    /// Children.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "some_visible"
    )]
    pub children: Option<Vec<MenuEntry>>,

    #[serde(skip)]
    gate: Gate,
}

gate_builders!(MenuItem);

impl MenuItem {
    /// An item.
    pub fn new(id: impl Into<String>, title: impl Into<String>, href: impl Into<Href>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon: None,
            href: href.into(),
            external: None,
            method: None,
            target: None,
            badge: None,
            active: None,
            children: None,
            gate: Gate::default(),
        }
    }

    /// Icon token.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Mark active.
    #[must_use]
    pub fn active(mut self, active: bool) -> Self {
        self.active = Some(active);
        self
    }

    /// Method.
    #[must_use]
    pub fn method(mut self, method: MenuMethod) -> Self {
        self.method = Some(method);
        self
    }

    /// Badge.
    #[must_use]
    pub fn badge(mut self, badge: Badge) -> Self {
        self.badge = Some(badge);
        self
    }
}

/// A group of entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct MenuGroup {
    /// Identifier ([`is_identifier`](crate::is_identifier); checked when serialized and read).
    #[serde(
        serialize_with = "crate::common::ser_identifier",
        deserialize_with = "crate::common::de_identifier"
    )]
    pub id: String,
    /// Title.
    pub title: String,
    /// Icon token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Badge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<Badge>,
    /// Contains the current page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    /// Collapsed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapsed: Option<bool>,
    /// Entries.
    #[serde(serialize_with = "visible_entries")]
    pub children: Vec<MenuEntry>,

    #[serde(skip)]
    gate: Gate,
}

gate_builders!(MenuGroup);

impl MenuGroup {
    /// A group.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon: None,
            badge: None,
            active: None,
            collapsed: None,
            children: Vec::new(),
            gate: Gate::default(),
        }
    }

    /// Icon token.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Add an entry.
    #[must_use]
    pub fn entry(mut self, entry: impl Into<MenuEntry>) -> Self {
        self.children.push(entry.into());
        self
    }
}

/// A divider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct MenuDivider {
    /// Identifier ([`is_identifier`](crate::is_identifier); checked when serialized and read).
    #[serde(
        serialize_with = "crate::common::ser_identifier",
        deserialize_with = "crate::common::de_identifier"
    )]
    pub id: String,
    #[serde(skip)]
    gate: Gate,
}

gate_builders!(MenuDivider);

impl MenuDivider {
    /// A divider.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            gate: Gate::default(),
        }
    }
}

/// A menu entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum MenuEntry {
    /// Link.
    Item(MenuItem),
    /// Group.
    Group(MenuGroup),
    /// Divider.
    Divider(MenuDivider),
}

impl From<MenuItem> for MenuEntry {
    fn from(value: MenuItem) -> Self {
        Self::Item(value)
    }
}

impl From<MenuGroup> for MenuEntry {
    fn from(value: MenuGroup) -> Self {
        Self::Group(value)
    }
}

impl From<MenuDivider> for MenuEntry {
    fn from(value: MenuDivider) -> Self {
        Self::Divider(value)
    }
}

impl MenuEntry {
    fn authorize<P: Permissions + ?Sized>(&mut self, permissions: &P) {
        let (gate, children) = match self {
            Self::Item(item) => (&mut item.gate, item.children.as_mut()),
            Self::Group(group) => (&mut group.gate, Some(&mut group.children)),
            Self::Divider(divider) => (&mut divider.gate, None),
        };
        gate.authorize(permissions);
        let Some(children) = children else { return };
        for child in children.iter_mut() {
            child.authorize(permissions);
        }
        // A group without a visible entry (hidden ones, or none at all) is hidden too.
        if let Self::Group(group) = self
            && !group
                .children
                .iter()
                .any(|child| child.gate().is_visible() && !matches!(child, Self::Divider(_)))
        {
            group.gate.visible_if(false);
        }
    }
}

impl MenuEntry {
    /// Whether the entry is sent: its gate passes and, for a group, at least one entry other
    /// than a divider is sent, with or without `authorize` (an unresolved permission fails).
    fn is_sent(&self) -> Result<bool, UnresolvedPermission> {
        if !self.gate().check()? {
            return Ok(false);
        }
        let Self::Group(group) = self else {
            return Ok(true);
        };
        for child in &group.children {
            if !matches!(child, Self::Divider(_)) && child.is_sent()? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// `serialize_with` for lists of menu entries: entries that are not sent
/// ([`MenuEntry::is_sent`]) are left out, so a group whose entries are all hidden is absent,
/// title included, and an unresolved permission fails the serialization.
fn visible_entries<S: Serializer>(entries: &[MenuEntry], serializer: S) -> Result<S::Ok, S::Error> {
    use serde::ser::{Error as _, SerializeSeq as _};

    let mut kept = Vec::with_capacity(entries.len());
    for entry in entries {
        if entry.is_sent().map_err(S::Error::custom)? {
            kept.push(entry);
        }
    }
    let mut seq = serializer.serialize_seq(Some(kept.len()))?;
    for entry in kept {
        seq.serialize_element(entry)?;
    }
    seq.end()
}

impl Gated for MenuEntry {
    fn gate(&self) -> &Gate {
        match self {
            Self::Item(item) => &item.gate,
            Self::Group(group) => &group.gate,
            Self::Divider(divider) => &divider.gate,
        }
    }
}

#[allow(clippy::ref_option)]
fn some_visible<S: Serializer>(
    items: &Option<Vec<MenuEntry>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    visible_entries(items.as_deref().unwrap_or_default(), serializer)
}

/// The menu tree `xk.menu`. Entries the actor may not see are absent (§8.4).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Menu(#[serde(serialize_with = "visible_entries")] pub Vec<MenuEntry>);

impl Menu {
    /// An empty menu.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add an entry.
    #[must_use]
    pub fn entry(mut self, entry: impl Into<MenuEntry>) -> Self {
        self.0.push(entry.into());
        self
    }

    /// Add an item.
    #[must_use]
    pub fn item(self, item: MenuItem) -> Self {
        self.entry(item)
    }

    /// Add a group.
    #[must_use]
    pub fn group(self, group: MenuGroup) -> Self {
        self.entry(group)
    }

    /// Mark the item whose `href` equals `path` (and its groups) active.
    #[must_use]
    pub fn activate(mut self, path: &str) -> Self {
        fn walk(entries: &mut [MenuEntry], path: &str) -> bool {
            let mut any = false;
            for entry in entries {
                match entry {
                    MenuEntry::Item(item) => {
                        let child = item
                            .children
                            .as_deref_mut()
                            .is_some_and(|children| walk(children, path));
                        let active = item.href.as_str() == path || child;
                        item.active = Some(active);
                        any |= active;
                    }
                    MenuEntry::Group(group) => {
                        let active = walk(&mut group.children, path);
                        group.active = Some(active);
                        any |= active;
                    }
                    MenuEntry::Divider(_) => {}
                }
            }
            any
        }
        walk(&mut self.0, path);
        self
    }

    /// Resolve `.can(..)` permissions in the whole tree. Groups left without visible entries
    /// are hidden (serializing leaves them out too, authorized or not).
    #[must_use]
    pub fn authorize<P: Permissions + ?Sized>(mut self, permissions: &P) -> Self {
        for entry in &mut self.0 {
            entry.authorize(permissions);
        }
        self
    }
}

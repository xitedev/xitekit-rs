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

/// A link. Its `href` is a same-origin [`LocalHref`](crate::LocalHref) unless the item is
/// [`external`](MenuItem::external), and an external item is followed with `get` (D68): checked
/// when serialized and read.
///
/// ```
/// use xitekit_core::{MenuItem, MenuMethod};
///
/// assert!(serde_json::to_value(MenuItem::new("orders", "Orders", "/admin/orders")).is_ok());
/// assert!(serde_json::to_value(MenuItem::new("docs", "Docs", "https://docs.example.com")).is_err());
/// let docs = MenuItem::new("docs", "Docs", "https://docs.example.com").external();
/// assert!(serde_json::to_value(&docs).is_ok());
/// assert!(serde_json::to_value(docs.method(MenuMethod::Post)).is_err());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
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
    /// URL: a same-origin target, or any display link on an external item.
    pub href: Href,
    /// External link (D68: the only kind of item whose `href` may leave the app).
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

    /// Mark the link external: its `href` may leave the app, and it is followed with `get`.
    #[must_use]
    pub fn external(mut self) -> Self {
        self.external = Some(true);
        self
    }

    /// Why this item breaks D68, if it does: an `href` that is not a same-origin target on an
    /// item that is not external, or an external item followed with another method than `get`.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if self.external == Some(true) {
            return matches!(self.method, Some(MenuMethod::Post)).then(|| {
                format!(
                    "menu item `{}`: an external item is followed with `get`",
                    self.id
                )
            });
        }
        crate::check_local_href(self.href.as_str()).err().map(|_| {
            format!(
                "menu item `{}`: `href` `{}` is not a same-origin target; mark the item \
                     `external` to link out",
                self.id,
                self.href.as_str().escape_debug()
            )
        })
    }
}

impl Serialize for MenuItem {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        MenuItem::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for MenuItem {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let item = MenuItem::deserialize(deserializer)?;
        match item.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(item),
        }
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
    pub(crate) fn is_sent(&self) -> Result<bool, UnresolvedPermission> {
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

/// Sets `active` on every item (`hit`, or an active child) and group (an active entry);
/// whether any was active. A hidden item or group (`.visible_if(false)`, or `.can(..)`
/// resolved and not held) is never active and its children are not looked at, so an entry
/// the actor cannot see never makes a visible group active.
fn mark(entries: &mut [MenuEntry], hit: &dyn Fn(&MenuItem) -> bool) -> bool {
    let mut any = false;
    for entry in entries {
        if entry.gate().check().is_ok_and(|sent| !sent) {
            match entry {
                MenuEntry::Item(item) => item.active = Some(false),
                MenuEntry::Group(group) => group.active = Some(false),
                MenuEntry::Divider(_) => {}
            }
            continue;
        }
        match entry {
            MenuEntry::Item(item) => {
                let child = item
                    .children
                    .as_deref_mut()
                    .is_some_and(|children| mark(children, hit));
                let active = hit(item) || child;
                item.active = Some(active);
                any |= active;
            }
            MenuEntry::Group(group) => {
                let active = mark(&mut group.children, hit);
                group.active = Some(active);
                any |= active;
            }
            MenuEntry::Divider(_) => {}
        }
    }
    any
}

/// The app path of an href without query, fragment and trailing slashes (`/` stays `/`);
/// `None` for anything that is not an app path (`https:`, `mailto:`, `//host`, `/\host`).
fn section_of(href: &str) -> Option<&str> {
    let end = href.find(['?', '#']).unwrap_or(href.len());
    let path = &href[..end];
    if !path.starts_with('/') || path.starts_with("//") || path.starts_with("/\\") {
        return None;
    }
    let trimmed = path.trim_end_matches('/');
    Some(if trimmed.is_empty() { "/" } else { trimmed })
}

/// Whether `path` is `section` or below it on a segment boundary; `/` only matches `/`.
fn in_section(path: &str, section: &str) -> bool {
    path == section
        || (section != "/"
            && path
                .strip_prefix(section)
                .is_some_and(|rest| rest.starts_with('/')))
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

    /// Mark the item whose `href` equals `path` (and its groups) active. See
    /// [`activate_prefix`](Self::activate_prefix) for sections (`/admins/12/edit` under
    /// `/admins`).
    #[must_use]
    pub fn activate(mut self, path: &str) -> Self {
        mark(&mut self.0, &|item: &MenuItem| item.href.as_str() == path);
        self
    }

    /// Mark the item whose `href` is the longest path prefix of `path`, on segment boundaries,
    /// active (and its parents and groups): `/admins/12/edit` activates `/admins`, while
    /// `/adminsx` does not; with `/admins` and `/admins/12` both in the menu, `/admins/12`
    /// wins. Query strings and fragments (of `path` and of the hrefs) are ignored, trailing
    /// slashes too; an item `/` matches only `/` itself; links that are not app paths
    /// (`https:`, `mailto:`, `//host`) never match. Items already hidden (`.visible_if(false)`,
    /// or `.can(..)` resolved and not held) are skipped, so call it after `authorize` to skip
    /// every item the actor cannot see. Several items with the same best href are all active.
    ///
    /// ```
    /// use xitekit_core::{Menu, MenuItem};
    ///
    /// let menu = Menu::new()
    ///     .item(MenuItem::new("home", "Home", "/"))
    ///     .item(MenuItem::new("admins", "Admins", "/admins"))
    ///     .item(MenuItem::new("adminsx", "Other", "/adminsx"))
    ///     .activate_prefix("/admins/12/edit?tab=1");
    /// let json = serde_json::to_value(&menu).unwrap();
    /// assert_eq!(json[0]["active"], false);
    /// assert_eq!(json[1]["active"], true);
    /// assert_eq!(json[2]["active"], false);
    /// ```
    #[must_use]
    pub fn activate_prefix(mut self, path: &str) -> Self {
        fn best(entries: &[MenuEntry], path: &str) -> Option<usize> {
            entries
                .iter()
                .filter_map(|entry| match entry {
                    MenuEntry::Item(item) if !item.gate.check().is_ok_and(|sent| !sent) => {
                        let own = section_of(item.href.as_str())
                            .filter(|section| in_section(path, section))
                            .map(str::len);
                        let child = item.children.as_deref().and_then(|c| best(c, path));
                        own.max(child)
                    }
                    MenuEntry::Group(group) if !group.gate.check().is_ok_and(|sent| !sent) => {
                        best(&group.children, path)
                    }
                    _ => None,
                })
                .max()
        }
        let path = section_of(path).unwrap_or_default();
        match best(&self.0, path) {
            Some(length) => mark(&mut self.0, &|item: &MenuItem| {
                !item.gate.check().is_ok_and(|sent| !sent)
                    && section_of(item.href.as_str())
                        .is_some_and(|section| section.len() == length && in_section(path, section))
            }),
            None => mark(&mut self.0, &|_: &MenuItem| false),
        };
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

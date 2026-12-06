//! `xk.layout` and page chrome (`layout.schema.json`).

use serde::{Deserialize, Serialize};

use crate::access::{Gate, Gated, Permissions, UnresolvedPermission, gate_builders};
use crate::common::{Back, Badge, Breadcrumb, ClientAction, Href, LocalHref};
use crate::serde_util::wire_enum;

wire_enum! {
    /// Layout kind.
    pub enum LayoutKind {
        /// Signed-in application layout (sidebar, topbar).
        App = "app",
        /// Public pages that are not auth pages.
        Guest = "guest",
        /// `auth.*` preset pages: a centered card without app navigation (D15).
        Auth = "auth",
    }
}

/// Brand in the layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Brand {
    /// Name.
    pub title: String,
    /// Logo URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<Href>,
    /// Home link, a same-origin [`LocalHref`](crate::LocalHref) (D68).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<crate::LocalHref>,
    /// Application version shown next to the brand (D89): 1 to 32 characters
    /// `[0-9A-Za-z.+_-]`, starting with a letter or digit; only on `app` layouts and only for
    /// actors who may know it (staff), never for guests or self-registered end users. Checked
    /// when serialized and read.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "ser_version",
        deserialize_with = "de_version"
    )]
    pub version: Option<String>,
}

fn without_version(brand: Option<Brand>) -> Option<Brand> {
    brand.map(|brand| Brand {
        version: None,
        ..brand
    })
}

/// `layout.schema.json#/$defs/brand/version` (D89): `^[0-9A-Za-z][0-9A-Za-z.+_-]{0,31}$`.
#[must_use]
pub fn is_brand_version(version: &str) -> bool {
    let bytes = version.as_bytes();
    (1..=32).contains(&bytes.len())
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'_' | b'-'))
}

#[allow(clippy::ref_option)]
fn ser_version<S: serde::Serializer>(
    version: &Option<String>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match version {
        Some(version) if !is_brand_version(version) => Err(serde::ser::Error::custom(format!(
            "`{}` is not a brand version (D89)",
            version.escape_debug()
        ))),
        Some(version) => serializer.serialize_str(version),
        None => serializer.serialize_none(),
    }
}

fn de_version<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    let version = Option::<String>::deserialize(deserializer)?;
    match version {
        Some(version) if !is_brand_version(&version) => Err(serde::de::Error::custom(format!(
            "`{}` is not a brand version (D89)",
            version.escape_debug()
        ))),
        version => Ok(version),
    }
}

/// Topbar item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct TopbarItem {
    /// Identifier ([`is_identifier`](crate::is_identifier); checked when serialized and read).
    #[serde(
        serialize_with = "crate::common::ser_identifier",
        deserialize_with = "crate::common::de_identifier"
    )]
    pub id: String,
    /// Icon token.
    pub icon: String,
    /// Title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Badge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<Badge>,
    /// Action.
    pub action: ClientAction,
}

/// `xk.layout` (§8.5).
///
/// `kind: auth` has no app navigation: `topbar`, `showNotifications` and `collapsibleSidebar`
/// are invalid with it, even as `false` or `[]` (D18), so serializing or deserializing such a
/// layout fails. [`Layout::for_auth`] turns any layout into its auth form.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "LayoutWire")]
#[non_exhaustive]
pub struct Layout {
    /// Kind.
    pub kind: LayoutKind,
    /// Locale switcher.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_locale_switcher: Option<bool>,
    /// Notifications bell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_notifications: Option<bool>,
    /// Theme toggle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_theme_toggle: Option<bool>,
    /// Collapsible sidebar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapsible_sidebar: Option<bool>,
    /// Brand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brand: Option<Brand>,
    /// Topbar items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topbar: Option<Vec<TopbarItem>>,
}

impl Layout {
    /// The `app` layout.
    #[must_use]
    pub fn app() -> Self {
        Self::new(LayoutKind::App)
    }

    /// The `guest` layout.
    #[must_use]
    pub fn guest() -> Self {
        Self::new(LayoutKind::Guest)
    }

    /// The `auth` layout, for `auth.*` preset forms (sign in, forgot and reset password).
    #[must_use]
    pub fn auth() -> Self {
        Self::new(LayoutKind::Auth)
    }

    fn new(kind: LayoutKind) -> Self {
        Self {
            kind,
            show_locale_switcher: None,
            show_notifications: None,
            show_theme_toggle: None,
            collapsible_sidebar: None,
            brand: None,
            topbar: None,
        }
    }

    /// The same layout as `kind: auth`: keeps `brand` (without its version, D89),
    /// `showLocaleSwitcher` and `showThemeToggle`, drops what the auth layout forbids
    /// (`topbar`, `showNotifications`, `collapsibleSidebar`).
    #[must_use]
    pub fn for_auth(self) -> Self {
        Self {
            kind: LayoutKind::Auth,
            show_notifications: None,
            collapsible_sidebar: None,
            topbar: None,
            brand: without_version(self.brand),
            ..self
        }
    }

    /// The same layout with another `kind`; for `auth` see [`for_auth`](Self::for_auth). Any
    /// kind but `app` drops the brand's version (D89).
    #[must_use]
    pub fn with_kind(self, kind: LayoutKind) -> Self {
        match kind {
            LayoutKind::Auth => self.for_auth(),
            LayoutKind::App => Self { kind, ..self },
            kind => Self {
                kind,
                brand: without_version(self.brand),
                ..self
            },
        }
    }

    /// Show the locale switcher.
    #[must_use]
    pub fn show_locale_switcher(mut self, show: bool) -> Self {
        self.show_locale_switcher = Some(show);
        self
    }

    /// Show the theme toggle.
    #[must_use]
    pub fn show_theme_toggle(mut self, show: bool) -> Self {
        self.show_theme_toggle = Some(show);
        self
    }

    /// Show the notifications bell (not with `kind: auth`).
    #[must_use]
    pub fn show_notifications(mut self, show: bool) -> Self {
        self.show_notifications = Some(show);
        self
    }

    /// Add a topbar item (not with `kind: auth`).
    #[must_use]
    pub fn topbar_item(mut self, item: TopbarItem) -> Self {
        self.topbar.get_or_insert_with(Vec::new).push(item);
        self
    }

    /// Brand title and home link.
    #[must_use]
    pub fn brand(mut self, title: impl Into<String>, href: impl Into<crate::LocalHref>) -> Self {
        let version = self.brand.take().and_then(|brand| brand.version);
        self.brand = Some(Brand {
            title: title.into(),
            logo: None,
            href: Some(href.into()),
            version,
        });
        self
    }

    /// The application version next to the brand (D89). Only an `app` layout carries it:
    /// serializing a `guest` or `auth` layout with a version fails. Send it only to actors who
    /// may know it (staff of the deployment); call it after [`brand`](Self::brand).
    ///
    /// # Panics
    ///
    /// When the layout has no brand yet.
    #[must_use]
    pub fn brand_version(mut self, version: impl Into<String>) -> Self {
        let brand = self
            .brand
            .as_mut()
            .expect("Layout::brand_version: set the brand first");
        brand.version = Some(version.into());
        self
    }
}

/// Wire form of [`Layout`]; conversions check the auth rule.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LayoutWire {
    kind: LayoutKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    show_locale_switcher: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    show_notifications: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    show_theme_toggle: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    collapsible_sidebar: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    brand: Option<Brand>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    topbar: Option<Vec<TopbarItem>>,
}

impl Layout {
    /// The keys `kind: auth` forbids that this layout carries, and `brand.version` outside
    /// `kind: app` (D89).
    fn auth_violation(&self) -> Option<&'static str> {
        if self.kind != LayoutKind::App
            && self
                .brand
                .as_ref()
                .is_some_and(|brand| brand.version.is_some())
        {
            return Some("brand.version");
        }
        if self.kind != LayoutKind::Auth {
            return None;
        }
        [
            ("topbar", self.topbar.is_some()),
            ("showNotifications", self.show_notifications.is_some()),
            ("collapsibleSidebar", self.collapsible_sidebar.is_some()),
        ]
        .into_iter()
        .find_map(|(key, set)| set.then_some(key))
    }
}

impl TryFrom<LayoutWire> for Layout {
    type Error = String;

    fn try_from(wire: LayoutWire) -> Result<Self, String> {
        let layout = Self {
            kind: wire.kind,
            show_locale_switcher: wire.show_locale_switcher,
            show_notifications: wire.show_notifications,
            show_theme_toggle: wire.show_theme_toggle,
            collapsible_sidebar: wire.collapsible_sidebar,
            brand: wire.brand,
            topbar: wire.topbar,
        };
        match layout.auth_violation() {
            Some("brand.version") => Err(format!(
                "`brand.version` is only allowed with layout kind `app` (D89), not `{}`",
                layout.kind.as_str()
            )),
            Some(key) => Err(format!("`{key}` is not allowed with layout kind `auth`")),
            None => Ok(layout),
        }
    }
}

impl serde::Serialize for Layout {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.auth_violation() == Some("brand.version") {
            return Err(serde::ser::Error::custom(
                "`brand.version` is only allowed with layout kind `app` (D89)",
            ));
        }
        if let Some(key) = self.auth_violation() {
            return Err(serde::ser::Error::custom(format!(
                "`{key}` is not allowed with layout kind `auth`; use `Layout::for_auth`"
            )));
        }
        LayoutWire::from(self.clone()).serialize(serializer)
    }
}

impl From<Layout> for LayoutWire {
    fn from(layout: Layout) -> Self {
        Self {
            kind: layout.kind,
            show_locale_switcher: layout.show_locale_switcher,
            show_notifications: layout.show_notifications,
            show_theme_toggle: layout.show_theme_toggle,
            collapsible_sidebar: layout.collapsible_sidebar,
            brand: layout.brand,
            topbar: layout.topbar,
        }
    }
}

/// Per-page breadcrumbs and explicit back link (`layout.schema.json#/$defs/page`), sent as
/// `xk.page` ([`crate::Page::chrome`]) on any page, a table or a dashboard included.
///
/// ```
/// use xitekit_core::{Back, Breadcrumb, PageChrome};
///
/// let chrome = PageChrome::new()
///     .breadcrumbs([Breadcrumb::link("Items", "/admin/items"), Breadcrumb::new("Item 12")])
///     .back(Back::new("/admin/items"));
/// assert_eq!(serde_json::to_value(&chrome).unwrap()["back"]["href"], "/admin/items");
/// let none = PageChrome::new();
/// assert_eq!(serde_json::to_value(&none).unwrap()["back"], serde_json::Value::Null);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct PageChrome {
    /// Breadcrumbs.
    pub breadcrumbs: Vec<Breadcrumb>,
    /// Back link; `None` is `null`.
    pub back: Option<Back>,
    /// Page tabs (D85): each tab is its own page, an Inertia visit of `href`. Tabs the actor
    /// may not open are absent ([`PageTab::can`], resolved by [`PageChrome::authorize`]); with
    /// fewer than two left the key is left out. At most 12 sent, ids unique, at most one
    /// `active`.
    #[serde(
        default,
        skip_serializing_if = "no_tab_bar",
        serialize_with = "sent_tabs",
        deserialize_with = "read_tabs"
    )]
    pub tabs: Option<Vec<PageTab>>,
}

/// One page tab (`layout.schema.json#/$defs/pageTab`, D85).
///
/// ```
/// use xitekit_core::{PageChrome, PageTab};
///
/// let chrome = PageChrome::new().tabs([
///     PageTab::new("profile", "Profile", "/profile").icon("i-lucide-user"),
///     PageTab::new("password", "Password", "/profile/password").active(true),
///     PageTab::new("two-factor", "Two-factor", "/profile/two-factor").visible_if(false),
/// ]);
/// let json = serde_json::to_value(&chrome).unwrap();
/// assert_eq!(json["tabs"].as_array().unwrap().len(), 2);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct PageTab {
    /// Identifier, unique among the tabs.
    #[serde(
        serialize_with = "crate::common::ser_identifier",
        deserialize_with = "crate::common::de_identifier"
    )]
    pub id: String,
    /// Title (plain text).
    #[serde(
        serialize_with = "crate::common::ser_title",
        deserialize_with = "crate::common::de_title"
    )]
    pub title: String,
    /// The tab's page, a same-origin link.
    pub href: LocalHref,
    /// Icon token.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::common::ser_opt_icon",
        deserialize_with = "crate::common::de_opt_icon"
    )]
    pub icon: Option<String>,
    /// Badge, counted in the actor's scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<Badge>,
    /// The current tab; without it the renderer matches `href` against the current path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    #[serde(skip)]
    gate: Gate,
}

gate_builders!(PageTab);

impl PageTab {
    /// A tab linking to `href`.
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        href: impl Into<LocalHref>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            href: href.into(),
            icon: None,
            badge: None,
            active: None,
            gate: Gate::default(),
        }
    }

    /// Icon token.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Badge.
    #[must_use]
    pub fn badge(mut self, badge: Badge) -> Self {
        self.badge = Some(badge);
        self
    }

    /// Mark the current tab.
    #[must_use]
    pub fn active(mut self, active: bool) -> Self {
        self.active = Some(active);
        self
    }
}

/// Most page tabs (D85).
pub const MAX_PAGE_TABS: usize = 12;

/// Checks a list of same-origin navigation links (page tabs, user menu items) as sent: ids
/// unique, at most one `active`, every `href` a `localHref`.
pub(crate) fn check_links<'a>(
    what: &str,
    links: impl IntoIterator<Item = (&'a str, Option<bool>, &'a LocalHref)>,
) -> Result<(), String> {
    let mut ids = std::collections::BTreeSet::new();
    let mut active = 0;
    for (id, is_active, href) in links {
        if !ids.insert(id) {
            return Err(format!("{what}: duplicate id `{id}`"));
        }
        active += usize::from(is_active == Some(true));
        crate::check_local_href(href.as_str())
            .map_err(|error| format!("{what} `{id}`: {error}"))?;
    }
    if active > 1 {
        return Err(format!("{what}: more than one entry is `active`"));
    }
    Ok(())
}

fn tabs_sent(tabs: &[PageTab]) -> Result<Vec<&PageTab>, UnresolvedPermission> {
    let mut sent = Vec::with_capacity(tabs.len());
    for tab in tabs {
        if tab.gate().check()? {
            sent.push(tab);
        }
    }
    Ok(sent)
}

#[allow(clippy::ref_option)]
fn no_tab_bar(tabs: &Option<Vec<PageTab>>) -> bool {
    match tabs.as_deref().map(tabs_sent) {
        None => true,
        Some(Ok(sent)) => sent.len() < 2,
        // Serialize, so the unresolved permission fails.
        Some(Err(_)) => false,
    }
}

#[allow(clippy::ref_option)]
fn sent_tabs<S: serde::Serializer>(
    tabs: &Option<Vec<PageTab>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    use serde::ser::Error as _;

    let sent = tabs_sent(tabs.as_deref().unwrap_or_default()).map_err(S::Error::custom)?;
    if sent.len() > MAX_PAGE_TABS {
        return Err(S::Error::custom(format!(
            "page tabs: {} sent, at most {MAX_PAGE_TABS} (D85)",
            sent.len()
        )));
    }
    check_links(
        "page tabs",
        sent.iter()
            .map(|tab| (tab.id.as_str(), tab.active, &tab.href)),
    )
    .map_err(S::Error::custom)?;
    sent.serialize(serializer)
}

fn read_tabs<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<PageTab>>, D::Error> {
    use serde::de::Error as _;

    let tabs = Vec::<PageTab>::deserialize(deserializer)?;
    if !(2..=MAX_PAGE_TABS).contains(&tabs.len()) {
        return Err(D::Error::custom(format!(
            "page tabs: {} tabs, 2 to {MAX_PAGE_TABS} (D85)",
            tabs.len()
        )));
    }
    check_links(
        "page tabs",
        tabs.iter()
            .map(|tab| (tab.id.as_str(), tab.active, &tab.href)),
    )
    .map_err(D::Error::custom)?;
    Ok(Some(tabs))
}

impl PageChrome {
    /// No breadcrumbs and no back link (`back: null`).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Breadcrumbs.
    #[must_use]
    pub fn breadcrumbs(mut self, breadcrumbs: impl IntoIterator<Item = Breadcrumb>) -> Self {
        self.breadcrumbs = breadcrumbs.into_iter().collect();
        self
    }

    /// The back link.
    #[must_use]
    pub fn back(mut self, back: Back) -> Self {
        self.back = Some(back);
        self
    }

    /// No back link (`back: null`, the default).
    #[must_use]
    pub fn no_back(mut self) -> Self {
        self.back = None;
        self
    }

    /// Page tabs (D85), in display order.
    #[must_use]
    pub fn tabs(mut self, tabs: impl IntoIterator<Item = PageTab>) -> Self {
        self.tabs = Some(tabs.into_iter().collect());
        self
    }

    /// Resolve the `.can(..)` permissions of the tabs; serializing an unresolved one fails.
    #[must_use]
    pub fn authorize<P: Permissions + ?Sized>(mut self, permissions: &P) -> Self {
        for tab in self.tabs.iter_mut().flatten() {
            tab.gate.authorize(permissions);
        }
        self
    }
}

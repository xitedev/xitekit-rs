//! `xk.layout` and page chrome (`layout.schema.json`).

use serde::{Deserialize, Serialize};

use crate::common::{Back, Badge, Breadcrumb, ClientAction, Href};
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

    /// The same layout as `kind: auth`: keeps `brand`, `showLocaleSwitcher` and
    /// `showThemeToggle`, drops what the auth layout forbids (`topbar`, `showNotifications`,
    /// `collapsibleSidebar`).
    #[must_use]
    pub fn for_auth(self) -> Self {
        Self {
            kind: LayoutKind::Auth,
            show_notifications: None,
            collapsible_sidebar: None,
            topbar: None,
            ..self
        }
    }

    /// The same layout with another `kind`; for `auth` see [`for_auth`](Self::for_auth).
    #[must_use]
    pub fn with_kind(self, kind: LayoutKind) -> Self {
        match kind {
            LayoutKind::Auth => self.for_auth(),
            kind => Self { kind, ..self },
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
        self.brand = Some(Brand {
            title: title.into(),
            logo: None,
            href: Some(href.into()),
        });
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
    /// The keys `kind: auth` forbids that this layout carries.
    fn auth_violation(&self) -> Option<&'static str> {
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
            Some(key) => Err(format!("`{key}` is not allowed with layout kind `auth`")),
            None => Ok(layout),
        }
    }
}

impl serde::Serialize for Layout {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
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
}

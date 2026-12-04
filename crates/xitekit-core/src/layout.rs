//! `xk.layout` and page chrome (`layout.schema.json`).

use serde::{Deserialize, Serialize};

use crate::common::{Back, Badge, Breadcrumb, ClientAction};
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
pub struct Brand {
    /// Name.
    pub title: String,
    /// Logo URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    /// Home link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
}

/// Topbar item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TopbarItem {
    /// Identifier.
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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

    /// Brand title and home link.
    #[must_use]
    pub fn brand(mut self, title: impl Into<String>, href: impl Into<String>) -> Self {
        self.brand = Some(Brand {
            title: title.into(),
            logo: None,
            href: Some(href.into()),
        });
        self
    }
}

/// Per-page breadcrumbs and explicit back link (`layout.schema.json#/$defs/page`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PageChrome {
    /// Breadcrumbs.
    pub breadcrumbs: Vec<Breadcrumb>,
    /// Back link; `None` is `null`.
    pub back: Option<Back>,
}

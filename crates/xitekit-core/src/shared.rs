//! Shared props `xk` on every Inertia page (`shared-props.schema.json`).

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::common::Key;
use crate::layout::{Layout, PageChrome};
use crate::menu::Menu;
use crate::number::checked;
use crate::serde_util::{present, wire_enum};

/// The signed-in user as pages see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct SharedUser {
    /// Key.
    pub id: Key,
    /// Display name.
    pub name: String,
    /// Email.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Avatar URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<crate::Href>,
}

impl SharedUser {
    /// A user.
    pub fn new(id: impl Into<Key>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            email: None,
            avatar: None,
        }
    }

    /// Email.
    #[must_use]
    pub fn email(mut self, email: impl Into<String>) -> Self {
        self.email = Some(email.into());
        self
    }
}

wire_enum! {
    /// Toast type.
    pub enum ToastType {
        /// Success.
        Success = "success",
        /// Info.
        Info = "info",
        /// Warning.
        Warning = "warning",
        /// Error.
        Error = "error",
    }
}

/// Flash toast in `xk.notify`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Toast {
    /// Server id, 1 to 64 characters (checked when serialized and read).
    #[serde(with = "toast_id")]
    pub id: String,
    /// Type.
    #[serde(rename = "type")]
    pub toast_type: ToastType,
    /// Message.
    pub message: String,
    /// Details.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Milliseconds; `Some(None)` (`null`) keeps it until dismissed.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none",
        serialize_with = "checked"
    )]
    pub timeout: Option<Option<u64>>,
}

impl Toast {
    /// A toast. `id` comes from the server and lets the client show a flashed toast once.
    pub fn new(id: impl Into<String>, toast_type: ToastType, message: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            toast_type,
            message: message.into(),
            description: None,
            timeout: None,
        }
    }

    /// Details under the message.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Milliseconds before it closes; `None` keeps it until dismissed (`null`).
    #[must_use]
    pub fn timeout(mut self, timeout: Option<u64>) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

/// Notification polling settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct NotificationSettings {
    /// Poll interval, at least 1000 ms (checked when serialized and read).
    #[serde(default, skip_serializing_if = "Option::is_none", with = "poll_ms")]
    pub poll_ms: Option<u64>,
    /// Broadcast channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
}

/// One entry of `xk.locales`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct LocaleOption {
    /// Code, e.g. `uk`.
    pub code: String,
    /// Label in its own language.
    pub label: String,
}

/// `props.xk`, already filtered for the current actor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct SharedProps {
    /// Menu tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub menu: Option<Menu>,
    /// Layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Layout>,
    /// Page chrome.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<PageChrome>,
    /// Toasts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify: Option<Vec<Toast>>,
    /// Notification settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notifications: Option<NotificationSettings>,
    /// Dictionary overrides (`ui.*`, `table.*`, `form.*`, `auth.*`; `i18n.schema.json`):
    /// checked with [`i18n_problem`] when serialized and deserialized, so a key outside the
    /// namespaces or a value that is empty, longer than 500 characters or holds `<` / `>`
    /// fails closed.
    #[serde(serialize_with = "checked_i18n", deserialize_with = "read_i18n")]
    pub i18n: BTreeMap<String, String>,
    /// Current locale.
    pub locale: String,
    /// Locales for the switcher.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locales: Option<Vec<LocaleOption>>,
    /// Signed-in user; `Some(None)` is `null` (a guest).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub user: Option<Option<SharedUser>>,
}

impl SharedProps {
    /// Shared props for `locale` with no dictionary overrides and no layout. A renderer shows a
    /// page without `layout` (or without a known `kind`) in `guest`, never `app` inferred from
    /// `user` or `menu` (D65): set [`Layout::app`] where the app shell is needed, and a layout
    /// on every page.
    pub fn new(locale: impl Into<String>) -> Self {
        Self {
            menu: None,
            layout: None,
            page: None,
            notify: None,
            notifications: None,
            i18n: BTreeMap::new(),
            locale: locale.into(),
            locales: None,
            user: None,
        }
    }

    /// Guest: `guest` layout and `user: null`.
    pub fn guest(locale: impl Into<String>) -> Self {
        Self {
            layout: Some(Layout::guest()),
            user: Some(None),
            ..Self::new(locale)
        }
    }

    /// Signed in: `app` layout, menu and user.
    pub fn app(locale: impl Into<String>, user: SharedUser, menu: Menu) -> Self {
        Self {
            layout: Some(Layout::app()),
            user: Some(Some(user)),
            menu: Some(menu),
            ..Self::new(locale)
        }
    }

    /// Layout.
    #[must_use]
    pub fn layout(mut self, layout: Layout) -> Self {
        self.layout = Some(layout);
        self
    }

    /// Apply the layout `page` requires ([`Page::layout_kind`](crate::Page::layout_kind)):
    /// `auth` for `auth.*` presets (D18), `app` for `profile.*` presets. Only the `kind` of the
    /// shared layout changes: `brand`, `showLocaleSwitcher` and `showThemeToggle` stay, and for
    /// `auth` the keys it forbids (`topbar`, `showNotifications`, `collapsibleSidebar`) are
    /// dropped ([`Layout::for_auth`]). Without a shared layout the page gets `{kind}`.
    #[must_use]
    pub fn for_page(mut self, page: &crate::Page) -> Self {
        if let Some(kind) = page.layout_kind() {
            self.layout = Some(match self.layout.take() {
                Some(layout) => layout.with_kind(kind),
                None => page.layout().unwrap_or_else(Layout::app),
            });
        }
        self
    }

    /// Add a toast.
    #[must_use]
    pub fn toast(mut self, toast: Toast) -> Self {
        self.notify.get_or_insert_with(Vec::new).push(toast);
        self
    }
}

/// Whether `key` is an `i18n.schema.json` dictionary key: dotted lowercase segments
/// (`[a-z][a-z0-9_]*`) in the `ui`, `table`, `form` or `auth` namespace, such as
/// `ui.pagination.page_of`.
#[must_use]
pub fn is_i18n_key(key: &str) -> bool {
    let mut segments = key.split('.');
    let namespace_ok = segments
        .next()
        .is_some_and(|namespace| ["ui", "table", "form", "auth"].contains(&namespace));
    let mut rest = segments.peekable();
    namespace_ok
        && rest.peek().is_some()
        && rest.all(|segment| {
            let mut bytes = segment.bytes();
            bytes.next().is_some_and(|b| b.is_ascii_lowercase())
                && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

/// Whether `text` is an `i18n.schema.json` dictionary value: 1 to 500 characters, no `<` or
/// `>` (the schema's no-markup rule; a renderer may interpolate `{name}` placeholders into
/// HTML).
#[must_use]
pub fn is_i18n_value(text: &str) -> bool {
    (1..=500).contains(&text.chars().count()) && !text.contains(['<', '>'])
}

/// What is wrong with an `xk.i18n` dictionary (`i18n.schema.json`), if anything: the first
/// key that is not [`is_i18n_key`] or whose value is not [`is_i18n_value`].
///
/// ```
/// use std::collections::BTreeMap;
/// use xitekit_core::i18n_problem;
///
/// let mut dictionary = BTreeMap::from([("ui.save".to_owned(), "Save".to_owned())]);
/// assert_eq!(i18n_problem(&dictionary), None);
/// dictionary.insert("ui.cancel".to_owned(), "<b>Cancel</b>".to_owned());
/// assert!(i18n_problem(&dictionary).is_some());
/// ```
#[must_use]
pub fn i18n_problem(dictionary: &BTreeMap<String, String>) -> Option<String> {
    dictionary.iter().find_map(|(key, text)| {
        if !is_i18n_key(key) {
            Some(format!(
                "i18n key `{}` is not a dotted key in the ui, table, form or auth namespace",
                key.escape_debug()
            ))
        } else if !is_i18n_value(text) {
            Some(format!(
                "i18n value of `{key}` must be 1 to 500 characters without `<` or `>`"
            ))
        } else {
            None
        }
    })
}

fn checked_i18n<S: Serializer>(
    dictionary: &BTreeMap<String, String>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    if let Some(problem) = i18n_problem(dictionary) {
        return Err(serde::ser::Error::custom(problem));
    }
    dictionary.serialize(serializer)
}

fn read_i18n<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, String>, D::Error> {
    let dictionary = BTreeMap::<String, String>::deserialize(deserializer)?;
    match i18n_problem(&dictionary) {
        Some(problem) => Err(serde::de::Error::custom(problem)),
        None => Ok(dictionary),
    }
}

crate::serde_util::checked_with! {
    /// `notifications.schema.json#/$defs/settings/pollMs`: at least 1000 ms.
    mod poll_ms: Option<u64> = |ms| {
        ms.filter(|ms| *ms < 1000)
            .map(|ms| format!("pollMs {ms} is below 1000 ms"))
    }, via crate::number::safe_u64_opt;
}

crate::serde_util::checked_with! {
    /// `notifications.schema.json#/$defs/toast/id`: 1 to 64 characters.
    mod toast_id: String = |id| {
        (!crate::serde_util::chars_between(id, 1, 64))
            .then(|| "a toast id has 1 to 64 characters".to_owned())
    };
}

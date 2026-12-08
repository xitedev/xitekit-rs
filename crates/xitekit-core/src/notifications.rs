//! The notifications answer `GET /_xk/notifications?page=` (`notifications.schema.json`, §8.9)
//! and its live menu badges (D75).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize, Serializer};

use crate::common::{Badge, LocalHref, MAX_PLAIN_TEXT, is_identifier};
use crate::menu::{Menu, MenuEntry};

/// Most entries of `menuBadges` (D75).
pub const MAX_MENU_BADGES: usize = 200;

/// One notification of the inbox. Checked both ways: an `id` of 1 to 64 characters, plain
/// texts of at most 4000 characters, a same-origin `url` and a UTC instant `createdAt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Notification {
    /// Identifier.
    pub id: String,
    /// Title, plain text.
    pub title: String,
    /// Message, plain text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Where a click leads; `Some(None)` is `null` (nowhere).
    #[serde(
        default,
        deserialize_with = "crate::serde_util::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub url: Option<Option<LocalHref>>,
    /// Read already.
    pub read: bool,
    /// When it was created, a UTC instant (`2026-01-31T12:00:00Z`).
    pub created_at: String,
}

impl Notification {
    /// An unread notification `id` titled `title`, created at `created_at`.
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        created_at: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            message: None,
            url: None,
            read: false,
            created_at: created_at.into(),
        }
    }

    /// The message.
    #[must_use]
    pub fn message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// Where a click leads.
    #[must_use]
    pub fn url(mut self, url: impl Into<LocalHref>) -> Self {
        self.url = Some(Some(url.into()));
        self
    }

    /// Mark it read.
    #[must_use]
    pub fn read(mut self) -> Self {
        self.read = true;
        self
    }

    /// Why this breaks `notification`, if it does.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if !(1..=64).contains(&self.id.chars().count()) {
            return Some("a notification `id` has 1 to 64 characters".into());
        }
        let long = [Some(&self.title), self.message.as_ref()]
            .into_iter()
            .flatten()
            .any(|text| text.chars().count() > MAX_PLAIN_TEXT);
        if long {
            return Some(format!(
                "notification `{}`: a text is longer than 4000 characters",
                self.id
            ));
        }
        (!crate::form::is_instant(&self.created_at)).then(|| {
            format!(
                "notification `{}`: `createdAt` `{}` is not a UTC instant (YYYY-MM-DDTHH:MM:SSZ)",
                self.id,
                self.created_at.escape_debug()
            )
        })
    }
}

impl Serialize for Notification {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        Notification::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Notification {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let notification = Notification::deserialize(deserializer)?;
        match notification.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(notification),
        }
    }
}

/// The answer of `GET /_xk/notifications?page=`: a page of the actor's notifications, the
/// unread count and, since D75, live menu badges.
///
/// `menuBadges` carries badges only for `item` and `group` entries of the actor's own menu.
/// Build it with [`menu_badge`](Self::menu_badge) and finish with
/// [`for_menu`](Self::for_menu), which drops every id the actor's menu (after its gates) does
/// not show, so an answer never names an entry the actor may not see:
///
/// ```
/// use xitekit_core::{Badge, Menu, MenuItem, NotificationsPage};
///
/// let menu = Menu::new()
///     .item(MenuItem::new("orders", "Orders", "/admin/orders"))
///     .item(MenuItem::new("billing", "Billing", "/admin/billing").visible_if(false));
/// let page = NotificationsPage::new(Vec::new(), 0)
///     .menu_badge("orders", Some(Badge::new("12")))
///     .menu_badge("billing", Some(Badge::new("3")))
///     .for_menu(&menu);
/// let json = serde_json::to_value(&page).unwrap();
/// assert_eq!(json["menuBadges"], serde_json::json!({"orders": {"text": "12"}}));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct NotificationsPage {
    /// The notifications of this page.
    pub items: Vec<Notification>,
    /// Unread notifications in all.
    pub unread_count: u32,
    /// More pages follow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_more: Option<bool>,
    /// D75: menu entry id → its new badge, or `None` to remove it. Set with
    /// [`menu_badge`](NotificationsPage::menu_badge), then limit with
    /// [`for_menu`](NotificationsPage::for_menu): serializing badges that were not limited to
    /// the actor's menu fails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    menu_badges: Option<BTreeMap<String, Option<Badge>>>,
    #[serde(skip)]
    limited: bool,
}

impl NotificationsPage {
    /// The page `items` with `unread_count` unread notifications in all.
    #[must_use]
    pub fn new(items: Vec<Notification>, unread_count: u32) -> Self {
        Self {
            items,
            unread_count,
            has_more: None,
            menu_badges: None,
            limited: false,
        }
    }

    /// Whether more pages follow.
    #[must_use]
    pub fn has_more(mut self, has_more: bool) -> Self {
        self.has_more = Some(has_more);
        self
    }

    /// D75: the badge of menu entry `id` (`None` removes the badge the page was built with).
    #[must_use]
    pub fn menu_badge(mut self, id: impl Into<String>, badge: Option<Badge>) -> Self {
        self.menu_badges
            .get_or_insert_with(BTreeMap::new)
            .insert(id.into(), badge);
        self.limited = false;
        self
    }

    /// The badges as set (D75).
    #[must_use]
    pub fn menu_badges(&self) -> Option<&BTreeMap<String, Option<Badge>>> {
        self.menu_badges.as_ref()
    }

    /// D75: keep only the badges of `item` and `group` entries that `menu`, the actor's menu
    /// after its gates, shows at any depth.
    #[must_use]
    pub fn for_menu(mut self, menu: &Menu) -> Self {
        if let Some(badges) = &mut self.menu_badges {
            let mut shown = Vec::new();
            shown_ids(&menu.0, &mut shown);
            badges.retain(|id, _| shown.contains(&id.as_str()));
        }
        self.limited = true;
        self
    }

    /// Why this breaks `notifications.schema.json`, if it does.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let badges = self.menu_badges.as_ref()?;
        if badges.len() > MAX_MENU_BADGES {
            return Some(format!(
                "`menuBadges` has {} entries (at most {MAX_MENU_BADGES})",
                badges.len()
            ));
        }
        badges.keys().find(|id| !is_identifier(id)).map(|id| {
            format!(
                "`menuBadges` key `{}` is not a menu entry id",
                id.escape_debug()
            )
        })
    }
}

/// The ids of the items and groups the menu sends, at any depth, by the rule serialization uses
/// (a group with nothing to show is absent; an unresolved permission counts as not shown).
fn shown_ids<'a>(entries: &'a [MenuEntry], out: &mut Vec<&'a str>) {
    for entry in entries.iter().filter(|entry| entry.is_sent() == Ok(true)) {
        match entry {
            MenuEntry::Item(item) => {
                out.push(&item.id);
                shown_ids(item.children.as_deref().unwrap_or_default(), out);
            }
            MenuEntry::Group(group) => {
                out.push(&group.id);
                shown_ids(&group.children, out);
            }
            MenuEntry::Divider(_) => {}
        }
    }
}

impl Serialize for NotificationsPage {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        if self.menu_badges.is_some() && !self.limited {
            return Err(serde::ser::Error::custom(
                "`menuBadges` must be limited to the actor's menu first (`for_menu`, D75)",
            ));
        }
        NotificationsPage::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for NotificationsPage {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut page = NotificationsPage::deserialize(deserializer)?;
        page.limited = true;
        match page.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(page),
        }
    }
}

/// The broadcast event on the notifications channel (D82), with a
/// [`NotificationsChanged`] payload.
pub const NOTIFICATIONS_CHANGED_EVENT: &str = "xk.notifications.changed";

/// The payload of [`NOTIFICATIONS_CHANGED_EVENT`] (`changedEvent`, D82): always `{}`. It carries
/// no notification, count or badge; the renderer refetches page 1 of the poll, which applies
/// the scope checks. Authorize the channel (`settings.channel`) only for its actor and login
/// session, and keep personal data other than the actor's own key out of its name.
///
/// ```
/// let json = serde_json::to_value(xitekit_core::NotificationsChanged::default()).unwrap();
/// assert_eq!(json, serde_json::json!({}));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotificationsChanged {}

/// D156: the page of `GET /_xk/notifications?page=` that the raw `query` asks for: `1` without
/// `page`, else a decimal from 1 without leading zeros, read after percent-decoding (a number
/// beyond `u32` is `u32::MAX`, a page past the end). `None` for any other value (`0`, `02`,
/// `-1`, `two`, empty) and for a repeated `page`: answer those with a bare `400`.
///
/// Page `N` holds the actor's rows `(N - 1) * size` to `N * size - 1`, newest first (compute
/// the offset in `u64`, saturating: `N` may be `u32::MAX`); fetch `size + 1` rows from that
/// offset to tell whether more follow (`hasMore`). A page past the
/// end is empty with the same `unreadCount`.
///
/// ```
/// use xitekit_core::notifications_page;
///
/// assert_eq!(notifications_page(""), Some(1));
/// assert_eq!(notifications_page("page=2"), Some(2));
/// assert_eq!(notifications_page("page=%32"), Some(2));
/// for refused in ["page=0", "page=02", "page=-1", "page=two", "page=", "page=1&page=2"] {
///     assert_eq!(notifications_page(refused), None, "{refused}");
/// }
/// ```
#[must_use]
pub fn notifications_page(query: &str) -> Option<u32> {
    // Every pair is scanned: a `page` past the usual pair cap is still read (and refused).
    let mut pages = crate::query::split_query(query)
        .filter(|(name, _)| name == "page")
        .map(|(_, value)| value);
    let Some(page) = pages.next() else {
        return Some(1);
    };
    if pages.next().is_some()
        || page.is_empty()
        || page.starts_with('0')
        || !page.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    Some(page.parse().unwrap_or(u32::MAX))
}

//! Shared props `xk` on every Inertia page (`shared-props.schema.json`).

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::common::Key;
use crate::head::{Head, Robots};
use crate::layout::{Layout, PageChrome};
use crate::menu::{Menu, UserMenu};
use crate::number::checked;
use crate::palette::PaletteSettings;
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
    /// Broadcast channel (D82), `private-` and `[a-z0-9_.-]+`, never `private-xk.run.…` or
    /// `private-encrypted-…` (D137 amended); checked when serialized and read. It carries no
    /// personal data beyond the actor's own key.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "channel_name"
    )]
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
///
/// `user_menu`, `palette` and the layout's `brand.version` are for a signed-in actor on an
/// `app` layout page only (D79, D86, D89): without a signed-in `user` or with another layout
/// kind they are left out when serialized.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
// `remote = "Self"`: the derive becomes an inherent function wrapped by the checked impl below.
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct SharedProps {
    /// Menu tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub menu: Option<Menu>,
    /// User dropdown entries above sign-out (D86); shown only with a signed-in `user` on
    /// `app` layout pages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_menu: Option<UserMenu>,
    /// Layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Layout>,
    /// Page chrome.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<PageChrome>,
    /// Toasts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify: Option<Vec<Toast>>,
    /// Notification settings. Sent only with a signed-in `user`: a guest page, or one that
    /// sends no user, never carries an actor's channel or poll endpoint.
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
    /// Command palette server search (D79); send it on `app` layout pages only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<PaletteSettings>,
    /// How instants are shown (D88): the app's or the actor's own time zone and hour cycle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub datetime: Option<DatetimeSettings>,
    /// The document head (D125): title, application name, template, description, theme
    /// colour and robots. Without it a renderer manages no tag and no title on the page.
    /// `robots: index` only with a `guest` layout (checked when serialized and read).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<Head>,
    /// The idle-session warning (D244): the idle lifetime the server enforces and how early the
    /// renderer warns. Sent only with a signed-in `user` on `app` layout pages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionSettings>,
    /// Password confirmation (D253): `true` turns on the renderer's dialog for a `423` with
    /// `X-Xitekit-Confirm: password`. Sent only with a signed-in `user` on `app` layout pages;
    /// never in an impersonated session or to an actor without a password. `false` is not on
    /// the wire (refused when read).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_confirmation: Option<bool>,
}

/// `xk.session` (`shared-props.schema.json#/$defs/sessionSettings`, D244): the idle lifetime
/// the server enforces (`idleSeconds`, 900 to 86400) and how long before its end the renderer
/// warns (`warnSeconds`, 30 to 600; the renderer's default is 120). Out-of-range values fail
/// when serialized and read. Send it only when the server really ends idle sessions after that
/// lifetime, with the same value.
///
/// ```
/// use std::time::Duration;
/// use xitekit_core::SessionSettings;
///
/// let settings = SessionSettings::new(Duration::from_secs(2 * 60 * 60)).warn(Duration::from_secs(120));
/// let json = serde_json::to_value(settings).unwrap();
/// assert_eq!(json, serde_json::json!({"idleSeconds": 7200, "warnSeconds": 120}));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct SessionSettings {
    /// Idle lifetime in seconds (900 to 86400).
    #[serde(
        serialize_with = "ser_idle_seconds",
        deserialize_with = "de_idle_seconds"
    )]
    pub idle_seconds: u64,
    /// Warning lead in seconds (30 to 600); without it the renderer warns 120 seconds before.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "ser_warn_seconds",
        deserialize_with = "de_warn_seconds"
    )]
    pub warn_seconds: Option<u64>,
}

/// The idle lifetimes `xk.session.idleSeconds` admits (D244).
pub const SESSION_IDLE_SECONDS: std::ops::RangeInclusive<u64> = 900..=86_400;
/// The warning leads `xk.session.warnSeconds` admits (D244).
pub const SESSION_WARN_SECONDS: std::ops::RangeInclusive<u64> = 30..=600;

impl SessionSettings {
    /// The idle lifetime the server enforces, in whole seconds (fractions are dropped).
    #[must_use]
    pub fn new(idle: std::time::Duration) -> Self {
        Self {
            idle_seconds: idle.as_secs(),
            warn_seconds: None,
        }
    }

    /// Warn this long before the end instead of the renderer's default of 120 seconds.
    #[must_use]
    pub fn warn(mut self, lead: std::time::Duration) -> Self {
        self.warn_seconds = Some(lead.as_secs());
        self
    }
}

fn ser_idle_seconds<S: Serializer>(seconds: &u64, serializer: S) -> Result<S::Ok, S::Error> {
    if !SESSION_IDLE_SECONDS.contains(seconds) {
        return Err(serde::ser::Error::custom(format!(
            "xk.session.idleSeconds {seconds} is outside 900 to 86400 (D244)"
        )));
    }
    serializer.serialize_u64(*seconds)
}

fn de_idle_seconds<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    let seconds = u64::deserialize(deserializer)?;
    if !SESSION_IDLE_SECONDS.contains(&seconds) {
        return Err(serde::de::Error::custom(format!(
            "xk.session.idleSeconds {seconds} is outside 900 to 86400 (D244)"
        )));
    }
    Ok(seconds)
}

#[allow(clippy::ref_option)]
fn ser_warn_seconds<S: Serializer>(
    seconds: &Option<u64>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match seconds {
        Some(seconds) if !SESSION_WARN_SECONDS.contains(seconds) => Err(serde::ser::Error::custom(
            format!("xk.session.warnSeconds {seconds} is outside 30 to 600 (D244)"),
        )),
        Some(seconds) => serializer.serialize_u64(*seconds),
        None => serializer.serialize_none(),
    }
}

fn de_warn_seconds<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    let seconds = u64::deserialize(deserializer)?;
    if !SESSION_WARN_SECONDS.contains(&seconds) {
        return Err(serde::de::Error::custom(format!(
            "xk.session.warnSeconds {seconds} is outside 30 to 600 (D244)"
        )));
    }
    Ok(Some(seconds))
}

/// The answer of `GET` and `POST /_xk/session` (`shared-props.schema.json#/$defs/sessionStatus`,
/// D244): whole seconds until the caller's own session ends if nothing extends it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct SessionStatus {
    /// Seconds left, 0 to 86400 (larger values are capped when built with [`Self::new`]; out of
    /// range fails when serialized and read).
    #[serde(serialize_with = "ser_remaining", deserialize_with = "de_remaining")]
    pub remaining: u64,
}

fn ser_remaining<S: Serializer>(seconds: &u64, serializer: S) -> Result<S::Ok, S::Error> {
    if *seconds > 86_400 {
        return Err(serde::ser::Error::custom(format!(
            "sessionStatus.remaining {seconds} is above 86400 (D244)"
        )));
    }
    serializer.serialize_u64(*seconds)
}

fn de_remaining<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    let seconds = u64::deserialize(deserializer)?;
    if seconds > 86_400 {
        return Err(serde::de::Error::custom(format!(
            "sessionStatus.remaining {seconds} is above 86400 (D244)"
        )));
    }
    Ok(seconds)
}

impl SessionStatus {
    /// `remaining` seconds left, capped at 86400.
    #[must_use]
    pub fn new(remaining: u64) -> Self {
        Self {
            remaining: remaining.min(86_400),
        }
    }
}

wire_enum! {
    /// `datetimeSettings.hourCycle` (D88).
    pub enum HourCycle {
        /// 24-hour time (`00`–`23`).
        H23 = "h23",
        /// 12-hour time.
        H12 = "h12",
    }
}

wire_enum! {
    /// `datetimeSettings.dateStyle` (D88).
    pub enum DateStyle {
        /// Short.
        Short = "short",
        /// Medium (the default).
        Medium = "medium",
        /// Long.
        Long = "long",
        /// D252: two-digit day and month and a four-digit year, in the formatting locale's
        /// order and separators (`26.12.2026` in `uk`).
        Numeric = "numeric",
    }
}

/// `xk.datetime` (`shared-props.schema.json#/$defs/datetimeSettings`, D88): instants stay UTC
/// on the wire; the renderer shows them in `time_zone`. Take the zone from the actor's stored
/// setting (validated against the tz database before it was stored) or the app default, never
/// from a request parameter.
///
/// ```
/// use xitekit_core::{DatetimeSettings, HourCycle};
///
/// let settings = DatetimeSettings::new().time_zone("Europe/Kyiv").hour_cycle(HourCycle::H23);
/// let json = serde_json::to_value(settings).unwrap();
/// assert_eq!(json, serde_json::json!({"timeZone": "Europe/Kyiv", "hourCycle": "h23"}));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct DatetimeSettings {
    /// IANA zone (`Europe/Kyiv`) or `UTC`; checked against the schema pattern
    /// ([`is_time_zone_name`]) when serialized and read.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "ser_time_zone",
        deserialize_with = "de_time_zone"
    )]
    pub time_zone: Option<String>,
    /// Hour cycle; without it the locale's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hour_cycle: Option<HourCycle>,
    /// Date style; without it `medium`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date_style: Option<DateStyle>,
    /// D252: the locale whose conventions format dates and times (`uk`, `en-GB`); without it
    /// `xk.locale`. Checked against `common.schema.json#/$defs/locale` ([`is_locale_tag`]) when
    /// serialized and read.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "ser_locale",
        deserialize_with = "de_locale"
    )]
    pub locale: Option<String>,
}

impl DatetimeSettings {
    /// No settings: the browser's zone and the locale's defaults.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The time zone (an IANA name the application validated, or `UTC`).
    #[must_use]
    pub fn time_zone(mut self, zone: impl Into<String>) -> Self {
        self.time_zone = Some(zone.into());
        self
    }

    /// The hour cycle.
    #[must_use]
    pub fn hour_cycle(mut self, cycle: HourCycle) -> Self {
        self.hour_cycle = Some(cycle);
        self
    }

    /// The date style.
    #[must_use]
    pub fn date_style(mut self, style: DateStyle) -> Self {
        self.date_style = Some(style);
        self
    }

    /// D252: the formatting locale of dates and times (`uk`, `en-GB`), apart from the
    /// interface language. Take it from the actor's stored setting or the app default,
    /// never from a request parameter.
    ///
    /// ```
    /// use xitekit_core::{DateStyle, DatetimeSettings};
    ///
    /// let settings = DatetimeSettings::new().locale("uk").date_style(DateStyle::Numeric);
    /// let json = serde_json::to_value(settings).unwrap();
    /// assert_eq!(json, serde_json::json!({"dateStyle": "numeric", "locale": "uk"}));
    /// ```
    #[must_use]
    pub fn locale(mut self, locale: impl Into<String>) -> Self {
        self.locale = Some(locale.into());
        self
    }
}

/// Whether `tag` fits `common.schema.json#/$defs/locale` (`^[a-z]{2,3}(-[A-Z]{2})?$`): a
/// language, optionally with a region (`uk`, `en-GB`).
#[must_use]
pub fn is_locale_tag(tag: &str) -> bool {
    let (language, region) = match tag.split_once('-') {
        Some((language, region)) => (language, Some(region)),
        None => (tag, None),
    };
    (2..=3).contains(&language.len())
        && language.bytes().all(|b| b.is_ascii_lowercase())
        && region.is_none_or(|region| {
            region.len() == 2 && region.bytes().all(|b| b.is_ascii_uppercase())
        })
}

#[allow(clippy::ref_option)]
fn ser_locale<S: Serializer>(tag: &Option<String>, serializer: S) -> Result<S::Ok, S::Error> {
    match tag {
        Some(tag) if !is_locale_tag(tag) => Err(serde::ser::Error::custom(format!(
            "`{}` is not a locale (D252)",
            tag.escape_debug()
        ))),
        Some(tag) => serializer.serialize_str(tag),
        None => serializer.serialize_none(),
    }
}

fn de_locale<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let tag = Option::<String>::deserialize(deserializer)?;
    match tag {
        Some(tag) if !is_locale_tag(&tag) => Err(serde::de::Error::custom(format!(
            "`{}` is not a locale (D252)",
            tag.escape_debug()
        ))),
        tag => Ok(tag),
    }
}

/// Whether `zone` fits `datetimeSettings.timeZone`
/// (`^(UTC|[A-Za-z][A-Za-z0-9_+-]*(/[A-Za-z0-9_+-]+){1,2})$`, at most 64 characters). It
/// checks the shape only: validate a zone against the tz database before storing it.
#[must_use]
pub fn is_time_zone_name(zone: &str) -> bool {
    if zone.len() > 64 {
        return false;
    }
    if zone == "UTC" {
        return true;
    }
    let part_ok = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-'))
    };
    let parts: Vec<&str> = zone.split('/').collect();
    (2..=3).contains(&parts.len())
        && parts[0]
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
        && parts.iter().all(|part| part_ok(part))
}

#[allow(clippy::ref_option)]
fn ser_time_zone<S: Serializer>(zone: &Option<String>, serializer: S) -> Result<S::Ok, S::Error> {
    match zone {
        Some(zone) if !is_time_zone_name(zone) => Err(serde::ser::Error::custom(format!(
            "`{}` is not a time zone name (D88)",
            zone.escape_debug()
        ))),
        Some(zone) => serializer.serialize_str(zone),
        None => serializer.serialize_none(),
    }
}

fn de_time_zone<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let zone = Option::<String>::deserialize(deserializer)?;
    match zone {
        Some(zone) if !is_time_zone_name(&zone) => Err(serde::de::Error::custom(format!(
            "`{}` is not a time zone name (D88)",
            zone.escape_debug()
        ))),
        zone => Ok(zone),
    }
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
            user_menu: None,
            palette: None,
            datetime: None,
            head: None,
            session: None,
            password_confirmation: None,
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

    /// The user dropdown entries (D86); authorize them first ([`UserMenu::authorize`]).
    #[must_use]
    pub fn user_menu(mut self, menu: UserMenu) -> Self {
        self.user_menu = Some(menu);
        self
    }

    /// The command palette server search (D79).
    #[must_use]
    pub fn palette(mut self, palette: PaletteSettings) -> Self {
        self.palette = Some(palette);
        self
    }

    /// Time zone, hour cycle and date style of instants (D88).
    #[must_use]
    pub fn datetime(mut self, datetime: DatetimeSettings) -> Self {
        self.datetime = Some(datetime);
        self
    }

    /// The idle-session warning (D244); kept only for a signed-in actor on an `app` page.
    #[must_use]
    pub fn session(mut self, session: SessionSettings) -> Self {
        self.session = Some(session);
        self
    }

    /// Turn on the password confirmation dialog (D253); kept only for a signed-in actor on an
    /// `app` page. Leave it off in an impersonated session and for an actor without a password.
    #[must_use]
    pub fn password_confirmation(mut self) -> Self {
        self.password_confirmation = Some(true);
        self
    }

    /// The document head (D125): set the application name, title template and theme colour
    /// here once per app, and the title and description per page with
    /// [`Page::head`](crate::Page::head).
    #[must_use]
    pub fn head(mut self, head: Head) -> Self {
        self.head = Some(head);
        self
    }

    /// Why these props may not be sent, if they may not: `head.robots: index` without a
    /// `guest` layout (D125 item 3). A layout-less page is not indexed either.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if self.password_confirmation == Some(false) {
            return Some("xk.passwordConfirmation is `true` or absent (D253)".to_owned());
        }
        let indexed = self
            .head
            .as_ref()
            .is_some_and(|head| head.robots == Some(Robots::Index));
        let guest = self
            .layout
            .as_ref()
            .is_some_and(|layout| layout.kind == crate::LayoutKind::Guest);
        (indexed && !guest).then(|| {
            "head.robots `index` needs a `guest` layout; only public guest pages are indexed (D125)"
                .to_owned()
        })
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

#[allow(clippy::trivially_copy_pass_by_ref)]
fn checked_i18n_ref<S: Serializer>(
    dictionary: &&BTreeMap<String, String>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    checked_i18n(dictionary, serializer)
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
    /// `notifications.schema.json#/$defs/settings/channel`:
    /// `^private-(?!encrypted-|xk\.run\.)[a-z0-9_.-]+$`.
    mod channel_name: Option<String> = |channel| {
        channel
            .as_deref()
            .filter(|channel| !is_private_channel(channel))
            .map(|channel| format!("`{}` is not a private channel name", channel.escape_debug()))
    };
}

/// `^private-(?!encrypted-|xk\.run\.)[a-z0-9_.-]+$` (D82, D137 amended), without lookaround:
/// never a run channel (`private-xk.run.…`, D132) nor an encrypted one, whose prefix a
/// broadcast endpoint strips before matching its rules.
fn is_private_channel(channel: &str) -> bool {
    channel.strip_prefix("private-").is_some_and(|rest| {
        !rest.is_empty()
            && !rest.starts_with("encrypted-")
            && !rest.starts_with("xk.run.")
            && rest.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-')
            })
    })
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

/// [`SharedProps`] as sent: the signed-in-only keys dropped for guests and non-app layouts.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SharedPropsWire<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    menu: Option<&'a Menu>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_menu: Option<&'a UserMenu>,
    #[serde(skip_serializing_if = "Option::is_none")]
    layout: Option<std::borrow::Cow<'a, Layout>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    page: Option<&'a PageChrome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    notify: Option<&'a Vec<Toast>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    notifications: Option<&'a NotificationSettings>,
    #[serde(serialize_with = "checked_i18n_ref")]
    i18n: &'a BTreeMap<String, String>,
    locale: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    locales: Option<&'a Vec<LocaleOption>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user: Option<&'a Option<SharedUser>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    palette: Option<&'a PaletteSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    datetime: Option<&'a DatetimeSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    head: Option<&'a Head>,
    #[serde(skip_serializing_if = "Option::is_none")]
    session: Option<&'a SessionSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    password_confirmation: Option<bool>,
}

impl Serialize for SharedProps {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        let signed_in_app = matches!(self.user, Some(Some(_)))
            && self
                .layout
                .as_ref()
                .is_some_and(|layout| layout.kind == crate::LayoutKind::App);
        let layout = self.layout.as_ref().map(|layout| {
            let versioned = layout
                .brand
                .as_ref()
                .is_some_and(|brand| brand.version.is_some());
            if signed_in_app || !versioned {
                std::borrow::Cow::Borrowed(layout)
            } else {
                let mut layout = layout.clone();
                if let Some(brand) = layout.brand.as_mut() {
                    brand.version = None;
                }
                std::borrow::Cow::Owned(layout)
            }
        });
        SharedPropsWire {
            menu: self.menu.as_ref(),
            user_menu: self.user_menu.as_ref().filter(|_| signed_in_app),
            layout,
            page: self.page.as_ref(),
            notify: self.notify.as_ref(),
            notifications: self
                .notifications
                .as_ref()
                .filter(|_| matches!(self.user, Some(Some(_)))),
            i18n: &self.i18n,
            locale: &self.locale,
            locales: self.locales.as_ref(),
            user: self.user.as_ref(),
            palette: self.palette.as_ref().filter(|_| signed_in_app),
            datetime: self.datetime.as_ref(),
            head: self.head.as_ref(),
            session: self.session.as_ref().filter(|_| signed_in_app),
            password_confirmation: self.password_confirmation.filter(|_| signed_in_app),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SharedProps {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let shared = SharedProps::deserialize(deserializer)?;
        match shared.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(shared),
        }
    }
}

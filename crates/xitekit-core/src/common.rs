//! Shared definitions from `common.schema.json`.

use std::collections::BTreeMap;
use std::fmt;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::number::{SafeInt, checked, int_or_string, safe_u64_opt};
use crate::serde_util::wire_enum;

/// The contract generation marker `$v`, always `1`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct SchemaVersion;

impl Serialize for SchemaVersion {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(1)
    }
}

impl<'de> Deserialize<'de> for SchemaVersion {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match u64::deserialize(deserializer)? {
            1 => Ok(Self),
            other => Err(D::Error::custom(format!(
                "unsupported `$v` {other}, expected 1"
            ))),
        }
    }
}

/// Primary key of a row or model: an integer or a non-empty string.
///
/// Integers beyond ±(2^53 − 1) become string keys (see [`crate::number`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Key {
    /// Integer key, a safe integer.
    Int(SafeInt),
    /// String key (1..=191 characters).
    Str(String),
}

macro_rules! key_from_int {
    ($($t:ty),*) => {$(
        impl From<$t> for Key {
            fn from(value: $t) -> Self {
                int_or_string(value).map_or_else(Self::Str, Self::Int)
            }
        }
    )*};
}
key_from_int!(i8, i16, i32, i64, u8, u16, u32, u64, isize, usize);

impl From<SafeInt> for Key {
    fn from(value: SafeInt) -> Self {
        Self::Int(value)
    }
}

impl From<&str> for Key {
    fn from(value: &str) -> Self {
        Self::Str(value.to_owned())
    }
}

impl From<String> for Key {
    fn from(value: String) -> Self {
        Self::Str(value)
    }
}

/// A link that failed the shared href rule (`common.schema.json#/$defs/href`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidHref(pub String);

impl fmt::Display for InvalidHref {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` is not an allowed link: use an app-relative path, `?query`, `#fragment`, \
             http(s)://, mailto: or tel:, without whitespace or control characters",
            self.0.escape_debug()
        )
    }
}

impl std::error::Error for InvalidHref {}

/// Checks `href` against the rule every link in the contract shares
/// (`common.schema.json#/$defs/href`):
///
/// - it starts with `/` (but not `//` or `/\`), `?`, `#`, `http://`, `https://`, `mailto:` or
///   `tel:`, so `javascript:`, `data:`, other schemes and protocol-relative links fail;
/// - it has no control character (C0, DEL, C1) and no whitespace anywhere, including tab, CR,
///   LF, NBSP, U+2028 and U+FEFF (URL parsers strip tab and newline, so `/\t/host` would become
///   `//host`); spaces are sent as `%20`;
/// - it is 1 to 2048 characters long.
///
/// ```
/// use xitekit_core::check_href;
///
/// assert!(check_href("/admin/items?filter[status]=open").is_ok());
/// assert!(check_href("mailto:team@example.test").is_ok());
/// assert!(check_href("javascript:alert(1)").is_err());
/// assert!(check_href("//evil.example").is_err());
/// assert!(check_href("/\t/evil.example").is_err());
/// ```
///
/// # Errors
///
/// [`InvalidHref`] when the rule is broken.
pub fn check_href(href: &str) -> Result<(), InvalidHref> {
    let forbidden = |c: char| c.is_control() || c.is_whitespace() || c == '\u{feff}';
    let length = href.chars().count();
    let allowed_start = match href.strip_prefix('/') {
        Some(rest) => !rest.starts_with(['/', '\\']),
        None => ["?", "#", "http://", "https://", "mailto:", "tel:"]
            .iter()
            .any(|prefix| href.starts_with(prefix)),
    };
    if (1..=2048).contains(&length) && allowed_start && !href.chars().any(forbidden) {
        Ok(())
    } else {
        Err(InvalidHref(href.to_owned()))
    }
}

/// A link (`common.schema.json#/$defs/href`): every `href`, redirect, logo, avatar and media URL
/// in the contract.
///
/// Builders accept any string; the rule ([`check_href`]) is checked when the value is
/// serialized, which fails instead of sending `javascript:`, `data:`, `//host` or a link with
/// control characters, and when it is deserialized.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Href(String);

impl Href {
    /// A link; checked when serialized. Use [`Href::parse`] to check it now.
    pub fn new(href: impl Into<String>) -> Self {
        Self(href.into())
    }

    /// A checked link.
    ///
    /// # Errors
    ///
    /// [`InvalidHref`] when `href` breaks the shared href rule.
    pub fn parse(href: impl Into<String>) -> Result<Self, InvalidHref> {
        let href = href.into();
        check_href(&href)?;
        Ok(Self(href))
    }

    /// The link.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::ops::Deref for Href {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Href {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for Href {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for Href {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&String> for Href {
    fn from(value: &String) -> Self {
        Self(value.clone())
    }
}

impl PartialEq<str> for Href {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for Href {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl Serialize for Href {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        check_href(&self.0).map_err(serde::ser::Error::custom)?;
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Href {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::parse(String::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}

/// Whether `path` is a protocol endpoint (`common.schema.json#/$defs/endpoint`): one or more
/// `/`-separated segments of `A-Z a-z 0-9 . _ ~ -`, none empty, `.` or `..`, at most 2048
/// characters. So no `%`, `\`, whitespace, control character, query or fragment can move the
/// path elsewhere.
pub(crate) fn is_endpoint(path: &str) -> bool {
    let segment_ok = |segment: &str| {
        !segment.is_empty()
            && segment != "."
            && segment != ".."
            && segment
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-'))
    };
    path.len() <= 2048
        && path
            .strip_prefix('/')
            .is_some_and(|rest| rest.split('/').all(segment_ok))
}

/// `can`: UI hints computed by server policies, only booleans.
pub type Can = BTreeMap<String, bool>;

/// Breadcrumb `{title, href?}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Breadcrumb {
    /// Text.
    pub title: String,
    /// Link; the last crumb usually has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<Href>,
}

impl Breadcrumb {
    /// A crumb without a link.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            href: None,
        }
    }

    /// A crumb with a link.
    pub fn link(title: impl Into<String>, href: impl Into<Href>) -> Self {
        Self {
            title: title.into(),
            href: Some(href.into()),
        }
    }
}

/// Explicit back link `{href}`; pages use `Option<Back>` where `None` is `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Back {
    /// Target.
    pub href: Href,
}

/// Badge `{text, color?}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Badge {
    /// 1..=32 characters.
    pub text: String,
    /// Semantic color token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

impl Badge {
    /// A badge with the default color.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            color: None,
        }
    }

    /// Set the color token (`primary`, `success`, ...).
    #[must_use]
    pub fn color(mut self, color: impl Into<String>) -> Self {
        self.color = Some(color.into());
        self
    }
}

/// Choice for select, checkbox, radio and async options.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct SelectOption {
    /// String, integer or boolean.
    #[serde(serialize_with = "checked")]
    pub value: serde_json::Value,
    /// Text.
    pub label: String,
    /// Secondary text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Not selectable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,
    /// Nesting level for tree options.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<u32>,
    /// Icon token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Color token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

impl SelectOption {
    /// An option.
    pub fn new(value: impl Into<serde_json::Value>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            description: None,
            disabled: None,
            depth: None,
            icon: None,
            color: None,
        }
    }

    /// Mark the option disabled.
    #[must_use]
    pub fn disabled(mut self) -> Self {
        self.disabled = Some(true);
        self
    }
}

wire_enum! {
    /// `mask.kind`. v1 defines only `phone`.
    pub enum MaskKind {
        /// `•••• •• ` followed by the last `keep` digits.
        Phone = "phone",
    }
}

/// How a sensitive value is masked before it leaves the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Mask {
    /// Mask kind.
    pub kind: MaskKind,
    /// Digits kept at the end, 0..=8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep: Option<u8>,
}

/// Confirmation dialog shown before a command runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct ConfirmDialog {
    /// Title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Message.
    pub message: String,
    /// Confirm button label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm_label: Option<String>,
    /// Cancel button label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel_label: Option<String>,
    /// Destructive styling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub danger: Option<bool>,
}

/// `confirm`: a message, or a dialog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum Confirm {
    /// Plain message.
    Message(String),
    /// Dialog.
    Dialog(ConfirmDialog),
}

impl From<&str> for Confirm {
    fn from(value: &str) -> Self {
        Self::Message(value.to_owned())
    }
}

impl From<String> for Confirm {
    fn from(value: String) -> Self {
        Self::Message(value)
    }
}

impl From<ConfirmDialog> for Confirm {
    fn from(value: ConfirmDialog) -> Self {
        Self::Dialog(value)
    }
}

wire_enum! {
    /// `modal.mode`.
    pub enum ModalMode {
        /// Centered modal.
        Modal = "modal",
        /// Drawer.
        Slideover = "slideover",
    }
}

wire_enum! {
    /// `modal.side` of a drawer.
    pub enum ModalSide {
        /// Right.
        Right = "right",
        /// Left.
        Left = "left",
    }
}

wire_enum! {
    /// `modal.maxWidth`.
    pub enum ModalWidth {
        /// sm
        Sm = "sm",
        /// md
        Md = "md",
        /// lg
        Lg = "lg",
        /// xl
        Xl = "xl",
        /// 2xl
        Xl2 = "2xl",
        /// 3xl
        Xl3 = "3xl",
        /// 4xl
        Xl4 = "4xl",
        /// 5xl
        Xl5 = "5xl",
        /// 6xl
        Xl6 = "6xl",
        /// 7xl
        Xl7 = "7xl",
        /// full
        Full = "full",
    }
}

/// Modal and drawer presentation (§8.7).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct ModalOptions {
    /// Modal or drawer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModalMode>,
    /// Drawer side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<ModalSide>,
    /// Maximum width.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<ModalWidth>,
    /// Close on Escape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_on_escape: Option<bool>,
    /// Close on a click outside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_on_click_away: Option<bool>,
    /// Destroy the content on close.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destroy_on_close: Option<bool>,
    /// Skip the previous modal on close.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_previous: Option<bool>,
    /// Ask before closing a dirty form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm_dirty_close: Option<bool>,
}

wire_enum! {
    /// `formRef.mode`.
    pub enum FormRefMode {
        /// Modal.
        Modal = "modal",
        /// Drawer.
        Slideover = "slideover",
        /// Full page.
        Page = "page",
    }
}

/// Reference to a form opened by id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct FormRef {
    /// Form identifier.
    pub form: String,
    /// Presentation override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<FormRefMode>,
    /// Prefill map; `$q` is the current search text.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "checked"
    )]
    pub fill: Option<BTreeMap<String, serde_json::Value>>,
}

impl FormRef {
    /// A reference to form `form`.
    pub fn new(form: impl Into<String>) -> Self {
        Self {
            form: form.into(),
            mode: None,
            fill: None,
        }
    }

    /// Set the presentation.
    #[must_use]
    pub fn mode(mut self, mode: FormRefMode) -> Self {
        self.mode = Some(mode);
        self
    }
}

/// Navigate to a URL or emit a named client event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub enum ClientAction {
    /// `{url}`.
    Url(Href),
    /// `{event}`.
    Event(String),
}

/// Opaque server-signed handle for locked state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct LockedState {
    /// Token.
    pub token: String,
    /// Expiry instant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
}

/// Stored file or image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Media {
    /// Id.
    pub id: Key,
    /// URL.
    pub url: Href,
    /// Thumbnail URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<Href>,
    /// File name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// MIME type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    /// Bytes.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "safe_u64_opt"
    )]
    pub size: Option<u64>,
}

wire_enum! {
    /// Link target.
    pub enum Target {
        /// Same tab.
        SelfTab = "_self",
        /// New tab.
        Blank = "_blank",
    }
}

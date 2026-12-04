//! Shared definitions from `common.schema.json`.

use std::collections::BTreeMap;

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

/// `can`: UI hints computed by server policies, only booleans.
pub type Can = BTreeMap<String, bool>;

/// Breadcrumb `{title, href?}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Breadcrumb {
    /// Text.
    pub title: String,
    /// Link; the last crumb usually has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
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
    pub fn link(title: impl Into<String>, href: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            href: Some(href.into()),
        }
    }
}

/// Explicit back link `{href}`; pages use `Option<Back>` where `None` is `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Back {
    /// Target.
    pub href: String,
}

/// Badge `{text, color?}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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
pub enum ClientAction {
    /// `{url}`.
    Url(String),
    /// `{event}`.
    Event(String),
}

/// Opaque server-signed handle for locked state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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
pub struct Media {
    /// Id.
    pub id: Key,
    /// URL.
    pub url: String,
    /// Thumbnail URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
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

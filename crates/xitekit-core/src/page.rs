//! Props of the `Xitekit` Inertia page (`page.schema.json`, spec decisions D16 and D18).
//!
//! Every xitekit page, whatever its kind, is the Inertia component `Xitekit` with the props:
//!
//! - `schema`: the page payload, a form (auth and profile presets included), table or dashboard,
//!   told apart by `kind`;
//! - `data`: on table pages only, the first page of rows (`table-data.schema.json`); a partial
//!   reload asks for `only: ["data"]`. Dashboards carry their widget data inside `schema`;
//! - `xk`: the shared props (usually shared by the Inertia middleware);
//! - `errors`: the Inertia error bag (added by the Inertia adapter).
//!
//! No other prop belongs to a xitekit page. Error pages use the `XitekitError` component with
//! `status` and `message`.
//!
//! [`Page::layout_kind`] is the layout the page requires: `auth` for `auth.*` preset forms
//! (D18: the server must send it) and `app` for `profile.*` presets. Adapters set it in
//! `xk.layout`, over the layout the middleware shares ([`crate::SharedProps::for_page`]).

use std::collections::BTreeMap;

use serde::de::Error as _;
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::dashboard::Dashboard;
use crate::form::{Form, FormPreset};
use crate::layout::{Layout, LayoutKind};
use crate::shared::SharedProps;
use crate::table::Table;
use crate::table_data::TableData;

/// Inertia component that renders every xitekit schema page.
pub const XITEKIT_COMPONENT: &str = "Xitekit";
/// Inertia component that renders error pages (`status`, `message`).
pub const XITEKIT_ERROR_COMPONENT: &str = "XitekitError";

/// A page schema, by `kind`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum PageSchema {
    /// `kind: form` (auth and profile presets included).
    Form(Form),
    /// `kind: table`.
    Table(Table),
    /// `kind: dashboard`.
    Dashboard(Dashboard),
}

impl<'de> Deserialize<'de> for PageSchema {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        let kind = value
            .get("kind")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let parsed = match kind.as_str() {
            "form" => serde_json::from_value(value).map(Self::Form),
            "table" => serde_json::from_value(value).map(Self::Table),
            "dashboard" => serde_json::from_value(value).map(Self::Dashboard),
            other => return Err(D::Error::custom(format!("unknown page kind `{other}`"))),
        };
        parsed.map_err(D::Error::custom)
    }
}

/// Messages of one key in the Inertia error bag: a single message, as Laravel's Inertia adapter
/// sends it, or a list (the 422 `ErrorBag` shape). Which one is canonical is open in the spec
/// (open question 11); both are accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ErrorMessages {
    /// One message.
    One(String),
    /// Several messages.
    Many(Vec<String>),
}

impl ErrorMessages {
    fn is_valid(&self) -> bool {
        match self {
            Self::One(message) => !message.is_empty(),
            Self::Many(messages) => {
                !messages.is_empty() && messages.iter().all(|message| !message.is_empty())
            }
        }
    }
}

/// An error bag key: the dotted paths of `validation-error.schema.json` (`email`, `name.uk`,
/// `items.0.qty`), never brackets.
fn is_error_key(key: &str) -> bool {
    let identifier = |part: &str| {
        part.bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    };
    let index = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let locale = |part: &str| {
        let (language, region) = part.split_once('-').unwrap_or((part, ""));
        (2..=3).contains(&language.len())
            && language.bytes().all(|b| b.is_ascii_lowercase())
            && (region.is_empty()
                || (region.len() == 2 && region.bytes().all(|b| b.is_ascii_uppercase())))
            && (part.contains('-') == !region.is_empty())
    };
    let mut parts = key.split('.');
    parts.next().is_some_and(identifier)
        && parts.all(|part| identifier(part) || index(part) || locale(part))
}

/// Props of a `Xitekit` page: `{schema, data?, xk?, errors?}`.
///
/// Adapters on a framework with an Inertia middleware send `schema` and `data` from here and
/// let the middleware add `xk` and `errors`; adapters that build the whole page set them with
/// [`Page::shared`] and [`Page::errors`]. Serialization enforces the page rules: `data` exactly
/// on table pages, and an `auth.*` page never in a layout other than `auth` (D18).
///
/// ```
/// use xitekit_core::{auth, Page, SharedProps};
///
/// let page = Page::form(auth::login());
/// let props = serde_json::to_value(&page).unwrap();
/// assert_eq!(props["schema"]["preset"], "auth.login");
/// assert_eq!(page.component(), "Xitekit");
///
/// let full = page.shared(SharedProps::guest("en")).to_props().unwrap();
/// assert_eq!(full["xk"]["layout"]["kind"], "auth");
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Page {
    /// The page schema.
    pub schema: PageSchema,
    /// First page of rows, on table pages.
    pub data: Option<TableData>,
    /// Shared props, when the adapter builds them per page.
    pub xk: Option<SharedProps>,
    /// Inertia error bag, when the adapter builds it.
    pub errors: Option<BTreeMap<String, ErrorMessages>>,
}

impl Page {
    fn new(schema: PageSchema, data: Option<TableData>) -> Self {
        Self {
            schema,
            data,
            xk: None,
            errors: None,
        }
    }

    /// A form page.
    #[must_use]
    pub fn form(form: Form) -> Self {
        Self::new(PageSchema::Form(form), None)
    }

    /// A table page with its first page of rows.
    #[must_use]
    pub fn table(table: Table, data: TableData) -> Self {
        Self::new(PageSchema::Table(table), Some(data))
    }

    /// A dashboard page. Table widgets carry their own data.
    #[must_use]
    pub fn dashboard(dashboard: Dashboard) -> Self {
        Self::new(PageSchema::Dashboard(dashboard), None)
    }

    /// Table data (table pages only).
    #[must_use]
    pub fn data(mut self, data: TableData) -> Self {
        self.data = Some(data);
        self
    }

    /// Shared props `xk`, with the layout this page requires applied
    /// ([`SharedProps::for_page`]).
    #[must_use]
    pub fn shared(mut self, shared: SharedProps) -> Self {
        self.xk = Some(shared.for_page(&self));
        self
    }

    /// Inertia error bag.
    #[must_use]
    pub fn errors(mut self, errors: BTreeMap<String, ErrorMessages>) -> Self {
        self.errors = Some(errors);
        self
    }

    /// The preset of a form page.
    #[must_use]
    pub fn preset(&self) -> Option<FormPreset> {
        match &self.schema {
            PageSchema::Form(form) => form.preset,
            _ => None,
        }
    }

    /// The layout kind this page must render in, over the shared one: `auth` for a form with
    /// an `auth.*` preset (D18), `app` for a `profile.*` preset, `None` otherwise.
    ///
    /// ```
    /// use xitekit_core::{auth, LayoutKind, Page};
    ///
    /// assert_eq!(Page::form(auth::login()).layout_kind(), Some(LayoutKind::Auth));
    /// assert_eq!(Page::form(auth::profile_password()).layout_kind(), Some(LayoutKind::App));
    /// ```
    #[must_use]
    pub fn layout_kind(&self) -> Option<LayoutKind> {
        let preset = self.preset()?;
        let preset = preset.as_str();
        if preset.starts_with("auth.") {
            Some(LayoutKind::Auth)
        } else if preset.starts_with("profile.") {
            Some(LayoutKind::App)
        } else {
            None
        }
    }

    /// The bare layout of [`layout_kind`](Self::layout_kind) (`{kind}`), for pages without a
    /// shared layout.
    #[must_use]
    pub fn layout(&self) -> Option<Layout> {
        self.layout_kind().map(|kind| match kind {
            LayoutKind::Auth => Layout::auth(),
            LayoutKind::Guest => Layout::guest(),
            _ => Layout::app(),
        })
    }

    /// The Inertia component, `Xitekit`.
    #[must_use]
    pub const fn component(&self) -> &'static str {
        XITEKIT_COMPONENT
    }

    /// The props as a JSON object.
    ///
    /// # Errors
    ///
    /// Fails when an entry gated with `.can(..)` was not resolved with `authorize`, or when a
    /// value breaks a contract rule the types check (see [`crate::number`], [`crate::Href`]).
    pub fn to_props(
        &self,
    ) -> Result<serde_json::Map<String, serde_json::Value>, serde_json::Error> {
        match serde_json::to_value(self)? {
            serde_json::Value::Object(map) => Ok(map),
            _ => Err(<serde_json::Error as serde::ser::Error>::custom(
                "page props must be an object",
            )),
        }
    }

    /// The page rules: `data` exactly on table pages, an `auth.*` page in the `auth` layout,
    /// error bag keys and messages.
    fn problem(&self) -> Option<String> {
        let is_table = matches!(self.schema, PageSchema::Table(_));
        if is_table && self.data.is_none() {
            return Some("a table page needs `data`".into());
        }
        if !is_table && self.data.is_some() {
            return Some("only table pages carry `data`".into());
        }
        if self.layout_kind() == Some(LayoutKind::Auth)
            && let Some(layout) = self.xk.as_ref().and_then(|xk| xk.layout.as_ref())
            && layout.kind != LayoutKind::Auth
        {
            return Some(format!(
                "an `auth.*` page renders in the `auth` layout, not `{}` (D18)",
                layout.kind
            ));
        }
        for (key, messages) in self.errors.iter().flatten() {
            if !is_error_key(key) {
                return Some(format!("error bag key `{key}` is not a dotted path"));
            }
            if !messages.is_valid() {
                return Some(format!("error bag key `{key}` has no message"));
            }
        }
        None
    }
}

#[derive(Serialize)]
struct PageOut<'a> {
    schema: &'a PageSchema,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<TableData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    xk: Option<&'a SharedProps>,
    #[serde(skip_serializing_if = "Option::is_none")]
    errors: Option<&'a BTreeMap<String, ErrorMessages>>,
}

impl Serialize for Page {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(S::Error::custom(problem));
        }
        // Rows only carry what the table sends: no cell of a hidden column (§6a.2).
        let data = match (&self.schema, &self.data) {
            (PageSchema::Table(table), Some(data)) => {
                Some(table.visible_data(data).map_err(S::Error::custom)?)
            }
            _ => None,
        };
        PageOut {
            schema: &self.schema,
            data,
            xk: self.xk.as_ref(),
            errors: self.errors.as_ref(),
        }
        .serialize(serializer)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PageIn {
    schema: PageSchema,
    #[serde(default)]
    data: Option<TableData>,
    #[serde(default)]
    xk: Option<SharedProps>,
    #[serde(default)]
    errors: Option<BTreeMap<String, ErrorMessages>>,
}

impl<'de> Deserialize<'de> for Page {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = PageIn::deserialize(deserializer)?;
        let page = Self {
            schema: wire.schema,
            data: wire.data,
            xk: wire.xk,
            errors: wire.errors,
        };
        match page.problem() {
            Some(problem) => Err(D::Error::custom(problem)),
            None => Ok(page),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_error_key;

    #[test]
    fn error_keys() {
        for good in ["email", "name.uk", "items.0.qty", "title.pt-BR", "_x.y_1"] {
            assert!(is_error_key(good), "{good}");
        }
        for bad in ["", "items[0]", "0.name", "a..b", "a.", "name.pt-br", "a-b"] {
            assert!(!is_error_key(bad), "{bad}");
        }
    }
}

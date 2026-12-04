//! Props of the `Xitekit` Inertia page component.
//!
//! Every kind renders with one Inertia component, `Xitekit`, and the props `schema` (the page
//! payload: a form, table or dashboard with its `kind`), `xk` (shared props, usually shared by
//! the Inertia middleware) and `errors` (added by the Inertia adapter). Dashboards carry the data
//! of their table widgets inside `schema`. A table *page* needs its rows outside the cached
//! schema; they travel in the prop `table` (`{rows, meta}`), so `only: ['table']` reloads data
//! without the schema (§1.2; see the R2a questions). Error pages use the `XitekitError`
//! component with `status` and `message`.
//!
//! [`Page::layout`] is the layout the page requires: `auth` for `auth.*` preset forms (D15).
//! Adapters put it in `xk.layout`, over the layout the middleware shares.

use serde::de::Error as _;
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::dashboard::Dashboard;
use crate::form::Form;
use crate::layout::Layout;
use crate::table::Table;
use crate::table_data::TableData;

/// Inertia component that renders every xitekit schema page.
pub const XITEKIT_COMPONENT: &str = "Xitekit";
/// Inertia component that renders error pages (`status`, `message`).
pub const XITEKIT_ERROR_COMPONENT: &str = "XitekitError";

/// A page schema, by `kind`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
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

/// Props of a `Xitekit` page: `{schema, table?}`.
///
/// ```
/// use xitekit_core::{auth, Page};
///
/// let page = Page::form(auth::login());
/// let props = serde_json::to_value(&page).unwrap();
/// assert_eq!(props["schema"]["preset"], "auth.login");
/// assert_eq!(page.component(), "Xitekit");
/// ```
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Page {
    /// The page schema.
    pub schema: PageSchema,
    /// Table data (`{rows, meta}`) for a table page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<TableData>,
}

impl Page {
    /// A form page.
    #[must_use]
    pub fn form(form: Form) -> Self {
        Self {
            schema: PageSchema::Form(form),
            table: None,
        }
    }

    /// A table page with its data.
    #[must_use]
    pub fn table(table: Table, data: TableData) -> Self {
        Self {
            schema: PageSchema::Table(table),
            table: Some(data),
        }
    }

    /// A dashboard page. Table widgets carry their own data.
    #[must_use]
    pub fn dashboard(dashboard: Dashboard) -> Self {
        Self {
            schema: PageSchema::Dashboard(dashboard),
            table: None,
        }
    }

    /// Table data.
    #[must_use]
    pub fn data(mut self, data: TableData) -> Self {
        self.table = Some(data);
        self
    }

    /// The layout this page must render in, over the shared one: `auth` for a form with an
    /// `auth.*` preset (spec D15: servers send `auth` for auth presets), `None` otherwise.
    ///
    /// ```
    /// use xitekit_core::{auth, LayoutKind, Page};
    ///
    /// assert_eq!(Page::form(auth::login()).layout().unwrap().kind, LayoutKind::Auth);
    /// assert!(Page::form(auth::profile_password()).layout().is_none());
    /// ```
    #[must_use]
    pub fn layout(&self) -> Option<Layout> {
        match &self.schema {
            PageSchema::Form(form)
                if form
                    .preset
                    .is_some_and(|preset| preset.as_str().starts_with("auth.")) =>
            {
                Some(Layout::auth())
            }
            _ => None,
        }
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
    /// Fails when an entry gated with `.can(..)` was not resolved with `authorize`.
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
}

#[derive(Serialize)]
struct PageWire<'a> {
    schema: &'a PageSchema,
    #[serde(skip_serializing_if = "Option::is_none")]
    table: Option<TableData>,
}

impl Serialize for Page {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // Rows only carry what the table sends: no cell of a hidden column (§6a.2).
        let table = match (&self.schema, &self.table) {
            (PageSchema::Table(table), Some(data)) => {
                Some(table.visible_data(data).map_err(S::Error::custom)?)
            }
            (_, data) => data.clone(),
        };
        PageWire {
            schema: &self.schema,
            table,
        }
        .serialize(serializer)
    }
}

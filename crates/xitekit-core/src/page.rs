//! Props of the `Xitekit` Inertia page (`page.schema.json`, spec decisions D16 and D18).
//!
//! Every xitekit page, whatever its kind, is the Inertia component `Xitekit` with the props:
//!
//! - `schema`: the page payload, a form (auth and profile presets included), table, dashboard or
//!   detail page (D54),
//!   told apart by `kind`;
//! - `data`: on table pages only, the first page of rows (`table-data.schema.json`); a partial
//!   reload asks for `only: ["data"]`. Dashboards carry their widget data inside `schema`;
//! - `xk`: the shared props (usually shared by the Inertia middleware);
//! - `errors`: the Inertia error bag (added by the Inertia adapter), one message string per
//!   dotted key (D23; the 422 body keeps lists, [`crate::ValidationError::page_errors`] joins
//!   them).
//!
//! No other prop belongs to a xitekit page. A partial reload (Inertia `only: ["data"]`)
//! answers the same envelope with props reduced to `data` and/or `errors`
//! ([`PartialProps`], [`Page::partial`]). Error pages use the `XitekitError` component with
//! [`crate::ErrorProps`] (D127).
//!
//! [`Page::layout_kind`] is the layout the page requires: `auth` for `auth.*` preset forms
//! (D18: the server must send it) and `app` for `profile.*` presets. Adapters set it in
//! `xk.layout`, over the layout the middleware shares ([`crate::SharedProps::for_page`]).

use std::collections::BTreeMap;

use serde::de::Error as _;
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::dashboard::Dashboard;
use crate::detail::Detail;
use crate::error::is_error_key;
use crate::field::HiddenFields;
use crate::form::{Form, FormPreset};
use crate::head::{Head, Robots};
use crate::layout::{Layout, LayoutKind, PageChrome};
use crate::shared::SharedProps;
use crate::table::Table;
use crate::table_data::TableData;

/// Inertia component that renders every xitekit schema page.
pub const XITEKIT_COMPONENT: &str = "Xitekit";
/// Inertia component that renders error pages ([`crate::ErrorProps`], D127).
pub const XITEKIT_ERROR_COMPONENT: &str = "XitekitError";

/// A page schema, by `kind`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
#[non_exhaustive]
// One schema per response; boxing the variants would only change the public API.
#[allow(clippy::large_enum_variant)]
pub enum PageSchema {
    /// `kind: form` (auth and profile presets included).
    Form(Form),
    /// `kind: table`.
    Table(Table),
    /// `kind: dashboard`.
    Dashboard(Dashboard),
    /// `kind: detail` (D54).
    Detail(Detail),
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
            "detail" => serde_json::from_value(value).map(Self::Detail),
            other => return Err(D::Error::custom(format!("unknown page kind `{other}`"))),
        };
        parsed.map_err(D::Error::custom)
    }
}

/// The Inertia error bag of a page (`page.schema.json#/$defs/errors`, D23): each dotted key
/// (`password`, `items.0.name`) has ONE non-empty message string. Several messages of a key are
/// joined with a single space before sending ([`crate::ValidationError::page_errors`],
/// [`crate::join_messages`]); the 422 body keeps a list per key.
pub type PageErrors = BTreeMap<String, String>;

/// Why an error bag breaks `page.schema.json#/$defs/errors`, if it does.
pub(crate) fn errors_problem(errors: &PageErrors) -> Option<String> {
    errors.iter().find_map(|(key, message)| {
        if !is_error_key(key) {
            Some(format!("error bag key `{key}` is not a dotted path"))
        } else if message.is_empty() {
            Some(format!("error bag key `{key}` has no message"))
        } else {
            None
        }
    })
}

/// A page that breaks a rule of `page.schema.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidPage(pub String);

impl std::fmt::Display for InvalidPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InvalidPage {}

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
    pub errors: Option<PageErrors>,
    /// Breadcrumbs and back link of this page (`xk.page`), set with [`Page::chrome`].
    pub chrome: Option<PageChrome>,
    /// This page's document head fields (`xk.head`), set with [`Page::head`].
    pub head: Option<Head>,
}

impl Page {
    fn new(schema: PageSchema, data: Option<TableData>) -> Self {
        Self {
            schema,
            data,
            xk: None,
            errors: None,
            chrome: None,
            head: None,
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

    /// A detail page (D54): one record, read-only.
    #[must_use]
    pub fn detail(detail: Detail) -> Self {
        Self::new(PageSchema::Detail(detail), None)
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

    /// This page's document head (D125), usually its title and description. The fields it
    /// sets replace those of the shared head ([`SharedProps::head`]), field by field: with
    /// shared props on the page ([`Page::shared`]) they are merged into its `xk.head`; without
    /// them the adapter sends them as page props (`xk.head.title`, ..), which Inertia merges
    /// into the shared `xk` (`xitekit_laravel_rust::render`).
    ///
    /// `robots: index` on an `auth.*` or `profile.*` page fails the render, and with a shared
    /// layout other than `guest` the page fails when serialized
    /// ([`SharedProps::problem`]). Without shared props on the page the merged head is checked
    /// only by `xitekit_laravel_rust::DocumentHead`, so install it. A page cannot unset a shared
    /// field: share only the app-wide ones (application name, template, theme colour).
    ///
    /// ```
    /// use xitekit_core::{Dashboard, Head, Page, SharedProps};
    ///
    /// let shared = SharedProps::guest("en").head(Head::new().app_name("Acme"));
    /// let page = Page::dashboard(Dashboard::new("home"))
    ///     .head(Head::new().title("Key figures"))
    ///     .shared(shared);
    /// let props = page.to_props().unwrap();
    /// assert_eq!(props["xk"]["head"]["appName"], "Acme");
    /// assert_eq!(props["xk"]["head"]["title"], "Key figures");
    /// ```
    #[must_use]
    pub fn head(mut self, head: Head) -> Self {
        self.head = Some(head);
        self
    }

    /// Breadcrumbs and back link of this page (`xk.page`, `layout.schema.json#/$defs/page`),
    /// on any page: a table or dashboard page has no `back` of its own, and a form page may
    /// use this as well as its `page.back`. With shared props ([`Page::shared`]) they are sent
    /// as their `page`; without them the adapter sends `xk.page` as a page prop, merged into
    /// the shared `xk` (`xitekit_laravel_rust::render`).
    ///
    /// ```
    /// use xitekit_core::{Back, Column, Page, PageChrome, SharedProps, Table, TableData, TableMeta};
    ///
    /// let table = Table::new("items").column(Column::text("name"));
    /// let page = Page::table(table, TableData::new(Vec::new(), TableMeta::paginate(1, 25, 0)))
    ///     .chrome(PageChrome::new().back(Back::new("/admin")))
    ///     .shared(SharedProps::guest("en"));
    /// let props = page.to_props().unwrap();
    /// assert_eq!(props["xk"]["page"]["back"]["href"], "/admin");
    /// ```
    #[must_use]
    pub fn chrome(mut self, chrome: PageChrome) -> Self {
        self.chrome = Some(chrome);
        self
    }

    /// Inertia error bag, one message per key (D23). On a form page, the keys of fields that
    /// are not sent (hidden, or gated with `.can(..)` and not granted) are dropped when the
    /// page is serialized, so an error never names a hidden field. Errors an Inertia
    /// middleware adds on its own (flashed by a failed submit) do not pass through here: a
    /// handler must not validate fields the actor may not see.
    #[must_use]
    pub fn errors(mut self, errors: PageErrors) -> Self {
        self.errors = Some(errors);
        self
    }

    /// The errors of the invalid filter values `query` dropped
    /// ([`TableQuery::page_errors`](crate::TableQuery::page_errors), D48), added to the page's
    /// error bag; nothing when the query had none.
    #[must_use]
    pub fn query_errors(mut self, query: &crate::TableQuery) -> Self {
        if let Some(errors) = query.page_errors() {
            self.errors
                .get_or_insert_with(PageErrors::new)
                .extend(errors);
        }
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

    /// The props of a partial reload of this page (Inertia `only: [...]`): `data` (table pages)
    /// when `only` names it, and `errors` (`{}` without errors) whatever `only` names (D33: a
    /// server sends the error bag with every Inertia response, so an earlier bag never stays
    /// in the page). The rows go through the same checks as a full visit
    /// ([`Table::visible_data`]), so no hidden column reaches the wire.
    ///
    /// ```
    /// use xitekit_core::{Column, Page, Table, TableData, TableMeta};
    ///
    /// let table = Table::new("items").column(Column::text("name"));
    /// let page = Page::table(table, TableData::new(Vec::new(), TableMeta::paginate(1, 25, 0)));
    /// let partial = serde_json::to_value(page.partial(&["data"]).unwrap()).unwrap();
    /// assert!(partial.get("data").is_some() && partial.get("schema").is_none());
    /// assert_eq!(partial["errors"], serde_json::json!({}));
    /// assert!(page.partial(&["schema"]).is_err());
    /// ```
    ///
    /// # Errors
    ///
    /// [`InvalidPage`] when `only` names another prop (`schema` and `xk` are never reloaded
    /// partially), when `only` is empty or names only `data` on a page without rows (next to
    /// `errors`, `data` is left out there), or when the page or its rows break a rule.
    pub fn partial(&self, only: &[&str]) -> Result<PartialProps, InvalidPage> {
        if let Some(problem) = self.problem() {
            return Err(InvalidPage(problem));
        }
        if let Some(other) = only
            .iter()
            .find(|name| !matches!(**name, "data" | "errors"))
        {
            return Err(InvalidPage(format!(
                "a partial reload carries only `data` and `errors`, not `{}`",
                other.escape_debug()
            )));
        }
        if only.is_empty() {
            return Err(InvalidPage(
                "a partial reload names `data` and/or `errors`".into(),
            ));
        }
        let data = match (&self.schema, &self.data) {
            (PageSchema::Table(table), Some(data)) if only.contains(&"data") => Some(
                table
                    .visible_data(data)
                    .map_err(|error| InvalidPage(error.0))?,
            ),
            // Nothing but `data` to reload, and no rows: refused, as before D33. Next to
            // `errors` it is left out, as it always was.
            _ if only.contains(&"data") && !only.contains(&"errors") => {
                return Err(InvalidPage("only a table page has `data` to reload".into()));
            }
            _ => None,
        };
        // D33, like Inertia's always-prop: the error bag goes with every partial reload, `{}`
        // when there are no errors.
        let errors = self.sent_errors().unwrap_or_default();
        let partial = PartialProps { data, errors };
        match partial.problem() {
            Some(problem) => Err(InvalidPage(problem)),
            None => Ok(partial),
        }
    }

    /// The error bag as sent: on a form page, without the keys of fields that are not sent
    /// (hidden, or gated and unresolved) and their `_confirmation` inputs (§6a.6), whose first
    /// segment would name them.
    fn sent_errors(&self) -> Option<PageErrors> {
        let errors = self.errors.as_ref()?;
        let PageSchema::Form(form) = &self.schema else {
            return Some(errors.clone());
        };
        let hidden = HiddenFields::of(&form.fields);
        Some(
            errors
                .iter()
                .filter(|(key, _)| hidden.sends(key.split('.').next().unwrap_or_default()))
                .map(|(key, message)| (key.clone(), message.clone()))
                .collect(),
        )
    }

    /// The page rules: `data` exactly on table pages, an `auth.*` page in the `auth` layout,
    /// error bag keys and messages.
    fn problem(&self) -> Option<String> {
        if let PageSchema::Form(form) = &self.schema
            && let Some(problem) = form.label_problem(self.xk.as_ref().map(|xk| &xk.i18n))
        {
            return Some(problem);
        }
        let is_table = matches!(self.schema, PageSchema::Table(_));
        if is_table && self.data.is_none() {
            return Some("a table page needs `data`".into());
        }
        if !is_table && self.data.is_some() {
            return Some("only table pages carry `data`".into());
        }
        if let Some(problem) = self.head.as_ref().and_then(Head::problem) {
            return Some(problem);
        }
        // D125: `index` only on guest pages; an `auth.*` or `profile.*` page never is one.
        let indexed =
            |head: Option<&Head>| head.is_some_and(|head| head.robots == Some(Robots::Index));
        if let Some(kind) = self.layout_kind().filter(|kind| *kind != LayoutKind::Guest)
            && (indexed(self.head.as_ref())
                || indexed(self.xk.as_ref().and_then(|xk| xk.head.as_ref())))
        {
            return Some(format!(
                "head.robots `index` on an `{kind}` page; only public guest pages are indexed (D125)"
            ));
        }
        // D18: with the shared props on the page, an `auth.*` page names the `auth` layout.
        // Without `xk` the adapter's middleware adds it ([`Page::layout_kind`]).
        if self.layout_kind() == Some(LayoutKind::Auth)
            && let Some(xk) = &self.xk
        {
            match &xk.layout {
                None => {
                    return Some(
                        "an `auth.*` page needs `xk.layout` with kind `auth` (D18)".into(),
                    );
                }
                Some(layout) if layout.kind != LayoutKind::Auth => {
                    return Some(format!(
                        "an `auth.*` page renders in the `auth` layout, not `{}` (D18)",
                        layout.kind
                    ));
                }
                Some(_) => {}
            }
        }
        self.errors.as_ref().and_then(errors_problem)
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
    errors: Option<PageErrors>,
}

impl Serialize for Page {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        crate::form::in_page(|| self.serialize_page(serializer))
    }
}

impl Page {
    fn serialize_page<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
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
        // The page's own chrome replaces the shared one; its head fields replace the shared
        // ones.
        let xk = match (&self.xk, &self.chrome, &self.head) {
            (Some(xk), None, None) => Some(std::borrow::Cow::Borrowed(xk)),
            (Some(xk), chrome, head) => {
                let mut xk = xk.clone();
                if let Some(chrome) = chrome {
                    xk.page = Some(chrome.clone());
                }
                if let Some(head) = head {
                    xk.head = Some(match xk.head.take() {
                        Some(shared) => head.clone().over(&shared),
                        None => head.clone(),
                    });
                }
                Some(std::borrow::Cow::Owned(xk))
            }
            (None, ..) => None,
        };
        PageOut {
            schema: &self.schema,
            data,
            xk: xk.as_deref(),
            errors: self.sent_errors(),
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
    errors: Option<PageErrors>,
}

impl<'de> Deserialize<'de> for Page {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // The page checks its form's labels itself, with its own `xk.i18n` rows (D112 item 3).
        let wire = crate::form::in_page(|| PageIn::deserialize(deserializer))?;
        let page = Self {
            schema: wire.schema,
            data: wire.data,
            xk: wire.xk,
            errors: wire.errors,
            chrome: None,
            head: None,
        };
        match page.problem() {
            Some(problem) => Err(D::Error::custom(problem)),
            None => Ok(page),
        }
    }
}

/// Props of a partial reload of a `Xitekit` page (`page.schema.json#/$defs/partialProps`):
/// `errors` always (`{}` without errors, D68) and `data` (the rows of a table page) when
/// reloaded, nothing else. `schema` and `xk` are not sent.
///
/// Built from the full page with [`Page::partial`], so the rows pass the same checks as on a
/// full visit; reading one checks the error bag and the rows.
#[derive(Debug, Clone, PartialEq)]
pub struct PartialProps {
    data: Option<TableData>,
    errors: PageErrors,
}

impl PartialProps {
    /// The rows, when reloaded.
    #[must_use]
    pub fn data(&self) -> Option<&TableData> {
        self.data.as_ref()
    }

    /// The error bag, `{}` without errors.
    #[must_use]
    pub fn errors(&self) -> &PageErrors {
        &self.errors
    }

    fn problem(&self) -> Option<String> {
        errors_problem(&self.errors)
    }
}

#[derive(Serialize)]
struct PartialOut<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<&'a TableData>,
    errors: &'a PageErrors,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PartialIn {
    #[serde(default)]
    data: Option<TableData>,
    errors: PageErrors,
}

impl Serialize for PartialProps {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(S::Error::custom(problem));
        }
        PartialOut {
            data: self.data.as_ref(),
            errors: &self.errors,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PartialProps {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = PartialIn::deserialize(deserializer)?;
        let partial = Self {
            data: wire.data,
            errors: wire.errors,
        };
        match partial.problem() {
            Some(problem) => Err(D::Error::custom(problem)),
            None => Ok(partial),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::error::is_error_key;

    #[test]
    fn error_keys() {
        // D40: a command key with `-` carries a message; `-` stays out of later segments.
        for good in [
            "email",
            "name.uk",
            "items.0.qty",
            "title.pt-BR",
            "_x.y_1",
            "mark-paid",
        ] {
            assert!(is_error_key(good), "{good}");
        }
        for bad in [
            "",
            "items[0]",
            "0.name",
            "a..b",
            "a.",
            "name.pt-br",
            "-a",
            "a.b-c",
            "a.-b",
        ] {
            assert!(!is_error_key(bad), "{bad}");
        }
    }
}

//! The document head (D125): `shared.xk.head` and the document title chain.
//!
//! An app sets the application name, title template and theme colour once
//! ([`SharedProps::head`](crate::SharedProps::head)) and the title and description per page
//! ([`Page::head`](crate::Page::head)). The server renders the same title and tags into the
//! first visit's HTML (`xitekit_laravel_rust::DocumentHead`); [`document_title`] is the title
//! chain both sides compute.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::serde_util::{chars_between, wire_enum};

/// The template when `titleTemplate` is absent.
pub const DEFAULT_TITLE_TEMPLATE: &str = "{title} · {app}";

/// The longest page title, in code points.
pub const MAX_HEAD_TITLE: usize = 200;

/// The longest application name, in code points.
pub const MAX_HEAD_APP_NAME: usize = 100;

const MAX_TEMPLATE: usize = 100;
const MAX_DESCRIPTION: usize = 300;

wire_enum! {
    /// `head.robots` (D125 item 3).
    pub enum Robots {
        /// `<meta name="robots" content="noindex, nofollow">`.
        Noindex = "noindex",
        /// No robots tag, Open Graph on: only on public `guest` pages whose URL carries no
        /// token.
        Index = "index",
    }
}

/// `head.themeColor`: one colour, or one per colour scheme. Colours are `#rrggbb`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ThemeColor {
    /// One `<meta name="theme-color">` without `media`.
    One(String),
    /// One tag per `prefers-color-scheme`.
    Schemes(ThemeColors),
}

/// The `{light, dark}` form of [`ThemeColor`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeColors {
    /// For `prefers-color-scheme: light`.
    pub light: String,
    /// For `prefers-color-scheme: dark`.
    pub dark: String,
}

/// `shared.xk.head` (`shared-props.schema.json#/$defs/head`, D125). Every field is optional;
/// texts are plain, server-localized text without control, line-separator or bidi-override
/// characters. Checked when serialized and read ([`Head::problem`]).
///
/// A title or description never carries a masked, sensitive or reveal-only value, a token or a
/// handle; on `auth` pages it is the same for every visitor and never names the account. A
/// resource whose record labels are sensitive sends a generic title on its detail and edit
/// pages: browser history keeps entry titles after sign-out (D125 item 5).
///
/// ```
/// use xitekit_core::{Head, Robots};
///
/// let app = Head::new().app_name("Acme").theme_colors("#7c3aed", "#a78bfa");
/// let page = Head::new().title("Price requests").description("Open requests.");
/// let head = page.over(&app);
/// assert_eq!(head.app_name.as_deref(), Some("Acme"));
/// assert_eq!(head.title.as_deref(), Some("Price requests"));
/// assert!(Head::new().title("Prices").robots(Robots::Index).problem().is_none());
/// assert!(Head::new().title_template("{app}").problem().is_some());
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
// `remote = "Self"`: the derives become inherent functions wrapped by the checked impls below.
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Head {
    /// The page's own title, without the application name (1 to 200 characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The application name in the actor's locale (1 to 100 characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_name: Option<String>,
    /// `{title}` exactly once, `{app}` at most once, no other braces (at most 100
    /// characters); [`DEFAULT_TITLE_TEMPLATE`] when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_template: Option<String>,
    /// `<meta name="description">` (1 to 300 characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// `<meta name="theme-color">`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme_color: Option<ThemeColor>,
    /// Indexing: on `app` and `auth` pages `noindex` whatever this says; `index` only with a
    /// `guest` layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub robots: Option<Robots>,
}

impl Head {
    /// An empty head.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The page's own title.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// The application name.
    #[must_use]
    pub fn app_name(mut self, name: impl Into<String>) -> Self {
        self.app_name = Some(name.into());
        self
    }

    /// How title and application name combine, such as `{app}: {title}`.
    #[must_use]
    pub fn title_template(mut self, template: impl Into<String>) -> Self {
        self.title_template = Some(template.into());
        self
    }

    /// The page description.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// One theme colour, `#rrggbb`.
    #[must_use]
    pub fn theme_color(mut self, color: impl Into<String>) -> Self {
        self.theme_color = Some(ThemeColor::One(color.into()));
        self
    }

    /// One theme colour per colour scheme, `#rrggbb` each.
    #[must_use]
    pub fn theme_colors(mut self, light: impl Into<String>, dark: impl Into<String>) -> Self {
        self.theme_color = Some(ThemeColor::Schemes(ThemeColors {
            light: light.into(),
            dark: dark.into(),
        }));
        self
    }

    /// Indexing ([`Robots::Index`] only on public `guest` pages).
    #[must_use]
    pub fn robots(mut self, robots: Robots) -> Self {
        self.robots = Some(robots);
        self
    }

    /// This head with every field it leaves unset taken from `base`: a page's head over the
    /// app's.
    #[must_use]
    pub fn over(self, base: &Head) -> Self {
        Self {
            title: self.title.or_else(|| base.title.clone()),
            app_name: self.app_name.or_else(|| base.app_name.clone()),
            title_template: self.title_template.or_else(|| base.title_template.clone()),
            description: self.description.or_else(|| base.description.clone()),
            theme_color: self.theme_color.or_else(|| base.theme_color.clone()),
            robots: self.robots.or(base.robots),
        }
    }

    /// Why this head may not be sent, if it may not: a text that is empty, too long or holds a
    /// control, line-separator or bidi-override character, a template without exactly one
    /// `{title}`, with `{app}` twice or other braces, or a colour that is not `#rrggbb`.
    /// The layout rule of `robots: index` is checked with the shared props.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let text = |name: &str, value: &Option<String>, max: usize| {
            let value = value.as_deref()?;
            if !chars_between(value, 1, max) {
                return Some(format!("head.{name} has 1 to {max} characters"));
            }
            value
                .chars()
                .any(is_unsafe)
                .then(|| format!("head.{name} holds a control, line-separator or bidi character"))
        };
        text("title", &self.title, MAX_HEAD_TITLE)
            .or_else(|| text("appName", &self.app_name, MAX_HEAD_APP_NAME))
            .or_else(|| text("description", &self.description, MAX_DESCRIPTION))
            .or_else(|| self.title_template.as_deref().and_then(template_problem))
            .or_else(|| {
                let colors: Vec<&str> = match &self.theme_color {
                    None => Vec::new(),
                    Some(ThemeColor::One(color)) => vec![color],
                    Some(ThemeColor::Schemes(pair)) => vec![&pair.light, &pair.dark],
                };
                colors
                    .into_iter()
                    .any(|color| !is_hex_color(color))
                    .then(|| "head.themeColor is `#rrggbb`".to_owned())
            })
    }
}

impl Serialize for Head {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        Head::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Head {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let head = Head::deserialize(deserializer)?;
        match head.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(head),
        }
    }
}

/// The characters a head text may not hold: C0, DEL, C1, U+2028, U+2029, U+202A–U+202E and
/// U+2066–U+2069.
fn is_unsafe(c: char) -> bool {
    matches!(c, '\u{0}'..='\u{1F}' | '\u{7F}'..='\u{9F}' | '\u{2028}' | '\u{2029}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

fn is_hex_color(color: &str) -> bool {
    color.len() == 7 && color.starts_with('#') && color[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn template_problem(template: &str) -> Option<String> {
    if template.chars().count() > MAX_TEMPLATE {
        return Some(format!(
            "head.titleTemplate has at most {MAX_TEMPLATE} characters"
        ));
    }
    if template.chars().any(is_unsafe) {
        return Some("head.titleTemplate holds a control, line-separator or bidi character".into());
    }
    let (mut titles, mut apps) = (0, 0);
    let mut rest = template;
    while let Some(at) = rest.find(['{', '}']) {
        rest = &rest[at..];
        if let Some(after) = rest.strip_prefix("{title}") {
            titles += 1;
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{app}") {
            apps += 1;
            rest = after;
        } else {
            return Some("head.titleTemplate holds a brace outside `{title}` and `{app}`".into());
        }
    }
    (titles != 1 || apps > 1)
        .then(|| "head.titleTemplate holds `{title}` exactly once and `{app}` at most once".into())
}

/// The values [`document_title`] picks from, as a page sends them.
#[derive(Debug, Clone, Copy, Default)]
#[non_exhaustive]
pub struct TitleSources<'a> {
    /// The page's `shared.xk.head`.
    pub head: Option<&'a Head>,
    /// The title of the last breadcrumb.
    pub breadcrumb: Option<&'a str>,
    /// The payload's own title (form, table, dashboard, detail).
    pub payload_title: Option<&'a str>,
    /// The dictionary title: the preset's title key, or `ui.dashboard.title` for a dashboard
    /// without a title.
    pub dictionary_title: Option<&'a str>,
    /// `layout.brand.title`.
    pub brand_title: Option<&'a str>,
    /// The root template's default title (`data-xk-default`).
    pub default_title: &'a str,
}

impl<'a> TitleSources<'a> {
    /// No sources: the title is empty.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The page's head.
    #[must_use]
    pub fn head(mut self, head: &'a Head) -> Self {
        self.head = Some(head);
        self
    }

    /// The last breadcrumb's title.
    #[must_use]
    pub fn breadcrumb(mut self, title: &'a str) -> Self {
        self.breadcrumb = Some(title);
        self
    }

    /// The payload's title.
    #[must_use]
    pub fn payload_title(mut self, title: &'a str) -> Self {
        self.payload_title = Some(title);
        self
    }

    /// The dictionary title.
    #[must_use]
    pub fn dictionary_title(mut self, title: &'a str) -> Self {
        self.dictionary_title = Some(title);
        self
    }

    /// The brand title.
    #[must_use]
    pub fn brand_title(mut self, title: &'a str) -> Self {
        self.brand_title = Some(title);
        self
    }

    /// The default title.
    #[must_use]
    pub fn default_title(mut self, title: &'a str) -> Self {
        self.default_title = title;
        self
    }
}

/// The dictionary key of a page's title (D125 item 2): the preset's title key, or
/// `ui.dashboard.title` for a dashboard without a title; `None` for other pages.
#[must_use]
pub fn title_key(kind: &str, preset: Option<&str>, has_title: bool) -> Option<String> {
    match preset {
        Some("profile.edit") => Some("auth.profile.title".into()),
        Some("profile.password") => Some("auth.profile.password".into()),
        Some("profile.twofactor") => Some("auth.profile.twofactor".into()),
        Some("profile.social") => Some("auth.profile.social".into()),
        Some(preset) if preset.starts_with("auth.") => Some(format!("{preset}.title")),
        Some(_) => None,
        None => (kind == "dashboard" && !has_title).then(|| "ui.dashboard.title".into()),
    }
}

/// The shared dictionaries' text of a title key ([`title_key`]) in `locale` (`en` or `uk`, the
/// locales the renderer ships), copied from the spec's `i18n` files. A row the server sends in
/// `xk.i18n` wins over it.
#[must_use]
pub fn dictionary_title(key: &str, locale: &str) -> Option<&'static str> {
    let uk = locale == "uk" || locale.starts_with("uk-");
    let en = locale == "en" || locale.starts_with("en-");
    let (en_text, uk_text) = match key {
        "auth.login.title" => ("Sign in", "Вхід"),
        "auth.register.title" => ("Create account", "Створити обліковий запис"),
        "auth.forgot.title" => ("Forgot your password?", "Забули пароль?"),
        "auth.reset.title" => ("Reset password", "Скидання пароля"),
        "auth.verify.title" => ("Verify your email", "Підтвердіть email"),
        "auth.otp.title" => ("Enter the code", "Введіть код"),
        "auth.twofactor.title" | "auth.profile.twofactor" => {
            ("Two-factor authentication", "Двофакторна автентифікація")
        }
        "auth.profile.title" => ("Profile", "Профіль"),
        "auth.profile.password" => ("Change password", "Змінити пароль"),
        "ui.dashboard.title" => ("Dashboard", "Панель керування"),
        _ => return None,
    };
    if uk {
        Some(uk_text)
    } else if en {
        Some(en_text)
    } else {
        None
    }
}

/// The application name of the chain: `head.appName`, else the brand title, cleaned and cut
/// to 100 code points ([`head_text`]).
#[must_use]
pub fn application_name(head: Option<&Head>, brand_title: Option<&str>) -> Option<String> {
    [head.and_then(|head| head.app_name.as_deref()), brand_title]
        .into_iter()
        .find_map(|value| head_text(value?, MAX_HEAD_APP_NAME))
}

/// The page title of the chain: the first of `head.title`, the last breadcrumb, the payload
/// title and the dictionary title, cleaned and cut to 200 code points ([`head_text`]). It is
/// also `og:title` on indexed pages.
#[must_use]
pub fn page_title(sources: &TitleSources<'_>) -> Option<String> {
    [
        sources.head.and_then(|head| head.title.as_deref()),
        sources.breadcrumb,
        sources.payload_title,
        sources.dictionary_title,
    ]
    .into_iter()
    .find_map(|value| head_text(value?, MAX_HEAD_TITLE))
}

/// The document title (D125 item 2), as the server renders it into `<title>` and a renderer
/// sets it: the page title is the first of `head.title`, the last breadcrumb, the payload
/// title and the dictionary title; the application name is `head.appName`, else the brand
/// title. With both, the template (default [`DEFAULT_TITLE_TEMPLATE`]) is filled in one pass;
/// with one, that one; with neither, the default title. Pinned by
/// `fixtures/head/title/case.json`.
///
/// ```
/// use xitekit_core::{Head, TitleSources, document_title};
///
/// let head = Head::new().app_name("Acme");
/// let title = document_title(&TitleSources::new().head(&head).breadcrumb("Order 17"));
/// assert_eq!(title, "Order 17 · Acme");
/// ```
#[must_use]
pub fn document_title(sources: &TitleSources<'_>) -> String {
    let head = sources.head;
    let page = page_title(sources);
    let app = application_name(head, sources.brand_title);
    match (page, app) {
        (Some(page), Some(app)) => {
            let template = head
                .and_then(|head| head.title_template.as_deref())
                .unwrap_or(DEFAULT_TITLE_TEMPLATE);
            fill_template(template, &page, &app)
        }
        (Some(text), None) | (None, Some(text)) => text,
        (None, None) => sources.default_title.to_owned(),
    }
}

/// `{title}` and `{app}` replaced in one pass: substituted text is never rescanned.
fn fill_template(template: &str, title: &str, app: &str) -> String {
    let mut out = String::with_capacity(template.len() + title.len() + app.len());
    let mut rest = template;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some(after) = rest.strip_prefix("{title}") {
            out.push_str(title);
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{app}") {
            out.push_str(app);
            rest = after;
        } else {
            out.push('{');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// A head text as both sides clean it: unsafe characters become spaces, every run of
/// White_Space one space, the ends trimmed, cut to `limit` code points and trimmed again at
/// the end; `None` when nothing is left.
#[must_use]
pub fn head_text(value: &str, limit: usize) -> Option<String> {
    let mut text = String::with_capacity(value.len());
    let mut space = false;
    for c in value.chars() {
        if is_unsafe(c) || c.is_whitespace() {
            space = true;
        } else {
            if space {
                text.push(' ');
                space = false;
            }
            text.push(c);
        }
    }
    if space {
        text.push(' ');
    }
    // ECMAScript `trim` also strips U+FEFF, which is not White_Space.
    let trim = |c: char| c == ' ' || c == '\u{FEFF}';
    let text = text.trim_matches(trim);
    if text.is_empty() {
        return None;
    }
    let cut: String = text.chars().take(limit).collect();
    Some(cut.trim_end_matches(trim).to_owned())
}

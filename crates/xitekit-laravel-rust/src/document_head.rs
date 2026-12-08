//! D125: the document head in the first visit's HTML, and `X-Robots-Tag`.

use laravel::http::header::{CONTENT_LENGTH, HeaderName, HeaderValue};
use laravel::http::{IntoResponse, Json, Middleware, Next, Request, Response, StatusCode};
use serde_json::Value;
use xitekit_core::{
    Head, Robots, ThemeColor, TitleSources, application_name, dictionary_title, document_title,
    page_title, title_key,
};

use crate::{PageBody, inertia_body, page_body, page_data};

/// The `X-Robots-Tag` value of every answer that may not be indexed.
pub const NOINDEX: &str = "noindex, nofollow";

/// Middleware that puts a page's document head (D125) into the first visit's HTML and sends
/// `X-Robots-Tag: noindex, nofollow` where the spec requires it.
///
/// For the HTML document of a first visit (rendered on the client, as [`DropHeadProp`] sees
/// it) it reads the page's `xk.head` and:
///
/// - renders the root template's `<title>` as `<title data-xk-default="…">`, where the
///   attribute holds the default title (the application name: `head.appName`, else
///   `layout.brand.title`, else empty). On a page with `head` the title's text becomes the
///   document title of the chain ([`xitekit_core::document_title`]: `head.title`, the last
///   breadcrumb of `xk.page`, else of the payload, the payload's title, the preset's dictionary
///   title from `xk.i18n`); without `head` it keeps the framework's text. A document without
///   `<title>` gets one before `</head>`. A `data-inertia` attribute on it is dropped:
///   Inertia's head manager removes the elements it owns once the client renders, which would
///   leave the first visit with no title. A head that already holds `data-xk-head` tags only
///   loses that attribute;
/// - after the title, adds the tags of `head`, marked `data-xk-head`: `description`,
///   `theme-color` (two tags with `media` for a pair), `robots` (`noindex, nofollow`) on `app`
///   and `auth` pages and on `guest` pages with `robots: noindex`, and Open Graph (`og:title`,
///   `og:site_name`, `og:description`, `og:type`) on `guest` pages with `robots: index`.
///
/// Every value is escaped as HTML text or attribute value; nothing is injected as HTML and no
/// script is added, so the CSP holds. The kind of a page is its effective layout kind: an
/// `auth.*` preset is `auth`, a `profile.*` preset `app`, a page without a layout `guest`.
///
/// `X-Robots-Tag: noindex, nofollow` goes on every answer under `/_xk/`, every redirect and
/// error that is not a page and carries none (D163), every `app` and `auth`
/// page (first visit or Inertia visit, a partial reload without `xk` included) and every
/// `guest` page whose head says `robots: noindex`. A `guest` page without `head` or without
/// `robots` keeps whatever the app sent. An Inertia answer whose page object cannot be read (a
/// compressed body, a first visit rendered by an SSR gateway, unreadable page data) gets the
/// header too, so put this middleware inside any compression layer; with SSR, indexed pages
/// lose their tags. A page whose head breaks a spec rule, `robots: index` on a page whose
/// layout is not `guest` (a layout-less page included) among them, is answered `500` instead.
///
/// With `head`, the app emits no `description`, `robots`, `theme-color` or `og:*` tag of its
/// own (laravel-rust's `Head` defaults included). The dictionary title is the page's `xk.i18n`
/// row, else the `en` / `uk` text of the shared dictionaries ([`dictionary_title`]); for other
/// locales send `head.title` on preset pages. A page without `head` keeps the framework's
/// title text on the first visit; a client visit to it shows the default title. It writes the
/// managed tags into the HTML `<head>` only: never into Inertia's `serverHead` (an SSR gateway's
/// head) or the page object, where only the `xk.head` fields travel. The renderer manages the
/// tags on the client, and Inertia would add duplicates.
///
/// It must see the rendered page, so it goes **in front of** the Inertia middleware. Install it
/// globally (`DocumentHead::default()`, or [`DocumentHead::under`] with the prefix of
/// [`RequireXitekitHeader`]), in front of it, so the answers of global middleware under
/// `/_xk/` (the D24 `400`) carry the header too:
///
/// ```no_run
/// use laravel::prelude::*;
/// use xitekit_laravel_rust::{DocumentHead, RequireXitekitHeader};
///
/// Application::configure().with_middleware(|middleware, _| {
///     middleware.append(DocumentHead::default());
///     middleware.append(RequireXitekitHeader::under("/_xk"));
/// });
/// ```
///
/// [`DropHeadProp`]: crate::DropHeadProp
/// [`RequireXitekitHeader`]: crate::RequireXitekitHeader
#[derive(Debug, Clone)]
pub struct DocumentHead {
    prefix: String,
}

impl Default for DocumentHead {
    fn default() -> Self {
        Self::under("/_xk")
    }
}

impl DocumentHead {
    /// With the protocol prefix `prefix` (default `/_xk`), as given to
    /// [`RequireXitekitHeader::under`](crate::RequireXitekitHeader::under).
    #[must_use]
    pub fn under(prefix: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into().trim_end_matches('/').to_owned(),
        }
    }
}

impl Middleware for DocumentHead {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let path = request.path();
        let protocol = path
            .strip_prefix(self.prefix.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        let mut response = next.run(request).await;
        // A page answer this middleware cannot read (compressed) is never indexed.
        let page = page_body(response.headers()).is_some();
        if !page && inertia_body(response.headers()).is_some() {
            noindex(&mut response);
        }
        // D163: a redirect or an error is never an indexed document, whatever its route. An app
        // that wants another value sets the header itself.
        if !page
            && !response.status().is_success()
            && !response.headers().contains_key("x-robots-tag")
        {
            noindex(&mut response);
        }
        if let Some(body) = page_body(response.headers()) {
            response = match head_page(response, body).await {
                Ok(response) => response,
                Err(problem) => {
                    tracing::error!("DocumentHead: {problem}");
                    let body = serde_json::json!({ "message": "Server Error" });
                    let mut refused =
                        (StatusCode::INTERNAL_SERVER_ERROR, Json(body)).into_response();
                    noindex(&mut refused);
                    return Ok(refused);
                }
            };
        }
        if protocol {
            noindex(&mut response);
        }
        Ok(response)
    }
}

fn noindex(response: &mut Response) {
    response.headers_mut().insert(
        HeaderName::from_static("x-robots-tag"),
        HeaderValue::from_static(NOINDEX),
    );
}

/// The effective layout kind of a page (D18, D65).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    App,
    Auth,
    Guest,
}

/// What the page object says about its head.
struct PageHead {
    kind: Kind,
    head: Option<Head>,
    breadcrumb: Option<String>,
    payload_title: Option<String>,
    dictionary_title: Option<String>,
    brand_title: Option<String>,
}

impl PageHead {
    /// `None` for a page object without `xk` (a partial reload).
    fn read(page: &Value) -> Result<Option<Self>, String> {
        let props = &page["props"];
        let Some(xk) = props.get("xk").filter(|xk| xk.is_object()) else {
            return Ok(None);
        };
        let xitekit = page["component"].as_str() == Some(xitekit_core::XITEKIT_COMPONENT);
        let schema = if xitekit {
            &props["schema"]
        } else {
            &Value::Null
        };
        let preset = schema["preset"].as_str().unwrap_or_default();
        let layout = xk["layout"]["kind"].as_str();
        let kind = if preset.starts_with("auth.") {
            Kind::Auth
        } else if preset.starts_with("profile.") {
            Kind::App
        } else {
            match layout {
                Some("app") => Kind::App,
                Some("auth") => Kind::Auth,
                _ => Kind::Guest,
            }
        };
        let head = match xk.get("head") {
            None => None,
            Some(head) => Some(
                serde_json::from_value::<Head>(head.clone())
                    .map_err(|error| format!("xk.head: {error}"))?,
            ),
        };
        if head
            .as_ref()
            .is_some_and(|head| head.robots == Some(Robots::Index))
            && (kind != Kind::Guest || layout != Some("guest"))
        {
            return Err(
                "xk.head.robots `index` on a page whose layout is not `guest` (D125)".into(),
            );
        }
        let last_crumb = |crumbs: &Value| {
            crumbs
                .as_array()
                .and_then(|crumbs| crumbs.last())
                .and_then(|crumb| crumb["title"].as_str())
                .map(str::to_owned)
        };
        let preset = Some(preset).filter(|preset| !preset.is_empty());
        let kind_name = schema["kind"].as_str().unwrap_or_default();
        let has_title = schema["title"].as_str().is_some();
        let dictionary_title = title_key(kind_name, preset, has_title).and_then(|key| {
            xk["i18n"][key.as_str()]
                .as_str()
                .map(str::to_owned)
                .or_else(|| {
                    dictionary_title(&key, xk["locale"].as_str().unwrap_or_default())
                        .map(str::to_owned)
                })
        });
        Ok(Some(Self {
            kind,
            head,
            breadcrumb: last_crumb(&xk["page"]["breadcrumbs"])
                .or_else(|| last_crumb(&schema["breadcrumbs"]))
                .or_else(|| last_crumb(&schema["page"]["breadcrumbs"])),
            payload_title: schema["title"].as_str().map(str::to_owned),
            dictionary_title,
            brand_title: xk["layout"]["brand"]["title"].as_str().map(str::to_owned),
        }))
    }

    /// Whether the answer carries `X-Robots-Tag: noindex, nofollow`.
    fn noindex(&self) -> bool {
        self.kind != Kind::Guest
            || self
                .head
                .as_ref()
                .is_some_and(|head| head.robots == Some(Robots::Noindex))
    }

    fn sources<'a>(&'a self, default_title: &'a str) -> TitleSources<'a> {
        let mut sources = TitleSources::new().default_title(default_title);
        sources.head = self.head.as_ref();
        sources.breadcrumb = self.breadcrumb.as_deref();
        sources.payload_title = self.payload_title.as_deref();
        sources.dictionary_title = self.dictionary_title.as_deref();
        sources.brand_title = self.brand_title.as_deref();
        sources
    }

    /// The root template's default title: the application name, else empty.
    fn default_title(&self) -> String {
        application_name(self.head.as_ref(), self.brand_title.as_deref()).unwrap_or_default()
    }

    /// The tags of the head, marked `data-xk-head`.
    fn tags(&self) -> String {
        let Some(head) = &self.head else {
            return String::new();
        };
        let mut tags = String::new();
        let mut meta = |attribute: &str, name: &str, content: &str, media: Option<&str>| {
            tags.push_str("\n<meta ");
            tags.push_str(attribute);
            tags.push_str("=\"");
            tags.push_str(name);
            tags.push_str("\" content=\"");
            push_escaped(&mut tags, content);
            tags.push('"');
            if let Some(media) = media {
                tags.push_str(" media=\"");
                tags.push_str(media);
                tags.push('"');
            }
            tags.push_str(" data-xk-head>");
        };
        if let Some(description) = &head.description {
            meta("name", "description", description, None);
        }
        match &head.theme_color {
            Some(ThemeColor::One(color)) => meta("name", "theme-color", color, None),
            Some(ThemeColor::Schemes(colors)) => {
                let light = "(prefers-color-scheme: light)";
                let dark = "(prefers-color-scheme: dark)";
                meta("name", "theme-color", &colors.light, Some(light));
                meta("name", "theme-color", &colors.dark, Some(dark));
            }
            _ => {}
        }
        if self.noindex() {
            meta("name", "robots", NOINDEX, None);
        } else if head.robots == Some(Robots::Index) {
            let app = application_name(Some(head), self.brand_title.as_deref());
            let og_title = page_title(&self.sources(""))
                .or_else(|| app.clone())
                .unwrap_or_default();
            if !og_title.is_empty() {
                meta("property", "og:title", &og_title, None);
            }
            if let Some(app) = &app {
                meta("property", "og:site_name", app, None);
            }
            if let Some(description) = &head.description {
                meta("property", "og:description", description, None);
            }
            meta("property", "og:type", "website", None);
        }
        tags
    }
}

/// `response` with the head applied: `X-Robots-Tag`, and the title and tags in a first visit's
/// HTML. `Err` when the page's head breaks a rule.
async fn head_page(response: Response, body: PageBody) -> Result<Response, String> {
    let (mut parts, bytes) = response.into_http().into_parts();
    let bytes = laravel::axum::body::to_bytes(bytes, usize::MAX)
        .await
        .map_err(|error| format!("unreadable body: {error}"))?;
    let page = match body {
        PageBody::Json => serde_json::from_slice::<Value>(&bytes).ok(),
        PageBody::Html => std::str::from_utf8(&bytes)
            .ok()
            .and_then(|html| page_data(html).map(|(start, end)| &html[start..end]))
            .and_then(|json| serde_json::from_str::<Value>(json).ok()),
    };
    let rebuild = |parts, bytes| {
        Response::from_http(laravel::axum::http::Response::from_parts(
            parts,
            laravel::axum::body::Body::from(bytes),
        ))
    };
    let Some(page) = page else {
        return Ok(rebuild(parts, bytes.to_vec()));
    };
    let head = PageHead::read(&page)?;
    let mut out = bytes.to_vec();
    match &head {
        // A partial reload names no layout: it is never an indexed document.
        None if body == PageBody::Json => {
            parts.headers.insert(
                HeaderName::from_static("x-robots-tag"),
                HeaderValue::from_static(NOINDEX),
            );
        }
        None => {}
        Some(head) => {
            if head.noindex() {
                parts.headers.insert(
                    HeaderName::from_static("x-robots-tag"),
                    HeaderValue::from_static(NOINDEX),
                );
            }
            if body == PageBody::Html
                && let Ok(html) = std::str::from_utf8(&bytes)
            {
                out = rewrite_html(html, head).into_bytes();
                if parts.headers.contains_key(CONTENT_LENGTH) {
                    parts.headers.insert(CONTENT_LENGTH, out.len().into());
                }
            }
        }
    }
    Ok(rebuild(parts, out))
}

/// `html` with its `<title>` marked with the default title (and, with a head, holding the
/// document title) and the head's tags after it.
fn rewrite_html(html: &str, head: &PageHead) -> String {
    let default_title = head.default_title();
    let title = head
        .head
        .as_ref()
        .map(|_| document_title(&head.sources(&default_title)));
    let tags = head.tags();
    let head_end = find_ascii_ci(html, "</head").unwrap_or(0);
    let element = find_title(&html[..head_end]).and_then(|start| {
        let open_end = start + html[start..head_end].find('>')?;
        let close = open_end + find_ascii_ci(&html[open_end..head_end], "</title")?;
        let close_end = close + html[close..head_end].find('>')? + 1;
        Some((start, open_end, close, close_end))
    });
    if html[..head_end].contains("data-xk-head") {
        let Some((start, open_end, ..)) = element else {
            return html.to_owned();
        };
        let mut out = String::with_capacity(html.len());
        out.push_str(&html[..start + "<title".len()]);
        push_without_data_inertia(&mut out, &html[start + "<title".len()..open_end]);
        out.push_str(&html[open_end..]);
        return out;
    }
    let mut out = String::with_capacity(html.len() + tags.len() + 128);
    match element {
        Some((start, open_end, close, close_end)) => {
            let attributes = &html[start + "<title".len()..open_end];
            out.push_str(&html[..start]);
            out.push_str("<title");
            let mut kept = String::with_capacity(attributes.len());
            if !push_without_data_inertia(&mut kept, attributes) {
                out.push_str(" data-xk-default=\"");
                push_escaped(&mut out, &default_title);
                out.push('"');
            }
            out.push_str(&kept);
            out.push('>');
            match &title {
                Some(title) => push_escaped(&mut out, title),
                None => out.push_str(&html[open_end + 1..close]),
            }
            out.push_str(&html[close..close_end]);
            out.push_str(&tags);
            out.push_str(&html[close_end..]);
        }
        None if head_end > 0 => {
            out.push_str(&html[..head_end]);
            out.push_str("<title data-xk-default=\"");
            push_escaped(&mut out, &default_title);
            out.push_str("\">");
            push_escaped(&mut out, title.as_deref().unwrap_or(&default_title));
            out.push_str("</title>");
            out.push_str(&tags);
            out.push('\n');
            out.push_str(&html[head_end..]);
        }
        None => out.push_str(html),
    }
    out
}

/// `attributes` without `data-inertia`: Inertia's head manager owns tags carrying it and
/// removes them once the client renders, which would leave the first visit with no title.
/// Whether `data-xk-default` is among them.
fn push_without_data_inertia(out: &mut String, attributes: &str) -> bool {
    let bytes = attributes.as_bytes();
    let mut at = 0;
    let mut has_default = false;
    while at < bytes.len() {
        let start = at;
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        let name_start = at;
        while at < bytes.len()
            && !bytes[at].is_ascii_whitespace()
            && !matches!(bytes[at], b'=' | b'/')
        {
            at += 1;
        }
        let name = &attributes[name_start..at];
        if name.is_empty() && at < bytes.len() {
            at += 1;
        }
        let mut value_end = at;
        while value_end < bytes.len() && bytes[value_end].is_ascii_whitespace() {
            value_end += 1;
        }
        if !name.is_empty() && bytes.get(value_end) == Some(&b'=') {
            value_end += 1;
            while value_end < bytes.len() && bytes[value_end].is_ascii_whitespace() {
                value_end += 1;
            }
            match bytes.get(value_end) {
                Some(quote @ (b'"' | b'\'')) => {
                    value_end = attributes[value_end + 1..]
                        .find(*quote as char)
                        .map_or(bytes.len(), |end| value_end + 1 + end + 1);
                }
                _ => {
                    while value_end < bytes.len() && !bytes[value_end].is_ascii_whitespace() {
                        value_end += 1;
                    }
                }
            }
            at = value_end;
        }
        has_default |= name.eq_ignore_ascii_case("data-xk-default");
        if !name.eq_ignore_ascii_case("data-inertia") {
            out.push_str(&attributes[start..at]);
        }
    }
    has_default
}

/// The start of the first `<title>` or `<title ...>` tag, outside comments.
fn find_title(head: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = find_ascii_ci(&head[from..], "<title").map(|at| from + at) {
        if let Some(comment) = head[from..at].find("<!--").map(|c| from + c) {
            from = comment + head[comment..].find("-->")? + 3;
            continue;
        }
        let next = head.as_bytes().get(at + "<title".len());
        if next.is_some_and(|b| *b == b'>' || b.is_ascii_whitespace()) {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}

/// `text` escaped for HTML text and double-quoted attribute values.
fn push_escaped(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(xk: Value, schema: Value) -> Value {
        serde_json::json!({"component": "Xitekit", "props": {"schema": schema, "xk": xk}, "url": "/"})
    }

    const DOC: &str = "<!DOCTYPE html><html><head><meta charset=\"utf-8\">\n<title data-inertia=\"title\">Laravel</title>\n</head><body></body></html>";

    #[test]
    fn a_page_with_head_gets_its_title_and_tags() {
        let page = page(
            serde_json::json!({
                "layout": {"kind": "app", "brand": {"title": "Acme"}},
                "head": {"title": "Q&A <1>", "description": "Say \"hi\"", "themeColor": {"light": "#ffffff", "dark": "#000000"}}
            }),
            serde_json::json!({"kind": "dashboard", "title": "Dashboard"}),
        );
        let head = PageHead::read(&page).unwrap().unwrap();
        assert!(head.noindex());
        let html = rewrite_html(DOC, &head);
        assert!(
            html.contains("<title data-xk-default=\"Acme\">Q&amp;A &lt;1&gt; · Acme</title>"),
            "{html}"
        );
        assert!(
            html.contains(
                "<meta name=\"description\" content=\"Say &quot;hi&quot;\" data-xk-head>"
            )
        );
        assert!(html.contains("<meta name=\"theme-color\" content=\"#ffffff\" media=\"(prefers-color-scheme: light)\" data-xk-head>"));
        assert!(html.contains("<meta name=\"theme-color\" content=\"#000000\" media=\"(prefers-color-scheme: dark)\" data-xk-head>"));
        assert!(html.contains("<meta name=\"robots\" content=\"noindex, nofollow\" data-xk-head>"));
        assert!(!html.contains("og:"));
        assert!(!html.contains("data-inertia"), "{html}");
        // Each managed tag once, and the page data left as it was.
        assert_eq!(html.matches("name=\"description\"").count(), 1, "{html}");
        assert_eq!(html.matches("data-xk-head").count(), 4, "{html}");
        let script = "<script data-page=\"app\" type=\"application/json\">{\"props\":{}}</script>";
        let with_data = rewrite_html(&DOC.replace("<body>", &format!("<body>{script}")), &head);
        assert!(
            with_data.contains(&format!("<body>{script}</body>")),
            "{with_data}"
        );
        assert!(!with_data.contains("serverHead"), "{with_data}");
    }

    #[test]
    fn a_page_without_head_keeps_its_title_and_gets_the_default() {
        let page = page(
            serde_json::json!({"layout": {"kind": "guest", "brand": {"title": "Acme"}}}),
            serde_json::json!({"kind": "dashboard", "title": "Dashboard"}),
        );
        let head = PageHead::read(&page).unwrap().unwrap();
        assert!(!head.noindex());
        let html = rewrite_html(DOC, &head);
        assert!(
            html.contains("<title data-xk-default=\"Acme\">Laravel</title>\n</head>"),
            "{html}"
        );
        assert!(!html.contains("data-xk-head"));
    }

    #[test]
    fn the_root_title_loses_data_inertia_and_keeps_its_other_attributes() {
        let page = page(
            serde_json::json!({"layout": {"kind": "app", "brand": {"title": "Acme"}}, "head": {"title": "Home"}}),
            serde_json::json!({"kind": "dashboard"}),
        );
        let head = PageHead::read(&page).unwrap().unwrap();
        for (title, kept) in [
            ("<title data-inertia=\"title\">", ""),
            ("<title data-inertia>", ""),
            ("<title DATA-INERTIA = 'title' lang=\"en\">", " lang=\"en\""),
            (
                "<title id=x data-inertia=title class=\"a data-inertia=b\">",
                " id=x class=\"a data-inertia=b\"",
            ),
            (
                "<title data-inertia-x=\"1\" data-inertia=\"title\">",
                " data-inertia-x=\"1\"",
            ),
            ("<title data-inertia >", " "),
            ("<title\n\tdata-inertia=\"title\"\n>", "\n"),
            ("<title lang=\"en\"data-inertia='t'>", " lang=\"en\""),
            ("<title data-inertia=\"title\" data-inertia>", ""),
            (
                "<title data-підпис=\"назва\" data-inertia=\"заголовок\">",
                " data-підпис=\"назва\"",
            ),
            ("<title data-inertia=\"data-xk-default\">", ""),
        ] {
            let html = rewrite_html(
                &format!("<html><head>{title}Laravel</title></head></html>"),
                &head,
            );
            assert_eq!(
                html,
                format!(
                    "<html><head><title data-xk-default=\"Acme\"{kept}>Home · Acme</title>\
                     \n<meta name=\"robots\" content=\"noindex, nofollow\" data-xk-head></head></html>"
                ),
                "{title}"
            );
        }
    }

    #[test]
    fn a_title_with_its_default_keeps_it_and_loses_data_inertia() {
        let page = page(
            serde_json::json!({"layout": {"kind": "guest", "brand": {"title": "Acme"}}}),
            serde_json::json!({"kind": "dashboard"}),
        );
        let head = PageHead::read(&page).unwrap().unwrap();
        let html = rewrite_html(
            "<html><head><title data-xk-default=\"X\" data-inertia=\"title\">L</title></head></html>",
            &head,
        );
        assert_eq!(
            html,
            "<html><head><title data-xk-default=\"X\">L</title></head></html>"
        );
        let html = rewrite_html(
            "<html><head><title data-inertia=\"title\">L</title><meta name=\"a\" data-xk-head></head></html>",
            &head,
        );
        assert_eq!(
            html,
            "<html><head><title>L</title><meta name=\"a\" data-xk-head></head></html>"
        );
    }

    #[test]
    fn an_indexed_guest_page_gets_open_graph() {
        let page = page(
            serde_json::json!({
                "layout": {"kind": "guest"},
                "head": {"title": "Prices", "appName": "Acme", "description": "Public.", "robots": "index"}
            }),
            serde_json::json!({"kind": "dashboard"}),
        );
        let head = PageHead::read(&page).unwrap().unwrap();
        assert!(!head.noindex());
        let html = rewrite_html("<html><head></head></html>", &head);
        assert_eq!(
            html,
            "<html><head><title data-xk-default=\"Acme\">Prices · Acme</title>\
             \n<meta name=\"description\" content=\"Public.\" data-xk-head>\
             \n<meta property=\"og:title\" content=\"Prices\" data-xk-head>\
             \n<meta property=\"og:site_name\" content=\"Acme\" data-xk-head>\
             \n<meta property=\"og:description\" content=\"Public.\" data-xk-head>\
             \n<meta property=\"og:type\" content=\"website\" data-xk-head>\n</head></html>"
        );
    }

    #[test]
    fn index_is_refused_outside_guest_pages() {
        let indexed = serde_json::json!({"title": "Sign in", "robots": "index"});
        for (xk, schema) in [
            (
                serde_json::json!({"layout": {"kind": "app"}, "head": indexed}),
                serde_json::json!({"kind": "dashboard"}),
            ),
            (
                serde_json::json!({"layout": {"kind": "guest"}, "head": indexed}),
                serde_json::json!({"kind": "form", "preset": "auth.login"}),
            ),
        ] {
            assert!(PageHead::read(&page(xk, schema)).is_err());
        }
        let broken = page(
            serde_json::json!({"layout": {"kind": "guest"}, "head": {"title": "a\u{7}"}}),
            Value::Null,
        );
        assert!(PageHead::read(&broken).is_err());
    }

    #[test]
    fn the_title_falls_back_along_the_chain() {
        let page = page(
            serde_json::json!({
                "layout": {"kind": "auth", "brand": {"title": "Acme"}},
                "head": {},
                "i18n": {"auth.login.title": "Sign in"}
            }),
            serde_json::json!({"kind": "form", "preset": "auth.login"}),
        );
        let head = PageHead::read(&page).unwrap().unwrap();
        assert_eq!(head.kind, Kind::Auth);
        assert_eq!(document_title(&head.sources("")), "Sign in · Acme");
        let crumbs = page_with_crumbs();
        let head = PageHead::read(&crumbs).unwrap().unwrap();
        assert_eq!(document_title(&head.sources("")), "Order 17");
    }

    #[test]
    fn layout_less_pages_are_never_indexed() {
        let page = page(
            serde_json::json!({"head": {"title": "Prices", "robots": "index"}}),
            serde_json::json!({"kind": "dashboard"}),
        );
        assert!(PageHead::read(&page).is_err());
    }

    #[test]
    fn guest_pages_follow_their_robots() {
        let guest = |head: Value| {
            PageHead::read(&page(
                serde_json::json!({"layout": {"kind": "guest"}, "head": head}),
                serde_json::json!({"kind": "dashboard", "title": "Prices"}),
            ))
            .unwrap()
            .unwrap()
        };
        let noindex = guest(serde_json::json!({"robots": "noindex", "themeColor": "#7c3aed"}));
        assert!(noindex.noindex());
        let html = rewrite_html(DOC, &noindex);
        assert!(html.contains("<meta name=\"robots\" content=\"noindex, nofollow\" data-xk-head>"));
        assert!(html.contains("<meta name=\"theme-color\" content=\"#7c3aed\" data-xk-head>"));
        let unmanaged = guest(serde_json::json!({}));
        assert!(!unmanaged.noindex());
        assert!(!rewrite_html(DOC, &unmanaged).contains("robots"));
        // `og:title` falls back to the application name.
        let named = PageHead::read(&page(
            serde_json::json!({"layout": {"kind": "guest"}, "head": {"appName": "Acme", "robots": "index"}}),
            serde_json::json!({"kind": "form"}),
        ))
        .unwrap()
        .unwrap();
        assert!(
            rewrite_html(DOC, &named)
                .contains("<meta property=\"og:title\" content=\"Acme\" data-xk-head>")
        );
    }

    #[test]
    fn the_title_element_is_found_and_rewritten_once() {
        let head = PageHead::read(&page(
            serde_json::json!({"layout": {"kind": "app"}, "head": {"title": "  ", "appName": "Acme"}}),
            serde_json::json!({"kind": "table", "title": "Orders"}),
        ))
        .unwrap()
        .unwrap();
        let doc = "<html><head><!-- <title>x</title> --><titlebar></titlebar><TITLE>Laravel</TITLE></head></html>";
        let html = rewrite_html(doc, &head);
        assert!(
            html.contains(
                "<titlebar></titlebar><title data-xk-default=\"Acme\">Orders · Acme</TITLE>"
            ),
            "{html}"
        );
        assert_eq!(rewrite_html(&html, &head), html);
        // No `</head>`: nothing to do.
        assert_eq!(rewrite_html("<p>x</p>", &head), "<p>x</p>");
    }

    #[test]
    fn titles_come_from_form_breadcrumbs_and_the_dictionary() {
        let form = PageHead::read(&page(
            serde_json::json!({"layout": {"kind": "app"}, "head": {}}),
            serde_json::json!({"kind": "form", "title": "Edit", "page": {"breadcrumbs": [{"title": "Items"}, {"title": "Item 7"}]}}),
        ))
        .unwrap()
        .unwrap();
        assert_eq!(document_title(&form.sources("")), "Item 7");
        for (locale, expected) in [("en", "Sign in"), ("uk", "Вхід"), ("ka", "")] {
            let login = PageHead::read(&page(
                serde_json::json!({"layout": {"kind": "auth"}, "head": {}, "locale": locale}),
                serde_json::json!({"kind": "form", "preset": "auth.login"}),
            ))
            .unwrap()
            .unwrap();
            assert_eq!(document_title(&login.sources("")), expected, "{locale}");
        }
        let dashboard = PageHead::read(&page(
            serde_json::json!({"layout": {"kind": "app"}, "head": {"appName": "Acme"}, "locale": "en"}),
            serde_json::json!({"kind": "dashboard"}),
        ))
        .unwrap()
        .unwrap();
        assert_eq!(document_title(&dashboard.sources("")), "Dashboard · Acme");
    }

    fn page_with_crumbs() -> Value {
        page(
            serde_json::json!({
                "layout": {"kind": "app"}, "head": {},
                "page": {"breadcrumbs": [{"title": "Orders", "href": "/orders"}, {"title": "Order 17"}]}
            }),
            serde_json::json!({"kind": "detail", "title": "Orders", "breadcrumbs": [{"title": "Other"}]}),
        )
    }
}

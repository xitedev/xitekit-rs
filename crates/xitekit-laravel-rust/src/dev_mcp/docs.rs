//! The docs index of D248 item 3: `devDocsPage`, `devSearch` and `devReadDoc` of the spec's
//! `scripts/lib.mjs`, over the indexes built into the crate.

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

/// `dev-mcp.schema.json#/$defs/docsIndex`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocsIndex {
    /// `spec`, `backend` or `renderer`.
    pub source: String,
    /// The version the docs belong to.
    pub version: String,
    /// The pages, in path order.
    pub pages: Vec<DocsPage>,
}

/// One page of a [`DocsIndex`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocsPage {
    /// `spec/decisions`, `backend/guide/tables`.
    pub page: String,
    /// The first level-1 heading, or the fallback title.
    pub title: String,
    /// The sections in order.
    pub sections: Vec<Section>,
}

/// One section of a [`DocsPage`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    /// The heading text.
    pub heading: String,
    /// 1 to 3.
    pub depth: u8,
    /// The Markdown under the heading, trimmed.
    pub text: String,
}

static SPEC: LazyLock<DocsIndex> = LazyLock::new(|| {
    serde_json::from_str(include_str!("data/docs-spec.json"))
        .expect("docs-spec.json is a docs index")
});
static BACKEND: LazyLock<DocsIndex> = LazyLock::new(|| {
    serde_json::from_str(include_str!("data/docs-backend.json"))
        .expect("docs-backend.json is a docs index")
});

/// The built-in indexes (spec, backend) and the renderer's, when it is installed.
pub(crate) fn indexes(renderer: Option<&DocsIndex>) -> Vec<&DocsIndex> {
    let mut all = vec![&*SPEC, &*BACKEND];
    all.extend(renderer);
    all
}

fn fence_mark(line: &str) -> Option<(&str, &str)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let mark = rest.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let run = rest.len() - rest.trim_start_matches(mark).len();
    (run >= 3).then(|| (&rest[..run], &rest[run..]))
}

fn heading(line: &str) -> Option<(u8, String)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let hashes = rest.len() - rest.trim_start_matches('#').len();
    if !(1..=3).contains(&hashes) {
        return None;
    }
    let after = &rest[hashes..];
    let body = after.trim_start_matches([' ', '\t']);
    if body.len() == after.len() {
        return None;
    }
    let body = body.trim_end_matches([' ', '\t']);
    if body.is_empty() {
        // `.+?` then takes one of the blanks when there are two or more.
        return (after.len() >= 2).then(|| (hashes as u8, String::new()));
    }
    let closing = body.len() - body.trim_end_matches('#').len();
    let mut content = body;
    if closing > 0 && closing < body.len() {
        let before = &body[..body.len() - closing];
        if before.ends_with([' ', '\t']) {
            let kept = before.trim_end_matches([' ', '\t']);
            if !kept.is_empty() {
                content = kept;
            }
        }
    }
    Some((hashes as u8, js_trim(content).to_owned()))
}

fn is_js_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

/// `devDocsPage(page, markdown, fallbackTitle)`.
#[must_use]
pub fn page(page: &str, markdown: &str, fallback_title: &str) -> DocsPage {
    let text = markdown.replace("\r\n", "\n").replace('\r', "\n");
    let mut sections = Vec::new();
    let mut current: Option<(String, u8)> = None;
    let mut fence: Option<String> = None;
    let mut title: Option<String> = None;
    let mut body: Vec<&str> = Vec::new();
    let flush =
        |current: &Option<(String, u8)>, body: &mut Vec<&str>, sections: &mut Vec<Section>| {
            if let Some((heading, depth)) = current {
                sections.push(Section {
                    heading: heading.clone(),
                    depth: *depth,
                    text: js_trim(&body.join("\n")).to_owned(),
                });
            }
            body.clear();
        };
    for line in text.split('\n') {
        let mut is_fence_line = false;
        if let Some((mark, info)) = fence_mark(line) {
            let first = mark.chars().next();
            match &fence {
                None if !(first == Some('`') && info.contains('`')) => {
                    fence = Some(mark.to_owned());
                    is_fence_line = true;
                }
                Some(open)
                    if open.chars().next() == first
                        && mark.len() >= open.len()
                        && js_trim(info).is_empty() =>
                {
                    fence = None;
                    is_fence_line = true;
                }
                _ => {}
            }
        }
        let found = if fence.is_none() && !is_fence_line {
            heading(line)
        } else {
            None
        };
        if let Some((depth, text)) = found {
            if current.is_some() || !js_trim(&body.concat()).is_empty() {
                if current.is_none() {
                    current = Some((fallback_title.to_owned(), 1));
                }
                flush(&current, &mut body, &mut sections);
            }
            if title.is_none() && depth == 1 {
                title = Some(text.clone());
            }
            current = Some((text, depth));
        } else {
            body.push(line);
        }
    }
    if current.is_none() {
        current = Some((fallback_title.to_owned(), 1));
    }
    flush(&current, &mut body, &mut sections);
    DocsPage {
        page: page.to_owned(),
        title: title.unwrap_or_else(|| fallback_title.to_owned()),
        sections,
    }
}

fn fold(text: &str) -> String {
    text.nfkc().collect::<String>().to_lowercase()
}

fn tokens(query: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for token in fold(query).split(|c: char| !c.is_alphanumeric()) {
        if !token.is_empty() && !out.iter().any(|seen| seen == token) {
            out.push(token.to_owned());
        }
    }
    out
}

const SOURCES: [&str; 3] = ["spec", "backend", "renderer"];

/// `devSearch(indexes, query, area)`: `{matches: [..]}`.
#[must_use]
pub fn search(indexes: &[&DocsIndex], query: &str, area: Option<&str>) -> Value {
    let tokens = tokens(query);
    let mut hits = Vec::new();
    if !tokens.is_empty() {
        for index in indexes {
            if let Some(area) = area
                && SOURCES.contains(&area)
                && index.source != area
            {
                continue;
            }
            for page in &index.pages {
                if let Some(area) = area
                    && !SOURCES.contains(&area)
                    && !page.page.starts_with(area)
                {
                    continue;
                }
                for (number, section) in page.sections.iter().enumerate() {
                    let heading = fold(&section.heading);
                    let text = fold(&section.text);
                    if !tokens
                        .iter()
                        .all(|t| heading.contains(t.as_str()) || text.contains(t.as_str()))
                    {
                        continue;
                    }
                    let score: usize = tokens
                        .iter()
                        .map(|t| {
                            usize::from(heading.contains(t.as_str())) * 3
                                + usize::from(text.contains(t.as_str()))
                        })
                        .sum();
                    hits.push((score, page, section, number));
                }
            }
        }
    }
    // A stable sort keeps the index, page and section order among equal scores.
    hits.sort_by_key(|hit| std::cmp::Reverse(hit.0));
    let matches: Vec<Value> = hits
        .into_iter()
        .take(10)
        .map(|(_, page, section, number)| {
            json!({
                "page": page.page,
                "title": page.title,
                "heading": section.heading,
                "section": number,
                "excerpt": excerpt(&section.text, &tokens),
            })
        })
        .collect();
    json!({ "matches": matches })
}

fn excerpt(original: &str, tokens: &[String]) -> String {
    let mut flat = String::new();
    let mut blank = false;
    for c in original.chars() {
        if is_js_space(c) {
            blank = true;
        } else {
            if blank && !flat.is_empty() {
                flat.push(' ');
            }
            blank = false;
            flat.push(c);
        }
    }
    let chars: Vec<char> = flat.chars().collect();
    let lower = fold(&flat);
    let at = tokens
        .iter()
        .filter_map(|t| lower.find(t.as_str()))
        .min()
        .map(|byte| lower[..byte].chars().count());
    let start = at.map_or(0, |at| at.saturating_sub(80).min(chars.len()));
    let end = chars.len().min(start + 200);
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.extend(&chars[start..end]);
    if end < chars.len() {
        out.push('…');
    }
    out
}

/// The most code points `read-doc` answers as Markdown.
pub const READ_LIMIT: usize = 200_000;

/// `devReadDoc(page, section)`; `None` for a section index out of range.
#[must_use]
pub fn read(page: &DocsPage, section: Option<usize>) -> Option<Value> {
    let mut sections = &page.sections[..];
    if let Some(first) = section {
        if first >= sections.len() {
            return None;
        }
        let mut end = first + 1;
        while end < sections.len() && sections[end].depth > sections[first].depth {
            end += 1;
        }
        sections = &sections[first..end];
    }
    let parts: Vec<String> = sections
        .iter()
        .map(|s| {
            format!(
                "{} {}\n\n{}",
                "#".repeat(usize::from(s.depth)),
                s.heading,
                s.text
            )
            .trim_end_matches(is_js_space)
            .to_owned()
        })
        .collect();
    let markdown = format!("{}\n", parts.join("\n\n"));
    if markdown.chars().count() <= READ_LIMIT {
        return Some(json!({ "page": page.page, "title": page.title, "markdown": markdown }));
    }
    let first = section.unwrap_or(0);
    let outline: Vec<Value> = sections
        .iter()
        .enumerate()
        .map(|(i, s)| json!({ "section": first + i, "heading": s.heading, "depth": s.depth }))
        .collect();
    Some(json!({ "page": page.page, "title": page.title, "outline": outline }))
}

/// A docs index from the Markdown files under `dir`: page ids are `prefix` and the file's path
/// under `dir` without `.md`, lower-cased.
///
/// # Errors
///
/// Returns an error when a file cannot be read.
pub fn build(source: &str, version: &str, dir: &std::path::Path) -> std::io::Result<DocsIndex> {
    let mut files = Vec::new();
    collect(dir, &mut files)?;
    files.sort();
    let mut pages = Vec::new();
    for file in files {
        let relative = file.strip_prefix(dir).unwrap_or(&file);
        let id = relative.with_extension("");
        let id = id
            .components()
            .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
            .collect::<Vec<_>>()
            .join("/");
        let fallback = relative
            .file_stem()
            .map_or_else(|| id.clone(), |stem| stem.to_string_lossy().into_owned());
        let markdown = std::fs::read_to_string(&file)?;
        pages.push(page(&format!("{source}/{id}"), &markdown, &fallback));
    }
    Ok(DocsIndex {
        source: source.to_owned(),
        version: version.to_owned(),
        pages,
    })
}

fn collect(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect(&path, files)?;
        } else if path.extension().is_some_and(|ext| ext == "md") {
            files.push(path);
        }
    }
    Ok(())
}

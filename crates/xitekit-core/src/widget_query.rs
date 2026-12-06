//! D72 and D74: the state of a lazy table widget in the page URL.
//!
//! A widget with `features.history` keeps its query (page, perPage, sort, filters, search,
//! strict of the enabled features) in the page URL under the namespace `{id}[`:
//! `filter[status]` becomes `orders[filter][status]`. Keys are flat strings on the decoded
//! query and are never parsed into nested structures, so `orders[search]` and
//! `orders[search][sku]` stay apart. The renderer does the mapping; a server uses these
//! functions to build a link that opens a page with a widget's state, and must otherwise echo
//! the page query unchanged (never re-serialize a parsed one).
//!
//! ```
//! use xitekit_core::{TableFeatures, widget_query};
//!
//! let features = TableFeatures::new().filters().history();
//! let none: [(&str, &str); 0] = [];
//! let page = widget_query::write("orders", &features, &none, &[("filter[status]", "paid & due")]);
//! assert_eq!(page, [("orders[filter][status]".to_owned(), "paid & due".to_owned())]);
//! assert_eq!(widget_query::serialize(&page), "orders%5Bfilter%5D%5Bstatus%5D=paid+%26+due");
//! assert_eq!(
//!     widget_query::read("orders", &features, &page),
//!     [("filter[status]".to_owned(), "paid & due".to_owned())]
//! );
//! ```

use crate::TableFeatures;

/// D72: a history widget's id is an identifier and never one of the bare table keys.
fn usable_id(widget: &str) -> bool {
    crate::is_identifier(widget)
        && !matches!(widget, "filter" | "search" | "sort" | "page" | "strict")
}

/// The `features` flag that owns a bare table query key, if one does.
fn feature_of(features: &TableFeatures, bare: &str) -> Option<bool> {
    let simple = |rest: &str| {
        rest.strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
            .is_some_and(|name| !name.is_empty() && !name.contains(['[', ']']))
    };
    let flag = match bare {
        "page" | "perPage" => features.pagination,
        "sort" => features.sort,
        "search" | "strict" => features.search,
        _ if bare.strip_prefix("search").is_some_and(simple) => features.search,
        _ if bare.strip_prefix("filter").is_some_and(is_filter_rest) => features.filters,
        _ => return None,
    };
    Some(flag == Some(true))
}

/// `[name]` followed by any number of `[...]` groups without brackets inside: the shape of a
/// `filter[...]` key after `filter`.
fn is_filter_rest(rest: &str) -> bool {
    let Some(groups) = brackets(rest) else {
        return false;
    };
    groups.first().is_some_and(|name| !name.is_empty())
}

/// The contents of `[a][b]...`, or `None` when `text` is not only such groups.
fn brackets(mut text: &str) -> Option<Vec<&str>> {
    let mut groups = Vec::new();
    while !text.is_empty() {
        let rest = text.strip_prefix('[')?;
        let end = rest.find(']')?;
        let inner = &rest[..end];
        if inner.contains('[') {
            return None;
        }
        groups.push(inner);
        text = &rest[end + 1..];
    }
    Some(groups)
}

/// `name` + groups: a run of ASCII letters, then only `[...]` groups.
fn split_bare(key: &str) -> Option<(&str, &str)> {
    let end = key
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(key.len());
    let (name, rest) = key.split_at(end);
    (!name.is_empty() && brackets(rest).is_some()).then_some((name, rest))
}

fn owned(
    pairs: impl IntoIterator<Item = (impl AsRef<str>, impl AsRef<str>)>,
) -> Vec<(String, String)> {
    pairs
        .into_iter()
        .map(|(key, value)| (key.as_ref().to_owned(), value.as_ref().to_owned()))
        .collect()
}

/// The bare query the renderer sends on the lazy `url` of widget `widget`, read from the
/// decoded page query `page` (D72 `read`): only well-formed keys of enabled features, in
/// their order, duplicates and blank values included. Nothing without `history` or for an id
/// that is not an identifier or is a bare table key.
#[must_use]
pub fn read<K: AsRef<str>, V: AsRef<str>>(
    widget: &str,
    features: &TableFeatures,
    page: &[(K, V)],
) -> Vec<(String, String)> {
    if features.history != Some(true) || !usable_id(widget) {
        return Vec::new();
    }
    let prefix = format!("{widget}[");
    let mut out = Vec::new();
    for (key, value) in page {
        let Some(rest) = key.as_ref().strip_prefix(&prefix) else {
            continue;
        };
        // `name]` + groups.
        let Some(close) = rest.find(']') else {
            continue;
        };
        let (name, groups) = (&rest[..close], &rest[close + 1..]);
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphabetic()) {
            continue;
        }
        if brackets(groups).is_none() {
            continue;
        }
        let bare = format!("{name}{groups}");
        if feature_of(features, &bare) == Some(true) {
            out.push((bare, value.as_ref().to_owned()));
        }
    }
    out
}

/// The page query after widget `widget` reached `state` (bare pairs; D72 `write`): every key
/// of the widget's namespace is removed, every other key kept in its order, and the state
/// appended under the namespace, only the keys of enabled features. `page` unchanged without
/// `history` or for an id that is not an identifier or is a bare table key.
#[must_use]
pub fn write<K: AsRef<str>, V: AsRef<str>, SK: AsRef<str>, SV: AsRef<str>>(
    widget: &str,
    features: &TableFeatures,
    page: &[(K, V)],
    state: &[(SK, SV)],
) -> Vec<(String, String)> {
    if features.history != Some(true) || !usable_id(widget) {
        return owned(page.iter().map(|(k, v)| (k, v)));
    }
    let prefix = format!("{widget}[");
    let mut out = owned(
        page.iter()
            .filter(|(key, _)| !key.as_ref().starts_with(&prefix))
            .map(|(k, v)| (k, v)),
    );
    for (bare, value) in state {
        let bare = bare.as_ref();
        if feature_of(features, bare) != Some(true) {
            continue;
        }
        if let Some((name, groups)) = split_bare(bare) {
            out.push((
                format!("{prefix}{name}]{groups}"),
                value.as_ref().to_owned(),
            ));
        }
    }
    out
}

/// The query string (without `?`) of `pairs` as the WHATWG `application/x-www-form-urlencoded`
/// serializer writes it (`URLSearchParams.toString()`, D74): every byte of a key or value
/// outside `A-Z a-z 0-9 * - . _` is percent-encoded and a space is `+`, so a key or value with
/// `&`, `=`, `#`, `%` or `+` never injects or splits a parameter.
#[must_use]
pub fn serialize<K: AsRef<str>, V: AsRef<str>>(pairs: &[(K, V)]) -> String {
    let mut out = String::new();
    for (i, (key, value)) in pairs.iter().enumerate() {
        if i > 0 {
            out.push('&');
        }
        encode(&mut out, key.as_ref());
        out.push('=');
        encode(&mut out, value.as_ref());
    }
    out
}

fn encode(out: &mut String, text: &str) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
                out.push(char::from(byte));
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                out.push(char::from(HEX[usize::from(byte >> 4)]));
                out.push(char::from(HEX[usize::from(byte & 0xf)]));
            }
        }
    }
}

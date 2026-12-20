//! `devSchema` of the spec (`scripts/lib.mjs`, D248 item 5): a payload without what records,
//! users and sessions put in it, by the allowlist `keys.json`.

use std::collections::HashSet;
use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::{Map, Value};

/// `dev-mcp.schema.json#/$defs/redaction`, vendored byte for byte.
pub(crate) const KEYS_JSON: &str = include_str!("data/keys.json");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Table {
    keep: HashSet<String>,
    data: HashSet<String>,
    hrefs: HashSet<String>,
    flags: HashSet<String>,
    #[serde(rename = "recordRoot")]
    record_root: Vec<String>,
}

pub(crate) static TABLE: LazyLock<Table> =
    LazyLock::new(|| serde_json::from_str(KEYS_JSON).expect("keys.json is a redaction table"));

fn redacted(value: &Value) -> Value {
    let kind = match value {
        Value::Null => return Value::Null,
        Value::Array(_) => "array",
        Value::Object(_) => "object",
        Value::String(_) => "string",
        Value::Number(_) => "number",
        Value::Bool(_) => "boolean",
    };
    Value::String(format!("[redacted:{kind}]"))
}

/// The path of a local href stays; its query and fragment become `?[redacted]` / `#[redacted]`.
/// Anything that is not a local path is replaced whole.
pub(crate) fn href(text: &str) -> Value {
    if !text.starts_with('/') || text.starts_with("//") {
        return Value::String("[redacted:string]".to_owned());
    }
    match text.find(['?', '#']) {
        None => Value::String(text.to_owned()),
        Some(cut) => {
            let rest = if text.as_bytes()[cut] == b'?' {
                "?[redacted]"
            } else {
                "#[redacted]"
            };
            Value::String(format!("{}{rest}", &text[..cut]))
        }
    }
}

fn walk(table: &Table, node: &Value, key: Option<&str>) -> Value {
    match node {
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| walk(table, item, key)).collect())
        }
        Value::Object(members) => {
            let mut out = Map::new();
            for (name, child) in members {
                let value = if table.data.contains(name)
                    || !table.keep.contains(name)
                    || (table.flags.contains(name) && !child.is_boolean())
                {
                    redacted(child)
                } else {
                    walk(table, child, Some(name))
                };
                out.insert(name.clone(), value);
            }
            Value::Object(out)
        }
        Value::String(text) if key.is_some_and(|key| table.hrefs.contains(key)) => href(text),
        other => other.clone(),
    }
}

/// `devSchema(value, keys.json)` of the spec.
pub fn schema(value: &Value) -> Value {
    let table = &*TABLE;
    let mut out = walk(table, value, None);
    let kind = value.get("kind").and_then(Value::as_str);
    if let (Some("form" | "detail"), Value::Object(root), Value::Object(redacted_root)) =
        (kind, value, &mut out)
    {
        let record_page =
            kind == Some("detail") || root.get("model").is_some_and(|model| !model.is_null());
        for name in &table.record_root {
            if let Some(original) = root.get(name)
                && (name != "title" || record_page)
            {
                redacted_root.insert(name.clone(), redacted(original));
            }
        }
    }
    out
}

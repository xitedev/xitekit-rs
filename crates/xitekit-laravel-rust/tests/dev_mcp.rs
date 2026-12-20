//! The development MCP server's data and pure parts (D248): the built-in tool list, redaction
//! table and docs indexes match the vendored spec and docs, and the spec's `devSchema`,
//! `devDocsPage` and `devDocsSearch` vectors hold. `XK_BLESS_DEV_MCP=1` rewrites the data files
//! under `src/dev_mcp/data/` after a repin or a docs change.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use xitekit_laravel_rust::dev_mcp::{
    DocsIndex, build_docs, docs_page, redact_payload, search_docs,
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn vendor(path: &str) -> PathBuf {
    root().join("vendor/xitekit-spec").join(path)
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(
        &std::fs::read_to_string(path).unwrap_or_else(|_| panic!("{}", path.display())),
    )
    .unwrap()
}

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/dev_mcp/data")
        .join(name)
}

/// Compares `expected` with the data file, or writes it when blessing.
fn golden(name: &str, expected: &str) {
    let path = data(name);
    if std::env::var("XK_BLESS_DEV_MCP").is_ok_and(|value| value == "1") {
        std::fs::write(&path, expected).unwrap();
        return;
    }
    let actual = std::fs::read_to_string(&path).unwrap();
    assert!(
        actual == expected,
        "{} is stale: run XK_BLESS_DEV_MCP=1 cargo test -p xitekit-laravel-rust --features dev-mcp --test dev_mcp",
        path.display()
    );
}

/// `$ref`s of the dev MCP schema inlined, against it and `common.schema.json`.
fn resolve(node: &Value, own: &Value, common: &Value) -> Value {
    match node {
        Value::Object(members) => {
            if let Some(Value::String(target)) = members.get("$ref") {
                let (document, pointer) = target.split_once('#').unwrap();
                let base = if document.is_empty() { own } else { common };
                assert!(
                    document.is_empty() || document == "common.schema.json",
                    "{target}"
                );
                let found = base.pointer(pointer).unwrap_or_else(|| panic!("{target}"));
                let mut resolved = resolve(found, own, common);
                if let Value::Object(out) = &mut resolved {
                    for (name, value) in members {
                        if name != "$ref" {
                            out.insert(name.clone(), resolve(value, own, common));
                        }
                    }
                    out.remove("$id");
                }
                return resolved;
            }
            Value::Object(
                members
                    .iter()
                    .map(|(name, value)| (name.clone(), resolve(value, own, common)))
                    .collect::<Map<_, _>>(),
            )
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| resolve(item, own, common))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn tools_json() -> Value {
    let mut list = read_json(&vendor("fixtures/dev-mcp/valid/xitekit.json"));
    let own = read_json(&vendor("schema/dev-mcp.schema.json"));
    let common = read_json(&vendor("schema/common.schema.json"));
    for tool in list["tools"].as_array_mut().unwrap() {
        let output = tool["output"].as_str().unwrap().to_owned();
        let mut schema = resolve(&own["$defs"][&output], &own, &common);
        schema["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
        tool["outputSchema"] = schema;
    }
    list
}

fn pretty(value: &impl serde::Serialize) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap();
    text.push('\n');
    text
}

#[test]
fn the_tool_list_is_the_spec_fixture() {
    golden("tools.json", &pretty(&tools_json()));
}

#[test]
fn the_redaction_table_is_the_spec_fixture() {
    let vendored =
        std::fs::read_to_string(vendor("fixtures/dev-mcp/defs/redaction/valid/keys.json")).unwrap();
    golden("keys.json", &vendored);
}

#[test]
fn the_docs_indexes_are_built_from_the_installed_docs() {
    let version = std::fs::read_to_string(vendor("SPEC_VERSION"))
        .unwrap()
        .trim()
        .to_owned();
    let spec = build_docs("spec", &version, &vendor("docs")).unwrap();
    golden("docs-spec.json", &serde_json::to_string(&spec).unwrap());
    let backend = build_docs("backend", env!("CARGO_PKG_VERSION"), &root().join("docs")).unwrap();
    golden(
        "docs-backend.json",
        &serde_json::to_string(&backend).unwrap(),
    );
    for index in [&spec, &backend] {
        assert!(!index.pages.is_empty());
        let schema = read_json(&vendor("schema/dev-mcp.schema.json"));
        let pattern = schema
            .pointer("/$defs/docsIndex/properties/pages/items/properties/page/pattern")
            .unwrap();
        let pattern = pattern.as_str().unwrap();
        for page in &index.pages {
            assert!(
                page.page.split('/').all(|part| !part.is_empty()),
                "{} ({pattern})",
                page.page
            );
            assert!(
                page.sections
                    .iter()
                    .all(|section| (1..=3).contains(&section.depth))
            );
        }
    }
}

fn vectors(case: &str) -> Vec<Value> {
    read_json(&vendor(&format!("fixtures/{case}/case.json")))["vectors"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn dev_schema_vectors_hold() {
    for (i, vector) in vectors("dev-schema/redact").iter().enumerate() {
        assert_eq!(
            redact_payload(&vector["input"]["payload"]),
            vector["expected"],
            "vector {i}: {}",
            vector["note"]
        );
    }
}

#[test]
fn dev_docs_page_vectors_hold() {
    for (i, vector) in vectors("dev-docs/page").iter().enumerate() {
        let input = &vector["input"];
        let page = docs_page(
            input["page"].as_str().unwrap(),
            input["markdown"].as_str().unwrap(),
            input["fallbackTitle"].as_str().unwrap(),
        );
        assert_eq!(
            serde_json::to_value(page).unwrap(),
            vector["expected"],
            "vector {i}: {}",
            vector["note"]
        );
    }
}

#[test]
fn dev_docs_search_vectors_hold() {
    for (i, vector) in vectors("dev-docs/search").iter().enumerate() {
        let input = &vector["input"];
        let indexes: Vec<DocsIndex> = serde_json::from_value(input["indexes"].clone()).unwrap();
        let refs: Vec<&DocsIndex> = indexes.iter().collect();
        let found = search_docs(
            &refs,
            input["query"].as_str().unwrap(),
            input["area"].as_str(),
        );
        assert_eq!(
            found["matches"], vector["expected"],
            "vector {i}: {}",
            vector["note"]
        );
    }
}

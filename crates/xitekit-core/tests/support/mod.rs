//! Loads the vendored spec (`vendor/xitekit-spec`) for the golden tests. Only tests read it.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use jsonschema::{Registry, Validator};
use serde_json::Value;

pub fn spec_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/xitekit-spec")
}

pub fn read_json(path: &Path) -> Value {
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// `$id` of each schema by its short name (`form` for `schema/form.schema.json`).
pub fn schema_ids() -> &'static BTreeMap<String, (String, Value)> {
    static IDS: OnceLock<BTreeMap<String, (String, Value)>> = OnceLock::new();
    IDS.get_or_init(|| {
        let mut ids = BTreeMap::new();
        for entry in fs::read_dir(spec_dir().join("schema")).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            let Some(short) = name.strip_suffix(".schema.json") else {
                continue;
            };
            let schema = read_json(&path);
            let id = schema["$id"]
                .as_str()
                .expect("every schema has an $id")
                .to_owned();
            ids.insert(short.to_owned(), (id, schema));
        }
        ids
    })
}

fn registry() -> &'static Registry<'static> {
    static REGISTRY: OnceLock<Registry<'static>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut registry = Registry::new();
        for (id, schema) in schema_ids().values() {
            registry = registry
                .add(id.as_str(), schema.clone())
                .expect("schema resource");
        }
        registry.prepare().expect("registry prepares")
    })
}

/// Validator for `schema` (short name), or for `schema#/$defs/def`.
pub fn validator(schema: &str, def: Option<&str>) -> Validator {
    let (id, _) = schema_ids()
        .get(schema)
        .unwrap_or_else(|| panic!("no schema `{schema}`"));
    let reference = match def {
        Some(def) => format!("{id}#/$defs/{def}"),
        None => id.clone(),
    };
    jsonschema::options()
        .with_draft(jsonschema::Draft::Draft202012)
        .should_validate_formats(true)
        .with_registry(registry())
        .build(&serde_json::json!({ "$ref": reference }))
        .unwrap_or_else(|e| panic!("validator for {reference}: {e}"))
}

/// Errors of `value` against `schema` / `def`, as text; empty when valid.
pub fn errors(schema: &str, def: Option<&str>, value: &Value) -> Vec<String> {
    validator(schema, def)
        .iter_errors(value)
        .map(|error| format!("{} at {}", error, error.instance_path()))
        .collect()
}

#[track_caller]
pub fn assert_valid(schema: &str, def: Option<&str>, value: &Value) {
    let errors = errors(schema, def, value);
    assert!(
        errors.is_empty(),
        "not valid against {schema}{}:\n{}\n{}",
        def.map(|d| format!("#/$defs/{d}")).unwrap_or_default(),
        errors.join("\n"),
        serde_json::to_string_pretty(value).unwrap()
    );
}

/// A unit fixture: its path under `fixtures/`, schema, optional `$defs` entry and whether it
/// must pass (`docs/fixtures.md`).
#[derive(Debug, Clone)]
pub struct UnitFixture {
    pub rel: String,
    pub path: PathBuf,
    pub schema: String,
    pub def: Option<String>,
    pub valid: bool,
}

/// Every unit fixture (cases with a `case.json` and their files are not unit fixtures).
pub fn unit_fixtures() -> Vec<UnitFixture> {
    let root = spec_dir().join("fixtures");
    let mut out = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let rel = path
                .strip_prefix(&root)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            if let Some(fixture) = classify(&rel, &path) {
                out.push(fixture);
            }
        }
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    out
}

fn classify(rel: &str, path: &Path) -> Option<UnitFixture> {
    let parts: Vec<&str> = rel.split('/').collect();
    let schema = parts[0].to_owned();
    if !schema_ids().contains_key(&schema) {
        return None;
    }
    let fixture = |def: Option<&str>, valid: bool| UnitFixture {
        rel: rel.to_owned(),
        path: path.to_owned(),
        schema: schema.clone(),
        def: def.map(str::to_owned),
        valid,
    };
    match parts.as_slice() {
        [_, "valid", _] => Some(fixture(None, true)),
        [_, "invalid", _] => Some(fixture(None, false)),
        [_, "defs", def, "valid", _] => Some(fixture(Some(def), true)),
        [_, "defs", def, "invalid", _] => Some(fixture(Some(def), false)),
        [_, file] if file.starts_with("valid") => Some(fixture(None, true)),
        [_, file] if file.starts_with("invalid") => Some(fixture(None, false)),
        _ => None,
    }
}

//! D115 consumer fixtures (`fixtures/<schema>/consumer/*.json`): the payload of a later minor,
//! with the JSON pointers of the keys it adds. A renderer ignores those keys; this crate is a
//! producer and stays strict (D115 item 1), so its types refuse the payload as it is and read
//! it once the added keys are gone.

use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde_json::Value;
use xitekit_core as xk;

fn vendor() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/xitekit-spec/fixtures")
}

fn read<T: DeserializeOwned>(value: &Value) -> Result<(), String> {
    serde_json::from_value::<T>(value.clone())
        .map(drop)
        .map_err(|error| error.to_string())
}

fn read_page(value: &Value) -> Result<(), String> {
    let envelope: xk::Envelope =
        serde_json::from_value(value.clone()).map_err(|error| error.to_string())?;
    read::<xk::Page>(&Value::Object(envelope.props))
}

fn reader(schema: &str) -> fn(&Value) -> Result<(), String> {
    match schema {
        "dashboard" => read::<xk::Dashboard>,
        "detail" => read::<xk::Detail>,
        "form" => read::<xk::Form>,
        "page" => read_page,
        "shared-props" => read::<xk::SharedProps>,
        "table" => read::<xk::Table>,
        "table-data" => read::<xk::TableData>,
        other => panic!("no reader for consumer fixtures of `{other}`"),
    }
}

fn strip(payload: &mut Value, pointer: &str) {
    let (parent, last) = pointer.rsplit_once('/').expect("a JSON pointer");
    let key = last.replace("~1", "/").replace("~0", "~");
    assert!(
        payload.pointer(parent).is_some(),
        "pointer {pointer}: no parent {parent}"
    );
    let removed = payload
        .pointer_mut(parent)
        .and_then(Value::as_object_mut)
        .and_then(|object| object.remove(&key));
    assert!(
        removed.is_some(),
        "pointer {pointer} names no object member"
    );
}

#[test]
fn consumer_payloads_are_refused_as_is_and_read_without_the_added_keys() {
    let mut seen = 0;
    let mut schemas: Vec<_> = std::fs::read_dir(vendor()).unwrap().flatten().collect();
    schemas.sort_by_key(std::fs::DirEntry::file_name);
    for schema in schemas {
        let dir = schema.path().join("consumer");
        let Ok(files) = std::fs::read_dir(&dir) else {
            continue;
        };
        let name = schema.file_name().to_string_lossy().into_owned();
        let read = reader(&name);
        for file in files.flatten() {
            let fixture: Value =
                serde_json::from_str(&std::fs::read_to_string(file.path()).unwrap()).unwrap();
            let rel = format!("{name}/consumer/{}", file.file_name().to_string_lossy());
            let mut payload = fixture["payload"].clone();
            assert!(
                read(&payload).is_err(),
                "{rel}: read with keys of a later minor"
            );
            let pointers: Vec<&str> = fixture["unknown"]
                .as_array()
                .expect("`unknown` pointers")
                .iter()
                .map(|pointer| pointer.as_str().expect("a pointer string"))
                .collect();
            // Each added key alone is refused: strip the others and read.
            for (index, pointer) in pointers.iter().enumerate() {
                let mut alone = fixture["payload"].clone();
                for (other, rest) in pointers.iter().enumerate() {
                    if other != index {
                        strip(&mut alone, rest);
                    }
                }
                assert!(read(&alone).is_err(), "{rel}: {pointer} alone is read");
            }
            for pointer in &pointers {
                strip(&mut payload, pointer);
            }
            if let Err(error) = read(&payload) {
                panic!("{rel}: refused without the added keys: {error}");
            }
            seen += 1;
        }
    }
    assert!(seen >= 7, "only {seen} consumer fixtures");
}

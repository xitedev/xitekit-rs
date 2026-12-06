//! The spec's widget query vectors (`fixtures/widget-query/namespace/case.json`, D72, D74)
//! against `xitekit_core::widget_query`.

mod support;

use serde_json::Value;
use support::{read_json, spec_dir};
use xitekit_core::{TableFeatures, widget_query};

fn pairs(value: &Value) -> Vec<(String, String)> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| {
            (
                pair[0].as_str().unwrap().to_owned(),
                pair[1].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn namespace_vectors() {
    let case = read_json(&spec_dir().join("fixtures/widget-query/namespace/case.json"));
    let vectors = case["vectors"].as_array().unwrap();
    let mut ops = std::collections::BTreeSet::new();
    for vector in vectors {
        let input = &vector["input"];
        let widget = input["widget"].as_str().unwrap();
        let features: TableFeatures = serde_json::from_value(input["features"].clone()).unwrap();
        let page = pairs(&input["page"]);
        let op = vector["op"].as_str().unwrap();
        ops.insert(op);
        match op {
            "read" => assert_eq!(
                widget_query::read(widget, &features, &page),
                pairs(&vector["expected"]),
                "{vector}"
            ),
            "write" => assert_eq!(
                widget_query::write(widget, &features, &page, &pairs(&input["state"])),
                pairs(&vector["expected"]),
                "{vector}"
            ),
            "serialize" => assert_eq!(
                widget_query::serialize(&page),
                vector["expected"].as_str().unwrap(),
                "{vector}"
            ),
            other => panic!("unknown op {other}"),
        }
    }
    assert_eq!(
        ops.into_iter().collect::<Vec<_>>(),
        ["read", "serialize", "write"]
    );
}

/// D74: a key or value that holds `&`, `=`, `#`, `%` or `+` stays one pair after a round trip
/// through the serialized query.
#[test]
fn serialized_queries_never_split_or_inject() {
    let page = [
        ("orders[filter][a&b=c]", "x#y%z+w"),
        ("orders[page]", "2&orders[page]=9"),
    ];
    let text = widget_query::serialize(&page);
    assert!(!text.contains(['#', '[', ']']), "{text}");
    assert_eq!(text.matches('&').count(), 1, "{text}");
    assert_eq!(text.matches('=').count(), 2, "{text}");
    let features = TableFeatures::new().pagination().filters().history();
    let decoded: Vec<(String, String)> = text
        .split('&')
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap();
            let decode = |s: &str| {
                let s = s.replace('+', " ");
                let bytes = s.as_bytes();
                let mut out = Vec::new();
                let mut i = 0;
                while i < bytes.len() {
                    if bytes[i] == b'%' {
                        out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
                        i += 3;
                    } else {
                        out.push(bytes[i]);
                        i += 1;
                    }
                }
                String::from_utf8(out).unwrap()
            };
            (decode(key), decode(value))
        })
        .collect();
    assert_eq!(
        widget_query::read("orders", &features, &decoded),
        [
            ("filter[a&b=c]".to_owned(), "x#y%z+w".to_owned()),
            ("page".to_owned(), "2&orders[page]=9".to_owned()),
        ]
    );
}

#[test]
fn without_history_nothing_is_read_or_written() {
    let features = TableFeatures::new().filters();
    let page = [("orders[filter][x]", "1"), ("tab", "a")];
    assert!(widget_query::read("orders", &features, &page).is_empty());
    assert_eq!(
        widget_query::write("orders", &features, &page, &[("filter[x]", "2")]),
        [
            ("orders[filter][x]".to_owned(), "1".to_owned()),
            ("tab".to_owned(), "a".to_owned())
        ]
    );
}

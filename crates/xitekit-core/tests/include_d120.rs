//! D120: `table.includes`, `include=` and `table-data.included`.

use serde_json::{Value, json};
use xitekit_core::{
    Cell, Column, IgnoreReason, Included, Key, Mask, Permissions, RelatedRow, Row, Table,
    TableData, TableFeatures, TableInclude, TableMeta, TableQuery,
};

struct Actor(&'static [&'static str]);

impl Permissions for Actor {
    fn allows(&self, permission: &str) -> bool {
        self.0.contains(&permission)
    }
}

fn parts() -> Table {
    Table::new("parts")
        .column(Column::text("name"))
        .column(Column::relation("brand"))
        .include("brand")
        .include(TableInclude::new("sellers").can("sellers.view"))
}

fn ignored(query: &TableQuery) -> Value {
    serde_json::to_value(&query.ignored).unwrap()
}

#[test]
fn includes_go_out_per_actor() {
    let table = parts().authorize(&Actor(&["sellers.view"]));
    let wire = serde_json::to_value(&table).unwrap();
    assert_eq!(wire["includes"], json!(["brand", "sellers"]));

    let table = parts().authorize(&Actor(&[]));
    assert_eq!(
        serde_json::to_value(&table).unwrap()["includes"],
        json!(["brand"])
    );

    let none = Table::new("parts")
        .column(Column::text("name"))
        .include(TableInclude::new("sellers").can("sellers.view"))
        .authorize(&Actor(&[]));
    assert!(
        serde_json::to_value(&none)
            .unwrap()
            .get("includes")
            .is_none()
    );

    // Unresolved, duplicate, badly named or more than ten for one actor: refused.
    assert!(serde_json::to_value(parts()).is_err());
    let twice = Table::new("t")
        .column(Column::text("name"))
        .include("a")
        .include("a");
    assert!(serde_json::to_value(twice).is_err());
    let bad = Table::new("t")
        .column(Column::text("name"))
        .include("Bad Name");
    assert!(serde_json::to_value(bad).is_err());
    let mut many = Table::new("t").column(Column::text("name"));
    for index in 0..11 {
        many = many.include(format!("r{index}"));
    }
    assert!(serde_json::to_value(&many).is_err());
}

#[test]
fn relations_name_what_the_columns_read() {
    let table = Table::new("parts")
        .column(Column::text("name"))
        .column(Column::relation("brand"))
        .column(Column::relation_count("offers"))
        .column(Column::stack(
            "seller",
            [Column::relation("seller"), Column::text("city")],
        ))
        .column(Column::relation_many("brand", 3));
    assert_eq!(table.relations(), ["brand", "offers", "seller"]);
}

#[test]
fn only_a_json_call_reads_include() {
    let table = parts().authorize(&Actor(&["sellers.view"]));
    assert!(
        TableQuery::parse(&table, "include=brand")
            .unwrap()
            .includes
            .is_empty()
    );
    assert!(
        TableQuery::parse(&table, "include=brand")
            .unwrap()
            .ignored
            .is_empty()
    );

    let query = TableQuery::parse_json(&table, "include=%20brand%20,,sellers,brand").unwrap();
    assert_eq!(query.includes, ["brand", "sellers"]);
    assert!(query.ignored.is_empty());

    // The last `include` counts; `include[]` is not `include`.
    let query =
        TableQuery::parse_json(&table, "include=brand&include[]=x&include=sellers").unwrap();
    assert_eq!(query.includes, ["sellers"]);
    assert!(query.ignored.is_empty());

    // A lazy widget URL reads it whatever its features.
    let query = TableQuery::parse_widget(&table, None, "include=brand").unwrap();
    assert_eq!(query.includes, ["brand"]);
    let features = TableFeatures::default();
    let query = TableQuery::parse_widget(&table, Some(&features), "include=brand").unwrap();
    assert_eq!(query.includes, ["brand"]);

    // Without `includes` the parameter belongs to the application.
    let plain = Table::new("plain").column(Column::text("name"));
    let query = TableQuery::parse_json(&plain, "include=brand").unwrap();
    assert!(query.includes.is_empty() && query.ignored.is_empty());
}

#[test]
fn refused_names_are_reported_in_query_order() {
    // `sellers` is not offered to this actor: reported like a relation that does not exist.
    let table = parts().authorize(&Actor(&[]));
    let names: Vec<String> = (0..12).map(|index| format!("r{index}")).collect();
    let query = TableQuery::parse_json(
        &table,
        &format!(
            "sort=x&include=sellers,Bad%20Name,brand,{}&strict=1",
            names.join(",")
        ),
    )
    .unwrap();
    assert_eq!(query.includes, ["brand"]);
    let ignored = ignored(&query);
    assert_eq!(
        ignored[0],
        json!({"param": "sort", "value": "x", "reason": "unknown"})
    );
    assert_eq!(
        ignored[1],
        json!({"param": "include", "value": "sellers", "reason": "unknown"})
    );
    assert_eq!(ignored[2], json!({"param": "include", "reason": "unknown"}));
    // Ten distinct names are tried: sellers, Bad Name, brand and r0..r6.
    assert_eq!(ignored[3]["value"], "r0");
    assert_eq!(
        ignored[9],
        json!({"param": "include", "value": "r6", "reason": "unknown"})
    );
    assert_eq!(
        ignored[10],
        json!({"param": "include", "value": "r7", "reason": "not_allowed"})
    );
    assert_eq!(ignored[14]["value"], "r11");
    assert_eq!(ignored[15]["param"], "strict");
    assert_eq!(query.ignored[15].reason, IgnoreReason::Disabled);
}

fn page(keys: &[i64]) -> TableData {
    let rows = keys
        .iter()
        .map(|key| Row::new(*key).cell("name", Cell::new(format!("Part {key}"))))
        .collect();
    TableData::new(rows, TableMeta::paginate(1, 25, keys.len() as u64))
}

fn brands() -> Table {
    Table::new("brands").column(Column::text("name"))
}

fn related(key: impl Into<Key>) -> RelatedRow {
    RelatedRow::for_table(&brands(), key, []).unwrap()
}

fn brand(key: i64) -> RelatedRow {
    RelatedRow::for_table(
        &brands(),
        key,
        [("name".to_owned(), Cell::new(format!("Brand {key}")))],
    )
    .unwrap()
}

#[test]
fn included_has_every_row_and_one_shape() {
    let data = page(&[12, 13]).include(
        "brand",
        [
            (Key::from(12), Included::one(Some(brand(4)))),
            (Key::from(13), Included::one(None)),
        ],
    );
    let wire = serde_json::to_value(&data).unwrap();
    assert_eq!(
        wire["included"],
        json!({"brand": {"12": {"key": 4, "cells": {"name": {"v": "Brand 4"}}}, "13": null}})
    );
    assert_eq!(serde_json::from_value::<TableData>(wire).unwrap(), data);

    let missing = page(&[12, 13]).include("brand", [(Key::from(12), Included::one(None))]);
    assert!(serde_json::to_value(&missing).is_err());
    let extra = page(&[12]).include(
        "brand",
        [
            (Key::from(12), Included::one(None)),
            (Key::from(99), Included::one(None)),
        ],
    );
    assert!(serde_json::to_value(&extra).is_err());
    let mixed = page(&[12, 13]).include(
        "brand",
        [
            (Key::from(12), Included::one(None)),
            (Key::from(13), Included::many([])),
        ],
    );
    assert!(serde_json::to_value(&mixed).is_err());

    let mut also_ignored = page(&[12]).include("brand", [(Key::from(12), Included::one(None))]);
    also_ignored
        .meta
        .ignored
        .push(xitekit_core::IgnoredParam::new("include", IgnoreReason::Unknown).value("brand"));
    assert!(serde_json::to_value(&also_ignored).is_err());

    // A page without rows has an empty entry map.
    let empty = page(&[]).include("brand", Vec::<(Key, Included)>::new());
    assert_eq!(
        serde_json::to_value(&empty).unwrap()["included"],
        json!({"brand": {}})
    );
}

#[test]
fn many_is_ordered_by_key_and_capped() {
    let records = (0..150)
        .rev()
        .map(brand)
        .chain([related("b"), related("a"), related("7")]);
    let Included::Many(rows) = Included::many(records) else {
        panic!("a list");
    };
    assert_eq!(rows.len(), xitekit_core::MAX_INCLUDED);
    assert_eq!(rows[0].key, Key::from(0));
    assert_eq!(rows[99].key, Key::from(99));

    let rows = Included::many([related("b"), brand(7), related("7")]);
    let data = page(&[1]).include("models", [(Key::from(1), rows)]);
    assert_eq!(
        serde_json::to_value(&data).unwrap()["included"]["models"]["1"],
        json!([{"key": 7, "cells": {"name": {"v": "Brand 7"}}}, {"key": "b", "cells": {}}])
    );

    // Hand-built lists out of order, or with a key twice, are refused.
    let mut data = page(&[1]).include(
        "models",
        [(Key::from(1), Included::Many(vec![brand(2), brand(1)]))],
    );
    assert!(serde_json::to_value(&data).is_err());
    data = page(&[1]).include(
        "models",
        [(Key::from(1), Included::Many(vec![brand(4), related("4")]))],
    );
    assert!(serde_json::to_value(&data).is_err());
}

#[test]
fn related_rows_pass_the_related_tables_visibility_and_masks() {
    let brands = Table::new("brands")
        .column(Column::text("name"))
        .column(Column::text("revenue").can("brands.finance"))
        .column(Column::text("phone").masked(Mask::phone(2)))
        .authorize(&Actor(&[]));
    let row = RelatedRow::for_table(
        &brands,
        4,
        [
            ("name".to_owned(), Cell::new("Acme")),
            ("revenue".to_owned(), Cell::new("1000")),
            ("phone".to_owned(), Cell::null()),
        ],
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(&row).unwrap(),
        json!({"key": 4, "cells": {"name": {"v": "Acme"}, "phone": {"v": null}}})
    );
    let unresolved = Table::new("brands").column(Column::text("revenue").can("brands.finance"));
    assert!(RelatedRow::for_table(&unresolved, 4, []).is_err());
    let raw = RelatedRow::for_table(
        &brands,
        4,
        [("phone".to_owned(), Cell::new("+380 44 123 45 67"))],
    );
    assert!(raw.is_err());
}

#[test]
fn visible_data_answers_exactly_the_applied_names() {
    let table = parts().authorize(&Actor(&["sellers.view"]));
    let query = TableQuery::parse_json(&table, "include=brand").unwrap();
    let rows = page(&[1]).rows;
    let data = || TableData::new(rows.clone(), query.meta(1));
    let answered = data().include("brand", [(Key::from(1), Included::one(None))]);
    assert!(table.visible_data(&answered).unwrap().included.is_some());
    // An applied name left unanswered, or a name the query did not apply.
    assert!(table.visible_data(&data()).is_err());
    let extra = answered
        .clone()
        .include("sellers", [(Key::from(1), Included::many([]))]);
    assert!(table.visible_data(&extra).is_err());
    // A query that did not read `include` (an Inertia visit), or a hand-built meta.
    let inertia = TableQuery::parse(&table, "include=brand").unwrap();
    let data = TableData::new(page(&[1]).rows, inertia.meta(1))
        .include("brand", [(Key::from(1), Included::one(None))]);
    assert!(table.visible_data(&data).is_err());
    let data = page(&[1]).include("brand", [(Key::from(1), Included::one(None))]);
    assert!(table.visible_data(&data).is_err());
    assert!(table.visible_data(&page(&[1])).unwrap().included.is_none());

    // Parsed against the widest table, sent with one that does not offer `sellers`.
    let query = TableQuery::parse_json(&table, "include=brand,sellers").unwrap();
    let data = TableData::new(page(&[1]).rows, query.meta(1))
        .include("brand", [(Key::from(1), Included::one(None))])
        .include("sellers", [(Key::from(1), Included::many([]))]);
    let narrow = parts().authorize(&Actor(&[]));
    let sent = narrow.visible_data(&data).unwrap().included.unwrap();
    assert!(sent.contains_key("brand") && !sent.contains_key("sellers"));
}

#[test]
fn include_names_trim_unicode_white_space() {
    let table = parts().authorize(&Actor(&[]));
    for (raw, applied) in [
        ("include=%C2%85brand", true),
        ("include=%C2%A0brand%C2%A0", true),
        ("include=%EF%BB%BFbrand", false),
    ] {
        let query = TableQuery::parse_json(&table, raw).unwrap();
        assert_eq!(query.includes == ["brand"], applied, "{raw}");
    }
    let query = TableQuery::parse_json(&table, "include=%C2%85,brand").unwrap();
    assert!(query.ignored.is_empty());
}

#[test]
fn a_long_include_value_reports_at_most_the_ignored_cap() {
    let table = parts().authorize(&Actor(&[]));
    let names: Vec<String> = (0..5000).map(|index| format!("r{index}")).collect();
    let query = TableQuery::parse_json(&table, &format!("include={}", names.join(","))).unwrap();
    assert_eq!(query.ignored.len(), xitekit_core::MAX_IGNORED);
    assert_eq!(query.ignored[49].value.as_deref(), Some("r49"));
    assert_eq!(query.ignored[49].reason, IgnoreReason::NotAllowed);
}

//! D245 table export, D246 saved views and D247 order and accent folding: the spec vectors
//! (`fixtures/export/*`, `fixtures/sort/*`, `fixtures/search/fold/*`) and the builders.

mod support;

use serde_json::{Value, json};
use support::{read_json, spec_dir};
use xitekit_core::{
    Cell, Column, ExportDelimiter, ExportFile, ExportFormat, ExportName, IgnoreReason, Key, Mask,
    Money, Row, SearchSpec, SqlDialect, Table, TableData, TableExport, TableQuery, TableViews,
    ViewRefusal, ViewSaveRequest, ViewUpdateRequest, csv_field, fold_accents,
};

fn vectors(path: &str) -> Vec<Value> {
    let case = read_json(&spec_dir().join("fixtures").join(path));
    case["vectors"].as_array().expect("vectors").clone()
}

#[test]
fn csv_cell_vectors() {
    for vector in vectors("export/csv-cell/case.json") {
        let input = &vector["input"];
        let delimiter = match input["delimiter"].as_str() {
            Some(";") => ExportDelimiter::Semicolon,
            _ => ExportDelimiter::Comma,
        };
        let (text, number) = match &input["value"] {
            Value::Null => (String::new(), false),
            Value::String(text) => (text.clone(), input["number"] == true),
            Value::Number(number) => (number.to_string(), true),
            Value::Bool(b) => (b.to_string(), false),
            other => panic!("unexpected value {other}"),
        };
        assert_eq!(
            csv_field(&text, number, delimiter),
            vector["expected"].as_str().expect("expected"),
            "{}",
            vector["note"]
        );
    }
}

#[test]
fn filename_vectors() {
    for vector in vectors("export/filename/case.json") {
        let input = &vector["input"];
        let format =
            ExportFormat::parse(input["format"].as_str().expect("format")).expect("a format");
        let name = ExportName::new(
            input["base"].as_str().expect("base"),
            input["date"].as_str().expect("date"),
            format,
        );
        assert_eq!(
            name.content_disposition(),
            vector["expected"].as_str().expect("expected"),
            "{}",
            vector["note"]
        );
    }
}

#[test]
fn sort_vectors() {
    for vector in vectors("sort/nulls/case.json") {
        let input = &vector["input"];
        let mut column = Column::text("value").sortable();
        if input["nulls"] == "first" {
            column = column.sort_nulls_first();
        }
        let table = Table::new("t")
            .column(Column::text("key"))
            .column(column)
            .sort("value", ["value"]);
        let query = TableQuery::parse(&table, &format!("sort={}", input["sort"].as_str().unwrap()))
            .expect("a query");
        let order = query.order(&table, "key");
        let mut rows: Vec<&Value> = input["rows"].as_array().unwrap().iter().collect();
        rows.sort_by(|a, b| {
            for key in &order {
                let value = |row: &Value| -> Option<String> {
                    match &row[key.key.as_str()] {
                        Value::Null => None,
                        // Zero-padded so text order is number order in the vectors.
                        Value::Number(n) => Some(format!("{:020}", n.as_i64().unwrap())),
                        Value::String(s) => Some(s.clone()),
                        other => panic!("{other}"),
                    }
                };
                let ordering = key.compare(value(a), value(b));
                if ordering.is_ne() {
                    return ordering;
                }
            }
            std::cmp::Ordering::Equal
        });
        let per_page = usize::try_from(input["perPage"].as_u64().unwrap()).unwrap();
        let pages: Vec<Vec<i64>> = rows
            .chunks(per_page)
            .map(|page| {
                page.iter()
                    .map(|row| row["key"].as_i64().unwrap())
                    .collect()
            })
            .collect();
        let expected: Vec<Vec<i64>> = serde_json::from_value(vector["expected"].clone()).unwrap();
        assert_eq!(pages, expected, "{}", vector["note"]);
    }
}

#[test]
fn order_sql_per_dialect() {
    let table = Table::new("t")
        .column(Column::text("name").sortable())
        .column(Column::text("note").sortable().sort_nulls_first())
        .sort("name", ["name", "note"]);
    let query = TableQuery::parse(&table, "sort=-name,note").unwrap();
    let order = query.order(&table, "id");
    let sql: Vec<String> = order
        .iter()
        .map(|key| key.sql(&key.key, SqlDialect::Postgres))
        .collect();
    assert_eq!(
        sql,
        [
            "name DESC NULLS LAST",
            "note ASC NULLS FIRST",
            "id ASC NULLS LAST"
        ]
    );
    assert_eq!(
        order[0].sql("name", SqlDialect::Sqlite),
        "name IS NULL ASC, name DESC"
    );
    assert_eq!(
        order[1].sql("note", SqlDialect::MySql),
        "note IS NULL DESC, note ASC"
    );
    // A sort that ends with the key gets no second key.
    let by_id = Table::new("t")
        .column(Column::text("id").sortable())
        .sort("id", ["id"]);
    let query = TableQuery::parse(&by_id, "sort=-id").unwrap();
    assert_eq!(query.order(&by_id, "id").len(), 1);
}

/// The fold vectors, run against the seed's products: the term and each `name` and `sku`
/// lowercased (Q9), folded when the SearchSpec asks, and matched by containment.
#[test]
fn fold_vectors() {
    let dir = spec_dir().join("fixtures/search/fold");
    let seed = std::fs::read_to_string(dir.join("seed.sql")).unwrap();
    let products: Vec<(i64, String, String)> = seed
        .lines()
        .filter(|line| line.starts_with("INSERT INTO products"))
        .map(|line| {
            let values = line.split("VALUES (").nth(1).unwrap();
            let mut parts = values.splitn(4, ", ");
            let id = parts.next().unwrap().parse().unwrap();
            parts.next();
            let rest = parts.next().unwrap().to_owned() + ", " + parts.next().unwrap();
            let mut quoted = rest.split('\'').skip(1).step_by(2);
            (
                id,
                quoted.next().unwrap().to_owned(),
                quoted.next().unwrap().to_owned(),
            )
        })
        .collect();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path().join("case.json");
        if !path.exists() {
            continue;
        }
        let case = read_json(&path);
        let spec: SearchSpec = serde_json::from_value(case["spec"].clone()).expect("a SearchSpec");
        let url = case["url"].as_str().unwrap();
        let term = url.split("search=").nth(1).unwrap();
        let term = percent_decode(term).to_lowercase();
        let fold = |text: &str| {
            if spec.folds_accents() {
                fold_accents(text)
            } else {
                text.to_owned()
            }
        };
        let term = fold(&term);
        let ids: Vec<i64> = products
            .iter()
            .filter(|(_, name, sku)| {
                fold(&name.to_lowercase()).contains(&term)
                    || fold(&sku.to_lowercase()).contains(&term)
            })
            .map(|(id, ..)| *id)
            .collect();
        let expected: Vec<i64> = serde_json::from_value(case["expected_ids"].clone()).unwrap();
        assert_eq!(ids, expected, "{}", case["id"]);
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            out.push(u8::from_str_radix(&text[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

fn items(export: bool) -> Table {
    let phone_mask = Mask::partial(4);
    let mut table = Table::new("items")
        .column(Column::formatted("id", xitekit_core::TextFormat::Id).title("ID"))
        .column(Column::text("name").title("Name"))
        .column(
            Column::text("phone")
                .title("Phone")
                .sensitive_mask(phone_mask),
        )
        .column(
            Column::text("internal")
                .title("Internal")
                .can("items.internal"),
        )
        .column(Column::text("price").title("Price"))
        .column(Column::actions("actions"));
    if export {
        table = table
            .export(TableExport::new([ExportFormat::Csv, ExportFormat::Xlsx]).can("items.export"));
    }
    table
}

fn rows() -> Vec<Row> {
    vec![
        Row::new(1)
            .cell("id", Cell::new(1))
            .cell("name", Cell::new("=HYPERLINK(\"x\")"))
            .cell("phone", Cell::new("+380501234567"))
            .cell("internal", Cell::new("SECRET-CODE"))
            .cell(
                "price",
                Cell::money(
                    Money::new("-12.50".parse().unwrap(), "USD".parse().unwrap()).unwrap(),
                    "-$12.50",
                ),
            ),
    ]
}

#[test]
fn export_needs_its_own_ability() {
    let table = items(true).authorize(&["items.view"][..]);
    let json = serde_json::to_value(&table).unwrap();
    assert!(json.get("export").is_none(), "absent, not disabled");
    assert!(ExportFile::new(&table, ExportFormat::Csv).is_err());

    let table = items(true).authorize(&["items.export"][..]);
    let json = serde_json::to_value(&table).unwrap();
    assert_eq!(json["export"], json!({"formats": ["csv", "xlsx"]}));
}

#[test]
fn csv_holds_only_visible_columns_masked_and_guarded() {
    // The actor may see the phone in clear on screen: the file still carries the mask.
    let table = items(true).authorize(&["items.export"][..]);
    let data = TableData::new(rows(), TableQuery::first_page(&table).meta(1));
    let mut file = ExportFile::new(&table, ExportFormat::Csv).unwrap();
    file.push(&data).unwrap();
    let text = String::from_utf8(file.finish()).unwrap();
    assert_eq!(
        text,
        "\u{feff}ID,Name,Phone,Price\r\n1,\"'=HYPERLINK(\"\"x\"\")\",•••• 4567,'-$12.50\r\n"
    );
    assert!(
        !text.contains("SECRET") && !text.contains("380501234567") && !text.contains("Internal")
    );
}

#[test]
fn xlsx_holds_values_only() {
    let table = items(true).authorize(&["items.export", "items.internal"][..]);
    let data = TableData::new(rows(), TableQuery::first_page(&table).meta(1));
    let mut file = ExportFile::new(&table, ExportFormat::Xlsx).unwrap();
    file.push(&data).unwrap();
    let bytes = file.finish();
    assert_eq!(&bytes[..4], b"PK\x03\x04");
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.contains("SECRET-CODE"),
        "the internal column is visible to this actor"
    );
    assert!(text.contains("=HYPERLINK(&quot;x&quot;)"));
    assert!(text.contains("<v>-12.50</v>"));
    assert!(!text.contains("<f>") && !text.contains("t=\"str\"") && !text.contains("definedName"));
    assert!(!text.contains("380501234567"));
}

#[test]
fn a_sensitive_column_without_a_file_mask_refuses_the_export() {
    let table = Table::new("items")
        .column(Column::text("phone").sensitive())
        .export(TableExport::new([ExportFormat::Csv]).open_to_table_viewers())
        .authorize(&[""][..]);
    assert!(ExportFile::new(&table, ExportFormat::Csv).is_err());
}

#[test]
fn an_export_without_a_gate_is_never_offered() {
    let table = Table::new("items")
        .column(Column::text("name"))
        .export(TableExport::new([ExportFormat::Csv]))
        .authorize(&["items.export"][..]);
    assert!(table.sent_export().is_none());
    assert!(ExportFile::new(&table, ExportFormat::Csv).is_err());
    assert!(serde_json::to_value(&table).is_err());

    let open = Table::new("items")
        .column(Column::text("name"))
        .export(TableExport::new([ExportFormat::Csv]).open_to_table_viewers())
        .authorize(&[""][..]);
    assert!(open.sent_export().is_some());
    assert!(serde_json::to_value(&open).unwrap()["export"].is_object());
}

#[test]
fn a_stack_exports_its_children() {
    let table = Table::new("items")
        .column(
            Column::stack(
                "who",
                [
                    Column::text("name").title("Name"),
                    Column::text("mail").title("Mail").can("mail"),
                ],
            )
            .title("Who"),
        )
        .export(TableExport::new([ExportFormat::Csv]).open_to_table_viewers())
        .authorize(&["x"][..]);
    let data = TableData::new(
        vec![
            Row::new(1)
                .cell("name", Cell::new("Ann"))
                .cell("mail", Cell::new("a@example.test")),
        ],
        TableQuery::first_page(&table).meta(1),
    );
    let mut file = ExportFile::new(&table, ExportFormat::Csv).unwrap();
    file.push(&data).unwrap();
    assert_eq!(file.finish(), "\u{feff}Who · Name\r\nAnn\r\n".as_bytes());
}

#[test]
fn export_declarations_are_checked() {
    for bad in [
        json!({"formats": []}),
        json!({"formats": ["csv", "csv"]}),
        json!({"formats": ["csv"], "maxRows": 0}),
        json!({"formats": ["csv"], "maxRows": 100_001}),
        json!({"formats": ["csv"], "filename": ".hidden"}),
        json!({"formats": ["csv"], "filename": "a/b"}),
    ] {
        let table = json!({"$v": 1, "kind": "table", "id": "t", "endpoint": "/_xk/table/t",
            "columns": [{"type": "text", "name": "a"}], "export": bad});
        assert!(serde_json::from_value::<Table>(table).is_err(), "{bad}");
    }
    let too_many = TableExport::new([ExportFormat::Csv]).max_rows(4);
    assert_eq!(
        too_many.too_many_message(),
        "The export has more than 4 rows. Narrow it with filters or search."
    );
}

fn views_table(can_internal: bool) -> Table {
    Table::new("items")
        .column(Column::text("status").filterable())
        .column(Column::text("name").sortable())
        .column(Column::text("phone").sortable().masked(Mask::partial(4)))
        .column(Column::text("internal").sortable().can("internal"))
        .filter(xitekit_core::Filter::text("status"))
        .filter(xitekit_core::Filter::text("internal").can("internal"))
        .sort("name", ["name", "internal"])
        .views(TableViews::new().max(2))
        .authorize(&[if can_internal { "internal" } else { "none" }][..])
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn a_saved_state_keeps_only_what_the_actor_may_use() {
    let state = pairs(&[
        ("filter[status]", "draft"),
        ("filter[internal]", "AC"),
        ("sort", "-internal,name"),
        ("page", "2"),
        ("filter[phone]", "x"),
        ("selection", "1"),
        ("perPage", "50"),
    ]);
    let reduced = views_table(false).reduce_view_state(&state);
    assert_eq!(
        reduced.kept,
        pairs(&[("filter[status]", "draft"), ("sort", "name")])
    );
    let ignored: Vec<(String, IgnoreReason, Option<String>)> = reduced
        .ignored
        .iter()
        .map(|i| (i.param.clone(), i.reason, i.value.clone()))
        .collect();
    assert_eq!(
        ignored,
        [
            ("filter[internal]".into(), IgnoreReason::Unknown, None),
            (
                "sort".into(),
                IgnoreReason::Unknown,
                Some("-internal".into())
            ),
            ("page".into(), IgnoreReason::NotAllowed, Some("2".into())),
            ("filter[phone]".into(), IgnoreReason::Masked, None),
            ("selection".into(), IgnoreReason::Unknown, None),
            ("perPage".into(), IgnoreReason::Disabled, Some("50".into())),
        ]
    );
    // An actor who sees the internal column keeps its pairs.
    let kept = views_table(true).reduce_view_state(&state).kept;
    assert!(kept.contains(&("filter[internal]".to_owned(), "AC".to_owned())));
    assert!(kept.contains(&("sort".to_owned(), "-internal,name".to_owned())));
}

#[test]
fn a_hidden_sort_key_after_many_invalid_ones_is_never_kept() {
    let mut sort: Vec<String> = (1..=51).map(|n| format!("j{n}")).collect();
    sort.push("internal".to_owned());
    sort.push("x".repeat(300));
    sort.push("name".to_owned());
    sort.push("name".to_owned());
    let state = vec![("sort".to_owned(), sort.join(","))];
    let kept = views_table(false).reduce_view_state(&state).kept;
    assert_eq!(kept, pairs(&[("sort", "name")]));
}

#[test]
fn the_default_state_is_reduced_and_left_out_when_empty() {
    let table = views_table(false);
    let views = TableViews::new().default_state(&table, &pairs(&[("filter[internal]", "AC")]));
    assert_eq!(views.default_state, None);
    let views = TableViews::new().default_state(&table, &pairs(&[("sort", "-internal,name")]));
    assert_eq!(views.default_state, Some(pairs(&[("sort", "name")])));
}

#[test]
fn view_bodies_are_read_leniently() {
    let saved = ViewSaveRequest::read(
        &json!({"name": "  Drafts ", "state": [["sort", "name"]], "default": true}),
    )
    .unwrap();
    assert_eq!(saved.name, "Drafts");
    assert_eq!(saved.default, Some(true));
    let refused = ViewSaveRequest::read(&json!({"name": "", "state": [["sort", 1]]})).unwrap_err();
    let ViewRefusal::Invalid(messages) = refused else {
        panic!()
    };
    assert_eq!(messages.keys().collect::<Vec<_>>(), ["name", "state"]);
    assert_eq!(
        ViewSaveRequest::read(&json!([1])),
        Err(ViewRefusal::Malformed)
    );
    assert_eq!(
        ViewUpdateRequest::read(&json!({})),
        Err(ViewRefusal::Malformed)
    );
    assert!(ViewUpdateRequest::read(&json!({"default": false})).is_ok());
    let _ = Key::from(1);
}

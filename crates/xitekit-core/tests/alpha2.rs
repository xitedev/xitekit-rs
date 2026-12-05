//! Spec 0.3.0-alpha.2 (decisions D35–D53) as far as the core types carry them: the table
//! query rules of `access/table-query-rules` (D36, D37, D38, D41, D42, D48), filter `default`
//! validity (D36), and error keys with `-` (D40).

mod support;

use serde_json::{Value, json};
use support::{assert_valid, read_json, spec_dir};
use xitekit_core::{
    Column, Filter, FilterInput, FilterStrategy, FilterValue, IgnoreReason, Page, PageErrors,
    Scalar, SelectOption, Table, TableData, TableQuery, TextFormat, ValidationError,
};

fn fixture(rel: &str) -> Value {
    read_json(&spec_dir().join("fixtures").join(rel))
}

fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("serializes")
}

/// The items table of `access/table-query-rules` as the admin sees it.
fn items() -> Table {
    Table::new("items")
        .title("Items")
        .endpoint("/_xk/table/items")
        .column(
            Column::formatted("id", TextFormat::Id)
                .title("ID")
                .sortable(),
        )
        .column(Column::text("name").title("Name").sortable().filterable())
        .column(
            Column::badge("status")
                .title("Status")
                .sortable()
                .filterable(),
        )
        .column(
            Column::formatted("cost", TextFormat::Money)
                .title("Cost")
                .sortable(),
        )
        .filter(
            Filter::select("status")
                .title("Status")
                .strategy(FilterStrategy::Exact)
                .options([
                    SelectOption::new("draft", "Draft"),
                    SelectOption::new("published", "Published"),
                    SelectOption::new("archived", "Archived"),
                ])
                .default_value(FilterValue::Scalar(Scalar::from("draft"))),
        )
        .filter(
            Filter::text("name")
                .title("Name")
                .strategy(FilterStrategy::Prefix),
        )
        .filter(
            Filter::date_range("updatedAt")
                .title("Updated")
                .strategy(FilterStrategy::Range),
        )
        .sort("id", ["id", "name", "status", "cost"])
        .per_page(25)
        .per_page_options([25, 50])
}

fn query_of(url: &str) -> &str {
    url.split_once('?').map_or("", |(_, query)| query)
}

/// `meta` without the row counts, which depend on the rows the case seeds.
fn query_meta(meta: &Value) -> Value {
    let mut meta = meta.clone();
    let object = meta.as_object_mut().unwrap();
    object.remove("total");
    object.remove("lastPage");
    meta
}

#[test]
fn table_query_rules_case() {
    let case = "access/table-query-rules";
    let table = items();
    // The case runner's schema spells out the empty command lists and `selectable: false`.
    let mut schema = fixture(&format!("{case}/expected.admin.schema.json"));
    for key in ["actions", "buttons", "selectable"] {
        schema.as_object_mut().unwrap().remove(key);
    }
    assert_eq!(to_json(&table), schema);
    let steps = fixture(&format!("{case}/request.json"))["steps"].clone();
    let expected = fixture(&format!("{case}/expected.admin.protocol.json"))["steps"].clone();
    let mut checked = 0;
    for (step, answer) in steps
        .as_array()
        .unwrap()
        .iter()
        .zip(expected.as_array().unwrap())
    {
        let id = step["id"].as_str().unwrap();
        assert_eq!(answer["id"], id);
        let query = query_of(step["url"].as_str().unwrap());
        if step["headers"]["X-Inertia"] == "true" {
            // D48: the page, the bad filter dropped, its message in `props.errors`.
            assert_eq!(answer["status"], 200, "{id}");
            let read = TableQuery::parse_visit(&table, query);
            let props = &answer["body"]["props"];
            let props = if props.is_null() {
                &answer["body"]
            } else {
                props
            };
            let page = Page::table(table.clone(), TableData::new(Vec::new(), read.meta(0)))
                .filter_errors(&read);
            assert_eq!(to_json(&page.errors), props["errors"], "{id}");
            assert_eq!(
                query_meta(&to_json(&read.meta(0))),
                query_meta(&props["data"]["meta"]),
                "{id}"
            );
        } else if answer["status"] == 422 {
            let error = TableQuery::parse(&table, query).unwrap_err();
            assert_eq!(to_json(&error.validation_error()), answer["body"], "{id}");
            assert_valid(
                "validation-error",
                None,
                &to_json(&error.validation_error()),
            );
        } else {
            let read = TableQuery::parse(&table, query).unwrap_or_else(|e| panic!("{id}: {e}"));
            let rows = fixture(&format!("{case}/{}", answer["bodyFile"].as_str().unwrap()));
            assert_eq!(
                query_meta(&to_json(&read.meta(0))),
                query_meta(&rows["meta"]),
                "{id}"
            );
        }
        checked += 1;
    }
    assert_eq!(checked, 15);
}

/// D36: a missing parameter applies the `default`, a blank one clears it; filters switched off
/// on a widget apply none.
#[test]
fn filter_defaults_apply_when_the_parameter_is_missing() {
    let table = Table::new("t")
        .column(Column::text("n"))
        .filter(Filter::boolean("active").default_value(FilterValue::Scalar(Scalar::Bool(true))))
        .filter(
            Filter::select("tag")
                .option(1, "One")
                .option(2, "Two")
                .multiple()
                .default_value(FilterValue::List(vec![Scalar::from(2)])),
        )
        .filter(Filter::date_range("on").default_value(FilterValue::Range(
            xitekit_core::Range::new(Some("2026-01-01".into()), None),
        )));
    let query = TableQuery::parse(&table, "").unwrap();
    assert_eq!(query.filters["active"], FilterInput::Bool(true));
    assert_eq!(
        to_json(&query.meta(0).filters),
        json!({"active": true, "tag": [2], "on": {"from": "2026-01-01"}})
    );
    // Each blank form clears its own filter, and only that one.
    let query = TableQuery::parse(
        &table,
        "filter[active]=&filter[tag][]=&filter[on][from]=&filter[on][to]=",
    )
    .unwrap();
    assert!(query.filters.is_empty(), "{:?}", query.filters);
    assert!(query.ignored.is_empty());
    // A blank parameter of a shape the filter does not take is blank too (D37).
    let query = TableQuery::parse(&table, "filter[active][]=&filter[tag]=%20&filter[on]=").unwrap();
    assert!(query.filters.is_empty(), "{:?}", query.filters);
    // A value replaces the default.
    let query = TableQuery::parse(&table, "filter[active]=0").unwrap();
    assert_eq!(query.filters["active"], FilterInput::Bool(false));
    // A dropped invalid value does not bring the default back (D48).
    let query = TableQuery::parse_visit(&table, "filter[active]=yes");
    assert!(!query.filters.contains_key("active"));
    assert_eq!(query.invalid.unwrap().errors[0].key, "filter.active");
    // A widget with filters off applies no default; with filters on it does.
    let off = TableQuery::parse_widget(&table, None, "").unwrap();
    assert!(off.filters.is_empty());
    let features = xitekit_core::TableFeatures::new().filters();
    let on = TableQuery::parse_widget(&table, Some(&features), "").unwrap();
    assert_eq!(on.filters.len(), 3);
}

/// D36: an invalid `default` is a server error when the schema is built: it never serializes.
#[test]
fn invalid_filter_defaults_fail_closed() {
    let scalar = |value: Scalar| FilterValue::Scalar(value);
    for (filter, default) in [
        (Filter::boolean("b"), scalar(Scalar::from("1"))),
        (
            Filter::boolean("b"),
            FilterValue::List(vec![Scalar::Bool(true)]),
        ),
        (
            Filter::select("s").option(3, "Three"),
            scalar(Scalar::from("3")),
        ),
        (
            Filter::select("s").option("a", "A"),
            scalar(Scalar::from("b")),
        ),
        (
            Filter::select("s").option("a", "A").multiple(),
            scalar(Scalar::from("a")),
        ),
        (Filter::text("t"), scalar(Scalar::from(" padded "))),
        (Filter::text("t"), scalar(Scalar::from("tab\there"))),
        (Filter::date("d"), scalar(Scalar::from("2026-13-45"))),
        (Filter::number("n"), scalar(Scalar::from("5"))),
        (Filter::async_select("o", "owner"), scalar(Scalar::from(12))),
        (
            Filter::date_range("r"),
            FilterValue::Range(xitekit_core::Range::new(
                Some("2026-02-01".into()),
                Some("2026-01-01".into()),
            )),
        ),
    ] {
        let filter = filter.default_value(default.clone());
        assert!(
            serde_json::to_value(&filter).is_err(),
            "{default:?} accepted"
        );
    }
    for (filter, default) in [
        (Filter::boolean("b"), scalar(Scalar::Bool(false))),
        (
            Filter::select("s").option(3, "Three"),
            scalar(Scalar::from(3)),
        ),
        (Filter::text("t"), scalar(Scalar::from("Alpha"))),
        (Filter::number("n"), scalar(Scalar::from(5))),
        (
            Filter::async_select("o", "owner"),
            scalar(Scalar::from("12")),
        ),
    ] {
        let filter = filter.default_value(default.clone());
        assert!(serde_json::to_value(&filter).is_ok(), "{default:?} refused");
    }
    // The spec's fixtures with a default read back.
    let filter: Filter =
        serde_json::from_value(fixture("filter/valid/boolean-default.json")).unwrap();
    assert_eq!(
        to_json(&filter),
        fixture("filter/valid/boolean-default.json")
    );
}

/// D38: `meta.filters` is the typed state of `table-data/valid/typed-filters.json`.
#[test]
fn meta_filters_are_typed() {
    let table = Table::new("t")
        .column(Column::text("n"))
        .filter(Filter::boolean("active"))
        .filter(Filter::select("brand").option(3, "Three"))
        .filter(Filter::date_range("createdAt"))
        .filter(Filter::text("name"))
        .filter(Filter::async_select("owner", "owner"))
        .filter(Filter::number_range("qty"))
        .filter(Filter::async_select("reviewers", "reviewers").multiple());
    let query = TableQuery::parse(
        &table,
        "filter[active]=1&filter[brand]=3&filter[createdAt][from]=2026-01-01&\
         filter[createdAt][to]=2026-01-31&filter[name]=%20Alpha%20&filter[owner]=12&\
         filter[qty][from]=5&filter[qty][to]=10&filter[reviewers][]=12&filter[reviewers][]=15",
    )
    .unwrap();
    let expected = fixture("table-data/valid/typed-filters.json");
    assert_eq!(to_json(&query.meta(0).filters), expected["meta"]["filters"]);
}

/// D41: control characters and long `async_select` values are a 422; search terms are cleaned.
#[test]
fn control_characters_in_filter_values() {
    let table = Table::new("t")
        .column(Column::text("n"))
        .filter(Filter::text("name"))
        .filter(Filter::async_select("owner", "owner"))
        .filter(Filter::text("code").state(xitekit_core::FilterState::Range));
    for (query, key) in [
        ("filter[name]=%00", "filter.name"),
        ("filter[name]=a%7Fb", "filter.name"),
        ("filter[owner]=%09x", "filter.owner"),
        ("filter[code][from]=a%C2%85b", "filter.code.from"),
    ] {
        let error = TableQuery::parse(&table, query).unwrap_err();
        assert_eq!(error.errors[0].key, key, "{query}");
    }
    let long = "x".repeat(256);
    let error = TableQuery::parse(&table, &format!("filter[owner]={long}")).unwrap_err();
    assert_eq!(error.errors[0].key, "filter.owner");
    // White_Space that is also a control character is blank, or trimmed from text.
    let query = TableQuery::parse(&table, "filter[name]=%C2%85&filter[code][to]=%0Bz%0C").unwrap();
    assert!(!query.filters.contains_key("name"));
    assert_eq!(
        query.filters["code"],
        FilterInput::TextRange {
            from: None,
            to: Some("z".into())
        }
    );
    // `filter[n]` names a visible column without a filter: `not_allowed`.
    let query = TableQuery::parse(&table, "filter[n]=1").unwrap();
    assert_eq!(query.ignored[0].reason, IgnoreReason::NotAllowed);
}

/// D40: error keys may carry `-` in their first segment (a command key).
#[test]
fn command_keys_can_carry_errors() {
    let body =
        ValidationError::new().error("mark-paid", "Only open invoices can be marked as paid.");
    assert_eq!(
        to_json(&body),
        fixture("validation-error/valid/command-key.json")
    );
    let errors: PageErrors = [("mark-paid".to_owned(), "No.".to_owned())].into();
    let page = Page::table(
        Table::new("t").column(Column::text("n")),
        TableData::new(Vec::new(), xitekit_core::TableMeta::paginate(1, 25, 0)),
    )
    .errors(errors.clone());
    assert_eq!(to_json(&page)["errors"], to_json(&errors));
    for bad in ["-mark", "mark.-paid"] {
        let bad: PageErrors = [(bad.to_owned(), "No.".to_owned())].into();
        let page = Page::table(
            Table::new("t").column(Column::text("n")),
            TableData::new(Vec::new(), xitekit_core::TableMeta::paginate(1, 25, 0)),
        )
        .errors(bad);
        assert!(serde_json::to_value(&page).is_err());
    }
}

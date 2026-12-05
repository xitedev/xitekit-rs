//! Spec 0.3.0-alpha.2: the table query rules of D35–D38, D41, D42 and D48, and the spec's
//! `access/table-query-rules` case read with [`TableQuery`] (the meta of every step; rows are
//! the application's).

mod support;

use serde_json::{Value, json};
use support::{assert_valid, read_json, spec_dir};
use xitekit_core::{
    Column, Filter, FilterInput, FilterValue, Page, Range, Scalar, Table, TableData, TableFeatures,
    TableMeta, TableQuery,
};

fn case(name: &str) -> Value {
    read_json(
        &spec_dir()
            .join("fixtures/access/table-query-rules")
            .join(name),
    )
}

/// The table of `access/table-query-rules` (`input.json`). The case's `select` filter carries
/// no options; the Rust builder needs them to read a value, so they are the badge's labels.
fn items() -> Table {
    Table::new("items")
        .title("Items")
        .column(Column::text("id").title("ID").sortable())
        .column(Column::text("name").title("Name").sortable().filterable())
        .column(
            Column::badge("status")
                .title("Status")
                .sortable()
                .filterable(),
        )
        .column(Column::text("cost").title("Cost").sortable())
        .filter(
            Filter::select("status")
                .option("draft", "Draft")
                .option("published", "Published")
                .option("archived", "Archived")
                .default_value(FilterValue::Scalar(Scalar::from("draft"))),
        )
        .filter(Filter::text("name").title("Name"))
        .filter(Filter::date_range("updatedAt").title("Updated"))
        .sort("id", ["id", "name", "status", "cost"])
        .per_page(25)
        .per_page_options([25, 50])
}

fn meta_json(meta: &TableMeta) -> Value {
    serde_json::to_value(meta).unwrap()
}

/// Every step of the case, as the admin's expected answer has it: `meta` without the row counts
/// for 200s, the 422 body of a plain-JSON client, and `props.errors` with the filters left in
/// `meta` for the two Inertia visits (D48).
#[test]
fn table_query_rules_case() {
    let table = items();
    let steps = case("request.json")["steps"].as_array().unwrap().clone();
    let expected = case("expected.admin.protocol.json")["steps"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(steps.len(), expected.len());
    for (step, answer) in steps.iter().zip(&expected) {
        let id = step["id"].as_str().unwrap();
        assert_eq!(answer["id"], step["id"]);
        let url = step["url"].as_str().unwrap();
        let query = url.split_once('?').map_or("", |(_, query)| query);
        let inertia = step["headers"]["X-Inertia"] == "true";
        let parsed = TableQuery::parse(&table, query);
        match answer["status"].as_u64().unwrap() {
            422 => {
                let error = parsed.expect_err(id);
                let body = serde_json::to_value(error.validation_error()).unwrap();
                assert_eq!(body, answer["body"], "{id}");
            }
            200 if inertia => {
                // D48: the page, the bad filter dropped, its message in `props.errors`.
                let error = parsed.expect_err(id);
                let query = *error.query;
                let props = &answer["body"]["props"];
                let page_errors = serde_json::to_value(query.page_errors().unwrap()).unwrap();
                assert_eq!(page_errors, props["errors"], "{id}");
                let mut meta = meta_json(&query.meta(3));
                meta["lastPage"] = props["data"]["meta"]["lastPage"].clone();
                assert_eq!(meta, props["data"]["meta"], "{id}");
            }
            200 => {
                let query = parsed.unwrap_or_else(|e| panic!("{id}: {e}"));
                let rows = case(answer["bodyFile"].as_str().unwrap());
                let total = rows["meta"]["total"].as_u64().unwrap();
                assert_eq!(meta_json(&query.meta(total)), rows["meta"], "{id}");
                assert!(query.page_errors().is_none(), "{id}");
            }
            other => panic!("{id}: unexpected status {other}"),
        }
    }
}

/// D36: a missing parameter applies the default, a blank one of any shape clears it, and the
/// default is reported in `meta.filters`; widgets apply it only with `features.filters` on.
#[test]
fn filter_defaults_apply_when_the_parameter_is_missing() {
    let table = items();
    let draft = FilterInput::Choice(Scalar::from("draft"));
    assert_eq!(
        TableQuery::parse(&table, "").unwrap().filters["status"],
        draft
    );
    assert_eq!(TableQuery::first_page(&table).filters.len(), 0);
    for cleared in [
        "filter[status]=",
        "filter[status]=%20",
        "filter[status][]=",
        "filter[status][from]=&filter[status][to]=",
        "filter[status][x]=",
    ] {
        let query = TableQuery::parse(&table, cleared).unwrap();
        assert!(query.filters.is_empty(), "{cleared}");
        assert!(query.ignored.is_empty(), "{cleared}");
    }
    // A blank parameter of another filter leaves the default in place.
    let query = TableQuery::parse(&table, "filter[name]=").unwrap();
    assert_eq!(query.filters["status"], draft);
    // A shape the filter does not take, with a value, stays a 422.
    assert!(TableQuery::parse(&table, "filter[status][]=draft").is_err());

    let on = TableFeatures::new().filters();
    let widget = TableQuery::parse_widget(&table, Some(&on), "").unwrap();
    assert_eq!(widget.filters["status"], draft);
    let off = TableQuery::parse_widget(&table, None, "").unwrap();
    assert!(off.filters.is_empty());

    // A gated filter applies no default.
    let gated = Table::new("t")
        .column(Column::text("n"))
        .filter(
            Filter::select("s")
                .option("a", "A")
                .default_value(FilterValue::Scalar(Scalar::from("a")))
                .can("t.filter"),
        )
        .authorize(&[] as &[&str]);
    assert!(TableQuery::parse(&gated, "").unwrap().filters.is_empty());
}

/// D36 (a): a default must be a valid value of its filter, exactly as typed; a table with an
/// invalid one fails to serialize. Reading such a filter (a renderer's side) still works.
#[test]
fn invalid_filter_defaults_fail_the_schema() {
    let with = |filter: Filter| {
        let table = Table::new("t").column(Column::text("n")).filter(filter);
        serde_json::to_value(table)
    };
    let scalar = |value: Scalar| FilterValue::Scalar(value);
    let valid = [
        Filter::boolean("active").default_value(scalar(Scalar::Bool(false))),
        Filter::select("s")
            .option(3, "Three")
            .default_value(scalar(Scalar::from(3_i64))),
        Filter::select("s")
            .option("a", "A")
            .option("b", "B")
            .multiple()
            .default_value(FilterValue::List(vec![
                Scalar::from("b"),
                Scalar::from("a"),
            ])),
        Filter::date_range("d").default_value(FilterValue::Range(Range::new(
            Some("2026-01-01".into()),
            None,
        ))),
        Filter::text("q").default_value(scalar(Scalar::from("acme"))),
    ];
    for filter in valid {
        let name = filter.name.clone();
        assert!(with(filter).is_ok(), "{name}");
    }
    let invalid = [
        Filter::boolean("active").default_value(scalar(Scalar::from("yes"))),
        Filter::select("s")
            .option(3, "Three")
            .default_value(scalar(Scalar::from("3"))),
        Filter::select("s")
            .option("a", "A")
            .default_value(scalar(Scalar::from("z"))),
        Filter::select("s")
            .option("a", "A")
            .multiple()
            .default_value(FilterValue::List(vec![
                Scalar::from("a"),
                Scalar::from("a"),
            ])),
        Filter::date_range("d").default_value(FilterValue::Range(Range::new(
            Some("2026-13-45".into()),
            None,
        ))),
        Filter::date_range("d").default_value(scalar(Scalar::from("2026-01-01"))),
        Filter::text("q").default_value(scalar(Scalar::from(" acme "))),
        Filter::text("q").default_value(scalar(Scalar::from(""))),
    ];
    for filter in invalid {
        let json = serde_json::to_value(&filter.default).unwrap();
        let error = with(filter).expect_err(&json.to_string()).to_string();
        assert!(error.contains("D36"), "{error}");
    }
    // A reader accepts it: the rule is the server's (D36), not the schema's.
    let filter: Filter = serde_json::from_value(json!({
        "name": "s", "type": "select", "options": [{"value": "a", "label": "A"}], "default": "z"
    }))
    .unwrap();
    assert_eq!(filter.name, "s");
}

/// D37: blank values in every shape, the order blank test → trim → control check, and
/// half-open ranges.
#[test]
fn blank_values_mean_no_value() {
    let table = Table::new("t")
        .column(Column::text("n"))
        .filter(Filter::text("name"))
        .filter(Filter::boolean("flag"))
        .filter(Filter::date_range("at"))
        .filter(
            Filter::select("tags")
                .option("a", "A")
                .option("b", "B")
                .multiple(),
        );
    for blank in [
        "filter[name]=%09",
        "filter[name]=%C2%A0%E3%80%80",
        "filter[flag]=",
        "filter[flag][]=",
        "filter[flag][from]=",
        "filter[at]=&filter[at][from]=%20",
        "filter[tags][]=&filter[tags][]=%20",
        "filter[tags]=",
    ] {
        let query = TableQuery::parse(&table, blank).unwrap_or_else(|e| panic!("{blank}: {e}"));
        assert!(query.filters.is_empty(), "{blank}");
        assert!(query.ignored.is_empty(), "{blank}");
    }
    let query = TableQuery::parse(&table, "filter[tags][]=&filter[tags][]=b").unwrap();
    assert_eq!(
        query.filters["tags"],
        FilterInput::Choices(vec![Scalar::from("b")])
    );
    let query = TableQuery::parse(&table, "filter[at][from]=&filter[at][to]=2026-02-01").unwrap();
    assert_eq!(
        serde_json::to_value(query.filters["at"].to_value()).unwrap(),
        json!({"to": "2026-02-01"})
    );
    let query = TableQuery::parse(&table, "filter[name]=%09Al%20pha%0A").unwrap();
    assert_eq!(query.filters["name"], FilterInput::Text("Al pha".into()));
    for bad in [
        "filter[name]=Al%09pha",
        "filter[flag]=%201",
        "filter[flag][]=1",
    ] {
        assert!(TableQuery::parse(&table, bad).is_err(), "{bad}");
    }
}

/// D35 and D38: a boolean filter's three states and the typed state in `meta.filters`.
#[test]
fn boolean_filters_have_three_states_and_report_typed_values() {
    let table = Table::new("t")
        .column(Column::text("n"))
        .filter(Filter::boolean("paid").nullable())
        .filter(Filter::select("qty").option(3, "Three"));
    let any = TableQuery::parse(&table, "filter[paid]=").unwrap();
    assert!(any.filters.is_empty());
    let yes = TableQuery::parse(&table, "filter[paid]=1&filter[qty]=3").unwrap();
    let no = TableQuery::parse(&table, "filter[paid]=0").unwrap();
    assert_eq!(yes.filters["paid"], FilterInput::Bool(true));
    assert_eq!(no.filters["paid"], FilterInput::Bool(false));
    assert_eq!(
        serde_json::to_value(yes.meta(0).filters).unwrap(),
        json!({"paid": true, "qty": 3})
    );
}

/// D48: [`InvalidFilters::query`] drops only the invalid filter (its default does not come
/// back), and [`Page::query_errors`] puts the messages in the page's error bag.
#[test]
fn invalid_filters_give_the_query_without_them() {
    let table = items();
    let error = TableQuery::parse(&table, "filter[status]=bogus&filter[name]=Al").unwrap_err();
    let query = *error.query;
    assert!(!query.filters.contains_key("status"));
    assert_eq!(query.filters["name"], FilterInput::Text("Al".into()));
    assert_eq!(query.invalid, error.errors);
    let errors = query.page_errors().unwrap();
    assert_eq!(errors["filter.status"], "Status: invalid value.");
    let page = Page::table(table, TableData::new(Vec::new(), query.meta(0))).query_errors(&query);
    let partial = page.partial(&["data"]).unwrap();
    assert_eq!(partial.errors().unwrap(), &errors);
    let json = serde_json::to_value(&partial).unwrap();
    assert_valid("page", Some("partialProps"), &json);
    // A query without invalid values adds nothing.
    let clean = TableQuery::parse(&items(), "").unwrap();
    let page = Page::table(items(), TableData::new(Vec::new(), clean.meta(0))).query_errors(&clean);
    assert!(page.errors.is_none());
}

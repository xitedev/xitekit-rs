//! Table filters (`filter.schema.json`) and the table query (`TableQuery`, §8.1, S9, Q7, Q13,
//! and D32).

mod support;

use serde_json::{Value, json};
use support::{assert_valid, read_json, spec_dir};
use xitekit_core::Decimal;
use xitekit_core::{
    Cell, Column, Date, Filter, FilterInput, FilterValue, IgnoreReason, InvalidFilters,
    MAX_IGNORED, MAX_LIST_ITEMS, MAX_QUERY_PAIRS, Mask, Page, Pagination, Row, Scalar, SearchSpec,
    SelectOption, Table, TableData, TableFeatures, TableMeta, TableQuery,
};

fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("serializes")
}

/// The items table of the spec's `access/filter-invalid-422` case (admin's schema).
fn items() -> Table {
    Table::new("items")
        .title("Items")
        .endpoint("/_xk/table/items")
        .column(
            Column::formatted("id", xitekit_core::TextFormat::Id)
                .title("ID")
                .sortable(),
        )
        .column(Column::text("name").title("Name").sortable())
        .column(
            Column::badge("status")
                .title("Status")
                .sortable()
                .filterable(),
        )
        .column(Column::text("phone").title("Phone").masked(Mask::phone(4)))
        .column(
            Column::text("cost")
                .title("Cost")
                .can("items.cost")
                .sortable(),
        )
        .filter(
            Filter::select("status")
                .title("Status")
                .strategy(xitekit_core::FilterStrategy::Exact)
                .options([
                    SelectOption::new("draft", "Draft"),
                    SelectOption::new("published", "Published"),
                    SelectOption::new("archived", "Archived"),
                ]),
        )
        .filter(Filter::date_range("updatedAt").title("Updated"))
        .filter(Filter::boolean("active"))
        .filter(Filter::number_range("price"))
        .filter(
            Filter::select("tag")
                .option(1, "One")
                .option(2, "Two")
                .multiple(),
        )
        .filter(Filter::text("sku"))
        .filter(Filter::async_select("brand_id", "brand_id"))
        .filter(Filter::select("cost").option("x", "X"))
        .sort("id", ["id", "name", "status", "cost"])
        .search(SearchSpec::fields(["name"]).allowlist(["name"]))
        .per_page(25)
        .per_page_options([10, 25, 100])
        .authorize(&["nothing"][..])
}

fn parse(query: &str) -> Result<TableQuery, InvalidFilters> {
    TableQuery::parse(&items(), query)
}

fn keys(error: &InvalidFilters) -> Vec<&str> {
    error.errors.iter().map(|e| e.key.as_str()).collect()
}

#[test]
fn filters_serialize_per_the_schema() {
    let json = to_json(&items());
    assert_valid("table", None, &json);
    let names: Vec<&str> = json["filters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    // `cost` belongs to the hidden column `cost`: absent like the column.
    assert_eq!(
        names,
        [
            "status",
            "updatedAt",
            "active",
            "price",
            "tag",
            "sku",
            "brand_id"
        ]
    );
    for filter in json["filters"].as_array().unwrap() {
        assert_valid("filter", None, filter);
    }
    // The builders give the spec's fixtures.
    let fixture = |rel: &str| read_json(&spec_dir().join("fixtures/filter/valid").join(rel));
    assert_eq!(
        to_json(
            &Filter::async_select("brand_id", "brand_id")
                .title("Brand")
                .placeholder("Brands")
                .state(xitekit_core::FilterState::Scalar)
                .strategy(xitekit_core::FilterStrategy::Exact)
                .size(2)
                .searchable()
                .fill_on_create()
                .reset_on_change(Vec::<String>::new())
        ),
        fixture("async-select.json")
    );
    assert_eq!(
        to_json(&Filter::date_range("createdAt")),
        fixture("date-range.json")
    );
    assert_eq!(
        to_json(
            &Filter::select("status")
                .option("draft", "Draft")
                .option("published", "Published")
                .multiple()
        ),
        fixture("multi-select.json")
    );
    let nullable = to_json(&Filter::select("status").option("a", "A").nullable());
    assert_eq!(nullable["nullable"], true);
    support::assert_valid("filter", None, &nullable);
}

#[test]
fn filter_rules_fail_closed_both_ways() {
    let mut range = Filter::date_range("createdAt");
    range.multiple = Some(true);
    let mut async_select = Filter::async_select("brand", "brand");
    async_select.source = None;
    let mut object_option = Filter::select("status");
    object_option.options = Some(vec![SelectOption::new(json!({"a": 1}), "A")]);
    let bad = [
        Filter::text("a:1;b:2"),
        Filter::text("x").size(13),
        Filter::text("x").size(0),
        Filter::async_select("brand", "../x"),
        Filter::text("x").reset_on_change(["a", "a"]),
        Filter::text("x").reset_on_change(["a b"]),
        Filter::text("x").default_value(FilterValue::List(vec![])),
        Filter::date_range("x").state(xitekit_core::FilterState::List),
        Filter::select("n").option(json!(9_007_199_254_740_992_u64), "big"),
        Filter::select("n").option(json!(1.5), "fraction"),
        range,
        async_select,
        object_option,
    ];
    for filter in bad {
        assert!(filter.problem().is_some(), "{filter:?}");
        assert!(serde_json::to_value(&filter).is_err(), "{filter:?}");
        // The same JSON is refused when read (built without the check).
        let table = Table::new("t").column(Column::text("x")).filter(filter);
        assert!(serde_json::to_value(&table).is_err());
    }
    for value in [
        json!([]),
        json!({}),
        json!({"a": 1}),
        json!({"from": true}),
        json!({"from": 1.5}),
    ] {
        assert!(
            serde_json::from_value::<FilterValue>(value.clone()).is_err(),
            "{value}"
        );
    }
    for value in [
        json!("a"),
        json!([1, 2]),
        json!({"from": 10}),
        json!({"to": "2026-01-31"}),
    ] {
        let read: FilterValue = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(to_json(&read), value);
    }
}

#[test]
fn hidden_and_masked_columns_have_no_filter() {
    // A masked column cannot carry a filter, built or read.
    let masked = Table::new("t")
        .column(Column::text("name"))
        .column(Column::text("phone").masked(Mask::phone(4)))
        .filter(Filter::text("phone"));
    let error = serde_json::to_value(&masked).unwrap_err().to_string();
    assert!(
        error.contains("masked column `phone` cannot have a filter"),
        "{error}"
    );
    let json = json!({
        "$v": 1, "kind": "table", "id": "t", "endpoint": "/_xk/table/t",
        "columns": [{"type": "text", "name": "phone", "masked": true, "mask": {"kind": "phone", "keep": 4}}],
        "filters": [{"type": "text", "name": "phone"}]
    });
    assert!(serde_json::from_value::<Table>(json).is_err());

    // Filters are unique by name.
    let twice = Table::new("t")
        .column(Column::text("name"))
        .filter(Filter::text("name"))
        .filter(Filter::text("name"));
    assert!(serde_json::to_value(&twice).is_err());

    // A filter gated on its own or of a hidden column (`filterable_by`) is absent; the
    // visible column that named it loses `filterable`, and `resetOnChange` forgets it.
    let table = Table::new("t")
        .column(
            Column::text("brand")
                .filterable_by("brand_id")
                .can("brands"),
        )
        .column(Column::text("status").filterable())
        .column(Column::text("name").filterable())
        .filter(Filter::select("brand_id").option(1, "Acme"))
        .filter(
            Filter::select("status")
                .option("a", "A")
                .can("status.filter"),
        )
        .filter(Filter::text("name").reset_on_change(["status", "brand_id", "name2"]))
        .filter(Filter::text("name2").visible_if(false))
        .authorize(&["nothing"][..]);
    let json = to_json(&table);
    assert_valid("table", None, &json);
    assert_eq!(
        json["filters"],
        json!([{"type": "text", "name": "name", "resetOnChange": []}])
    );
    assert_eq!(
        json["columns"][0],
        json!({"type": "text", "name": "status"})
    );
    assert_eq!(json["columns"][1]["filterable"], json!(true));

    // Unresolved `.can` fails instead of leaking.
    let unresolved = Table::new("t")
        .column(Column::text("name"))
        .filter(Filter::text("name").can("x"));
    assert!(serde_json::to_value(&unresolved).is_err());

    // `meta` never reports a hidden filter. An ignored hidden filter is reported as if it did
    // not exist: `unknown` without a visible column of its name, the column's `not_allowed`
    // with one (`status`), whatever reason the server gave.
    let mut meta = TableMeta::paginate(1, 25, 0);
    meta.filters
        .insert("status".into(), FilterValue::Scalar(Scalar::from("a")));
    meta.filters
        .insert("brand_id".into(), FilterValue::Scalar(Scalar::from(1)));
    for param in ["filter[status]", "filter[name2]", "filter[brand_id]"] {
        meta.ignored.push(xitekit_core::IgnoredParam::new(
            param,
            IgnoreReason::NotAllowed,
        ));
    }
    let data = table
        .visible_data(&TableData::new(Vec::new(), meta))
        .unwrap();
    assert!(data.meta.filters.is_empty());
    let reasons: Vec<_> = data.meta.ignored.iter().map(|i| i.reason).collect();
    assert_eq!(
        reasons,
        [
            IgnoreReason::NotAllowed,
            IgnoreReason::Unknown,
            IgnoreReason::Unknown
        ]
    );
    // The query gives the same reasons as for a table without the hidden filters.
    let query = TableQuery::parse(&table, "filter[status]=a&filter[name2]=x").unwrap();
    let without = Table::new("t")
        .column(Column::text("status"))
        .column(Column::text("name"));
    let plain = TableQuery::parse(&without, "filter[status]=a&filter[name2]=x").unwrap();
    assert_eq!(query.ignored, plain.ignored);
    let data = table
        .visible_data(&TableData::new(Vec::new(), query.meta(0)))
        .unwrap();
    assert_eq!(data.meta.ignored, plain.ignored);

    // The same for a hidden filter named by a visible column's `filterable_by` key: the
    // actor cannot tell the gated filter from no filter at all (review S1).
    let gated = Table::new("t")
        .column(Column::text("brand").filterable_by("brand_id"))
        .filter(
            Filter::select("brand_id")
                .option(1, "A")
                .can("brands.filter"),
        )
        .authorize(&["nothing"][..]);
    let ungated = Table::new("t").column(Column::text("brand").filterable_by("brand_id"));
    assert_eq!(to_json(&gated), to_json(&ungated));
    let query = "filter[brand_id]=1&filter[brand]=x&filter[other]=y";
    let answers = [&gated, &ungated].map(|table| {
        let parsed = TableQuery::parse(table, query).unwrap();
        table
            .visible_data(&TableData::new(Vec::new(), parsed.meta(0)))
            .unwrap()
            .meta
            .ignored
    });
    assert_eq!(answers[0], answers[1]);
    let reasons: Vec<_> = answers[0].iter().map(|i| i.reason).collect();
    assert_eq!(
        reasons,
        [
            IgnoreReason::NotAllowed,
            IgnoreReason::NotAllowed,
            IgnoreReason::Unknown
        ]
    );

    // A table whose filters are all hidden sends no `filters` key (not `[]`).
    let none = Table::new("t")
        .column(Column::text("name"))
        .filter(Filter::text("name").visible_if(false));
    assert!(to_json(&none).get("filters").is_none());
}

#[test]
fn async_options_target_is_checked() {
    // D25: `endpoint + "/options/" + name` must be a localHref, length included.
    let long = format!("/{}", "a".repeat(2030));
    let table = Table::new("t")
        .endpoint(long)
        .column(Column::text("name"))
        .filter(Filter::async_select("brand", "brand_options"));
    assert!(serde_json::to_value(&table).is_err());
}

#[test]
fn per_page_options_builder() {
    let table = Table::new("t")
        .column(Column::text("n"))
        .per_page_options([10, 50]);
    assert_eq!(
        to_json(&table)["pagination"],
        json!({"perPage": 10, "perPageOptions": [10, 50]})
    );
    let table = Table::new("t").column(Column::text("n")).pagination(
        Pagination::new(20)
            .options([20, 40])
            .mode(xitekit_core::PaginationMode::Simple),
    );
    assert_valid("table", None, &to_json(&table));
    for bad in [vec![0], vec![501], vec![], vec![10, 10]] {
        let table = Table::new("t")
            .column(Column::text("n"))
            .per_page(10)
            .per_page_options(bad.clone());
        assert!(serde_json::to_value(&table).is_err(), "{bad:?}");
    }
    // `offers` keeps to 1..=500 even for a pagination built out of range.
    assert!(!Pagination::new(600).offers(600));
    assert!(!Pagination::new(0).offers(0));
    assert!(!Pagination::new(10).options([501]).offers(501));
    assert!(Pagination::new(500).offers(500));
    assert!(Pagination::new(10).options([20]).offers(20));
    assert!(!Pagination::new(10).options([20]).offers(30));
}

#[test]
fn query_applies_what_the_table_offers() {
    let query = parse(
        "page=3&perPage=100&sort=-name,id,-name&search=%20acme%20&search[name]=x&\
         filter[status]=draft&filter[updatedAt][from]=2026-01-01&filter[updatedAt][to]=2026-01-31&\
         filter[active]=0&filter[price][from]=10.50&filter[tag][]=2&filter[tag][]=1&filter[tag][]=2&\
         filter[sku]=%20AB-12%20&filter[brand_id]=7&other=1",
    )
    .unwrap();
    assert_eq!((query.page, query.per_page, query.offset()), (3, 100, 200));
    assert_eq!(query.sort_expression(), "-name,id");
    assert_eq!(query.search.term, "acme");
    assert_eq!(query.search.fields["name"], "x");
    assert!(query.ignored.is_empty(), "{:?}", query.ignored);
    let f = &query.filters;
    assert_eq!(f["status"], FilterInput::Choice(Scalar::from("draft")));
    assert_eq!(
        f["updatedAt"],
        FilterInput::DateRange {
            from: Date::new(2026, 1, 1),
            to: Date::new(2026, 1, 31)
        }
    );
    assert_eq!(f["active"], FilterInput::Bool(false));
    assert_eq!(
        f["price"],
        FilterInput::NumberRange {
            from: Some(Decimal::new(1050, 2)),
            to: None
        }
    );
    assert_eq!(
        f["tag"],
        FilterInput::Choices(vec![Scalar::from(2), Scalar::from(1)])
    );
    assert_eq!(f["sku"], FilterInput::Text("AB-12".into()));
    assert_eq!(f["brand_id"], FilterInput::Choice(Scalar::from("7")));

    let meta = query.meta(1234);
    assert_eq!(meta.last_page, 13);
    let data = TableData::new(Vec::new(), meta);
    let json = to_json(&data);
    assert_valid("table-data", None, &json);
    assert_eq!(json["meta"]["filters"]["price"], json!({"from": "10.5"}));
    assert_eq!(json["meta"]["filters"]["active"], json!(false));
    assert_eq!(json["meta"]["filters"]["tag"], json!([2, 1]));
    assert_eq!(
        json["meta"]["filters"]["updatedAt"],
        json!({"from": "2026-01-01", "to": "2026-01-31"})
    );

    // Defaults: no query.
    let query = parse("").unwrap();
    assert_eq!(
        (query.page, query.per_page, query.sort_expression()),
        (1, 25, "id".to_owned())
    );
    assert!(query.filters.is_empty());
}

#[test]
fn query_drops_what_the_table_does_not_offer() {
    let query = parse(
        "sort=phone,-cost,nope,status&search[phone]=1&search[cost]=1&search[nope]=1&\
         filter[phone]=1&filter[cost]=x&filter[name]=x&filter[nope]=1&filter=status:draft;team_id:20&\
         strict=1&page[x]=1&search[name][x]=1",
    )
    .unwrap();
    assert_eq!(query.sort_expression(), "status");
    let ignored: Vec<(String, Option<String>, IgnoreReason)> = query
        .ignored
        .iter()
        .map(|i| (i.param.clone(), i.value.clone(), i.reason))
        .collect();
    let s = |t: &str| t.to_owned();
    assert_eq!(
        ignored,
        [
            (s("sort"), Some(s("phone")), IgnoreReason::Masked),
            // A hidden column is reported like a missing one (Q13).
            (s("sort"), Some(s("-cost")), IgnoreReason::Unknown),
            (s("sort"), Some(s("nope")), IgnoreReason::Unknown),
            (s("search[phone]"), None, IgnoreReason::Masked),
            (s("search[cost]"), None, IgnoreReason::Unknown),
            (s("search[nope]"), None, IgnoreReason::Unknown),
            (s("filter[phone]"), None, IgnoreReason::Masked),
            (s("filter[cost]"), None, IgnoreReason::Unknown),
            (s("filter[name]"), None, IgnoreReason::NotAllowed),
            (s("filter[nope]"), None, IgnoreReason::Unknown),
            (
                s("filter"),
                Some(s("status:draft;team_id:20")),
                IgnoreReason::Unknown
            ),
            (s("strict"), Some(s("1")), IgnoreReason::Disabled),
            (s("page[x]"), None, IgnoreReason::Unknown),
            (s("search[name][x]"), None, IgnoreReason::Unknown),
        ]
    );
    assert!(query.filters.is_empty());
    assert!(query.search.fields.is_empty());

    // The data carrying them is valid and names no hidden column.
    let json = to_json(
        &items()
            .visible_data(&TableData::new(Vec::new(), query.meta(0)))
            .unwrap(),
    );
    assert_valid("table-data", None, &json);
    assert!(!json.to_string().contains("\"cost\""));
}

#[test]
fn invalid_filter_values_are_422_with_dotted_keys() {
    // The spec's `access/filter-invalid-422` steps.
    for (query, expected) in [
        (
            "filter[updatedAt][from]=2026-13-45",
            vec!["filter.updatedAt.from"],
        ),
        (
            "filter[updatedAt][from]=2026-12-31&filter[updatedAt][to]=2026-01-01",
            vec!["filter.updatedAt"],
        ),
        ("filter[status]=bogus", vec!["filter.status"]),
    ] {
        let error = parse(query).unwrap_err();
        assert_eq!(keys(&error), expected, "{query}");
        assert_valid(
            "validation-error",
            None,
            &to_json(&error.validation_error()),
        );
    }
    let error = parse("filter[status]=bogus")
        .unwrap_err()
        .validation_error();
    assert_eq!(
        to_json(&error),
        json!({"errors": {"filter.status": ["Status: invalid value."]}})
    );
    // The label falls back to the column title, then the name.
    let error = parse("filter[active]=yes").unwrap_err();
    assert_eq!(error.errors[0].label, "active");
    // The filter's own title comes before its column's title (the renderer's order).
    let titled = Table::new("t")
        .column(Column::badge("status").title("Column status"))
        .column(Column::badge("kind").title("Column kind"))
        .filter(
            Filter::select("status")
                .title("Filter status")
                .option("a", "A"),
        )
        .filter(Filter::select("kind").option("a", "A"));
    let error = TableQuery::parse(&titled, "filter[status]=x&filter[kind]=x").unwrap_err();
    let labels: Vec<&str> = error.errors.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(labels, ["Filter status", "Column kind"]);

    // D32: a boolean filter without options takes `1` / `0` only.
    for bad in ["true", "false", "yes", "2", "01", " 1"] {
        let error = parse(&format!("filter[active]={bad}")).unwrap_err();
        assert_eq!(keys(&error), ["filter.active"], "{bad}");
    }
    for (query, key) in [
        ("filter[active][]=1", "filter.active"),
        ("filter[active][from]=1", "filter.active"),
        ("filter[status][]=draft", "filter.status"),
        ("filter[status][x]=draft", "filter.status"),
        ("filter[updatedAt]=2026-01-01", "filter.updatedAt"),
        ("filter[updatedAt][]=2026-01-01", "filter.updatedAt"),
        ("filter[updatedAt][to]=yesterday", "filter.updatedAt.to"),
        ("filter[price][from]=1e3", "filter.price.from"),
        ("filter[price][from]=5&filter[price][to]=4", "filter.price"),
        ("filter[price][to]=0x10", "filter.price.to"),
        ("filter[tag][]=3", "filter.tag"),
        ("filter[tag][from]=1", "filter.tag"),
        ("filter[sku][]=a", "filter.sku"),
    ] {
        let error = parse(query).unwrap_err();
        assert_eq!(keys(&error), [key], "{query}");
    }
    // Both bounds, several filters: every key, in filter order, once.
    let error = parse(
        "filter[tag][]=9&filter[updatedAt][from]=x&filter[updatedAt][to]=y&filter[status]=no",
    )
    .unwrap_err();
    assert_eq!(
        keys(&error),
        [
            "filter.status",
            "filter.updatedAt.from",
            "filter.updatedAt.to",
            "filter.tag"
        ]
    );
    // Messages can be translated; the value is never in them.
    let body = error.validation_error_with(|e| format!("{} – ungültig", e.label));
    assert!(!to_json(&body).to_string().contains("no\""));
}

#[test]
fn empty_values_apply_nothing() {
    let query = parse(
        "filter[status]=&filter[updatedAt][from]=&filter[tag][]=&filter[sku]=%20%20&search[name]=&filter[price]=&filter[updatedAt]=%20",
    )
    .unwrap();
    assert!(query.filters.is_empty(), "{:?}", query.filters);
    assert!(query.search.fields.is_empty());
    // Only whitespace is no value in every shape: a range bound, a list item, a one value of
    // any type, a search term.
    let table = Table::new("t")
        .column(Column::text("n"))
        .column(Column::text("code"))
        .filter(Filter::date_range("updatedAt"))
        .filter(Filter::number("qty"))
        .filter(Filter::date("day"))
        .filter(Filter::boolean("active"))
        .filter(Filter::select("tag").option(1, "One").multiple())
        .filter(Filter::async_select("owner", "owners"))
        .filter(Filter::text("code").state(xitekit_core::FilterState::Range))
        .search(SearchSpec::fields(["n"]).allowlist(["n"]));
    let query = TableQuery::parse(
        &table,
        "filter[updatedAt][from]=%20&filter[updatedAt][to]=%09&filter[tag][]=%20&filter[tag][]=+\
         &filter[qty]=%20&filter[day]=%20%20&filter[active]=%20&filter[owner]=%0A\
         &filter[code][from]=%20&search=%20%00&search[n]=%09",
    )
    .unwrap();
    assert!(query.filters.is_empty(), "{:?}", query.filters);
    assert_eq!(query.search.term, "");
    assert!(query.search.fields.is_empty());
    assert!(query.ignored.is_empty());
    // Around a value, whitespace is trimmed from text only; another value must be exact.
    let query = TableQuery::parse(
        &table,
        "filter[code][from]=%20a%20&filter[code][to]=b%20&filter[tag][]=%201",
    );
    assert_eq!(keys(&query.unwrap_err()), ["filter.tag"]);
    let query = TableQuery::parse(&table, "filter[code][from]=%20a%20&filter[code][to]=b%20");
    assert_eq!(
        query.unwrap().filters["code"],
        FilterInput::TextRange {
            from: Some("a".into()),
            to: Some("b".into())
        }
    );
    for bad in ["filter[qty]=%205", "filter[day]=2026-01-01%20"] {
        assert!(TableQuery::parse(&table, bad).is_err(), "{bad}");
    }
}

/// Review v2 S1: a control character (U+0000 included) is never handed to the application,
/// which binds the value as a parameter (PostgreSQL rejects U+0000 in text): a text, async or
/// text-range filter value with one is a 422; a search term has it replaced by a space.
#[test]
fn control_characters_never_reach_the_application() {
    let table = Table::new("t")
        .column(Column::text("name"))
        .column(Column::text("code"))
        .column(Column::text("status"))
        .filter(Filter::text("sku"))
        .filter(Filter::async_select("owner", "owners"))
        .filter(Filter::async_select("owners", "owners").multiple())
        .filter(Filter::text("code").state(xitekit_core::FilterState::Range))
        .search(SearchSpec::fields(["name", "status"]).allowlist(["name", "status"]));
    for (raw, expected) in [
        ("filter[sku]=%00", vec!["filter.sku"]),
        ("filter[sku]=a%00b", vec!["filter.sku"]),
        ("filter[sku]=a%0Ab", vec!["filter.sku"]),
        ("filter[sku]=a%7Fb", vec!["filter.sku"]),
        ("filter[sku]=a%C2%85b", vec!["filter.sku"]),
        ("filter[sku]=a%1Bb", vec!["filter.sku"]),
        ("filter[owner]=%00", vec!["filter.owner"]),
        ("filter[owner]=1%0A2", vec!["filter.owner"]),
        ("filter[owner]=1%092", vec!["filter.owner"]),
        (
            "filter[owners][]=1&filter[owners][]=%00",
            vec!["filter.owners"],
        ),
        ("filter[code][from]=a%00", vec!["filter.code.from"]),
        ("filter[code][to]=b%0D%0Ac", vec!["filter.code.to"]),
        (
            "filter[code][from]=%00x&filter[code][to]=%00y",
            vec!["filter.code.from", "filter.code.to"],
        ),
    ] {
        let error = TableQuery::parse(&table, raw).unwrap_err();
        assert_eq!(keys(&error), expected, "{raw}");
        assert_valid(
            "validation-error",
            None,
            &to_json(&error.validation_error()),
        );
        let _ = TableQuery::parse_widget(&table, None, raw);
    }
    // Control characters around a text value are trimmed whitespace (tab, newline) or a 422.
    assert_eq!(
        TableQuery::parse(&table, "filter[sku]=%09abc%0A")
            .unwrap()
            .filters["sku"],
        FilterInput::Text("abc".into())
    );
    assert!(TableQuery::parse(&table, "filter[sku]=abc%00").is_err());
    // Unicode that is not a control character stays.
    assert_eq!(
        TableQuery::parse(&table, "filter[sku]=%E2%80%AEa%C2%A0b")
            .unwrap()
            .filters["sku"],
        FilterInput::Text("\u{202E}a\u{A0}b".into())
    );

    // Search has no 422: every control character becomes a space, then the term is trimmed.
    let query = TableQuery::parse(
        &table,
        "search=%00a%00b%7F&search[status]=a%00b&search[name]=%00",
    )
    .unwrap();
    assert_eq!(query.search.term, "a b");
    assert_eq!(query.search.fields["status"], "a b");
    assert!(!query.search.fields.contains_key("name"));
    let meta = to_json(&query.meta(0));
    assert_valid("table-data", Some("meta"), &meta);
    assert!(!meta.to_string().contains("\\u0000"), "{meta}");
    // The cut to 255 characters comes after the cleaning.
    let long = format!("%00{}", "a".repeat(300));
    assert_eq!(
        TableQuery::parse(&table, &format!("search={long}"))
            .unwrap()
            .search
            .term,
        "a".repeat(255)
    );
}

#[test]
fn hostile_queries_never_panic_and_stay_bounded() {
    let many_items = "filter[tag][]=1&".repeat(MAX_LIST_ITEMS + 1);
    assert_eq!(keys(&parse(&many_items).unwrap_err()), ["filter.tag"]);
    let ok_items = "filter[tag][]=1&".repeat(MAX_LIST_ITEMS);
    assert!(parse(&ok_items).is_ok());

    let many_unknown = "x[a]=1&filter[nope]=1&".repeat(MAX_QUERY_PAIRS);
    let query = parse(&many_unknown).unwrap();
    assert_eq!(query.ignored.len(), MAX_IGNORED);

    let long = "a".repeat(10_000);
    let query = parse(&format!("search={long}&sort={long}")).unwrap();
    assert_eq!(query.search.term.chars().count(), 255);
    assert_eq!(
        query.ignored[0].value.as_ref().unwrap().chars().count(),
        255
    );
    assert_eq!(
        keys(&parse(&format!("filter[sku]={long}")).unwrap_err()),
        ["filter.sku"]
    );
    assert_eq!(
        keys(&parse(&format!("filter[brand_id]={long}")).unwrap_err()),
        ["filter.brand_id"]
    );

    // Repeated keys: the last one-value filter, page, sort and search win.
    let query = parse("page=2&page=5&filter[status]=bogus&filter[status]=draft&sort=name&sort=-id")
        .unwrap();
    assert_eq!(query.page, 5);
    assert_eq!(
        query.filters["status"],
        FilterInput::Choice(Scalar::from("draft"))
    );
    assert_eq!(query.sort_expression(), "-id");

    for page in [
        "0",
        "-1",
        "+2",
        "1e3",
        "9007199254740992",
        "99999999999999999999999",
        "٣",
        "",
    ] {
        assert_eq!(parse(&format!("page={page}")).unwrap().page, 1, "{page}");
    }
    assert_eq!(
        parse("page=9007199254740991").unwrap().page,
        9_007_199_254_740_991
    );
    assert!(to_json(&parse("page=9007199254740991&perPage=100").unwrap().meta(0)).is_object());

    // perPage: only the table's sizes; another size is the table's, reported as `not_allowed`
    // with the value as sent (D42).
    for (value, size, reported) in [
        ("10", 10, false),
        ("100", 100, false),
        ("25", 25, false),
        ("50", 25, true),
        ("501", 25, true),
        ("0", 25, true),
        ("x", 25, true),
    ] {
        let query = parse(&format!("perPage={value}")).unwrap();
        assert_eq!(query.per_page, size, "{value}");
        if reported {
            assert_eq!(
                query.ignored,
                [
                    xitekit_core::IgnoredParam::new("perPage", IgnoreReason::NotAllowed)
                        .value(value)
                ],
                "{value}"
            );
        } else {
            assert!(query.ignored.is_empty(), "{value}");
        }
    }
    // Without page-size choices, every `perPage` is `disabled`, the table's own size too (D42).
    let plain = Table::new("t").column(Column::text("n")).per_page(25);
    let query = TableQuery::parse(&plain, "perPage=25").unwrap();
    assert_eq!(
        (query.per_page, query.ignored[0].reason),
        (25, IgnoreReason::Disabled)
    );
    let query = TableQuery::parse(&plain, "perPage=500").unwrap();
    assert_eq!(
        (query.per_page, query.ignored[0].reason),
        (25, IgnoreReason::Disabled)
    );

    // Percent-encoding: names and values, `+`, broken escapes and invalid UTF-8.
    let query = parse("filter%5Bstatus%5D=dra%66t&search=a+b%2Bc&search%5Bname%5D=%FF%FE").unwrap();
    assert_eq!(
        query.filters["status"],
        FilterInput::Choice(Scalar::from("draft"))
    );
    assert_eq!(query.search.term, "a b+c");
    assert_eq!(query.search.fields["name"], "\u{FFFD}\u{FFFD}");
    for raw in [
        "%",
        "%%",
        "%zz",
        "%e2%82",
        "&&&",
        "=",
        "==",
        "filter[",
        "filter[]",
        "filter[]=1",
        "filter[[status]]=1",
        "filter]status[=1",
        "sort=,,,",
        "sort=-",
        "sort=--id",
        "search[]=1",
        "filter[status]=%00",
        "?page=2",
        "filter[updatedAt][from]=2026-02-30",
        "filter[price][from]=99999999999999999999999999999999999999",
        "filter[price][from]=-0.0",
        "filter[tag][]=%E2%80%AE",
        "filter[sku]=%00",
        "filter[brand_id]=%00",
        "filter[brand_id]=1%0A2",
        "search=%00",
        "search[name]=a%00b",
        "filter[updatedAt][from]=%00",
        "filter[tag][]=%00",
    ] {
        let _ = parse(raw);
        let _ = TableQuery::parse_widget(&items(), None, raw);
    }
    assert_eq!(parse("?page=2").unwrap().page, 2);
    // Control characters: a 422 for a filter value, a space in a search term (review v2 S1).
    for (raw, key) in [
        ("filter[sku]=%00", "filter.sku"),
        ("filter[brand_id]=%00", "filter.brand_id"),
        ("filter[brand_id]=1%0A2", "filter.brand_id"),
        ("filter[updatedAt][from]=%00", "filter.updatedAt.from"),
        ("filter[tag][]=%00", "filter.tag"),
        ("filter[status]=%00", "filter.status"),
    ] {
        assert_eq!(keys(&parse(raw).unwrap_err()), [key], "{raw}");
    }
    // A hidden filter (`cost`, of a hidden column) with one is still dropped like a missing
    // one, never a 422 that would tell it exists.
    let hidden = parse("filter[cost]=%00").unwrap();
    let missing = parse("filter[nope]=%00").unwrap();
    assert!(hidden.filters.is_empty());
    assert_eq!(
        (hidden.ignored.len(), hidden.ignored[0].reason),
        (1, missing.ignored[0].reason)
    );
    let query = parse("search=%00&search[name]=a%00b").unwrap();
    assert_eq!(query.search.term, "");
    assert_eq!(query.search.fields["name"], "a b");
    assert_eq!(
        keys(&parse("filter[updatedAt][from]=2026-02-30").unwrap_err()),
        ["filter.updatedAt.from"]
    );
    assert_eq!(
        keys(&parse("filter[price][from]=99999999999999999999999999999999999999").unwrap_err()),
        ["filter.price.from"]
    );
}

#[test]
fn widget_queries_honour_features() {
    let table = items();
    let query = TableQuery::parse_widget(
        &table,
        None,
        "page=2&perPage=10&sort=name&search=x&search[name]=y&strict=1&filter[status]=draft&filter=a:1",
    )
    .unwrap();
    let reasons: Vec<(&str, IgnoreReason)> = query
        .ignored
        .iter()
        .map(|i| (i.param.as_str(), i.reason))
        .collect();
    assert_eq!(
        reasons,
        [
            ("page", IgnoreReason::Disabled),
            ("perPage", IgnoreReason::Disabled),
            ("sort", IgnoreReason::Disabled),
            ("search", IgnoreReason::Disabled),
            ("search[name]", IgnoreReason::Disabled),
            ("strict", IgnoreReason::Disabled),
            ("filter[status]", IgnoreReason::Disabled),
            ("filter", IgnoreReason::Unknown),
        ]
    );
    let features = TableFeatures::new().filters().pagination();
    let query = TableQuery::parse_widget(
        &table,
        Some(&features),
        "page=2&filter[status]=draft&sort=name",
    )
    .unwrap();
    assert_eq!(query.page, 2);
    assert!(query.filters.contains_key("status"));
    assert_eq!(query.ignored[0].reason, IgnoreReason::Disabled);
}

/// `disabled` does not depend on the key, so it is never rewritten: a hidden column or filter
/// and a missing one get the same reasons (review round 1, blocker).
#[test]
fn disabled_reasons_do_not_tell_hidden_keys_apart() {
    let gated = Table::new("t")
        .column(Column::text("name"))
        .column(
            Column::text("cost")
                .sortable()
                .filterable()
                .can("items.cost"),
        )
        .filter(Filter::text("cost"))
        .filter(Filter::text("secret").can("items.secret"))
        .sort("name", ["name", "cost"])
        .authorize(&["nothing"][..]);
    let plain = Table::new("t")
        .column(Column::text("name"))
        .sort("name", ["name"]);
    assert_eq!(to_json(&gated), to_json(&plain));
    let query = "page=2&sort=cost&search=x&search[cost]=x&filter[cost]=1&filter[secret]=1";
    let answer = |table: &Table, features: Option<&TableFeatures>, widget: bool| {
        let parsed = if widget {
            TableQuery::parse_widget(table, features, query)
        } else {
            TableQuery::parse(table, query)
        }
        .unwrap();
        table
            .visible_data(&TableData::new(Vec::new(), parsed.meta(0)))
            .unwrap()
            .meta
            .ignored
    };
    let flags = [
        None,
        Some(TableFeatures::new()),
        Some(TableFeatures::new().filters()),
        Some(TableFeatures::new().sort()),
        Some(TableFeatures::new().search()),
        Some(TableFeatures::new().pagination().sort().filters().search()),
    ];
    for features in &flags {
        let (a, b) = (
            answer(&gated, features.as_ref(), true),
            answer(&plain, features.as_ref(), true),
        );
        assert_eq!(a, b, "{features:?}");
    }
    // Every control off: every entry is `disabled`.
    let all_off = answer(&gated, None, true);
    assert!(
        all_off.iter().all(|i| i.reason == IgnoreReason::Disabled),
        "{all_off:?}"
    );
    // A full table page without a SearchSpec: `search[cost]` is `disabled` either way.
    let (a, b) = (answer(&gated, None, false), answer(&plain, None, false));
    assert_eq!(a, b);
    assert!(
        a.iter()
            .any(|i| i.param == "search[cost]" && i.reason == IgnoreReason::Disabled),
        "{a:?}"
    );
}

/// D19: an integral filter number is a safe integer (echoed as a JSON number); a larger one
/// has no encoding and is a 422. Fractions stay canonical decimal strings.
#[test]
fn number_filters_take_safe_integers_only() {
    let table = Table::new("t")
        .column(Column::text("name"))
        .filter(Filter::number("n"))
        .filter(Filter::number_range("r"));
    let meta = |query: &str| {
        let parsed = TableQuery::parse(&table, query).unwrap();
        let data = TableData::new(Vec::new(), parsed.meta(0));
        let json = to_json(&data);
        assert_valid("table-data", None, &json);
        json["meta"]["filters"].clone()
    };
    assert_eq!(
        meta("filter[n]=9007199254740991&filter[r][from]=-9007199254740991"),
        json!({"n": 9_007_199_254_740_991_i64, "r": {"from": -9_007_199_254_740_991_i64}})
    );
    assert_eq!(
        meta("filter[n]=9007199254740993.5&filter[r][to]=1.50"),
        json!({"n": "9007199254740993.5", "r": {"to": "1.5"}})
    );
    for (query, key) in [
        ("filter[n]=9007199254740992", "filter.n"),
        ("filter[n]=-9007199254740992", "filter.n"),
        ("filter[n]=9007199254740992.0", "filter.n"),
        ("filter[n]=99999999999999999999", "filter.n"),
        ("filter[r][from]=99999999999999999999", "filter.r.from"),
        ("filter[r][to]=-9007199254740993", "filter.r.to"),
    ] {
        let error = TableQuery::parse(&table, query).unwrap_err();
        assert_eq!(keys(&error), [key], "{query}");
    }
}

/// The spec's `access/masked-sort-blocked` case for the manager, who sees `phone` masked.
#[test]
fn masked_columns_are_never_applied() {
    let table = Table::new("items")
        .column(Column::text("id").sortable())
        .column(Column::text("name").sortable())
        .column(Column::text("phone").masked(Mask::phone(4)).revealable())
        .sort("id", ["id", "name"])
        .search(SearchSpec::fields(["name"]).allowlist(["name"]));
    let query = TableQuery::parse(&table, "sort=-phone&search[phone]=555").unwrap();
    assert_eq!(query.sort_expression(), "id");
    let query2 = TableQuery::parse(&table, "filter[phone]=%2B12025550143").unwrap();
    let data = TableData::new(
        vec![
            Row::new(1)
                .cell("id", Cell::new(1))
                .cell("name", Cell::new("Alpha"))
                .cell("phone", Cell::masked("•••• •• 4567")),
        ],
        query2.meta(1),
    );
    let json = to_json(&table.visible_data(&data).unwrap());
    assert_eq!(
        json["meta"]["ignored"],
        json!([{"param": "filter[phone]", "reason": "masked"}])
    );
    assert_eq!(json["meta"]["filters"], json!({}));
    let sent = to_json(&query.meta(3));
    assert_eq!(
        sent["ignored"],
        json!([
            {"param": "sort", "value": "-phone", "reason": "masked"},
            {"param": "search[phone]", "reason": "masked"}
        ])
    );
    // A table page with these rows serializes.
    assert!(Page::table(table, data).to_props().is_ok());
}

#[test]
fn dates() {
    assert_eq!(Date::parse("2024-02-29").unwrap().to_string(), "2024-02-29");
    assert!(Date::parse("2023-02-29").is_none());
    assert!(Date::parse("1900-02-29").is_none());
    assert!(Date::parse("2000-02-29").is_some());
    assert!(Date::parse("0000-01-01").is_none());
    assert!(Date::parse("2026-04-31").is_none());
    assert!(Date::parse("2026-01-01") < Date::parse("2026-01-02"));
}

#[test]
fn options_requests_are_bounded_and_names_resolve_to_sent_filters() {
    use xitekit_core::{OptionsRequest, OptionsResponse};

    let request = OptionsRequest::parse(
        "search=%20acme%20&limit=50&cursor=abc&values[brand]=1&values[a.b]=2&q=x&page=3",
    );
    assert_eq!(request.search.as_deref(), Some("acme"));
    assert_eq!(request.limit(), 50);
    assert_eq!(request.cursor.as_deref(), Some("abc"));
    assert_eq!(request.values.as_ref().unwrap().len(), 1);
    assert_valid("options", Some("request"), &to_json(&request));
    // D42: not an integer or below 1 is 20, above 100 is 100.
    for (query, limit) in [
        ("limit=0", 20),
        ("limit=000", 20),
        ("limit=101", 100),
        ("limit=-1", 20),
        ("limit=-500", 20),
        ("limit=1e2", 20),
        ("limit=1.5", 20),
        ("limit=", 20),
        ("limit=abc", 20),
        ("limit=100", 100),
        ("limit=007", 7),
        ("limit=99999999999", 100),
        ("limit=99999999999999999999999999999", 100),
    ] {
        assert_eq!(OptionsRequest::parse(query).limit(), limit, "{query}");
    }
    let long = "x".repeat(5000);
    let request = OptionsRequest::parse(&format!("search={long}&cursor={long}"));
    assert_eq!(request.search.unwrap().chars().count(), 255);
    assert!(request.cursor.is_none());
    let many: String = (0..500).map(|i| format!("values[v{i}]=1&")).collect();
    assert_eq!(
        OptionsRequest::parse(&many).values.unwrap().len(),
        xitekit_core::MAX_OPTIONS_VALUES
    );
    for raw in ["%", "values[]=1", "values[=1", "=&=", "search=%FF"] {
        let _ = OptionsRequest::parse(raw);
    }
    // No control character reaches the application (review v2 S1): in `search` and
    // `values[name]` it becomes a space; a cursor with one is dropped (the first page).
    let request =
        OptionsRequest::parse("search=%00ac%0Ame%7F&cursor=ab%00c&values[brand]=1%002&limit=5");
    assert_eq!(request.search.as_deref(), Some("ac me"));
    assert!(request.cursor.is_none());
    // D58: a dependency value with a control character is invalid (empty items), not mended.
    assert!(!request.values.as_ref().unwrap().contains_key("brand"));
    assert!(request.has_invalid_values());
    assert_eq!(request.limit(), 5);
    assert!(OptionsRequest::parse("search=%00%09").search.is_none());
    assert_eq!(
        OptionsRequest::parse("cursor=eyJpZCI6Mn0%3D")
            .cursor
            .as_deref(),
        Some("eyJpZCI6Mn0=")
    );

    let long_cursor = OptionsResponse::page([], "c".repeat(513));
    assert!(serde_json::to_value(&long_cursor).is_err());
    let object = OptionsResponse::last([SelectOption::new(json!({"a": 1}), "A")]);
    assert!(serde_json::to_value(&object).is_err());

    // Only the options of a filter the actor is sent resolve.
    let table = Table::new("t")
        .column(
            Column::text("brand")
                .filterable_by("brand_id")
                .can("brands"),
        )
        .column(Column::text("maker"))
        .filter(Filter::async_select("brand_id", "brands"))
        .filter(Filter::async_select("maker", "makers"))
        .filter(Filter::async_select("owner", "owners").can("owners"))
        .authorize(&["nothing"][..]);
    assert!(table.options_filter("brands").is_none());
    assert!(table.options_filter("owners").is_none());
    assert!(table.options_filter("nope").is_none());
    assert_eq!(table.options_filter("makers").unwrap().name, "maker");
}

/// S5 (`search/strict-relation-key`): strict searches root fields only. A relation key in the
/// allowlist is dropped as `disabled` in strict mode, wherever `strict=1` stands in the query,
/// and its entry keeps its place in query-string order.
#[test]
fn strict_search_drops_relation_keys() {
    let mut spec = SearchSpec::fields(["name", "sku"])
        .relation(xitekit_core::SearchRelation::new("brand", ["name"]))
        .allowlist(["name", "sku", "brand.name"]);
    spec.strict_toggle = Some(true);
    let table = Table::new("products")
        .column(Column::text("name"))
        .column(Column::text("sku"))
        .column(Column::text("brand"))
        .search(spec);
    let dropped = |query: &TableQuery| -> Vec<(String, IgnoreReason)> {
        query
            .ignored
            .iter()
            .map(|i| (i.param.clone(), i.reason))
            .collect()
    };

    // The spec's case, and the same with `strict` first.
    for raw in [
        "search[brand.name]=glob%25&strict=1",
        "strict=1&search[brand.name]=glob%25",
    ] {
        let query = TableQuery::parse(&table, raw).unwrap();
        assert!(query.search.strict, "{raw}");
        assert!(query.search.fields.is_empty(), "{raw}");
        assert_eq!(
            dropped(&query),
            [("search[brand.name]".to_owned(), IgnoreReason::Disabled)],
            "{raw}"
        );
    }
    // A root key stays (a LIKE pattern on that key); entries keep query-string order.
    let query = TableQuery::parse(
        &table,
        "search[nope]=1&search[brand.name]=a&search[name]=b%25&sort=zz&strict=1",
    )
    .unwrap();
    assert_eq!(
        query.search.fields.get("name").map(String::as_str),
        Some("b%")
    );
    assert!(!query.search.fields.contains_key("brand.name"));
    assert_eq!(
        dropped(&query),
        [
            ("search[nope]".to_owned(), IgnoreReason::Unknown),
            ("search[brand.name]".to_owned(), IgnoreReason::Disabled),
            ("sort".to_owned(), IgnoreReason::Unknown),
        ]
    );
    // Without strict (or `strict=0` last) the relation key applies; only `1` turns strict on
    // (`strict=true`, `strict=2`, `strict=` are off, as for the renderer, which sends `1`).
    for raw in [
        "search[brand.name]=a",
        "strict=1&search[brand.name]=a&strict=0",
        "strict=true&search[brand.name]=a",
        "strict=2&search[brand.name]=a",
        "strict=&search[brand.name]=a",
        "strict=1&strict=on&search[brand.name]=a",
    ] {
        assert!(
            !TableQuery::parse(&table, raw).unwrap().search.strict,
            "{raw}"
        );
        let query = TableQuery::parse(&table, raw).unwrap();
        assert_eq!(
            query.search.fields.get("brand.name").map(String::as_str),
            Some("a"),
            "{raw}"
        );
        assert!(query.ignored.is_empty(), "{raw}");
    }
}

/// A boolean filter is always one value, `multiple` or not (as the renderer reads it), and the
/// offset of a page set by hand to 0 does not underflow.
#[test]
fn boolean_filters_are_scalar_and_offsets_saturate() {
    let table = Table::new("t")
        .column(Column::text("name"))
        .filter(
            Filter::boolean("active")
                .option(true, "Yes")
                .option(false, "No")
                .multiple(),
        )
        .filter(Filter::boolean("plain").multiple());
    for filter in table.filters.iter().flatten() {
        assert_eq!(filter.shape(), xitekit_core::FilterShape::Scalar);
    }
    let query = TableQuery::parse(&table, "filter[active]=1&filter[plain]=0").unwrap();
    assert_eq!(
        to_json(&query.meta(0))["filters"],
        json!({"active": true, "plain": false})
    );
    assert!(TableQuery::parse(&table, "filter[active][]=1").is_err());

    let mut query = TableQuery::first_page(&table);
    query.page = 0;
    assert_eq!(query.offset(), 0);
    query.page = u64::MAX;
    assert_eq!(query.offset(), u64::MAX);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Active,
    Draft,
    Archived,
}

impl xitekit_core::FilterEnum for Status {
    const VARIANTS: &'static [Self] = &[Self::Active, Self::Draft, Self::Archived];

    fn value(&self) -> Scalar {
        match self {
            Self::Active => "active",
            Self::Draft => "draft",
            Self::Archived => "archived",
        }
        .into()
    }

    fn label(&self) -> String {
        match self {
            Self::Active => "Active",
            Self::Draft => "Draft",
            Self::Archived => "Archived",
        }
        .to_owned()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Priority {
    Low,
    High,
}

impl xitekit_core::FilterEnum for Priority {
    const VARIANTS: &'static [Self] = &[Self::Low, Self::High];

    fn value(&self) -> Scalar {
        match self {
            Self::Low => Scalar::from(1),
            Self::High => Scalar::from(2),
        }
    }

    fn label(&self) -> String {
        format!("{self:?}")
    }

    fn option(&self) -> SelectOption {
        let mut option = SelectOption::new(self.value(), self.label());
        if *self == Self::High {
            option.description = Some("Needs attention".to_owned());
        }
        option
    }
}

fn enum_table() -> Table {
    Table::new("t")
        .endpoint("/_xk/table/t")
        .column(Column::badge("status").title("Status").filterable())
        .column(Column::badge("priority").filterable())
        .column(Column::badge("internal").filterable().can("internal"))
        .filter(Filter::select_enum::<Status>("status"))
        .filter(Filter::select_enum::<Priority>("priority").multiple())
        .filter(Filter::select_enum::<Status>("internal"))
}

/// RS-3: a select filter built from an enum is the hand-written one, and the applied value
/// maps back to a variant.
#[test]
fn select_filter_options_come_from_an_enum() {
    let by_hand = Filter::select("status")
        .option("active", "Active")
        .option("draft", "Draft")
        .option("archived", "Archived");
    assert_eq!(Filter::select_enum::<Status>("status"), by_hand);
    assert_eq!(
        to_json(&Filter::select_enum::<Status>("status")),
        to_json(&by_hand)
    );
    let priority = to_json(&Filter::select_enum::<Priority>("priority"));
    assert_valid("filter", None, &priority);
    assert_eq!(
        priority["options"],
        json!([
            {"value": 1, "label": "Low"},
            {"value": 2, "label": "High", "description": "Needs attention"}
        ])
    );

    let table = enum_table().authorize(&["internal"][..]);
    assert_valid("table", None, &to_json(&table));
    let query = TableQuery::parse(
        &table,
        "filter[status]=draft&filter[priority][]=2&filter[priority][]=1",
    )
    .unwrap();
    assert_eq!(query.choice::<Status>("status"), Ok(Some(Status::Draft)));
    assert_eq!(
        query.choices::<Priority>("priority"),
        Ok(vec![Priority::High, Priority::Low])
    );
    assert_eq!(query.choice::<Status>("internal"), Ok(None));
    assert_eq!(query.choices::<Priority>("absent"), Ok(Vec::new()));
    assert_eq!(
        query.meta(0).filters["status"],
        FilterValue::Scalar("draft".into())
    );

    // A value that is not a variant is a 422 under the filter's key, as for any select.
    let error = TableQuery::parse(&table, "filter[status]=deleted&filter[priority]=3").unwrap_err();
    assert_eq!(keys(&error), ["filter.status", "filter.priority"]);

    // Read as the wrong enum, or a list read as one value: an error, never "no filter".
    assert!(query.choice::<Priority>("status").is_err());
    assert!(query.choice::<Priority>("priority").is_err());
    let error = query.choices::<Status>("priority").unwrap_err();
    assert!(!error.to_string().contains('2'), "{error}");

    // A gated filter stays absent and is ignored like any hidden one.
    let gated = enum_table().authorize(&["nothing"][..]);
    let json = to_json(&gated);
    assert_valid("table", None, &json);
    let names: Vec<_> = json["filters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|filter| filter["name"].clone())
        .collect();
    assert_eq!(names, [json!("status"), json!("priority")]);
    let query = TableQuery::parse(&gated, "filter[internal]=draft").unwrap();
    assert_eq!(query.choice::<Status>("internal"), Ok(None));
    assert_eq!(query.ignored.len(), 1);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Clash {
    Yes,
    One,
}

impl xitekit_core::FilterEnum for Clash {
    const VARIANTS: &'static [Self] = &[Self::Yes, Self::One];

    fn value(&self) -> Scalar {
        match self {
            Self::Yes => Scalar::from(true),
            Self::One => Scalar::from("1"),
        }
    }

    fn label(&self) -> String {
        format!("{self:?}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Never {}

impl xitekit_core::FilterEnum for Never {
    const VARIANTS: &'static [Self] = &[];

    fn value(&self) -> Scalar {
        match *self {}
    }

    fn label(&self) -> String {
        match *self {}
    }
}

/// RS-3: an enum the URL cannot tell apart, or without variants, fails at the declaration.
#[test]
fn select_enum_fails_closed_on_an_unrepresentable_enum() {
    let clash = std::panic::catch_unwind(|| Filter::select_enum::<Clash>("clash")).unwrap_err();
    let message = clash.downcast_ref::<String>().unwrap();
    assert!(
        message.contains("two variants with the value `1`"),
        "{message}"
    );
    assert!(std::panic::catch_unwind(|| Filter::select_enum::<Never>("never")).is_err());
}

fn widget_table() -> Table {
    Table::new("w")
        .endpoint("/_xk/dashboard/d/widgets/w")
        .column(Column::text("name").sortable())
        .column(Column::text("qty"))
        .column(Column::text("phone").masked(Mask::phone(4)))
        .column(Column::text("cost").can("cost"))
        .filter(Filter::select_enum::<Status>("name"))
        .sort("name", ["name"])
}

/// RS-4: a lazy widget's fixed sort is applied whatever the table's default, a client `sort`
/// is ignored as `disabled`, and an illegal pin fails closed.
#[test]
fn widget_query_pins_its_sort() {
    let table = widget_table().authorize(&["nothing"][..]);
    let all = TableFeatures::new().pagination().sort().filters().search();
    for features in [None, Some(&all)] {
        let query =
            TableQuery::parse_widget_sorted(&table, features, "-qty,name", "sort=-name&page=1")
                .unwrap();
        assert_eq!(query.sort_expression(), "-qty,name");
        assert_eq!(query.meta(0).sort, "-qty,name");
        let sort: Vec<_> = query
            .ignored
            .iter()
            .filter(|ignored| ignored.param == "sort")
            .map(|ignored| ignored.reason)
            .collect();
        assert_eq!(sort, [IgnoreReason::Disabled]);
    }
    // Everything else reads as without the pin.
    let pinned =
        TableQuery::parse_widget_sorted(&table, Some(&all), "-qty", "filter[name]=draft&page=2")
            .unwrap();
    let plain = TableQuery::parse_widget(&table, Some(&all), "filter[name]=draft&page=2").unwrap();
    assert_eq!(pinned.page, plain.page);
    assert_eq!(pinned.filters, plain.filters);
    assert_eq!(pinned.ignored, plain.ignored);

    // Invalid filter values are still a 422.
    let error =
        TableQuery::parse_widget_sorted(&table, Some(&all), "-qty", "filter[name]=x").unwrap_err();
    assert!(matches!(error, xitekit_core::WidgetQueryError::Filters(_)));

    // A masked column, a column the actor cannot see, or no sort expression: refused.
    for sort in ["-phone", "cost", "qty,-cost", "", "-", "name;drop", "a b"] {
        let error = TableQuery::parse_widget_sorted(&table, None, sort, "").unwrap_err();
        assert!(
            matches!(error, xitekit_core::WidgetQueryError::Sort(_)),
            "{sort}: {error}"
        );
    }
    // The same `cost` pin is fine for an actor who sees the column.
    let admin = widget_table().authorize(&["cost"][..]);
    let query = TableQuery::parse_widget_sorted(&admin, None, "-cost", "").unwrap();
    assert_eq!(query.sort_expression(), "-cost");
}

/// D58: a single dependency value is `values[name]=`, a list `values[name][]=` once per item,
/// a boolean `1` / `0`, and `null`, an absent value and an empty list are sent empty.
#[test]
fn options_dependency_values_follow_d58() {
    use xitekit_core::OptionsRequest;

    let request = OptionsRequest::parse(
        "values[brand_id]=3&values%5Btags%5D%5B%5D=new&values[tags][]=sale&values[active]=1\
         &values[country]=&values[a.b][]=x&values[shut]=0&values[odd]=yes",
    );
    assert_eq!(
        request.values.as_ref().unwrap(),
        &serde_json::from_value(json!({
            "brand_id": "3",
            "tags": ["new", "sale"],
            "active": "1",
            "country": "",
            "shut": "0",
            "odd": "yes",
        }))
        .unwrap()
    );
    assert_valid("options", Some("request"), &to_json(&request));
    assert_eq!(request.value("brand_id"), Some("3"));
    assert_eq!(request.value("country"), None);
    assert_eq!(request.value("tags"), None);
    assert_eq!(request.list("tags"), ["new", "sale"]);
    assert_eq!(request.list("brand_id"), ["3"]);
    assert!(request.list("country").is_empty());
    assert_eq!(request.flag("active"), Some(true));
    assert_eq!(request.flag("shut"), Some(false));
    assert_eq!(request.flag("odd"), None);
    assert_eq!(request.flag("missing"), None);
    assert!(!request.has_invalid_values());

    let long = "x".repeat(256);
    let invalid = OptionsRequest::parse(&format!("values[a]={long}&values[b]=ok"));
    assert!(invalid.has_invalid_values());
    assert_eq!(invalid.value("a"), None);
    assert_eq!(invalid.value("b"), Some("ok"));
    let many: String = (0..101).map(|i| format!("values[t][]={i}&")).collect();
    let invalid = OptionsRequest::parse(&many);
    assert!(invalid.has_invalid_values());
    assert!(invalid.list("t").is_empty());
    assert!(OptionsRequest::parse("values[t][]=").list("t").is_empty());
}

/// D59: the modal load query, the fill allowlist and the load path of a `formRef`.
#[test]
fn modal_form_loads_follow_d59() {
    use xitekit_core::{Field, FillValue, Form, FormRef, Key, LoadRequest};

    let request = LoadRequest::parse(
        "key=12&fill[name]=Preset&fill[tags][]=new&fill[tags][]=sale&fill[a.b]=x&fill[secret]=s\
         &fill[locked]=l&fill[gone]=g&fill[pw]=p&parent=7",
    );
    assert_eq!(request.key, Some(Key::from(12)));
    assert_eq!(
        request.fill["tags"],
        FillValue::Many(vec!["new".into(), "sale".into()])
    );
    assert!(!request.fill.contains_key("a.b"));
    assert_valid("form", Some("loadRequest"), &to_json(&request));

    let form = Form::new("admin.item", "/_xk/form/admin.item")
        .field(Field::text("name"))
        .field(Field::text("tags"))
        .field(Field::text("locked").readonly_unless(false))
        .field(Field::text("gone").visible_if(false))
        .field(Field::password("pw"));
    let allowed: Vec<&str> = request.fill_for(&form).into_keys().collect();
    assert_eq!(allowed, ["name", "tags"]);

    assert_eq!(LoadRequest::parse("key=007").key, Some(Key::from("007")));
    assert_eq!(LoadRequest::parse("key=abc").key, Some(Key::from("abc")));
    for broken in ["key=..", "key=a%2Fb", "key="] {
        assert!(LoadRequest::parse(broken).key.is_none(), "{broken}");
        assert!(LoadRequest::sent_key(broken), "{broken}");
    }
    assert!(!LoadRequest::sent_key("fill[name]=x"));
    // Review (cross-model): a control character is no key, `-0` is a string key, and a key
    // past the pair cap is still sent, so the load is a 404 rather than a create.
    assert!(LoadRequest::parse("key=a%00b").key.is_none());
    assert_eq!(LoadRequest::parse("key=-0").key, Some(Key::from("-0")));
    assert_eq!(LoadRequest::parse("key=-5").key, Some(Key::from(-5)));
    let padded = format!("{}key=12", "x=1&".repeat(1000));
    assert!(LoadRequest::parse(&padded).key.is_none());
    assert!(LoadRequest::sent_key(&padded));
    assert!(serde_json::from_value::<LoadRequest>(json!({"key": null})).is_err());
    // Fill values keep line breaks and tabs and are not trimmed.
    let text = LoadRequest::parse("fill[note]=%20l1%0Al2%09t%00");
    assert_eq!(text.fill["note"], FillValue::One(" l1\nl2\tt".into()));
    let structured = Form::new("f", "/_xk/form/f")
        .field(Field::money("price", xitekit_core::Currency::UAH))
        .field(Field::phone("phone"));
    let request = LoadRequest::parse("fill[price]=3&fill[phone]=%2B12025550177");
    // A phone takes its number as a string (`access/fill-ignores-masked`); money stays out.
    let filled = request.fill_for(&structured);
    assert_eq!(filled.keys().copied().collect::<Vec<_>>(), ["phone"]);
    let masked = Form::new("f", "/_xk/form/f")
        .field(Field::phone("phone").masked(xitekit_core::Mask::phone(4)));
    assert!(request.fill_for(&masked).is_empty());
    assert!(LoadRequest::parse("").fill.is_empty());

    assert_eq!(
        FormRef::new("admin.item").load_endpoint(),
        "/_xk/form/admin.item"
    );
    assert_eq!(FormRef::new("a b").load_endpoint(), "/_xk/form/a%20b");
    let with = FormRef::new("admin.item").endpoint("/_xk/items/form");
    assert_eq!(with.load_endpoint(), "/_xk/items/form");
    assert_valid("common", Some("formRef"), &to_json(&with));
    assert!(serde_json::to_value(FormRef::new("x").endpoint("https://evil.test/f")).is_err());
}

/// D61: `nullable` adds no value or option on any filter type; a "not set" choice is a
/// declared option with `strategy: "custom"`, applied like any other value.
#[test]
fn nullable_filters_follow_d61() {
    use xitekit_core::{FilterState, FilterStrategy};

    let fixture = |rel: &str| read_json(&spec_dir().join("fixtures/filter/valid").join(rel));
    let category = Filter::select("category")
        .title("Category")
        .options([
            SelectOption::new("hardware", "Hardware"),
            SelectOption::new("software", "Software"),
            SelectOption::new("none", "Not set"),
        ])
        .state(FilterState::Scalar)
        .strategy(FilterStrategy::Custom)
        .nullable()
        .default_value(FilterValue::Scalar(Scalar::from("none")));
    assert_eq!(to_json(&category), fixture("select-nullable-not-set.json"));
    let status = Filter::select("status")
        .options([
            SelectOption::new("draft", "Draft"),
            SelectOption::new("published", "Published"),
        ])
        .multiple()
        .strategy(FilterStrategy::In)
        .nullable();
    assert_eq!(to_json(&status), fixture("multi-select-nullable.json"));
    assert_eq!(
        to_json(&Filter::date_range("createdAt").nullable()),
        fixture("date-range-nullable.json")
    );

    // The "not set" option is a value like any other (the default here); a blank parameter
    // means "not applied", never NULL.
    let table = || {
        Table::new("items")
            .column(Column::text("name"))
            .filter(category.clone())
    };
    let query = TableQuery::parse(&table(), "").unwrap();
    assert_eq!(
        query.filter("category"),
        Some(&FilterInput::Choice(Scalar::from("none")))
    );
    let query = TableQuery::parse(&table(), "filter[category]=").unwrap();
    assert!(query.filter("category").is_none());
    let query = TableQuery::parse(&table(), "filter[category]=hardware").unwrap();
    assert_eq!(
        query.filter("category"),
        Some(&FilterInput::Choice(Scalar::from("hardware")))
    );
    assert!(TableQuery::parse(&table(), "filter[category]=null").is_err());

    // `in` and `range` on nullable filters: blanks are not applied, one bound stays open.
    let both = || {
        Table::new("items")
            .column(Column::text("name"))
            .filter(status.clone())
            .filter(Filter::date_range("createdAt").nullable())
    };
    let parse = |query: &str| TableQuery::parse(&both(), query).unwrap();
    assert_eq!(
        parse("filter[status][]=draft&filter[status][]=").filter("status"),
        Some(&FilterInput::Choices(vec![Scalar::from("draft")]))
    );
    assert!(parse("filter[status][]=").filter("status").is_none());
    assert_eq!(
        parse("filter[createdAt][from]=2026-01-01&filter[createdAt][to]=").filter("createdAt"),
        Some(&FilterInput::DateRange {
            from: Date::parse("2026-01-01"),
            to: None
        })
    );
    assert!(
        parse("filter[createdAt][from]=&filter[createdAt][to]=")
            .filter("createdAt")
            .is_none()
    );
}

/// D68: the rules the spec now machine-checks are refused when read, not only when sent.
#[test]
fn d68_invalid_fixtures_fail_to_read() {
    fn read<T: serde::de::DeserializeOwned>(rel: &str) -> bool {
        serde_json::from_value::<T>(support::read_json(
            &support::spec_dir().join("fixtures").join(rel),
        ))
        .is_err()
    }
    for rel in [
        "filter/invalid/boolean-default-string.json",
        "filter/invalid/date-range-default-not-date.json",
        "filter/invalid/default-outside-options.json",
        "filter/invalid/number-default-fraction.json",
        "filter/invalid/number-range-state-default-text.json",
        "filter/invalid/select-empty-options-default.json",
        "filter/invalid/text-default-blank.json",
    ] {
        assert!(read::<xitekit_core::Filter>(rel), "{rel}");
    }
    for rel in [
        "table/invalid/filter-default-invalid.json",
        "table/invalid/duplicate-action-key.json",
        "table/invalid/duplicate-filter-name.json",
        "table/invalid/duplicate-global-key.json",
        "table/invalid/duplicate-row-key.json",
    ] {
        assert!(read::<xitekit_core::Table>(rel), "{rel}");
    }
    for rel in [
        "menu/invalid/external-false-https.json",
        "menu/invalid/external-href-without-flag.json",
        "menu/invalid/external-post.json",
        "menu/invalid/hash-placeholder.json",
    ] {
        assert!(read::<xitekit_core::Menu>(rel), "{rel}");
    }
    assert!(read::<xitekit_core::Layout>(
        "layout/invalid/brand-href-external.json"
    ));
    assert!(read::<xitekit_core::Widget>(
        "dashboard/defs/stat/invalid/href-external.json"
    ));
    assert!(read::<xitekit_core::Form>(
        "form/invalid/back-external.json"
    ));
    for rel in [
        "form/invalid/duplicate-input-name.json",
        "form/invalid/duplicate-confirmation-name.json",
    ] {
        assert!(read::<xitekit_core::Form>(rel), "{rel}");
    }
    for rel in [
        "field/invalid/text-max-unsafe.json",
        "field/invalid/text-min-trailing-zero.json",
        "field/invalid/text-step-fraction.json",
        "field/invalid/text-step-negative.json",
        "field/invalid/text-step-zero.json",
    ] {
        assert!(read::<xitekit_core::Field>(rel), "{rel}");
    }

    // A present `options` list is authoritative whatever the type.
    for filter in [
        json!({"type": "text", "name": "t", "options": [{"value": "a", "label": "A"}], "default": "b"}),
        json!({"type": "number", "name": "n", "options": [], "default": 3}),
        json!({"type": "date", "name": "d", "options": [{"value": "x", "label": "X"}], "default": "2026-01-01"}),
    ] {
        assert!(
            serde_json::from_value::<xitekit_core::Filter>(filter.clone()).is_err(),
            "{filter}"
        );
    }
}

/// `SaveRequest::values_to_write` keeps only fields the save writes and the body sends.
#[test]
fn a_save_writes_only_written_fields() {
    use xitekit_core::{Field, Form, Mask, SaveRequest};

    let mut hidden = Field::textarea("note");
    hidden.visible = Some(false);
    let mut disabled = Field::text("code");
    disabled.disabled = Some(true);
    let form = Form::new("items.edit", "/_xk/form/items.edit")
        .field(Field::text("name").required())
        .field(Field::text("secret").can("items.secret"))
        .field(Field::text("status").readonly_unless(false))
        .field(Field::phone("phone").masked(Mask::phone(4)))
        .field(hidden)
        .field(disabled)
        .field(Field::password("password").confirmation())
        .authorize(&Vec::<String>::new());
    let sent = json!({"name": "New", "secret": "s", "status": "published",
        "phone": {"number": "+12025550177"}, "note": "n", "code": "c", "team_id": 20,
        "password": "p", "password_confirmation": "p"});
    let save = SaveRequest::new(sent.as_object().unwrap().clone());
    let stored = json!({"name": "Old", "status": "draft"});
    let written = save.values_to_write(&form, stored.as_object().unwrap());
    assert_eq!(
        serde_json::Value::Object(written),
        json!({"name": "New", "password": "p"})
    );
    // The rules see the stored value of a field the save does not write, and of a written
    // field the body leaves out.
    let partial = SaveRequest::new(json!({"status": "published"}).as_object().unwrap().clone());
    let values = partial.values_for_rules(&form, stored.as_object().unwrap());
    assert_eq!(values["name"], "Old");
    assert_eq!(values["status"], "draft");
    assert!(
        form.fields
            .iter()
            .find(|field| field.name == "name")
            .unwrap()
            .is_written()
    );
    assert!(
        !form
            .fields
            .iter()
            .find(|field| field.name == "status")
            .unwrap()
            .is_written()
    );
}

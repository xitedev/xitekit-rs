//! XIT-515: the query keys of a hidden stack child, of every child of a hidden stack, and the
//! dotted paths under a hidden relation leave the schema and the query like a hidden column's.

use serde_json::Value;
use xitekit_core::{Column, Filter, SearchRelation, SearchSpec, Table, TableQuery};

fn to_json(table: &Table) -> Value {
    serde_json::to_value(table).unwrap()
}

/// A query for `table` that names `key` everywhere it can.
fn query(key: &str) -> String {
    format!("filter[{key}]=1&sort=-{key}&search[{key}]=x")
}

fn assert_hidden(table: &Table, key: &str) {
    let json = to_json(table).to_string();
    assert!(!json.contains(key), "{key} leaks: {json}");
    let parsed = TableQuery::parse(table, &query(key)).unwrap();
    assert!(!parsed.filters.contains_key(key), "{key} filtered");
    assert!(
        parsed
            .sort
            .iter()
            .all(|sort| !format!("{sort:?}").contains(key)),
        "{key} sorted"
    );
    assert!(
        !format!("{:?}", parsed.search).contains(key),
        "{key} searched"
    );
}

fn stack_table(stack: Column) -> Table {
    Table::new("t")
        .column(Column::text("name").filterable())
        .column(stack)
        .filter(Filter::text("name"))
        .filter(Filter::number("salary"))
        .sort("-salary", ["name", "salary"])
        .search(SearchSpec::fields(["name", "salary"]).allowlist(["name", "salary"]))
}

#[test]
fn a_gated_stack_child_takes_its_keys_with_it() {
    let child = Column::stack(
        "s",
        [
            Column::text("title"),
            Column::text("salary").can("x").filterable().sortable(),
        ],
    );
    let none: &[&str] = &[];
    assert_hidden(&stack_table(child.clone()).authorize(none), "salary");

    // With the permission every key is there.
    let allowed = stack_table(child).authorize(&["x"][..]);
    let json = to_json(&allowed);
    assert!(json["filters"].to_string().contains("salary"), "{json}");
    assert!(
        json["sort"]["allowed"].to_string().contains("salary"),
        "{json}"
    );
    let parsed = TableQuery::parse(&allowed, &query("salary")).unwrap();
    assert!(parsed.filters.contains_key("salary"));
}

#[test]
fn every_child_of_a_hidden_stack_is_hidden() {
    let stack = Column::stack(
        "s",
        [
            Column::text("title"),
            Column::text("salary").filterable().sortable(),
        ],
    )
    .can("y");
    let none: &[&str] = &[];
    assert_hidden(&stack_table(stack).authorize(none), "salary");
}

#[test]
fn dotted_paths_under_a_hidden_relation_are_hidden() {
    let table = Table::new("t")
        .column(Column::text("name"))
        .column(Column::relation("brand").can("x"))
        .sort("name", ["name", "brand.title"])
        .search(
            SearchSpec::fields(["name"])
                .relation(SearchRelation::new("brand", ["title"]))
                .allowlist(["name", "brand.title"]),
        );
    let none: &[&str] = &[];
    let denied = table.clone().authorize(none);
    assert_hidden(&denied, "brand.title");
    assert!(!to_json(&denied).to_string().contains("brand"));
    let allowed = table.authorize(&["x"][..]);
    assert!(to_json(&allowed).to_string().contains("brand.title"));
}

use xitekit_core::{Cell, Mask, Row, TableData, TableMeta};

#[test]
fn a_hidden_column_never_rides_on_a_stack_name() {
    // A stack and a gated column of the same name: refused, for the schema and the data.
    let table = Table::new("t")
        .column(Column::text("name"))
        .column(Column::stack("who", [Column::text("title")]))
        .column(Column::text("who").can("x"));
    let none: &[&str] = &[];
    let denied = table.authorize(none);
    assert!(serde_json::to_value(&denied).is_err());
    let data = TableData::new(
        vec![
            Row::new(1)
                .cell("title", Cell::new("t"))
                .cell("who", Cell::new("SECRET")),
        ],
        TableMeta::paginate(1, 25, 1),
    );
    assert!(denied.visible_data(&data).is_err());

    // Two leaves of one name, one hidden: the data is refused too, not only the schema.
    let twice = Table::new("t")
        .column(Column::text("name"))
        .column(Column::stack("s", [Column::text("salary")]))
        .column(Column::text("salary").can("x"))
        .authorize(none);
    assert!(twice.visible_data(&data).is_err());

    // A stack's own name is never a cell: a cell under it is dropped.
    let stack = Table::new("t")
        .column(Column::text("name"))
        .column(Column::stack("who", [Column::text("title")]))
        .authorize(none);
    let sent = stack.visible_data(&data).unwrap();
    assert!(!sent.rows[0].cells.contains_key("who"));
    assert!(sent.rows[0].cells.contains_key("title"));
}

#[test]
fn stack_children_are_cleaned_like_columns() {
    let mut bonus = Column::text("bonus").filterable();
    bonus.depends_on_sensitive = Some(vec!["salary".into()]);
    let table = Table::new("t")
        .column(Column::text("name"))
        .column(Column::text("salary").can("x"))
        .column(Column::stack("s", [Column::text("title"), bonus]))
        .filter(Filter::number("bonus").can("x"));
    let none: &[&str] = &[];
    let json = to_json(&table.authorize(none));
    let child = &json["columns"][1]["columns"][1];
    assert_eq!(child["name"], "bonus");
    assert!(child.get("dependsOnSensitive").is_none(), "{child}");
    assert!(child.get("filterable").is_none(), "{child}");
}

#[test]
fn dotted_paths_under_a_masked_relation_are_masked() {
    let table = Table::new("t")
        .column(Column::text("name"))
        .column(Column::relation("brand").masked(Mask::phone(2)))
        .sort("name", ["name", "brand.title"]);
    assert!(serde_json::to_value(&table).is_err());
    let parsed = TableQuery::parse(
        &Table::new("t")
            .column(Column::text("name"))
            .column(Column::relation("brand").masked(Mask::phone(2)))
            .sort("name", ["name"]),
        "sort=-brand.title",
    )
    .unwrap();
    assert!(
        parsed
            .sort
            .iter()
            .all(|sort| !format!("{sort:?}").contains("brand"))
    );
}

#[test]
fn table_data_meta_forgets_a_hidden_child_key() {
    let table = Table::new("t")
        .column(Column::text("name"))
        .column(Column::stack(
            "s",
            [Column::text("title"), Column::text("salary").can("x")],
        ))
        .filter(Filter::number("salary"))
        .sort("name", ["name", "salary"])
        .search(SearchSpec::fields(["name", "salary"]));
    let none: &[&str] = &[];
    let mut meta = TableMeta::paginate(1, 25, 0).sort("-salary");
    meta.search.fields.insert("salary".into(), "1".into());
    let data = table
        .authorize(none)
        .visible_data(&TableData::new(Vec::new(), meta))
        .unwrap();
    let json = serde_json::to_string(&data).unwrap();
    assert!(!json.contains("salary"), "{json}");
}

#[test]
fn stacks_keep_their_own_sort_and_secret_checks() {
    let none: &[&str] = &[];
    // A stack that sorts by its own name (either form) keeps it.
    for stack in [
        Column::stack("who", [Column::text("title")]).sortable(),
        Column::stack("who", [Column::text("title")]).sortable_by("who"),
    ] {
        let table = Table::new("t")
            .column(Column::text("name"))
            .column(stack)
            .sort("name", ["name", "who"])
            .authorize(none);
        assert!(
            to_json(&table)["sort"]["allowed"]
                .to_string()
                .contains("who"),
            "{}",
            to_json(&table)
        );
    }
    // A secret-looking sort key on a stack is still refused.
    let secret = Table::new("t")
        .column(Column::text("name"))
        .column(Column::stack("who", [Column::text("title")]).sortable_by("password_hash"));
    assert!(serde_json::to_value(&secret).is_err());
}

#[test]
fn a_visible_dotted_key_keeps_its_default_sort() {
    let none: &[&str] = &[];
    let table = Table::new("t")
        .column(Column::text("name").sortable())
        .column(Column::relation("brand").can("x"))
        .column(Column::text("brand_title").sortable_by("brand.title"))
        .sort("brand.title", ["name"])
        .authorize(none);
    let parsed = TableQuery::parse(&table, "").unwrap();
    assert!(
        parsed
            .sort
            .iter()
            .any(|sort| format!("{sort:?}").contains("brand.title")),
        "{:?}",
        parsed.sort
    );
}

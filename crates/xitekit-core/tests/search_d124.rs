//! D124: the `engine` search driver.

use serde_json::json;
use xitekit_core::{
    Column, Mask, Permissions, SearchDriver, SearchRelation, SearchSpec, Table, TableQuery,
};

struct Actor(&'static [&'static str]);

impl Permissions for Actor {
    fn allows(&self, permission: &str) -> bool {
        self.0.contains(&permission)
    }
}

fn parts(search: SearchSpec) -> Table {
    Table::new("parts")
        .column(Column::text("name"))
        .column(Column::text("sku"))
        .column(Column::relation("brand"))
        .sort("name", ["name", "sku"])
        .search(search)
}

#[test]
fn an_engine_spec_is_hybrid_over_fields_and_relations_only() {
    let spec = SearchSpec::fields(["name", "sku"])
        .relation(SearchRelation::new("brand", ["name"]))
        .engine();
    let json = serde_json::to_value(&spec).unwrap();
    assert_eq!(json["driver"], "engine");
    let read: SearchSpec = serde_json::from_value(json).unwrap();
    assert_eq!(read.driver, Some(SearchDriver::Engine));

    let refused = [
        json!({"enabled": true, "driver": "engine", "fields": ["name"], "exact": ["sku"]}),
        json!({"enabled": true, "driver": "engine", "fields": ["name"], "mode": "exact"}),
        json!({"enabled": true, "driver": "engine", "fields": ["name"], "strictToggle": true}),
        json!({"enabled": true, "driver": "engine", "fields": ["name"], "allowlist": ["name"]}),
        json!({"enabled": true, "driver": "engine", "fields": ["name"], "keyExact": true}),
        json!({"enabled": true, "driver": "engine", "fields": ["name"], "keyExact": false}),
        json!({"enabled": true, "driver": "engine", "fields": ["name"], "splitByComma": true}),
        json!({"enabled": true, "driver": "engine", "fields": ["name"], "normalize": {"name": "digits"}}),
        json!({"enabled": true, "driver": "engine", "fields": ["name"], "strategy": {"name": "prefix"}}),
        json!({"enabled": true, "driver": "engine"}),
        json!({"enabled": true, "driver": "engine", "fields": []}),
        json!({"enabled": true, "driver": "meilisearch", "fields": ["name"]}),
    ];
    for spec in refused {
        assert!(
            serde_json::from_value::<SearchSpec>(spec.clone()).is_err(),
            "{spec} is read"
        );
    }
    // Switched off, an engine spec needs nothing to search.
    let off: SearchSpec =
        serde_json::from_value(json!({"enabled": false, "driver": "engine"})).unwrap();
    assert!(off.is_engine());
    // The same controls stay fine on the `sql` driver.
    let sql = SearchSpec::fields(["name"]).allowlist(["name"]);
    assert!(serde_json::to_value(&sql).is_ok());
}

#[test]
fn an_engine_never_searches_a_column_some_actor_cannot_see() {
    let gated = Table::new("parts")
        .column(Column::text("name"))
        .column(Column::text("cost").can("parts.cost"))
        .search(SearchSpec::fields(["name", "cost"]).engine());
    // Refused for the actor who may see the column too: the index is shared.
    for actor in [Actor(&["parts.cost"]), Actor(&[])] {
        let error = serde_json::to_value(gated.clone().authorize(&actor)).unwrap_err();
        assert!(
            error.to_string().contains("`cost`, which is gated"),
            "{error}"
        );
    }
    // The same table with the `sql` driver drops the column per actor instead.
    let sql = Table::new("parts")
        .column(Column::text("name"))
        .column(Column::text("cost").can("parts.cost"))
        .search(SearchSpec::fields(["name", "cost"]));
    assert!(serde_json::to_value(sql.authorize(&Actor(&[]))).is_ok());

    let conditional = Table::new("parts")
        .column(Column::text("name"))
        .column(Column::text("note").visible_if(true))
        .search(SearchSpec::fields(["note"]).engine());
    assert!(serde_json::to_value(&conditional).is_err());

    let stacked = Table::new("parts")
        .column(Column::stack("main", [Column::text("name")]).can("parts.main"))
        .search(SearchSpec::fields(["name"]).engine());
    assert!(serde_json::to_value(stacked.authorize(&Actor(&["parts.main"]))).is_err());

    let masked = Table::new("parts")
        .column(Column::text("name"))
        .column(Column::text("phone").masked(Mask::partial(4)))
        .search(SearchSpec::fields(["phone"]).engine());
    assert!(serde_json::to_value(&masked).is_err());

    // An actor who may unmask the phone gets it unmasked, so only the marker refuses it.
    let unmasked = Table::new("parts")
        .column(Column::text("name"))
        .column(Column::text("phone").sensitive())
        .search(SearchSpec::fields(["phone"]).engine());
    let error = serde_json::to_value(&unmasked).unwrap_err();
    assert!(
        error.to_string().contains("`phone`, which is sensitive"),
        "{error}"
    );
    let wire = serde_json::to_value(
        Table::new("parts")
            .column(Column::text("name"))
            .column(Column::text("phone").sensitive()),
    )
    .unwrap();
    assert!(wire["columns"][1].get("sensitive").is_none());

    let undeclared = Table::new("parts")
        .column(Column::text("name"))
        .search(SearchSpec::fields(["name", "internal_code"]).engine());
    let error = serde_json::to_value(&undeclared).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("`internal_code`, which is not a column"),
        "{error}"
    );

    let mut derived = Column::text("score");
    derived.depends_on_sensitive = Some(vec!["income".into()]);
    let derived = Table::new("parts")
        .column(Column::text("name"))
        .column(derived)
        .search(SearchSpec::fields(["score"]).engine());
    assert!(serde_json::to_value(&derived).is_err());

    let relation = Table::new("parts")
        .column(Column::text("name"))
        .column(Column::relation("supplier").can("parts.suppliers"))
        .search(
            SearchSpec::fields(["name"])
                .relation(SearchRelation::new("supplier", ["name"]))
                .engine(),
        );
    let error = serde_json::to_value(relation.authorize(&Actor(&["parts.suppliers"]))).unwrap_err();
    assert!(
        error.to_string().contains("`supplier`, which is gated"),
        "{error}"
    );
}

#[test]
fn an_engine_table_reads_back_and_offers_no_unsupported_control() {
    let table = parts(
        SearchSpec::fields(["name", "sku"])
            .relation(SearchRelation::new("brand", ["name"]))
            .engine(),
    );
    let json = serde_json::to_value(&table).unwrap();
    assert_eq!(json["search"]["driver"], "engine");
    let read: Table = serde_json::from_value(json).unwrap();
    assert_eq!(read, table);

    // `search[key]=` and `strict=` are ignored as on any table without them.
    let query = TableQuery::parse(&table, "search=brake&search[name]=pad&strict=1").unwrap();
    assert_eq!(query.search.term, "brake");
    assert!(query.search.fields.is_empty());
    assert!(!query.search.strict);
    assert_eq!(query.ignored.len(), 2);
}

#[test]
fn rank_order_applies_only_to_an_engine_term_without_sort() {
    let table = parts(SearchSpec::fields(["name", "sku"]).min_length(3).engine());
    let ranked = TableQuery::parse(&table, "search=brake").unwrap();
    assert!(ranked.rank_order(&table));
    // Rank order is no sort expression: `meta.sort` is empty.
    assert_eq!(ranked.sort_expression(), "");
    assert!(ranked.sort.is_empty());

    let sorted = TableQuery::parse(&table, "search=brake&sort=-sku").unwrap();
    assert!(!sorted.rank_order(&table));
    assert_eq!(sorted.sort_expression(), "-sku");
    // Without a term the table's default sort applies.
    assert_eq!(
        TableQuery::parse(&table, "").unwrap().sort_expression(),
        "name"
    );
    // A sort without a usable key falls back to the default: still ranked.
    let unusable = TableQuery::parse(&table, "search=brake&sort=price").unwrap();
    assert!(unusable.rank_order(&table));
    assert_eq!(unusable.sort_expression(), "");
    // Below `minLength` or blank, the term adds no constraint.
    assert!(
        !TableQuery::parse(&table, "search=br")
            .unwrap()
            .rank_order(&table)
    );
    assert!(
        !TableQuery::parse(&table, "search=%20%20")
            .unwrap()
            .rank_order(&table)
    );
    // The `sql` driver has no rank.
    let sql = parts(SearchSpec::fields(["name"]));
    assert!(
        !TableQuery::parse(&sql, "search=brake")
            .unwrap()
            .rank_order(&sql)
    );
}

#[test]
fn applies_counts_code_points_after_cleaning() {
    let spec = SearchSpec::fields(["name"]).min_length(2);
    assert!(!spec.applies(""));
    assert!(!spec.applies("ä"));
    assert!(spec.applies("äö"));
    let off = SearchSpec::fields(["name"]).disabled();
    assert!(!off.applies("brake"));
}

//! D124: the two-phase engine search. `rank_models` runs on the `database` engine (no search
//! service), which stands in for Meilisearch or Typesense; a closure engine plays a stale or
//! careless engine against the real SQL re-check.

use laravel::Application;
use laravel::db::{self, Builder, col};
use laravel::model::model;
use laravel::search::Searchable;
use tempfile::TempDir;
use xitekit_core::{Column, SearchRelation, SearchSpec, Table, TableQuery};
use xitekit_laravel_rust::search::{EngineScope, engine_term, rank, rank_models};
use xitekit_laravel_rust::testing::TestDatabase;

/// A part of a team; held parts are out of the index and of every answer.
#[model(searchable)]
pub struct Part {
    /// Key.
    pub id: i64,
    /// The scope attribute, an engine filter.
    #[search(filterable)]
    pub team_id: i64,
    /// The indexed text.
    #[search]
    pub name: String,
    /// A searched relation (its name would be indexed by a real engine document).
    pub supplier_id: Option<i64>,
    /// D124 item 3: set in the transaction that hides or redacts a searched value.
    pub search_hold: bool,
    /// An applied filter.
    pub archived: bool,
}

impl Searchable for Part {
    fn indexed(query: laravel::db::Builder<Self>) -> laravel::db::Builder<Self> {
        query.filter(Part::search_hold.eq(false))
    }
}

async fn run(body: impl AsyncFnOnce() -> laravel::Result<()>) {
    let directory = TempDir::new().unwrap();
    let app = TestDatabase::create(directory.path())
        .await
        .configure(
            Application::configure()
                .for_testing(directory.path())
                .with_envs([("APP_DEBUG", "false"), ("SEARCH_ENGINE", "database")]),
        )
        .create();
    app.scope(async || {
        db::query!(
            "
CREATE TABLE suppliers (
    id INTEGER PRIMARY KEY,
    team_id INTEGER NOT NULL,
    name TEXT NOT NULL
);
CREATE TABLE parts (
    id INTEGER PRIMARY KEY,
    team_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    supplier_id INTEGER,
    search_hold BOOLEAN NOT NULL DEFAULT FALSE,
    archived BOOLEAN NOT NULL DEFAULT FALSE
);
INSERT INTO suppliers (id, team_id, name) VALUES (1, 1, 'Acme'), (2, 2, 'Secret Brakes Ltd');
INSERT INTO parts (id, team_id, name, supplier_id, search_hold, archived) VALUES
    (1, 1, 'Brake pad front', 1, FALSE, FALSE),
    (2, 1, 'Brake disc', NULL, FALSE, TRUE),
    (3, 1, 'Brake hose', NULL, TRUE, FALSE),
    (4, 1, 'Wiper blade', NULL, FALSE, FALSE),
    (5, 1, 'Brake pad rear', NULL, FALSE, FALSE),
    (6, 2, 'Brake pad rival', 2, FALSE, FALSE),
    (7, 1, 'Brake fluid', NULL, FALSE, FALSE),
    (8, 1, 'Rotor', 2, FALSE, FALSE);
"
        )
        .unprepared()
        .await
    })
    .await
    .unwrap();
    app.scope(body).await.unwrap();
}

/// The parts team `team` may see in this answer: the indexed rows, the scope, the applied
/// filter, and a supplier in the team's reach (the searched relation, `EXISTS` with scope).
fn in_reach(team: i64) -> Builder {
    let supplier = db::table("suppliers").filter(
        col("suppliers.id").eq(col("parts.supplier_id")) & col("suppliers.team_id").eq(team),
    );
    db::table("parts").filter(
        col("parts.search_hold").eq(false)
            & col("parts.team_id").eq(team)
            & col("parts.archived").eq(false)
            & (col("parts.supplier_id").is_null() | db::exists(supplier)),
    )
}

async fn recheck(team: i64, keys: Vec<i64>) -> laravel::Result<Vec<i64>> {
    in_reach(team)
        .filter(col("parts.id").is_in(keys))
        .pluck("parts.id")
        .await
}

fn parts() -> Table {
    Table::new("parts")
        .column(Column::text("name"))
        .column(Column::relation("supplier"))
        .sort("name", ["name"])
        .search(
            SearchSpec::fields(["name"])
                .relation(SearchRelation::new("supplier", ["name"]))
                .min_length(2)
                .engine(),
        )
}

fn sorted(keys: &[i64]) -> Vec<i64> {
    let mut keys = keys.to_vec();
    keys.sort_unstable();
    keys
}

#[laravel::test]
async fn the_engine_proposes_and_sql_decides() {
    run(async || {
        let table = parts();
        let query = TableQuery::parse(&table, "search=brake").unwrap();
        assert!(query.rank_order(&table));
        assert_eq!(query.sort_expression(), "");

        let team = 1;
        let ranked = rank_models(
            &table,
            &query,
            100,
            |term| Part::search(term),
            EngineScope::filter(move |search| search.filter(Part::team_id.eq(team))),
            |keys| recheck(team, keys),
        )
        .await?
        .expect("an engine term");
        // Not 2 (archived: the filter), 3 (held), 6 (team 2), 4 (no match).
        assert_eq!(sorted(ranked.keys()), [1, 5, 7]);
        assert_eq!(ranked.total(), 3);

        // The cap counts rows after the re-check.
        let capped = rank_models(
            &table,
            &query,
            2,
            |term| Part::search(term),
            EngineScope::filter(move |search| search.filter(Part::team_id.eq(team))),
            |keys| recheck(team, keys),
        )
        .await?
        .unwrap();
        assert_eq!(capped.total(), 2);
        assert!(capped.keys().iter().all(|key| [1, 5, 7].contains(key)));

        // The engine scope reaches the engine: with a re-check that keeps everything, team 2's
        // matching row is still not proposed.
        let engine_only = rank_models(
            &table,
            &query,
            100,
            |term| Part::search(term),
            EngineScope::filter(move |search| search.filter(Part::team_id.eq(team))),
            |keys| async { Ok(keys) },
        )
        .await?
        .unwrap();
        assert!(!engine_only.keys().contains(&6));

        // The model must index only what the table declares searchable.
        let other_fields = Table::new("parts")
            .column(Column::text("sku"))
            .search(SearchSpec::fields(["sku"]).engine());
        let other_query = TableQuery::parse(&other_fields, "search=brake").unwrap();
        let refused = rank_models(
            &other_fields,
            &other_query,
            100,
            |term| Part::search(term),
            EngineScope::shared(),
            |keys| async { Ok(keys) },
        )
        .await;
        let Err(error) = refused else {
            panic!("an undeclared indexed field is refused")
        };
        assert!(
            format!("{error:?}").contains("indexes text `name`"),
            "{error:?}"
        );

        // Below `minLength` the term adds no constraint; a `sql` table is a wiring error.
        let short = TableQuery::parse(&table, "search=b").unwrap();
        assert_eq!(engine_term(&table, &short)?, None);
        let sql = Table::new("parts")
            .column(Column::text("name"))
            .search(SearchSpec::fields(["name"]));
        let sql_query = TableQuery::parse(&sql, "search=brake").unwrap();
        assert!(engine_term(&sql, &sql_query).is_err());
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn a_stale_or_careless_engine_never_widens_the_answer() {
    run(async || {
        // The engine proposes everything it ever indexed, other teams' rows and the held row
        // included, and a row that matched through a supplier team 1 cannot see (8).
        let stale = |limit: u64| async move {
            Ok([6_i64, 3, 8, 2, 1, 7, 5, 4]
                .into_iter()
                .take(usize::try_from(limit).unwrap())
                .collect::<Vec<_>>())
        };
        let ranked = rank(100, stale, |keys| recheck(1, keys)).await?;
        assert_eq!(ranked.keys(), &[1, 7, 5, 4]);

        // A value redacted now: the row is held in the same transaction, so it leaves every
        // answer at commit although the index still has it.
        db::query!("UPDATE parts SET search_hold = TRUE WHERE id = 5")
            .unprepared()
            .await?;
        let after = rank(100, stale, |keys| recheck(1, keys)).await?;
        assert_eq!(after.keys(), &[1, 7, 4]);

        // Team 2 gets only its own row, whatever the engine proposed.
        let other = rank(100, stale, |keys| recheck(2, keys)).await?;
        assert_eq!(other.keys(), &[6]);

        // An explicit `sort=` reads the kept keys through SQL in that order.
        let table = parts();
        let query = TableQuery::parse(&table, "search=brake&sort=-name").unwrap();
        assert!(!query.rank_order(&table));
        let names: Vec<String> = in_reach(1)
            .filter(col("parts.id").is_in(after.keys().to_vec()))
            .order_by(col("parts.name").desc())
            .pluck("parts.name")
            .await?;
        assert_eq!(names, ["Wiper blade", "Brake pad front", "Brake fluid"]);

        // Rank order: rows read in any order come back ranked, and only ranked rows.
        let rows: Vec<(i64, String)> = in_reach(1).select(["parts.id", "parts.name"]).get().await?;
        let ordered = after.in_rank_order(rows, |row| row.0);
        let keys: Vec<i64> = ordered.iter().map(|row| row.0).collect();
        assert_eq!(keys, [1, 7, 4]);
        Ok(())
    })
    .await;
}

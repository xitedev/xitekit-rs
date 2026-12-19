//! `options::ModelOptions` on the engine of the test matrix: SQLite, or the PostgreSQL / MySQL
//! server of `XK_TEST_DATABASE_URL` (`docs/ci.md`).

use laravel::Application;
use laravel::db::{self, Direction, col};
use laravel::http::{Json, Request};
use laravel::routing::{Params, Router};
use laravel::testing::MakesHttpRequests;
use serde_json::{Value, json};
use tempfile::TempDir;
use xitekit_core::{
    Field, Form, OptionsRequest, OptionsResponse, SearchSpec, SearchStrategy, SelectOption,
};
use xitekit_laravel_rust::options::{MAX_ENGINE_HITS, MAX_OPTIONS_OFFSET, ModelOptions, ValueType};
use xitekit_laravel_rust::testing::{
    TestDatabase, TestEngine, assert_field_source, assert_filter_source, assert_no_leak,
    assert_same_answer,
};

/// Brands of team B that team A must never see.
const B_MARKERS: &[&str] = &["Bravo Hidden", "Acme Rival", "Odesa", "Bravo Model"];

async fn configure(directory: &TempDir) -> Application {
    TestDatabase::create(directory.path())
        .await
        .configure(
            Application::configure()
                .for_testing(directory.path())
                .with_envs([("APP_DEBUG", "false")]),
        )
        .with_routing(|routing, _| {
            routing.api(routes);
        })
        .create()
}

async fn seed(app: &Application) {
    app.scope(async || {
        db::query!(
            "
CREATE TABLE brands (
    id INTEGER PRIMARY KEY,
    team_id INTEGER NOT NULL,
    name TEXT,
    code TEXT,
    city TEXT,
    archived INTEGER NOT NULL DEFAULT 0,
    deleted_at TEXT
);
CREATE TABLE models (
    id INTEGER PRIMARY KEY,
    team_id INTEGER NOT NULL,
    brand_id INTEGER NOT NULL,
    name TEXT NOT NULL
);
CREATE TABLE countries (
    code VARCHAR(64) PRIMARY KEY,
    name TEXT NOT NULL,
    api_token TEXT
);
INSERT INTO brands (id, team_id, name, code, city, archived, deleted_at) VALUES
    (1, 1, 'Acme', 'AC', 'Kyiv', 0, NULL),
    (2, 1, 'Acme Pro', 'AP', 'Lviv', 0, NULL),
    (3, 1, '100% Juice', 'JU', 'Kyiv', 0, NULL),
    (4, 1, 'under_score', 'US', NULL, 0, NULL),
    (6, 1, NULL, 'NL', NULL, 0, NULL),
    (7, 1, 'Gone', 'GO', NULL, 0, '2026-01-01'),
    (8, 1, '', 'EM', NULL, 0, NULL),
    (50, 2, 'Bravo Hidden', 'BH', 'Odesa', 0, NULL),
    (51, 2, 'Acme Rival', 'AR', 'Odesa', 0, NULL);
INSERT INTO models (id, team_id, brand_id, name) VALUES
    (1, 1, 1, 'Road'),
    (2, 1, 1, 'Trail'),
    (3, 1, 2, 'City'),
    (60, 2, 50, 'Bravo Model');
INSERT INTO countries (code, name, api_token) VALUES
    ('UA', 'Ukraine', 't1'),
    ('PL', 'Poland', 't2'),
    ('10', 'Ten', 't3');
"
        )
        .unprepared()
        .await?;
        // Bound, as MySQL reads a backslash in a literal as an escape.
        let name = "back\\slash";
        db::query!(
            "INSERT INTO brands (id, team_id, name, code, city, archived, deleted_at)
             VALUES (5, 1, {name}, 'BS', NULL, 1, NULL)"
        )
        .insert()
        .await
        .map(|_| ())
    })
    .await
    .unwrap();
}

/// Whether the engine sorts NULL after every value in ascending order (PostgreSQL).
fn nulls_last() -> bool {
    TestEngine::current() == TestEngine::Postgres
}

/// `rows` (`(..)` tuples the test builds, no input) inserted in batches of 500.
async fn insert_rows(target: &str, rows: &[String]) -> laravel::Result<()> {
    for batch in rows.chunks(500) {
        let sql = format!("INSERT INTO {target} VALUES {}", batch.join(", "));
        db::default_connection()?
            .query(db::AssertSqlSafe(sql))
            .unprepared()
            .await?;
    }
    Ok(())
}

async fn run(body: impl AsyncFnOnce() -> laravel::Result<()>) {
    let directory = TempDir::new().unwrap();
    let app = configure(&directory).await;
    seed(&app).await;
    app.scope(body).await.unwrap();
}

/// The live brands of one team.
fn brands(team: i64) -> ModelOptions {
    ModelOptions::scoped(move || {
        db::table("brands").filter(col("team_id").eq(team) & col("deleted_at").is_null())
    })
    .label("name")
}

fn models(team: i64) -> ModelOptions {
    ModelOptions::scoped(move || db::table("models").filter(col("team_id").eq(team))).label("name")
}

async fn page(source: &ModelOptions, query: &str) -> OptionsResponse {
    xitekit_core::options(source, &OptionsRequest::parse(query))
        .await
        .unwrap()
}

fn labels(page: &OptionsResponse) -> Vec<String> {
    page.items
        .iter()
        .map(|option| option.label.clone())
        .collect()
}

fn values(page: &OptionsResponse) -> Vec<Value> {
    page.items
        .iter()
        .map(|option| option.value.clone())
        .collect()
}

#[laravel::test]
async fn the_builder_refuses_bad_columns_and_unimplemented_search() {
    run(async || {
        let broken = [
            brands(1).label("name; drop table brands"),
            brands(1).order("Name", Direction::Asc),
            brands(1).value("a.b.c", ValueType::Int),
            ModelOptions::unscoped("countries where 1=1"),
            brands(1).search(["lower(name)"]),
            brands(1).description("password_hint"),
            ModelOptions::unscoped("countries").search(["api_token"]),
            brands(1).columns(["secret_answer"]),
            brands(1).optional(),
            brands(1).search_spec(
                &SearchSpec::fields(["name"])
                    .relation(xitekit_core::SearchRelation::new("team", ["name"])),
            ),
            brands(1).search_spec(&SearchSpec::fields(["name"]).allowlist(["name"])),
            // D124 item 6 allows an engine for options; model options search through SQL.
            brands(1).search_spec(&SearchSpec::fields(["name"]).engine()),
            ModelOptions::unscoped("countries").value("api_token", ValueType::Str),
            ModelOptions::unscoped("countries")
                .value("code", ValueType::Str)
                .exclude([10]),
            brands(1).exclude(["1"]),
        ];
        for source in &broken {
            let problem = source.problem().expect("a problem");
            assert!(problem.starts_with("model options:"), "{problem}");
            assert!(
                xitekit_core::options(source, &OptionsRequest::parse(""))
                    .await
                    .is_err()
            );
            assert!(source.labels_of(&[json!(1)]).await.is_err());
        }
        let allowed = ModelOptions::unscoped("countries")
            .value("code", ValueType::Str)
            .search(["api_token"])
            .not_secret("api_token");
        assert_eq!(allowed.problem(), None);
        Ok(())
    })
    .await;
}

/// Labels through the public `OptionsScope` contract.
trait LabelsOf {
    async fn labels_of(&self, values: &[Value]) -> laravel::Result<Vec<SelectOption>>;
}

impl LabelsOf for ModelOptions {
    async fn labels_of(&self, values: &[Value]) -> laravel::Result<Vec<SelectOption>> {
        xitekit_core::OptionsScope::labels(self, values).await
    }
}

#[laravel::test]
async fn options_stay_in_scope_and_follow_the_order() {
    run(async || {
        let all = page(&brands(1), "").await;
        // Default order: the label, then the value; a NULL or empty label shows the value.
        // NULL sorts as the engine sorts it: first on SQLite and MySQL, last on PostgreSQL.
        let mut expected = vec![
            "6",
            "8",
            "100% Juice",
            "Acme",
            "Acme Pro",
            "back\\slash",
            "under_score",
        ];
        let mut expected_values = [6, 8, 3, 1, 2, 5, 4];
        if nulls_last() {
            expected.rotate_left(1);
            expected_values.rotate_left(1);
        }
        assert_eq!(labels(&all), expected);
        assert_eq!(
            values(&all),
            expected_values.iter().map(|v| json!(v)).collect::<Vec<_>>()
        );
        assert!(!all.has_more);
        assert_eq!(all.cursor, Some(None));
        let ordered = page(&brands(1).order("city", Direction::Desc), "").await;
        let cities = if nulls_last() { 4..7 } else { 0..3 };
        assert_eq!(values(&ordered)[cities], [json!(2), json!(1), json!(3)]);
        // Team B's rows and deleted rows never show.
        let other = page(&brands(2), "").await;
        assert_eq!(labels(&other), ["Acme Rival", "Bravo Hidden"]);
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn search_matches_every_token_literally_and_case_insensitively() {
    run(async || {
        let source = brands(1)
            .description("city")
            .search_spec(&SearchSpec::fields(["name", "city"]));
        assert_eq!(
            labels(&page(&source, "search=acme").await),
            ["Acme", "Acme Pro"]
        );
        // Every token must match, in any searched column.
        assert_eq!(
            labels(&page(&source, "search=ACME+lviv").await),
            ["Acme Pro"]
        );
        assert_eq!(
            labels(&page(&source, "search=acme%20odesa").await),
            Vec::<String>::new()
        );
        // `%`, `_` and `\` are literal.
        assert_eq!(labels(&page(&source, "search=%25").await), ["100% Juice"]);
        assert_eq!(labels(&page(&source, "search=_").await), ["under_score"]);
        assert_eq!(labels(&page(&source, "search=%5C").await), ["back\\slash"]);
        assert_eq!(
            labels(&page(&source, "search=c_e").await),
            Vec::<String>::new()
        );
        // Descriptions come from the declared column.
        let acme = &page(&source, "search=Acme+Kyiv").await.items[0];
        assert_eq!(acme.description.as_deref(), Some("Kyiv"));

        let mut prefix = SearchSpec::fields(["name"]);
        prefix.strategy = Some([("name".to_owned(), SearchStrategy::Prefix)].into());
        let prefix = brands(1).search_spec(&prefix);
        assert_eq!(
            labels(&page(&prefix, "search=pro").await),
            Vec::<String>::new()
        );
        assert_eq!(
            labels(&page(&prefix, "search=acme").await),
            ["Acme", "Acme Pro"]
        );

        // `exact`: `=` on the code; on the integer value only a canonical integer matches.
        let mut exact = SearchSpec::fields(["name"]);
        exact.exact = Some(vec!["code".into(), "id".into()]);
        let exact = brands(1).search_spec(&exact);
        assert_eq!(labels(&page(&exact, "search=AP").await), ["Acme Pro"]);
        // `=` on text follows the collation: exact on SQLite and PostgreSQL, case-insensitive
        // under MySQL's `_ci` collations (`docs/ci.md`).
        let lower = labels(&page(&exact, "search=ap").await);
        if TestEngine::current() == TestEngine::Mysql {
            assert_eq!(lower, ["Acme Pro"]);
        } else {
            assert!(lower.is_empty(), "{lower:?}");
        }
        assert_eq!(labels(&page(&exact, "search=3").await), ["100% Juice"]);
        assert_eq!(
            labels(&page(&exact, "search=50").await),
            Vec::<String>::new()
        );
        assert_eq!(
            labels(&page(&exact, "search=zzz").await),
            Vec::<String>::new()
        );

        // `minLength` adds no constraint; `min_search` answers empty items.
        let mut short = SearchSpec::fields(["name"]);
        short.min_length = Some(3);
        let short = brands(1).search_spec(&short);
        assert_eq!(page(&short, "search=ac").await.items.len(), 7);
        assert_eq!(
            labels(&page(&short, "search=acm").await),
            ["Acme", "Acme Pro"]
        );
        let guarded = source.clone().min_search(2);
        assert!(page(&guarded, "search=a").await.items.is_empty());
        assert_eq!(page(&guarded, "").await.items.len(), 7);
        // `enabled: false` ignores the term.
        let mut off = SearchSpec::fields(["name"]);
        off.enabled = false;
        assert_eq!(
            page(&brands(1).search_spec(&off), "search=acme")
                .await
                .items
                .len(),
            7
        );
        // A source without search ignores the term.
        assert_eq!(page(&brands(1), "search=acme").await.items.len(), 7);
        // SQLite folds ASCII only, so Cyrillic matches in its own case there; PostgreSQL's
        // `ILIKE` and MySQL's `_ci` collations fold it (spec Q9, `docs/ci.md`).
        db::table("brands")
            .insert(db::values! { id: 9, team_id: 1, name: "Ялта", code: "YA" })
            .await?;
        assert_eq!(
            labels(&page(&source, "search=%D0%AF%D0%BB%D1%82").await),
            ["Ялта"]
        );
        let folded = labels(&page(&source, "search=%D1%8F%D0%BB%D1%82").await);
        if TestEngine::current() == TestEngine::Sqlite {
            assert!(folded.is_empty());
        } else {
            assert_eq!(folded, ["Ялта"]);
        }
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn a_custom_search_binds_the_term() {
    run(async || {
        let source =
            brands(1).search_with(|query, term| query.filter(col("code").eq(term.to_uppercase())));
        assert_eq!(labels(&page(&source, "search=ac").await), ["Acme"]);
        assert_eq!(
            labels(&page(&source, "search=x'%20OR%201=1--").await),
            Vec::<String>::new()
        );
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn pages_are_offsets_inside_the_scope() {
    run(async || {
        let source = brands(1);
        let mut order = [6, 8, 3, 1, 2, 5, 4];
        if nulls_last() {
            order.rotate_left(1);
        }
        let all: Vec<Value> = order.iter().map(|v| json!(v)).collect();
        assert_eq!(values(&page(&source, "").await), all);
        let first = page(&source, "limit=3").await;
        assert_eq!(values(&first), all[..3]);
        assert_eq!(first.cursor, Some(Some("3".into())));
        let second = page(&source, "limit=3&cursor=3").await;
        assert_eq!(values(&second), all[3..6]);
        // The last page of exactly `limit` rows says so.
        let last = page(&source, "limit=1&cursor=6").await;
        assert_eq!(values(&last), all[6..]);
        assert!(!last.has_more);
        assert_eq!(last.cursor, Some(None));
        let exact = page(&source, "limit=7").await;
        assert!(!exact.has_more);
        // Ties on the order column page by the value, so every row shows once.
        let tied = brands(1).order("archived", Direction::Asc);
        let mut seen = Vec::new();
        let mut cursor = String::new();
        loop {
            let next = page(&tied, &format!("limit=2{cursor}")).await;
            seen.extend(values(&next));
            match next.cursor {
                Some(Some(at)) => cursor = format!("&cursor={at}"),
                _ => break,
            }
        }
        assert_eq!(
            seen,
            [
                json!(1),
                json!(2),
                json!(3),
                json!(4),
                json!(6),
                json!(8),
                json!(5)
            ]
        );
        // Malformed and huge cursors are the first page, never an error.
        for cursor in ["abc", "-1", "03", "99999999", "5001", "eyJpZCI6Mn0"] {
            assert_eq!(
                values(&page(&source, &format!("limit=3&cursor={cursor}")).await),
                values(&first),
                "{cursor}"
            );
        }
        // A cursor replayed by another actor moves only within that actor's rows.
        let replay = page(&brands(2), "limit=3&cursor=1").await;
        assert_eq!(labels(&replay), ["Bravo Hidden"]);
        assert!(page(&brands(2), "cursor=3").await.items.is_empty());
        // A row deleted between pages: the offset still moves forward.
        db::table("brands").filter(col("id").eq(6)).delete().await?;
        let after = page(&source, "limit=3&cursor=3").await;
        assert_eq!(values(&after), [json!(2), json!(5), json!(4)]);
        assert!(!after.has_more);
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn no_cursor_is_issued_past_the_offset_cap() {
    run(async || {
        let rows: Vec<String> = (1..=5100)
            .map(|x| format!("({}, 3, 'B{x:05}', 'C')", 1000 + x))
            .collect();
        insert_rows("brands (id, team_id, name, code)", &rows).await?;
        let source = brands(3);
        let near = page(&source, "limit=50&cursor=4950").await;
        assert_eq!(near.cursor, Some(Some(MAX_OPTIONS_OFFSET.to_string())));
        assert_eq!(near.items[0].label, "B04951");
        let capped = page(&source, "limit=50&cursor=5000").await;
        assert_eq!(capped.items.len(), 50);
        assert!(!capped.has_more);
        assert_eq!(capped.cursor, Some(None));
        // Rows past the cap are reachable by search.
        assert_eq!(
            labels(&page(&source.search(["name"]), "search=B05100").await),
            ["B05100"]
        );
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn values_are_typed_and_labels_follow_the_scope_only() {
    run(async || {
        let source = brands(1)
            .search(["name"])
            .exclude([2])
            .depends_on("kind", |query, kind| {
                (kind.value() == Some("x")).then(|| query.filter(col("archived").eq(0)))
            })
            .optional()
            .disabled_when(|row| Ok(row.get::<i64>("archived")? == 1))
            .columns(["archived"]);
        // Labels: in value order, each once; foreign, deleted, missing and mistyped values get
        // none; the exclusion, the dependency and the search do not apply; `disabled` does.
        let stored = json!([5, "1", 2, 50, 7, 999, 5, 1, 1.5, true]);
        let selected = xitekit_core::selected(&source, &stored).await?;
        let got: Vec<(Value, String, Option<bool>)> = selected
            .options()
            .iter()
            .map(|option| (option.value.clone(), option.label.clone(), option.disabled))
            .collect();
        assert_eq!(
            got,
            [
                (json!(5), "back\\slash".to_owned(), Some(true)),
                (json!(2), "Acme Pro".to_owned(), None),
                (json!(1), "Acme".to_owned(), None),
            ]
        );
        // Options: the excluded value never shows, wrong-type values are not values.
        let options = page(&source, "search=acme").await;
        assert_eq!(values(&options), [json!(1)]);
        assert!(source.labels_of(&[json!("1")]).await?.is_empty());

        let countries = ModelOptions::unscoped("countries")
            .value("code", ValueType::Str)
            .label("name")
            .exclude(["PL", "UA"]);
        assert_eq!(values(&page(&countries, "").await), [json!("10")]);
        let labelled = countries
            .labels_of(&[json!("UA"), json!(10), json!("10")])
            .await?;
        let mut codes: Vec<Value> = labelled.into_iter().map(|option| option.value).collect();
        codes.sort_by_key(Value::to_string);
        assert_eq!(codes, [json!("10"), json!("UA")]);
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn closures_read_only_declared_columns() {
    run(async || {
        let source = brands(1)
            .columns(["code", "archived", "city"])
            .label_with(|row| {
                Ok(format!(
                    "{} ({})",
                    row.text("name")?.unwrap_or_default(),
                    row.get::<String>("code")?
                ))
            })
            .description_with(|row| row.text("city"))
            .icon_with(|row| {
                let archived = row.get::<i64>("archived")? == 1;
                Ok(Some(
                    if archived {
                        "heroicon-o-archive-box"
                    } else {
                        "Not An Icon"
                    }
                    .to_owned(),
                ))
            })
            .color_with(|_| Ok(Some("success".into())));
        // "Acme" is the fourth label where NULL sorts first, the third where it sorts last.
        let cursor = if nulls_last() { 2 } else { 3 };
        let options = page(&source, &format!("limit=2&cursor={cursor}")).await;
        let acme = &options.items[0];
        assert_eq!(acme.label, "Acme (AC)");
        assert_eq!(acme.description.as_deref(), Some("Kyiv"));
        assert_eq!(acme.icon, None);
        assert_eq!(acme.color.as_deref(), Some("success"));
        let all = page(&source, "").await;
        let archived: Vec<&Value> = all
            .items
            .iter()
            .filter(|option| option.icon.as_deref() == Some("heroicon-o-archive-box"))
            .map(|option| &option.value)
            .collect();
        assert_eq!(archived, [&json!(5)]);
        // `city` is not declared here: the closure's error fails the page.
        let undeclared = brands(1).description_with(|row| row.text("city"));
        assert!(
            xitekit_core::options(&undeclared, &OptionsRequest::parse(""))
                .await
                .is_err()
        );
        // A label is cut at 255 characters.
        db::table("brands")
            .filter(col("id").eq(1))
            .update(db::values! { name: "x".repeat(400) })
            .await?;
        let long = brands(1).labels_of(&[json!(1)]).await?;
        assert_eq!(long[0].label.chars().count(), 255);
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn a_repeated_value_is_a_server_error() {
    run(async || {
        let joined = ModelOptions::scoped(|| {
            db::table("brands").join("models", col("models.brand_id").eq(col("brands.id")))
        })
        .value("brands.id", ValueType::Int)
        .label("brands.name");
        assert!(
            xitekit_core::options(&joined, &OptionsRequest::parse(""))
                .await
                .is_err()
        );
        assert!(joined.labels_of(&[json!(1)]).await.is_err());
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn dependencies_answer_empty_items_unless_they_match() {
    run(async || {
        let by_flag = brands(1).depends_on("archived", |query, archived| {
            archived
                .flag()
                .map(|flag| query.filter(col("archived").eq(i64::from(flag))))
        });
        assert!(page(&by_flag, "").await.items.is_empty());
        assert!(page(&by_flag, "values[archived]=").await.items.is_empty());
        assert!(
            page(&by_flag, "values[archived]=maybe")
                .await
                .items
                .is_empty()
        );
        assert_eq!(
            labels(&page(&by_flag, "values[archived]=1").await),
            ["back\\slash"]
        );
        // Names the source does not depend on are ignored.
        assert!(page(&by_flag, "values[other]=1").await.items.is_empty());
        let optional = by_flag.clone().optional();
        assert_eq!(page(&optional, "").await.items.len(), 7);

        // A key dependency goes through the parent's scope.
        let team_a = models(1).depends_on_scoped("brand_id", "brand_id", &brands(1));
        assert_eq!(
            labels(&page(&team_a, "values[brand_id]=1").await),
            ["Road", "Trail"]
        );
        assert_eq!(
            labels(&page(&team_a, "values[brand_id][]=1&values[brand_id][]=2").await),
            ["City", "Road", "Trail"]
        );
        for foreign in [
            "values[brand_id]=50",
            "values[brand_id]=01",
            "values[brand_id]=x",
            "values[brand_id][]=1&values[brand_id][]=x",
        ] {
            assert!(page(&team_a, foreign).await.items.is_empty(), "{foreign}");
        }
        // Even an unscoped child: a foreign parent key reaches nothing.
        let wide = ModelOptions::unscoped("models")
            .label("name")
            .depends_on_scoped("brand_id", "brand_id", &brands(1));
        assert!(page(&wide, "values[brand_id]=50").await.items.is_empty());
        assert_eq!(labels(&page(&wide, "values[brand_id]=2").await), ["City"]);
        let optional = models(1)
            .depends_on_scoped("brand_id", "brand_id", &brands(1))
            .optional();
        assert_eq!(page(&optional, "").await.items.len(), 3);
        assert!(
            page(&optional, "values[brand_id]=50")
                .await
                .items
                .is_empty()
        );
        // A string-keyed parent: the value is bound as text, a foreign code reaches nothing.
        let by_code = ModelOptions::scoped(|| db::table("brands").filter(col("team_id").eq(1)))
            .label("name")
            .depends_on_scoped(
                "country",
                "code",
                &ModelOptions::unscoped("countries")
                    .value("code", ValueType::Str)
                    .label("name"),
            );
        db::table("countries")
            .insert(db::values! { code: "AC", name: "Acme Land" })
            .await?;
        assert_eq!(
            labels(&page(&by_code, "values[country]=AC").await),
            ["Acme"]
        );
        assert!(page(&by_code, "values[country]=XX").await.items.is_empty());
        // Labels ignore the dependency.
        assert_eq!(team_a.labels_of(&[json!(3)]).await?.len(), 1);
        Ok(())
    })
    .await;
}

#[test]
fn the_test_helpers_compare_the_source_with_the_field() {
    let spec = SearchSpec::fields(["name"]);
    let mut field = Field::async_select("brand_id", "brands").search(spec.clone());
    field.depends_on = Some(vec!["kind".into()]);
    let source = brands(1)
        .search_spec(&spec)
        .depends_on("kind", |query, _| Some(query));
    assert_field_source(&field, &source);
    let filter = xitekit_core::Filter::async_select("brand", "brands");
    assert_filter_source(&filter, &brands(1).search(["name"]));

    let panics = |run: Box<dyn FnOnce()>| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).is_err()
    };
    let (f, s) = (
        field.clone(),
        brands(1)
            .search(["code"])
            .depends_on("kind", |q, _| Some(q)),
    );
    assert!(panics(Box::new(move || assert_field_source(&f, &s))));
    let (f, s) = (field.clone(), brands(1).search_spec(&spec));
    assert!(panics(Box::new(move || assert_field_source(&f, &s))));
    let (f, s) = (field, brands(1).label("bad name"));
    assert!(panics(Box::new(move || assert_field_source(&f, &s))));
    let s = brands(1).depends_on("kind", |q, _| Some(q));
    let f = filter;
    assert!(panics(Box::new(move || assert_filter_source(&f, &s))));
    let text = xitekit_core::Filter::text("brand");
    assert!(panics(Box::new(move || assert_filter_source(
        &text,
        &brands(1)
    ))));
    // A custom search must still gate like the field: `enabled` and `minLength`.
    let mut gated = spec;
    gated.min_length = Some(2);
    let mut field = Field::async_select("brand_id", "brands").search(gated.clone());
    field.depends_on = None;
    let custom = brands(1).search_spec(&gated).search_with(|q, _| q);
    assert_field_source(&field, &custom);
    let loose = brands(1).search_with(|q, _| q);
    assert!(panics(Box::new(move || assert_field_source(
        &field, &loose
    ))));
}

// --- HTTP: authorization order and two actors -------------------------------------------------

fn form() -> Form {
    let mut model = Field::async_select("model_id", "models").search(SearchSpec::fields(["name"]));
    model.depends_on = Some(vec!["brand_id".into()]);
    Form::new("orders", "/orders")
        .field(
            Field::async_select("brand_id", "brands").search(SearchSpec::fields(["name", "city"])),
        )
        .field(model)
}

fn team_of(request: &Request) -> i64 {
    match request.header("X-Actor") {
        Some("b") => 2,
        _ => 1,
    }
}

fn source_for(team: i64, name: &str) -> ModelOptions {
    match name {
        "brands" => brands(team).description("city").search(["name", "city"]),
        _ => models(team)
            .search(["name"])
            .depends_on_scoped("brand_id", "brand_id", &brands(team)),
    }
}

fn routes(route: &mut Router) {
    route.get(
        "/_xk/form/orders/options/{name}",
        async |Params(name): Params<String>,
               request: Request|
               -> laravel::Result<Json<OptionsResponse>> {
            let form = form();
            let (field, query) = xitekit_laravel_rust::field_options(&request, &form, &name)?;
            // The ability check comes before any query.
            if request.header("X-Can") == Some("no") {
                return Err(xitekit_laravel_rust::forbidden());
            }
            let source = source_for(team_of(&request), &name);
            assert_field_source(field, &source);
            xitekit_laravel_rust::options_answer(&source, &query).await
        },
    );
    route.get(
        "/orders/brand-label/{id}",
        async |Params(id): Params<i64>, request: Request| -> laravel::Result<Json<Value>> {
            let labels = xitekit_laravel_rust::selected(
                &source_for(team_of(&request), "brands"),
                &json!(id),
            )
            .await?;
            Ok(Json(
                serde_json::to_value(labels.options()).unwrap_or_default(),
            ))
        },
    );
}

#[laravel::test]
async fn the_options_endpoint_checks_the_name_then_the_ability_then_scopes() {
    let directory = TempDir::new().unwrap();
    let app = configure(&directory).await;
    seed(&app).await;
    let get = |query: &str, actor: &str| {
        app.get(format!("/api/_xk/form/orders/options/{query}"))
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Actor", actor)
    };
    get("nope", "a").await.assert_status(404);
    get("brands", "a")
        .header("X-Can", "no")
        .await
        .assert_status(403);
    let own = get("brands?search=acme", "a").await;
    own.assert_status(200).assert_see("Acme Pro");
    assert_no_leak(&own, B_MARKERS);
    // Search terms that only B's rows match answer as a term nothing matches.
    let probe = get("brands?search=odesa", "a").await;
    let nothing = get("brands?search=nowhere", "a").await;
    assert_same_answer(&probe, &nothing);
    assert_no_leak(&probe, B_MARKERS);
    // B's parent key answers as an unknown one.
    let foreign = get("models?values%5Bbrand_id%5D=50", "a").await;
    let unknown = get("models?values%5Bbrand_id%5D=999", "a").await;
    foreign.assert_status(200);
    assert_same_answer(&foreign, &unknown);
    assert_no_leak(&foreign, B_MARKERS);
    // A cursor replayed from B's paging stays within A's rows.
    let replay = get("brands?limit=1&cursor=1", "a").await;
    assert_no_leak(&replay, B_MARKERS);
    // B sees its own rows: the empty answers above are the scope.
    get("models?values%5Bbrand_id%5D=50", "b")
        .await
        .assert_see("Bravo Model");
    // Labels: B's key gets no label for A.
    let label = |id: i64, actor: &str| {
        app.get(format!("/api/orders/brand-label/{id}"))
            .header("Accept", "application/json")
            .header("X-Actor", actor)
    };
    label(1, "a").await.assert_see("Acme");
    let denied = label(50, "a").await;
    assert_same_answer(&denied, &label(999, "a").await);
    assert_no_leak(&denied, B_MARKERS);
}

// --- Nested-set trees ---------------------------------------------------------------------------

use xitekit_laravel_rust::options::{Context, MAX_TREE_DEPTH, NestedSet};

/// Menu 1 (team 1):            Menu 2 (team 1):   Menu 3 (team 2):
/// 1 Vehicles (1, 12)           20 Food (1, 4)     30 Secret Root (1, 4)
///   2 Cars (2, 7)                21 Fruit (2, 3)    31 Hidden Leaf (2, 3)
///     3 Sedans (3, 4)
///     4 Coupes (5, 6)
///   5 Bikes (8, 11)
///     6 Mountain (9, 10)
/// 7 Tools (13, 16)
///   8 Hammers (14, 15)
async fn seed_tree() -> laravel::Result<()> {
    db::query!(
        "
CREATE TABLE categories (
    id INTEGER PRIMARY KEY,
    team_id INTEGER NOT NULL,
    menu_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    lft INTEGER NOT NULL,
    rgt INTEGER NOT NULL,
    depth INTEGER NOT NULL,
    hidden INTEGER NOT NULL DEFAULT 0,
    archived INTEGER NOT NULL DEFAULT 0
);
INSERT INTO categories (id, team_id, menu_id, name, lft, rgt, depth, archived) VALUES
    (1, 1, 1, 'Vehicles', 1, 12, 0, 1),
    (2, 1, 1, 'Cars', 2, 7, 1, 0),
    (3, 1, 1, 'Sedans', 3, 4, 2, 0),
    (4, 1, 1, 'Coupes', 5, 6, 2, 0),
    (5, 1, 1, 'Bikes', 8, 11, 1, 0),
    (6, 1, 1, 'Mountain', 9, 10, 2, 0),
    (7, 1, 1, 'Tools', 13, 16, 0, 0),
    (8, 1, 1, 'Hammers', 14, 15, 1, 0),
    (20, 1, 2, 'Food', 1, 4, 0, 0),
    (21, 1, 2, 'Fruit', 2, 3, 1, 0),
    (30, 2, 3, 'Secret Root', 1, 4, 0, 0),
    (31, 2, 3, 'Hidden Leaf', 2, 3, 1, 0);
"
    )
    .unprepared()
    .await?;
    Ok(())
}

fn set() -> NestedSet {
    NestedSet::new("categories", "lft", "rgt").scope(["menu_id"])
}

fn categories(team: i64) -> ModelOptions {
    ModelOptions::scoped(move || {
        db::table("categories").filter(col("team_id").eq(team) & col("hidden").eq(0))
    })
    .label("name")
    .search(["name"])
    .tree(set())
}

/// (value, depth, disabled) of a page.
fn tree(page: &OptionsResponse) -> Vec<(i64, u32, bool)> {
    page.items
        .iter()
        .map(|option| {
            (
                option.value.as_i64().unwrap(),
                option.depth.unwrap(),
                option.disabled == Some(true),
            )
        })
        .collect()
}

#[laravel::test]
async fn a_tree_is_sent_in_pre_order_with_in_scope_depths() {
    run(async || {
        seed_tree().await?;
        let all = page(&categories(1), "").await;
        assert_eq!(
            tree(&all),
            [
                (1, 0, false),
                (2, 1, false),
                (3, 2, false),
                (4, 2, false),
                (5, 1, false),
                (6, 2, false),
                (7, 0, false),
                (8, 1, false),
                (20, 0, false),
                (21, 1, false),
            ]
        );
        // A scope hole: the hidden row is never sent, its descendants count only in-scope
        // ancestors, and a scope that starts inside a tree has its own roots at 0.
        db::table("categories")
            .filter(col("id").is_in([1, 5]))
            .update(db::values! { hidden: 1 })
            .await?;
        let holed = page(&categories(1), "search=mountain").await;
        assert_eq!(tree(&holed), [(6, 0, false)]);
        assert_eq!(
            tree(&page(&categories(1), "limit=4").await),
            [(2, 0, false), (3, 1, false), (4, 1, false), (6, 0, false)]
        );
        // The stored depth is the opt-in that ignores the scope.
        let stored = categories(1).depth_column("depth");
        assert_eq!(
            tree(&page(&stored, "search=sedan").await),
            [(2, 1, false), (3, 2, false)]
        );
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn a_tree_search_sends_ancestors_once_across_pages() {
    run(async || {
        seed_tree().await?;
        let source = categories(1);
        assert_eq!(
            tree(&page(&source, "search=sedan").await),
            [(1, 0, false), (2, 1, false), (3, 2, false)]
        );
        // `limit` counts ancestors; each ancestor once, before its first match.
        let mut seen = Vec::new();
        let mut cursor = String::new();
        loop {
            let next = page(&source, &format!("search=m&limit=2{cursor}")).await;
            assert!(next.items.len() <= 2);
            seen.extend(tree(&next));
            match next.cursor {
                Some(Some(at)) => cursor = format!("&cursor={at}"),
                _ => break,
            }
        }
        assert_eq!(
            seen,
            [
                (1, 0, false),
                (5, 1, false),
                (6, 2, false),
                (7, 0, false),
                (8, 1, false)
            ]
        );
        // Context rows on request, and always for rows that fail a dependency or exclusion.
        let disabled = categories(1).ancestors(Context::Disabled);
        assert_eq!(
            tree(&page(&disabled, "search=sedan").await),
            [(1, 0, true), (2, 1, true), (3, 2, false)]
        );
        let live = categories(1).depends_on("live", |query, live| {
            live.flag().map(|_| query.filter(col("archived").eq(0)))
        });
        assert_eq!(
            tree(&page(&live, "search=sedan&values[live]=1").await),
            [(1, 0, true), (2, 1, false), (3, 2, false)]
        );
        let excluded = categories(1).exclude([2]);
        assert_eq!(
            tree(&page(&excluded, "search=sedan").await),
            [(1, 0, false), (2, 1, true), (3, 2, false)]
        );
        // A qualified search column and a custom search work on a tree.
        let qualified =
            ModelOptions::scoped(|| db::table("categories").filter(col("team_id").eq(1)))
                .label("categories.name")
                .search(["categories.name"])
                .tree(set());
        assert_eq!(
            tree(&page(&qualified, "search=fruit").await),
            [(20, 0, false), (21, 1, false)]
        );
        let custom = categories(1)
            .search_with(|query, term| query.filter(col("categories.name").eq(term.to_owned())));
        assert_eq!(
            tree(&page(&custom, "search=Coupes").await),
            [(1, 0, false), (2, 1, false), (4, 2, false)]
        );
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn a_subtree_can_be_excluded_and_paths_label_the_chips() {
    run(async || {
        seed_tree().await?;
        // The parent picker of Cars: Cars and its descendants are never offered.
        let parent_picker = categories(1).exclude_subtree([2]);
        assert_eq!(
            values(&page(&parent_picker, "").await),
            [
                json!(1),
                json!(5),
                json!(6),
                json!(7),
                json!(8),
                json!(20),
                json!(21)
            ]
        );
        assert!(page(&parent_picker, "search=sedan").await.items.is_empty());

        let paths = categories(1).label_path(" / ");
        let found = page(&paths, "search=sedan").await;
        let descriptions: Vec<Option<&str>> = found
            .items
            .iter()
            .map(|option| option.description.as_deref())
            .collect();
        assert_eq!(
            descriptions,
            [None, Some("Vehicles"), Some("Vehicles / Cars")]
        );
        // Labels carry the path too, in value order through `selected`, with no depth.
        let chips = xitekit_core::selected(&paths, &json!([21, 3, 31])).await?;
        let chips: Vec<(Value, Option<String>, Option<u32>)> = chips
            .options()
            .iter()
            .map(|option| {
                (
                    option.value.clone(),
                    option.description.clone(),
                    option.depth,
                )
            })
            .collect();
        assert_eq!(
            chips,
            [
                (json!(21), Some("Food".to_owned()), None),
                (json!(3), Some("Vehicles / Cars".to_owned()), None),
            ]
        );
        // An out-of-scope ancestor is never in a path.
        db::table("categories")
            .filter(col("id").eq(1))
            .update(db::values! { hidden: 1 })
            .await?;
        let label = paths.labels_of(&[json!(3)]).await?;
        assert_eq!(label[0].description.as_deref(), Some("Cars"));
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn deep_trees_clamp_the_depth() {
    run(async || {
        seed_tree().await?;
        let rows: Vec<String> = (1..=40)
            .map(|x| {
                format!(
                    "({}, 1, 9, 'Level {x:02}', {x}, {}, {})",
                    100 + x,
                    81 - x,
                    x - 1
                )
            })
            .collect();
        insert_rows(
            "categories (id, team_id, menu_id, name, lft, rgt, depth)",
            &rows,
        )
        .await?;
        let deepest = page(&categories(1).label_path(">"), "search=Level+40&limit=100").await;
        assert_eq!(deepest.items.len(), 40);
        let last = deepest.items.last().unwrap();
        assert_eq!(last.depth, Some(MAX_TREE_DEPTH));
        let path = last.description.as_deref().unwrap();
        assert!(path.starts_with("Level 08>"), "{path}");
        // 32 ancestors, then the 255-character cut.
        assert_eq!(path.chars().count(), 255);
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn trees_stay_in_the_actors_scope() {
    run(async || {
        seed_tree().await?;
        let mine = categories(1);
        for query in [
            "search=hidden",
            "search=secret",
            "search=leaf",
            "limit=100&cursor=0",
        ] {
            let answer = serde_json::to_string(&page(&mine, query).await).unwrap();
            for marker in ["Secret Root", "Hidden Leaf"] {
                assert!(!answer.contains(marker), "{query}: {answer}");
            }
        }
        assert!(mine.labels_of(&[json!(30), json!(31)]).await?.is_empty());
        let theirs = page(&categories(2).label_path(" / "), "search=leaf").await;
        assert_eq!(tree(&theirs), [(30, 0, false), (31, 1, false)]);
        assert_eq!(theirs.items[1].description.as_deref(), Some("Secret Root"));
        Ok(())
    })
    .await;
}

#[test]
fn tree_sources_are_checked() {
    let broken = [
        categories(1).order("name", Direction::Asc),
        brands(1).label_path(" / "),
        brands(1).ancestors(Context::Disabled),
        brands(1).exclude_subtree([1]),
        ModelOptions::unscoped("brands").tree(set()),
        categories(1).exclude_subtree(["1"]),
        ModelOptions::unscoped("categories").tree(NestedSet::new("categories", "c.lft", "rgt")),
        categories(1).label("brands.name"),
    ];
    for source in &broken {
        assert!(source.problem().is_some());
    }
    let mut field =
        Field::async_select("category_id", "categories").search(SearchSpec::fields(["name"]));
    field.tree = Some(true);
    assert_field_source(&field, &categories(1));
    let panics = |run: Box<dyn FnOnce()>| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).is_err()
    };
    let flat =
        Field::async_select("category_id", "categories").search(SearchSpec::fields(["name"]));
    assert!(panics(Box::new(move || assert_field_source(
        &flat,
        &categories(1)
    ))));
    assert!(panics(Box::new(move || assert_field_source(
        &field,
        &brands(1).search(["name"])
    ))));
    let filter = xitekit_core::Filter::async_select("category", "categories");
    assert!(panics(Box::new(move || assert_filter_source(
        &filter,
        &categories(1)
    ))));
}

/// One shared tree for two teams, with string codes unique only per team: foreign rows sit
/// inside team 1's tree and share codes with team 1's rows.
async fn seed_shared_tree() -> laravel::Result<()> {
    seed_tree().await?;
    db::query!(
        "
INSERT INTO categories (id, team_id, menu_id, name, lft, rgt, depth) VALUES
    (40, 1, 5, 'Root', 1, 10, 0),
    (41, 2, 5, 'Foreign Secret', 2, 9, 1),
    (42, 1, 5, 'Leaf', 3, 4, 2),
    (43, 2, 5, 'Foreign Twin', 5, 6, 2),
    (44, 1, 5, 'Other Leaf', 7, 8, 2);
ALTER TABLE categories ADD COLUMN code TEXT;
UPDATE categories SET code = CONCAT('c', id);
UPDATE categories SET code = 'c42' WHERE id = 41;
UPDATE categories SET code = 'c44' WHERE id = 43;
"
    )
    .unprepared()
    .await?;
    Ok(())
}

fn shared(team: i64) -> ModelOptions {
    ModelOptions::scoped(move || {
        db::table("categories").filter(col("team_id").eq(team) & col("menu_id").eq(5))
    })
    .value("code", ValueType::Str)
    .label("name")
    .search(["name"])
    .tree(set())
}

const FOREIGN: &[&str] = &["Foreign Secret", "Foreign Twin"];

#[track_caller]
fn assert_clean(page: &OptionsResponse) {
    let text = serde_json::to_string(page).unwrap();
    for marker in FOREIGN {
        assert!(!text.contains(marker), "{marker} leaked: {text}");
    }
}

#[laravel::test]
async fn foreign_rows_inside_the_tree_are_never_sent_counted_or_named() {
    run(async || {
        seed_shared_tree().await?;
        xitekit_laravel_rust::testing::assert_tree_source(&shared(1)).await;
        let source = shared(1).label_path(" / ");
        let all = page(&source, "").await;
        assert_clean(&all);
        let got: Vec<(Value, u32, Option<String>)> = all
            .items
            .iter()
            .map(|option| {
                (
                    option.value.clone(),
                    option.depth.unwrap(),
                    option.description.clone(),
                )
            })
            .collect();
        // The foreign middle row is a hole: Leaf's in-scope parent is Root.
        assert_eq!(
            got,
            [
                (json!("c40"), 0, None),
                (json!("c42"), 1, Some("Root".into())),
                (json!("c44"), 1, Some("Root".into())),
            ]
        );
        // A foreign row's name matches nothing, even under an in-scope ancestor.
        for query in ["search=foreign", "search=twin", "search=secret"] {
            let found = page(&source, query).await;
            assert!(found.items.is_empty(), "{query}");
        }
        // Labels: the path skips the foreign twin ancestor.
        let labels = source.labels_of(&[json!("c42")]).await?;
        assert_eq!(labels[0].description.as_deref(), Some("Root"));
        // Every option shape stays clean: context rows, stored depth, subtree exclusion
        // anchored on a code the foreign row shares, replayed cursors.
        for variant in [
            source.clone().ancestors(Context::Disabled),
            shared(1).depth_column("depth"),
            source.clone().exclude_subtree(["c42"]),
        ] {
            for query in ["", "search=leaf", "limit=1&cursor=1", "limit=1&cursor=2"] {
                assert_clean(&page(&variant, query).await);
            }
        }
        // `exclude_subtree(c42)` drops only team 1's Leaf, not what sits under the foreign
        // row that shares its code.
        assert_eq!(
            values(&page(&shared(1).exclude_subtree(["c42"]), "").await),
            [json!("c40"), json!("c44")]
        );
        // Team 2 sees its own rows, with team 1's rows as holes.
        let theirs = page(&shared(2).label_path(" / "), "").await;
        assert_eq!(values(&theirs), [json!("c42"), json!("c44")]);
        assert_eq!(theirs.items[1].depth, Some(1));
        assert_eq!(
            theirs.items[1].description.as_deref(),
            Some("Foreign Secret")
        );
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn the_tree_helper_accepts_a_sound_tree() {
    run(async || {
        seed_tree().await?;
        xitekit_laravel_rust::testing::assert_tree_source(&categories(1)).await;
        Ok(())
    })
    .await;
}

#[laravel::test]
#[should_panic(expected = "is NULL in a scoped row")]
async fn the_tree_helper_refuses_a_null_tree_scope_column() {
    run(async || {
        seed_tree().await?;
        db::query!("ALTER TABLE categories ADD COLUMN grp INTEGER")
            .statement()
            .await?;
        let source = ModelOptions::scoped(|| db::table("categories").filter(col("team_id").eq(1)))
            .label("name")
            .tree(NestedSet::new("categories", "lft", "rgt").scope(["grp"]));
        xitekit_laravel_rust::testing::assert_tree_source(&source).await;
        Ok(())
    })
    .await;
}

#[laravel::test]
#[should_panic(expected = "is not unique")]
async fn the_tree_helper_refuses_a_key_that_is_not_unique() {
    run(async || {
        seed_tree().await?;
        let source = ModelOptions::scoped(|| db::table("categories").filter(col("team_id").eq(1)))
            .label("name")
            .tree(set().key("menu_id", ValueType::Int));
        xitekit_laravel_rust::testing::assert_tree_source(&source).await;
        Ok(())
    })
    .await;
}

#[laravel::test]
#[should_panic(expected = "the first page fails")]
async fn the_tree_helper_refuses_an_aliased_base() {
    run(async || {
        seed_tree().await?;
        let source =
            ModelOptions::scoped(|| db::table("categories as c").filter(col("c.team_id").eq(1)))
                .label("name")
                .tree(set())
                // A required dependency answers empty items before any query: the helper still runs
                // the tree queries on the base.
                .depends_on("kind", |query, _| Some(query));
        xitekit_laravel_rust::testing::assert_tree_source(&source).await;
        Ok(())
    })
    .await;
}

#[test]
fn the_sql_condition_refuses_what_it_does_not_implement() {
    use xitekit_laravel_rust::search::{sql_condition, sql_problem};
    let never = |_: &str| false;
    let engine = SearchSpec::fields(["name"]).engine();
    assert_eq!(sql_problem(&engine), Some("the `engine` driver"));
    assert!(sql_condition(&engine, "brake", never).is_err());
    let folded = SearchSpec::fields(["name"]).fold_accents(true);
    assert_eq!(sql_problem(&folded), Some("`foldAccents`"));
    assert!(sql_condition(&folded, "cafe", never).is_err());
    for bad in ["lower(name)", "Name", "a.b.c", "name; drop"] {
        assert!(
            sql_condition(&SearchSpec::fields([bad]), "brake", never).is_err(),
            "{bad}"
        );
    }
    assert!(sql_condition(&SearchSpec::fields(["brands.name", "code"]), "brake", never).is_ok());
}

/// D152: engine candidates are re-checked by the scoped query and labelled from the rows; no
/// or a blank term is the SQL list.
#[laravel::test]
async fn engine_hits_stay_in_scope_and_label_from_rows() {
    run(async || {
        // 50 is another team's, 7 deleted, 99 unknown.
        let source = brands(1).engine_hits([1, 50, 7, 99]);
        assert_eq!(source.problem(), None);
        assert_eq!(labels(&page(&source, "search=anything").await), ["Acme"]);
        assert_eq!(
            page(&source, "search=").await.items.len(),
            page(&brands(1), "").await.items.len()
        );
        assert_eq!(
            page(&source, "").await.items.len(),
            page(&brands(1), "").await.items.len()
        );
        // The SearchSpec's gates do not widen a term to the whole list.
        let disabled = brands(1)
            .search_spec(&xitekit_core::SearchSpec::fields(["name"]).disabled())
            .engine_hits([2]);
        assert_eq!(labels(&page(&disabled, "search=zz").await), ["Acme Pro"]);
        let short = brands(1).min_search(3).engine_hits([1]);
        assert!(page(&short, "search=ab").await.items.is_empty());
        let excluded = brands(1).engine_hits([1]).exclude([1]);
        assert!(page(&excluded, "search=acme").await.items.is_empty());
        assert!(brands(1).engine_hits(["1"]).problem().is_some());
        assert!(
            brands(1)
                .engine_hits(vec![1; MAX_ENGINE_HITS + 1])
                .problem()
                .is_some()
        );
        Ok(())
    })
    .await;
}

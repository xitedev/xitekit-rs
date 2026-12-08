//! `ScopedUnique`: a `unique` rule counts only rows inside the actor's scope (security §3,
//! D102). SEC-5 compensating control for the D102 rule-scope row of `docs/security.md` §9,
//! until the case DSL can declare uniqueness rules.

use laravel::Application;
use laravel::db::{self, col};
use serde_json::json;
use tempfile::TempDir;
use xitekit_core::Key;
use xitekit_laravel_rust::ScopedUnique;
use xitekit_laravel_rust::testing::TestDatabase;

async fn app(directory: &TempDir) -> Application {
    let app = TestDatabase::create(directory.path())
        .await
        .configure(
            Application::configure()
                .for_testing(directory.path())
                .with_envs([("APP_DEBUG", "false")]),
        )
        .create();
    app.scope(async || {
        db::query!(
            "
CREATE TABLE items (
    id INTEGER PRIMARY KEY,
    team_id INTEGER NOT NULL,
    code TEXT,
    number INTEGER,
    deleted_at TEXT
);
INSERT INTO items (id, team_id, code, number, deleted_at) VALUES
    (1, 1, 'AC-1', 10, NULL),
    (2, 1, 'AC-2', 20, NULL),
    (3, 2, 'BX-9', 90, NULL),
    (4, 1, 'GONE', 40, '2026-01-01');
"
        )
        .unprepared()
        .await
        .expect("seed");
    })
    .await;
    app
}

fn team(team: i64, column: &str) -> ScopedUnique {
    ScopedUnique::scoped(
        move || {
            db::table("items")
                .filter(col("team_id").eq(team))
                .filter(col("deleted_at").is_null())
        },
        column,
    )
}

#[laravel::test]
async fn a_value_is_taken_only_inside_the_scope() {
    let directory = TempDir::new().unwrap();
    let app = app(&directory).await;
    app.scope(async || {
        let codes = team(1, "code");
        assert!(codes.taken(&json!("AC-1"), None).await.unwrap());
        // Another team's value and a soft-deleted row are outside the scope: free.
        assert!(!codes.taken(&json!("BX-9"), None).await.unwrap());
        assert!(!codes.taken(&json!("GONE"), None).await.unwrap());
        assert!(team(2, "code").taken(&json!("BX-9"), None).await.unwrap());
        assert!(!team(2, "code").taken(&json!("AC-1"), None).await.unwrap());
        // Integers compare as integers.
        assert!(team(1, "number").taken(&json!(20), None).await.unwrap());
        assert!(!team(1, "number").taken(&json!(90), None).await.unwrap());
    })
    .await;
}

#[laravel::test]
async fn the_edited_record_keeps_its_own_value() {
    let directory = TempDir::new().unwrap();
    let app = app(&directory).await;
    app.scope(async || {
        let codes = team(1, "code");
        let one = Key::from(1_i64);
        assert!(!codes.taken(&json!("AC-1"), Some(&one)).await.unwrap());
        assert!(codes.taken(&json!("AC-2"), Some(&one)).await.unwrap());
    })
    .await;
}

#[laravel::test]
async fn a_value_taken_outside_the_scope_answers_like_a_free_one() {
    let directory = TempDir::new().unwrap();
    let app = app(&directory).await;
    app.scope(async || {
        let codes = team(1, "code");
        assert_eq!(
            codes
                .error("code", "Code", &json!("BX-9"), None)
                .await
                .unwrap(),
            codes
                .error("code", "Code", &json!("NEW-1"), None)
                .await
                .unwrap(),
        );
        let taken = codes
            .error("code", "Code", &json!("AC-2"), None)
            .await
            .unwrap()
            .expect("a taken value");
        assert_eq!(
            serde_json::to_value(&taken).unwrap()["errors"]["code"],
            json!(["Code has already been taken."])
        );
        // Blank, null and other kinds are left to other rules.
        for value in [json!(null), json!(" "), json!(1.5), json!(["AC-1"])] {
            assert!(!codes.taken(&value, None).await.unwrap(), "{value}");
        }
    })
    .await;
}

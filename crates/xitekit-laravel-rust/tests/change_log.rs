//! D249 write side (`spatie::activitylog`) on SQLite: the raw `activity_log` row of a
//! `ChangeLogged` model, the origin and the transaction.

use laravel::model::{create, model, update};
use laravel::testing::MakesConsoleRequests;
use laravel::{Application, db};
use serde_json::{Map, Value, json};
use spatie_activitylog::{Activity, observe, service_provider};
use tempfile::TempDir;
use xitekit_laravel_rust::change_log::{Origin, with_origin};
use xitekit_laravel_rust::spatie::activitylog::ChangeLogged;

/// A record with a secret by name, a declared secret, a JSON column and a scope column.
#[model(morph = "item")]
pub struct Item {
    /// Primary key.
    pub id: i64,
    /// Name.
    pub name: String,
    /// A secret by name.
    pub api_token: String,
    /// A declared secret.
    pub vault: String,
    /// Settings, logged as canonical JSON.
    pub settings: Value,
    /// Undeclared JSON, never logged.
    pub extra: Value,
    /// The scope column.
    pub team_id: i64,
}

impl ChangeLogged for Item {
    const SECRET: &'static [&'static str] = &["vault"];
    const JSON: &'static [&'static str] = &["settings"];

    fn change_log_scope(&self) -> Map<String, Value> {
        Map::from_iter([("team_id".into(), self.team_id.into())])
    }
}
xitekit_laravel_rust::change_logged!(Item);

async fn run(body: impl AsyncFnOnce() -> laravel::Result<()>) {
    let directory = TempDir::new().unwrap();
    let url = format!(
        "sqlite://{}?mode=rwc",
        directory.path().join("app.sqlite").display()
    );
    let app = Application::configure()
        .for_testing(directory.path())
        .with_env("DB_CONNECTION", "sqlite")
        .with_env("DATABASE_URL", url)
        .with_providers(|providers| {
            providers.add(service_provider());
        })
        .with_events(|events, _| {
            observe::<Item>(events);
        })
        .create();
    app.command("migrate --no-interaction")
        .await
        .assert_successful();
    app.scope(async || -> laravel::Result<()> {
        db::default_connection()?
            .schema()
            .create("items", |table| {
                table.id();
                table.string("name");
                table.string("api_token");
                table.string("vault");
                table.json("settings");
                table.json("extra");
                table.integer("team_id");
            })
            .await?;
        body().await
    })
    .await
    .unwrap();
}

async fn rows() -> laravel::Result<Vec<Value>> {
    let mut out = Vec::new();
    for activity in Activity::query().order_by(Activity::id).get().await? {
        out.push(json!({
            "subject_type": activity.subject_type,
            "event": activity.event,
            "attribute_changes": activity.attribute_changes,
            "properties": activity.properties,
        }));
    }
    Ok(out)
}

#[laravel::test]
async fn a_create_stores_no_secret_and_names_the_ones_set() {
    run(async || {
        with_origin(Origin::Ui, async {
            create!(Item {
                name: "Alpha",
                api_token: "tok-created-secret",
                vault: "vault-created-secret",
                settings: json!({"b": 2, "password": "pw-secret", "a": 1}),
                extra: json!({"x": 1}),
                team_id: 10
            })
            .await
        })
        .await?;
        let rows = rows().await?;
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        let text = row.to_string();
        assert!(!text.contains("-secret"), "{text}");
        assert!(!text.contains("extra"), "{text}");
        assert_eq!(row["subject_type"], "item");
        assert_eq!(row["event"], "created");
        assert_eq!(row["attribute_changes"]["attributes"]["name"], "Alpha");
        assert_eq!(
            row["attribute_changes"]["attributes"]["settings"],
            r#"{"a":1,"b":2}"#
        );
        assert_eq!(
            row["properties"]["xitekit"],
            json!({"v": 1, "origin": "ui", "secretChanged": ["api_token", "vault"], "scope": {"team_id": 10}})
        );
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn an_update_keeps_only_changes_and_the_origin_is_the_servers() {
    run(async || {
        let mut item = create!(Item {
            name: "Alpha",
            api_token: "tok-one-secret",
            vault: "v",
            settings: json!({}),
            extra: json!({}),
            team_id: 10
        })
        .await?;
        with_origin(Origin::Mcp, async {
            update!(item {
                name: "Beta",
                api_token: "tok-two-secret"
            })
            .await
        })
        .await?;
        let rows = rows().await?;
        assert_eq!(rows.len(), 2);
        let created = &rows[0];
        assert_eq!(created["properties"]["xitekit"]["origin"], "system");
        let updated = &rows[1];
        assert!(!updated.to_string().contains("-secret"), "{updated}");
        assert_eq!(
            updated["attribute_changes"],
            json!({"old": {"name": "Alpha"}, "attributes": {"name": "Beta"}})
        );
        assert_eq!(updated["properties"]["xitekit"]["origin"], "mcp");
        assert_eq!(
            updated["properties"]["xitekit"]["secretChanged"],
            json!(["api_token"])
        );
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn a_rolled_back_write_leaves_no_entry() {
    run(async || {
        let result: laravel::Result<()> = db::transaction(async |_| {
            create!(Item {
                name: "Gone",
                api_token: "t",
                vault: "v",
                settings: json!({}),
                extra: json!({}),
                team_id: 10
            })
            .await?;
            Err(laravel::Error::msg("rollback"))
        })
        .await;
        assert!(result.is_err());
        assert!(rows().await?.is_empty());
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn a_delete_lists_the_secrets_it_held() {
    run(async || {
        let item = create!(Item {
            name: "Alpha",
            api_token: "tok-delete-secret",
            vault: "",
            settings: json!({}),
            extra: json!({}),
            team_id: 20
        })
        .await?;
        item.delete().await?;
        let rows = rows().await?;
        let deleted = &rows[1];
        assert_eq!(deleted["event"], "deleted");
        assert!(!deleted.to_string().contains("-secret"), "{deleted}");
        assert_eq!(deleted["attribute_changes"]["old"]["name"], "Alpha");
        // `vault` was empty, not null: it is listed too.
        assert_eq!(
            deleted["properties"]["xitekit"]["secretChanged"],
            json!(["api_token", "vault"])
        );
        assert_eq!(
            deleted["properties"]["xitekit"]["scope"],
            json!({"team_id": 20})
        );
        Ok(())
    })
    .await;
}

/// The reader over the writer's own rows: an actor of team 10 with the change log ability.
struct Admin {
    team_id: i64,
    unmask: bool,
}

fn reader() -> xitekit_laravel_rust::change_log::ChangeLog<Admin> {
    use xitekit_laravel_rust::change_log::{ChangeLog, ChangeLogField, ChangeLogSubject, Reach};
    ChangeLog::new(|_: &Admin| true).subject(
        ChangeLogSubject::new("item", "Item", "items", |_: &Admin| true)
            .reach(|admin: &Admin| Reach::team("team_id", admin.team_id))
            .snapshot(["team_id"])
            .field(ChangeLogField::new("name", "Name").sensitive(|admin: &Admin| admin.unmask))
            .field(ChangeLogField::new("api_token", "API token")),
    )
}

#[laravel::test]
async fn the_history_reads_the_writers_rows_for_the_actor_now() {
    run(async || {
        let mut item = create!(Item {
            name: "Alpha",
            api_token: "tok-history-secret",
            vault: "",
            settings: json!({}),
            extra: json!({}),
            team_id: 10
        })
        .await?;
        update!(item { name: "Beta" }).await?;
        let log = reader();
        let key = item.id.to_string();
        let unmasked = Admin {
            team_id: 10,
            unmask: true,
        };
        let mut load = log.history(&unmasked, "item", &key, "en").expect("history");
        let entries = load(None, 10).await?;
        assert_eq!(entries.len(), 2);
        let text =
            serde_json::to_string(&entries.iter().map(|(_, e)| e).collect::<Vec<_>>()).unwrap();
        assert!(text.contains("Updated: Name"), "{text}");
        assert!(text.contains("Created: Name, API token"), "{text}");
        assert!(!text.contains("-secret"), "{text}");
        // Older than the newest: only the create.
        let older = load(Some(entries[0].0.clone()), 10).await?;
        assert_eq!(older.len(), 1);
        // Another team sees nothing of a record outside its reach.
        let other = Admin {
            team_id: 20,
            unmask: true,
        };
        let mut load = log.history(&other, "item", &key, "en").expect("history");
        assert!(load(None, 10).await?.is_empty());
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn a_hidden_entry_is_the_same_bare_404_as_an_unknown_one() {
    run(async || {
        let item = create!(Item {
            name: "Alpha",
            api_token: "t",
            vault: "",
            settings: json!({}),
            extra: json!({}),
            team_id: 10
        })
        .await?;
        let log = reader();
        let other = Admin {
            team_id: 20,
            unmask: false,
        };
        let hidden = log.show(&other, "1", "en").await?;
        let unknown = log.show(&other, "999", "en").await?;
        let malformed = log.show(&other, "01", "en").await?;
        for response in [&hidden, &unknown, &malformed] {
            assert_eq!(response.status(), 404);
            assert_eq!(response.headers()["cache-control"], "no-store");
        }
        // The record's own team reads it (the page itself renders through the Inertia
        // middleware, which `access/change-log` runs; here only "not the 404" is checked).
        let own = Admin {
            team_id: 10,
            unmask: false,
        };
        assert_ne!(log.show(&own, "1", "en").await?.status(), 404);
        // Gone: the stored snapshot keeps the entry visible to the same team only.
        item.delete().await?;
        assert_ne!(log.show(&own, "2", "en").await?.status(), 404);
        assert_eq!(log.show(&other, "2", "en").await?.status(), 404);
        Ok(())
    })
    .await;
}

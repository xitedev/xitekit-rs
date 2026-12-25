//! D249 write side (`spatie::activitylog`) on SQLite: the raw `activity_log` row of a
//! `ChangeLogged` model, the origin and the transaction.

use laravel::http::Request;
use laravel::inertia::{self, Props};
use laravel::model::{create, model, update};
use laravel::routing::Params;
use laravel::testing::{MakesConsoleRequests, MakesHttpRequests};
use laravel::{Application, db};
use serde_json::{Map, Value, json};
use spatie_activitylog::{Activity, ActivityLog, observe, service_provider};
use tempfile::TempDir;
use xitekit_core::SharedProps;
use xitekit_laravel_rust::change_log::{
    ChangeLog, ChangeLogField, ChangeLogSubject, Origin, Reach, with_origin,
};
use xitekit_laravel_rust::spatie::activitylog::{ChangeLogged, record};
use xitekit_laravel_rust::testing::inertia_visit;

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
    const LOG: Option<&'static str> = Some("items");

    fn change_log_scope(&self) -> Map<String, Value> {
        Map::from_iter([("team_id".into(), self.team_id.into())])
    }
}
xitekit_laravel_rust::change_logged!(Item);

async fn create_items() -> laravel::Result<()> {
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
        .await
}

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
            observe::<LooseItem>(events);
        })
        .create();
    app.command("migrate --no-interaction")
        .await
        .assert_successful();
    app.scope(async || -> laravel::Result<()> {
        create_items().await?;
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

fn reader() -> ChangeLog<Admin> {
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

/// A log over the writer's rows with its own limits, by the path it is served at.
fn divided(kind: &str) -> ChangeLog<Admin> {
    let log = reader()
        .url(format!("/{kind}"))
        .event("published", "Put on sale")
        .event("updated", "never used");
    match kind {
        "items" => log.log("items", "Items"),
        "both" => log.log("items", "Items").log("imports", "Imports"),
        "tenant" => log.reach(|admin: &Admin| Reach::team("tenant_id", admin.team_id)),
        "nobody" => log.reach(|_: &Admin| Reach::none()),
        "open" => log
            .unregistered(|_: &Admin| true)
            .reach(|admin: &Admin| Reach::team("tenant_id", admin.team_id)),
        _ => log,
    }
}

fn team(id: i64) -> Admin {
    Admin {
        team_id: id,
        unmask: true,
    }
}

/// The smallest shared props a page renders with.
struct Shares;

impl inertia::Middleware for Shares {
    async fn share(&self, _request: &Request) -> laravel::Result<Props> {
        Ok(xitekit_laravel_rust::share(&SharedProps::guest("en")))
    }
}

/// The blocks of the entry page `path`.
async fn entry(app: &Application, path: &str) -> Vec<Value> {
    let response = inertia_visit(app.get(path), "").await;
    response.assert_ok();
    response.json()["props"]["schema"]["blocks"]
        .as_array()
        .expect("blocks")
        .clone()
}

/// The application of the reading tests: `GET /{kind}` and `GET /{kind}/{id}` for team 10.
async fn reading(
    body: impl AsyncFnOnce(&Application) -> laravel::Result<()>,
    seed: impl AsyncFnOnce() -> laravel::Result<()>,
) {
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
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(inertia::middleware(Shares));
            });
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get(
                    "/{kind}",
                    async |Params(kind): Params<String>, request: Request| {
                        divided(&kind).index(&request, &team(10), "en").await
                    },
                );
                route.get(
                    "/{kind}/{id}",
                    async |Params((kind, id)): Params<(String, String)>| {
                        divided(&kind).show(&team(10), &id, "en").await
                    },
                );
            });
        })
        .create();
    app.command("migrate --no-interaction")
        .await
        .assert_successful();
    app.scope(async || -> laravel::Result<()> {
        create_items().await?;
        db::query!("ALTER TABLE activity_log ADD COLUMN tenant_id INTEGER")
            .unprepared()
            .await?;
        seed().await
    })
    .await
    .unwrap();
    body(&app).await.unwrap();
}

/// The rows of `GET path` as a data call: `(key, event value, event text, fields)`.
async fn list(app: &Application, path: &str) -> Vec<(i64, String, String, Value)> {
    let response = app
        .get(path)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .await;
    response.assert_ok();
    let answer = response.json();
    let rows = answer["rows"].as_array().expect("rows").clone();
    assert_eq!(answer["meta"]["total"], rows.len(), "{answer}");
    rows.iter()
        .map(|row| {
            let event = &row["cells"]["event"];
            (
                row["key"].as_i64().unwrap(),
                event["v"].as_str().unwrap().to_owned(),
                event["text"].as_str().unwrap().to_owned(),
                row["cells"]["fields"]["v"].clone(),
            )
        })
        .collect()
}

fn keys(rows: &[(i64, String, String, Value)]) -> Vec<i64> {
    rows.iter().map(|row| row.0).collect()
}

async fn alpha() -> laravel::Result<Item> {
    create!(Item {
        name: "Alpha",
        api_token: "t",
        vault: "",
        settings: json!({}),
        extra: json!({}),
        team_id: 10
    })
    .await
}

async fn set(id: i64, column: &str, value: impl db::IntoExpr) -> laravel::Result<()> {
    db::table("activity_log")
        .filter(db::col("id").eq(id))
        .update(db::Values::new().set(column, value))
        .await?;
    Ok(())
}

fn map(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

/// Write the application's own `event` of the item with `record`.
async fn note(item: &Item, event: &str, old: Value, new: Value) -> laravel::Result<()> {
    let log = laravel::resolve::<ActivityLog>().await?;
    record::<Item>(
        &log,
        item.id,
        event,
        map(old),
        map(new),
        item.change_log_scope(),
    )
    .await?;
    Ok(())
}

#[laravel::test]
async fn a_model_writes_to_its_own_log() {
    run(async || {
        let item = alpha().await?;
        note(&item, "published", json!({}), json!({})).await?;
        let names: Vec<Option<String>> = Activity::query()
            .order_by(Activity::id)
            .get()
            .await?
            .into_iter()
            .map(|activity| activity.log_name)
            .collect();
        assert_eq!(names, [Some("items".to_owned()), Some("items".to_owned())]);
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn a_log_reads_only_the_named_logs() {
    reading(
        async |app| {
            // 1 `items`, 2 `imports`, 3 another log, 4 no log at all.
            assert_eq!(keys(&list(app, "/all").await), [4, 3, 2, 1]);
            assert_eq!(keys(&list(app, "/items").await), [1]);
            assert_eq!(keys(&list(app, "/both").await), [2, 1]);
            assert_eq!(keys(&list(app, "/both?filter[log]=imports").await), [2]);
            // A log outside the declared ones is refused, not read.
            app.get("/both?filter[log]=other")
                .header("Accept", "application/json")
                .header("X-Xitekit", "1")
                .await
                .assert_status(422);
            // The entry page: another log's entry is the 404 of an unknown one.
            for id in [2, 3, 4, 999] {
                app.get(format!("/items/{id}")).await.assert_status(404);
            }
            app.scope(async || {
                let (log, actor) = (divided("items"), team(10));
                let mut load = log.history(&actor, "item", "1", "en").expect("history");
                assert_eq!(load(None, 10).await?.len(), 1);
                Ok(())
            })
            .await
        },
        async || {
            let item = alpha().await?;
            for _ in 0..3 {
                note(&item, "published", json!({}), json!({})).await?;
            }
            set(2, "log_name", "imports").await?;
            set(3, "log_name", "other").await?;
            set(4, "log_name", None::<String>).await
        },
    )
    .await;
}

#[laravel::test]
async fn an_own_event_shows_its_title_and_never_a_hidden_change() {
    reading(
        async |app| {
            let rows = list(app, "/all").await;
            // 5 changes only `team_id`, which the registry does not declare: absent, as an
            // update would be.
            assert_eq!(
                rows,
                [
                    // 6 and 7 are notes: the empty sides an older writer stored, and a change
                    // the writer does not keep (undeclared JSON).
                    (7, "archived".into(), "archived".into(), json!([])),
                    (6, "archived".into(), "archived".into(), json!([])),
                    (4, "archived".into(), "archived".into(), json!([])),
                    (3, "published".into(), "Put on sale".into(), json!(["Name"])),
                    (2, "published".into(), "Put on sale".into(), json!([])),
                    (
                        1,
                        "created".into(),
                        "Created".into(),
                        json!(["Name", "API token"])
                    ),
                ]
            );
            app.get("/all/5").await.assert_status(404);
            assert_eq!(
                keys(&list(app, "/all?filter[event]=published").await),
                [3, 2]
            );
            // The entry page: a note has no `changes` block, a change is sent as an update.
            let note = entry(app, "/all/2").await;
            assert_eq!(note.len(), 1, "{note:?}");
            assert!(note[0].to_string().contains("Put on sale"), "{note:?}");
            let changed = entry(app, "/all/3").await;
            assert_eq!(changed[1]["event"], "updated", "{changed:?}");
            assert_eq!(changed[1]["items"][0]["new"], "Beta", "{changed:?}");
            app.get("/all?filter[event]=archived")
                .header("Accept", "application/json")
                .header("X-Xitekit", "1")
                .await
                .assert_status(422);
            app.scope(async || {
                let (log, actor) = (divided("all"), team(10));
                let mut load = log.history(&actor, "item", "1", "en").expect("history");
                let entries = load(None, 10).await?;
                let text = serde_json::to_string(
                    &entries.iter().map(|(_, entry)| entry).collect::<Vec<_>>(),
                )
                .unwrap();
                assert!(text.contains("Put on sale: Name"), "{text}");
                assert!(!text.contains("Updated"), "{text}");
                Ok(())
            })
            .await
        },
        async || {
            let item = alpha().await?;
            note(&item, "published", json!({}), json!({})).await?;
            note(
                &item,
                "published",
                json!({"name": "Alpha"}),
                json!({"name": "Beta"}),
            )
            .await?;
            note(&item, "archived", json!({}), json!({})).await?;
            note(
                &item,
                "published",
                json!({"team_id": 9}),
                json!({"team_id": 10}),
            )
            .await?;
            note(&item, "archived", json!({}), json!({})).await?;
            set(6, "attribute_changes", json!({"old": {}, "attributes": {}})).await?;
            note(&item, "archived", json!({}), json!({"extra": {"x": 1}})).await
        },
    )
    .await;
}

#[laravel::test]
async fn the_reach_of_the_entry_narrows_every_surface() {
    reading(
        async |app| {
            // 1 of tenant 10, 2 of tenant 20, 3 of no tenant; 4 (tenant 20) and 5 (tenant 10)
            // of an unregistered type.
            assert_eq!(keys(&list(app, "/all").await), [3, 2, 1]);
            assert_eq!(keys(&list(app, "/tenant").await), [1]);
            assert_eq!(keys(&list(app, "/open").await), [5, 1]);
            assert!(list(app, "/nobody").await.is_empty());
            app.scope(async || {
                let (log, actor) = (divided("tenant"), team(10));
                let mut load = log.history(&actor, "item", "1", "en").expect("history");
                assert_eq!(load(None, 10).await?.len(), 1);
                Ok::<_, laravel::Error>(())
            })
            .await?;
            for path in ["/tenant/2", "/tenant/3", "/open/4", "/nobody/1"] {
                app.get(path).await.assert_status(404);
            }
            Ok(())
        },
        async || {
            let item = alpha().await?;
            for _ in 0..3 {
                note(&item, "published", json!({}), json!({})).await?;
            }
            set(1, "tenant_id", 10_i64).await?;
            set(2, "tenant_id", 20_i64).await?;
            set(4, "tenant_id", 20_i64).await?;
            set(4, "subject_type", "elsewhere").await?;
            note(&item, "published", json!({}), json!({})).await?;
            set(5, "tenant_id", 10_i64).await?;
            set(5, "subject_type", "elsewhere").await
        },
    )
    .await;
}

/// The item under a log name outside D250's names.
#[model(morph = "loose_item")]
pub struct LooseItem {
    /// Primary key.
    pub id: i64,
    /// Name.
    pub name: String,
}

impl ChangeLogged for LooseItem {
    const LOG: Option<&'static str> = Some("Loose items");
}
xitekit_laravel_rust::change_logged!(LooseItem);

#[laravel::test]
async fn a_name_outside_the_own_event_pattern_is_refused_and_writes_nothing() {
    run(async || {
        let item = alpha().await?;
        let before = rows().await?.len();
        for event in ["Put on sale", "published\n", "Published", "", "1st"] {
            assert!(
                note(&item, event, json!({}), json!({})).await.is_err(),
                "{event:?}"
            );
        }
        let log = laravel::resolve::<ActivityLog>().await?;
        let loose = record::<LooseItem>(
            &log,
            item.id,
            "published",
            Map::new(),
            Map::new(),
            Map::new(),
        );
        assert!(loose.await.is_err());
        assert_eq!(rows().await?.len(), before);
        // The model hook refuses the log too, and the write fails with it.
        db::default_connection()?
            .schema()
            .create("loose_items", |table| {
                table.id();
                table.string("name");
            })
            .await?;
        let created: laravel::Result<()> = db::transaction(async |_| {
            create!(LooseItem { name: "Loose" }).await?;
            Ok(())
        })
        .await;
        assert!(created.is_err());
        assert_eq!(rows().await?.len(), before);
        assert!(LooseItem::query().get().await?.is_empty());
        Ok(())
    })
    .await;
}

#[test]
#[should_panic(expected = "the event name")]
fn a_reader_refuses_an_event_name_outside_the_pattern() {
    let _ = reader().event("Put on sale", "Put on sale");
}

#[test]
#[should_panic(expected = "the log name")]
fn a_reader_refuses_a_log_name_outside_the_pattern() {
    let _ = reader().log("Items", "Items");
}

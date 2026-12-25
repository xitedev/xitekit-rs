# Change log

The change log of records (D249): every create, update and delete of an opted-in model is
written to the spatie `activity_log` table in the same transaction, without secrets, with
where it came from; xitekit serves the list, the entry page and the history block of a record
page, and an actor sees only what the actor may see now.

Two Cargo features: `change-log` (reading: `xitekit_laravel_rust::change_log`) and
`spatie-activitylog` (writing through spatie-laravel-activitylog; it turns on `change-log`).
The table is the PHP package's v5 layout, so a PHP application's entries read here and the
other way round. The application enables a laravel-rust database driver.

## Writing: opt a model in

```rust,ignore
use xitekit_laravel_rust::spatie::activitylog::ChangeLogged;

#[laravel::model(morph = "item")]
struct Item { id: i64, name: String, price: String, team_id: i64, api_token: String }

impl ChangeLogged for Item {
    const SECRET: &'static [&'static str] = &["vault_code"]; // beyond secret names
    const JSON: &'static [&'static str] = &["settings"];     // non-scalar columns to keep
    fn change_log_scope(&self) -> serde_json::Map<String, serde_json::Value> {
        serde_json::Map::from_iter([("team_id".into(), self.team_id.into())])
    }
}
xitekit_laravel_rust::change_logged!(Item);

// With the other listeners: spatie_activitylog::observe::<Item>(events);
// And the package: spatie_activitylog::service_provider().
```

- The subject type is the model's morph name (`#[model(morph = "..")]`), never a type path.
- Only changed attributes are logged on update; `created_at`, `updated_at` and `IGNORE` never.
- A secret attribute (named in `SECRET`, or secret by name: `change_log_secret`, the spec's
  `changeLogSecret`, such as `api_token`, `password_hash`, `stripe_key`) is never stored, in
  any form; its name goes into `properties.xitekit.secretChanged` when it changed.
- An attribute whose value is not a JSON scalar is left out unless `JSON` names it; then it is
  stored as canonical JSON text with every secret-named member dropped.
- `properties.xitekit.origin` comes from the task's origin, never from the request: put
  `ChangeLogOrigin::ui()` on the page routes and `/_xk/` calls and `ChangeLogOrigin::api()` on
  the API routes; the MCP server (feature `mcp`) logs as `mcp`; wrap console commands in
  `with_origin(Origin::Console, ..)`; a queued job carries `current_origin()` from its
  dispatcher and runs under it (else `Origin::Queue`). Everything else is `system`.
- Writes that bypass the model (bulk updates, raw SQL) write nothing: log them with
  `spatie::activitylog::record::<Item>(..)` inside the same transaction.

## Reading: the registry and the routes

```rust,ignore
use xitekit_laravel_rust::change_log::{
    ChangeLog, ChangeLogCausers, ChangeLogField, ChangeLogSubject, Reach,
};

fn change_log() -> ChangeLog<Admin> {
    ChangeLog::new(|a: &Admin| a.can("changelog.view"))
        .unregistered(|a: &Admin| a.can("changelog.view_unregistered"))
        .causers(ChangeLogCausers::new("user", "users", "name")
            .reach(|a: &Admin| if a.can("users.view_any") { Reach::All } else { Reach::team("team_id", a.team_id) }))
        .subject(
            ChangeLogSubject::new("item", "Item", "items", |a: &Admin| a.can("items.view"))
                .reach(|a: &Admin| if a.can("items.view_any") { Reach::All } else { Reach::team("team_id", a.team_id) })
                .snapshot(["team_id"])
                .field(ChangeLogField::new("name", "Name"))
                .field(ChangeLogField::new("price", "Price").sensitive(|a: &Admin| a.can("items.price.unmask")))
                .field(ChangeLogField::new("internal_code", "Internal code").see(|a: &Admin| a.can("items.internal.view"))),
        )
}

// GET /change-log          -> change_log().index(&request, &admin, locale)
// GET /change-log/{id}     -> change_log().show(&admin, &id, locale)
```

`index` answers the list page on a visit and its rows on a plain-JSON data call; `show`
answers the entry page (a `fields` block and a `changes` block). Every rule of D249 item 7
runs in the SQL query, before paging and counting: an entry shows only when its type is
registered, the actor holds that subject's ability and the record is in the actor's reach now
(a record that is gone: the bypass, or a stored scope snapshot equal to the actor's values),
and an update whose only changes are fields the actor may not see is absent. Fields are
shown only when declared and seen; sensitive fields without unmask and secrets are masked
items. Causers show by name only within the causer reach. Without a `reach`, a subject reaches
no record and every causer is "someone": write `Reach::All` for the bypass. Every answer is
`Cache-Control: no-store`; refusals are bare (`403` without the log's ability, the same `404`
for a hidden and an unknown entry).

### Named logs, own events and a tenant column

One `activity_log` table can hold several logs. `const LOG: Option<&'static str> =
Some("orders");` in `ChangeLogged` sends a model's entries to the log `orders`.

```rust,ignore
ChangeLog::new(|a: &Admin| a.can("changelog.view"))
    .log("orders", "Orders")           // only these logs are read
    .log("payments", "Payments")       // two or more: the list has a `log` filter
    .event("published", "Put on sale") // the application's own event and its title
    .reach(|a: &Admin| Reach::team("tenant_id", a.tenant_id)) // a column of activity_log
```

- `log` limits the list, the entry page and the history. An entry of another log, or of none,
  is the same `404` as an unknown one. Without `log` every log is read.
- An own event is written with `spatie::activitylog::record::<Item>(&log, key, "published",
  old, new, scope)`; with `old` and `new` empty it is a note. An undeclared event shows its
  stored name, so keep data out of event names.
- Names of own events and logs are lower-case letters, digits and `_`, starting with a letter,
  at most 64 (D250, `xitekit_core::change_log_name`). `record` refuses another event name and a
  `LOG` of that kind, writing nothing; `ChangeLog::event` and `::log` panic on one.
- An own event that stores changes shows only to an actor who sees one of its fields, as an
  update does. A note has nothing to hide and shows to everyone who reaches the record.
- `reach` reads a column the application added to the table and fills on every write. It
  narrows entries of unregistered types too, and does not replace a subject's `reach`.

## History on a record page

```rust,ignore
if let Some(load) = change_log.history(&admin, "item", &key, locale) {
    let paging = xitekit_laravel_rust::activity_paging(&request, &admin_id, &key, "history", "/_xk/items/history")?;
    let block = paging
        .block(ActivityBlock::new("history").href(change_log.history_href("item", &key)), load)
        .await?;
    detail = detail.block(block);
}
```

`history` is `None` for an actor without the change log ability (leave the block out). Its
"load more" (`paging.answer(..)` with a fresh `history(..)` loader) re-runs every rule.

## Not covered

- `Encrypted<T>` columns are not detected: name them in `SECRET`.
- An update that changes only an undeclared non-scalar attribute writes an entry with no
  attributes (spatie decides before the hook runs); readers never show it.
- The subject cell's `href` and an export of the log are not built.

//! The change log of records (D249): the list page, its data call, the entry page and the
//! history of a record page, read from the spatie `activity_log` table (PHP v5 layout, shared
//! with the Rust port), for one actor with the access of the moment.
//!
//! The application registers what it shows ([`ChangeLog`]): per morph name the subject's read
//! ability, its row scope ([`Reach`]), its fields and optionally a stored scope snapshot; the
//! causer store; who reads the log and who reads unregistered entries. Every rule of D249
//! item 7 runs in the SQL query, before paging and counting, so the page size, `total` and the
//! last page say nothing about hidden entries. Every answer, refusals included, is
//! `Cache-Control: no-store`; a refusal is bare ([`crate::bare_refusal`]) and a hidden entry is
//! the same `404` as an unknown one.
//!
//! Writing entries is the job of the `spatie-activitylog` feature
//! ([`crate::spatie::activitylog`]): this module only reads, so a PHP application's entries
//! show here as well.
//!
//! ```no_run
//! use laravel::prelude::*;
//! use xitekit_laravel_rust::change_log::{ChangeLog, ChangeLogField, ChangeLogSubject, Reach};
//!
//! struct Admin { team_id: i64, abilities: Vec<String> }
//!
//! impl Admin {
//!     fn can(&self, ability: &str) -> bool { self.abilities.iter().any(|held| held == ability) }
//! }
//!
//! fn change_log() -> ChangeLog<Admin> {
//!     ChangeLog::new(|admin: &Admin| admin.can("changelog.view")).subject(
//!         ChangeLogSubject::new("item", "Item", "items", |admin: &Admin| admin.can("items.view"))
//!             .reach(|admin: &Admin| Reach::team("team_id", admin.team_id))
//!             .snapshot(["team_id"])
//!             .field(ChangeLogField::new("name", "Name"))
//!             .field(ChangeLogField::new("price", "Price").sensitive(|admin: &Admin| admin.can("items.price.unmask"))),
//!     )
//! }
//!
//! async fn index(request: Request) -> laravel::Result<Response> {
//!     let admin = Admin { team_id: 10, abilities: vec!["changelog.view".into()] };
//!     change_log().index(&request, &admin, "en").await
//! }
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use laravel::db::{self, Condition, col};
use laravel::http::{IntoResponse, Json, Request, Response, StatusCode};
use serde_json::{Map, Value as JsonValue};
use xitekit_core::{
    ActivityEntry, Cell, CellValue, ChangeEvent, ChangeItem, ChangesBlock, Column, Detail,
    DetailItem, FieldsBlock, Filter, FilterInput, FilterStrategy, Key, Page, Row, Scalar, Table,
    TableData, TableQuery, TextFormat, change_log_secret, change_log_text,
};

use crate::{bare_refusal, cache_control};

/// The default URL of the list (D249 item 8); entries are at `{url}/{id}`.
pub const DEFAULT_URL: &str = "/change-log";

/// The default page size of the list.
pub const DEFAULT_PER_PAGE: u32 = 25;

/// The spatie table.
pub const DEFAULT_TABLE: &str = "activity_log";

/// The origins of D249 item 5, in their order.
pub const ORIGINS: [&str; 6] = ["ui", "api", "mcp", "console", "queue", "system"];

/// One load of [`ChangeLog::history`]: up to `limit` entries with their keyset values.
pub type HistoryPage<'a> =
    std::pin::Pin<Box<dyn Future<Output = laravel::Result<Vec<(String, ActivityEntry)>>> + 'a>>;

type Check<A> = Arc<dyn Fn(&A) -> bool + Send + Sync>;
type ReachOf<A> = Arc<dyn Fn(&A) -> Reach + Send + Sync>;

/// The rows of a table an actor reaches: all of them (the scope bypass) or those whose columns
/// equal the given values.
#[derive(Debug, Clone, PartialEq)]
pub enum Reach {
    /// Every row: the actor holds the scope bypass.
    All,
    /// Rows whose every `column` equals its value; with no pair, no row (fail closed).
    Where(Vec<(String, JsonValue)>),
}

impl Reach {
    /// Rows whose `column` equals `value`: the usual one-column tenant scope.
    pub fn team(column: impl Into<String>, value: impl Into<JsonValue>) -> Self {
        Self::Where(vec![(column.into(), value.into())])
    }

    /// No row: the default of a subject or causer store without a declared reach.
    #[must_use]
    pub fn none() -> Self {
        Self::Where(Vec::new())
    }

    fn conditions(&self, table: &str) -> Condition {
        match self {
            Self::All => db::all(Vec::<Condition>::new()),
            Self::Where(pairs) if pairs.is_empty() => db::any(Vec::<Condition>::new()),
            Self::Where(pairs) => db::all(
                pairs
                    .iter()
                    .map(|(column, value)| col(format!("{table}.{column}")).eq(sql_value(value))),
            ),
        }
    }
}

/// Where a write came from (D249 item 5), set by the server only: never from a header, a
/// parameter or a body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Origin {
    /// The backend's page routes and `/_xk/` calls.
    Ui,
    /// Routes the application marks as its API.
    Api,
    /// The backend's MCP server (D241–D243).
    Mcp,
    /// A console command.
    Console,
    /// A queued job (one that carries no origin of its dispatcher).
    Queue,
    /// None of these.
    System,
}

impl Origin {
    /// The stored name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ui => "ui",
            Self::Api => "api",
            Self::Mcp => "mcp",
            Self::Console => "console",
            Self::Queue => "queue",
            Self::System => "system",
        }
    }

    /// The origin of a stored name; `None` for any other.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        [
            Self::Ui,
            Self::Api,
            Self::Mcp,
            Self::Console,
            Self::Queue,
            Self::System,
        ]
        .into_iter()
        .find(|origin| origin.as_str() == name)
    }
}

tokio::task_local! {
    static ORIGIN: Origin;
}

/// Run `future` with the writes it makes logged under `origin`; the innermost call wins.
/// A queued job carries its dispatcher's [`current_origin`] and runs under it.
pub async fn with_origin<F: Future>(origin: Origin, future: F) -> F::Output {
    ORIGIN.scope(origin, future).await
}

/// The origin of the running task: [`Origin::System`] outside [`with_origin`].
#[must_use]
pub fn current_origin() -> Origin {
    ORIGIN.try_with(|origin| *origin).unwrap_or(Origin::System)
}

/// The middleware that logs a route group's writes under one origin: `ChangeLogOrigin::ui()`
/// on the page routes and `/_xk/` calls, `ChangeLogOrigin::api()` on the application's API.
/// It reads nothing from the request.
#[derive(Debug, Clone, Copy)]
pub struct ChangeLogOrigin(Origin);

impl ChangeLogOrigin {
    /// Writes of these routes are `ui`.
    #[must_use]
    pub fn ui() -> Self {
        Self(Origin::Ui)
    }

    /// Writes of these routes are `api`.
    #[must_use]
    pub fn api() -> Self {
        Self(Origin::Api)
    }
}

impl laravel::http::Middleware for ChangeLogOrigin {
    async fn handle(
        &self,
        request: Request,
        next: laravel::http::Next,
    ) -> laravel::Result<Response> {
        Ok(with_origin(self.0, next.run(request)).await)
    }
}

/// A scalar JSON value as a bound SQL value.
fn sql_value(value: &JsonValue) -> db::Value<'static> {
    match value {
        JsonValue::Null => text_value(None),
        JsonValue::Bool(flag) => {
            let value: db::Value<'static> = (*flag).into();
            value
        }
        JsonValue::Number(number) => match number.as_i64() {
            Some(number) => int_value(number),
            None => text_value(Some(number.to_string())),
        },
        JsonValue::String(text) => text_value(Some(text.clone())),
        other => text_value(Some(other.to_string())),
    }
}

fn int_value(number: i64) -> db::Value<'static> {
    number.into()
}

fn text_value(text: Option<String>) -> db::Value<'static> {
    text.into()
}

/// D249 item 7.3: values compare as their text, so `10` and `"10"` agree.
fn same(a: &JsonValue, b: &JsonValue) -> bool {
    fn text(value: &JsonValue) -> Option<String> {
        match value {
            JsonValue::Null => None,
            JsonValue::String(text) => Some(text.clone()),
            other => Some(other.to_string()),
        }
    }
    text(a).is_some() && text(a) == text(b)
}

/// One declared field of a subject (D249 item 6).
#[must_use]
pub struct ChangeLogField<A> {
    name: String,
    label: String,
    see: Option<Check<A>>,
    unmask: Option<Option<Check<A>>>,
    secret: bool,
}

impl<A> ChangeLogField<A> {
    /// Field `name` (the stored attribute name) labelled `label`, shown to every actor who
    /// reads the subject.
    pub fn new(name: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            label: label.into(),
            see: None,
            unmask: None,
            secret: false,
        }
    }

    /// Shown only to actors `see` lets through.
    pub fn see(mut self, see: impl Fn(&A) -> bool + Send + Sync + 'static) -> Self {
        self.see = Some(Arc::new(see));
        self
    }

    /// A sensitive field: masked unless `unmask` lets the actor through.
    pub fn sensitive(mut self, unmask: impl Fn(&A) -> bool + Send + Sync + 'static) -> Self {
        self.unmask = Some(Some(Arc::new(unmask)));
        self
    }

    /// A sensitive field nobody unmasks.
    pub fn always_masked(mut self) -> Self {
        self.unmask = Some(None);
        self
    }

    /// A secret field: always masked (its value is never stored by a xitekit writer).
    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    fn seen_by(&self, actor: &A) -> bool {
        self.see.as_ref().is_none_or(|see| see(actor))
    }

    fn masked_for(&self, actor: &A, secret_changed: &BTreeSet<String>) -> bool {
        self.secret
            || change_log_secret(&self.name)
            || secret_changed.contains(&self.name)
            || match &self.unmask {
                None => false,
                Some(None) => true,
                Some(Some(unmask)) => !unmask(actor),
            }
    }
}

/// One registered subject: a morph name the log shows (D249 item 6).
#[must_use]
pub struct ChangeLogSubject<A> {
    kind: String,
    title: String,
    table: String,
    key: String,
    ability: Check<A>,
    reach: Option<ReachOf<A>>,
    snapshot: Vec<String>,
    trashed: Option<String>,
    fields: Vec<ChangeLogField<A>>,
}

impl<A> ChangeLogSubject<A> {
    /// Entries of morph name `kind`, titled `title` (`"<title> #<id>"`), whose records live in
    /// `table` (key column `id`), for actors `ability` lets through. Without
    /// [`reach`](Self::reach) no record is in reach (write `Reach::All` for the bypass).
    pub fn new(
        kind: impl Into<String>,
        title: impl Into<String>,
        table: impl Into<String>,
        ability: impl Fn(&A) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            kind: kind.into(),
            title: title.into(),
            table: table.into(),
            key: "id".into(),
            ability: Arc::new(ability),
            reach: None,
            snapshot: Vec::new(),
            trashed: None,
            fields: Vec::new(),
        }
    }

    /// The key column, `id` by default.
    pub fn key(mut self, column: impl Into<String>) -> Self {
        self.key = column.into();
        self
    }

    /// The actor's row scope of the subject's table: the same scope as its own list. Without it
    /// no record is in reach.
    pub fn reach(mut self, reach: impl Fn(&A) -> Reach + Send + Sync + 'static) -> Self {
        self.reach = Some(Arc::new(reach));
        self
    }

    /// The scope columns written into `properties.xitekit.scope` (D249 item 7.3): an entry of
    /// a record that is gone is shown when each of them equals the value the scope compares
    /// it with for the actor.
    pub fn snapshot(mut self, columns: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.snapshot = columns.into_iter().map(Into::into).collect();
        self
    }

    /// The soft-delete column: a record with it set counts as gone.
    pub fn soft_deletes(mut self, column: impl Into<String>) -> Self {
        self.trashed = Some(column.into());
        self
    }

    /// Add a field; fields show in this order.
    pub fn field(mut self, field: ChangeLogField<A>) -> Self {
        self.fields.push(field);
        self
    }

    fn reach_of(&self, actor: &A) -> Reach {
        self.reach
            .as_ref()
            .map_or_else(Reach::none, |reach| reach(actor))
    }

    /// The SQL condition: a record of this subject that is gone shows (bypass or snapshot).
    fn gone_shown(&self, reach: &Reach) -> Condition {
        match reach {
            Reach::All => db::all(Vec::<Condition>::new()),
            Reach::Where(pairs) => {
                let wanted: BTreeMap<&str, &JsonValue> =
                    pairs.iter().map(|(c, v)| (c.as_str(), v)).collect();
                if self.snapshot.is_empty()
                    || self
                        .snapshot
                        .iter()
                        .any(|c| !wanted.contains_key(c.as_str()))
                {
                    return db::any(Vec::<Condition>::new());
                }
                db::all(self.snapshot.iter().map(|column| {
                    let path = format!("properties->xitekit->scope->{column}");
                    db::any(
                        text_forms(wanted[column.as_str()])
                            .into_iter()
                            .map(|form| col(path.clone()).json_contains(form)),
                    )
                }))
            }
        }
    }

    fn gone_shown_row(&self, reach: &Reach, scope: Option<&Map<String, JsonValue>>) -> bool {
        match reach {
            Reach::All => true,
            Reach::Where(pairs) => {
                let Some(scope) = scope else { return false };
                !self.snapshot.is_empty()
                    && self.snapshot.iter().all(|column| {
                        pairs
                            .iter()
                            .find(|(c, _)| c == column)
                            .is_some_and(|(_, value)| {
                                scope.get(column).is_some_and(|held| same(held, value))
                            })
                    })
            }
        }
    }

    fn record(&self, log: &str, driver: db::Driver) -> db::Builder {
        let key = as_text(&format!("{}.{}", self.table, self.key), driver);
        let subject_id = as_text(&format!("{log}.subject_id"), driver);
        let same = Condition::from(db::raw!(db::AssertSqlSafe(format!("{key} = {subject_id}"))));
        let mut query = db::table(self.table.as_str()).filter(same);
        if let Some(trashed) = &self.trashed {
            query = query.filter(col(format!("{}.{trashed}", self.table)).is_null());
        }
        query
    }
}

/// The JSON forms one value is stored under: a number also as its text, a numeric text also
/// as the number, so the stored type does not decide (D249 item 7.3).
fn text_forms(value: &JsonValue) -> Vec<JsonValue> {
    let mut forms = vec![value.clone()];
    match value {
        JsonValue::Number(number) => forms.push(JsonValue::String(number.to_string())),
        JsonValue::String(text) => {
            if let Ok(number) = text.parse::<i64>()
                && number.to_string() == *text
            {
                forms.push(JsonValue::from(number));
            }
        }
        _ => {}
    }
    forms
}

/// The causer store (D249 item 7.6): names of users the actor may see.
#[must_use]
pub struct ChangeLogCausers<A> {
    kind: String,
    table: String,
    key: String,
    label: String,
    reach: Option<ReachOf<A>>,
}

impl<A> ChangeLogCausers<A> {
    /// Causers of morph name `kind` in `table` (key `id`), named by the `label` column.
    pub fn new(
        kind: impl Into<String>,
        table: impl Into<String>,
        label: impl Into<String>,
    ) -> Self {
        Self {
            kind: kind.into(),
            table: table.into(),
            key: "id".into(),
            label: label.into(),
            reach: None,
        }
    }

    /// The users the actor may see; others are "someone". Without it every causer is
    /// "someone".
    pub fn reach(mut self, reach: impl Fn(&A) -> Reach + Send + Sync + 'static) -> Self {
        self.reach = Some(Arc::new(reach));
        self
    }
}

/// The change log of an application: who reads it and what it shows (D249).
#[must_use]
pub struct ChangeLog<A> {
    table: String,
    url: String,
    per_page: u32,
    ability: Check<A>,
    unregistered: Option<Check<A>>,
    subjects: Vec<ChangeLogSubject<A>>,
    causers: Option<ChangeLogCausers<A>>,
    logs: Vec<(String, String)>,
    events: Vec<(String, String)>,
    reach: Option<ReachOf<A>>,
}

/// One entry as stored.
#[derive(Debug, Clone)]
struct Entry {
    id: i64,
    kind: String,
    subject_id: String,
    event: ChangeEvent,
    /// The stored name of an event other than the three of D249; `event` is then `Updated`.
    named: Option<String>,
    causer: Option<(String, String)>,
    old: Map<String, JsonValue>,
    new: Map<String, JsonValue>,
    origin: &'static str,
    secret_changed: BTreeSet<String>,
    scope: Option<Map<String, JsonValue>>,
    at: String,
}

/// One entry as the actor sees it.
struct Seen {
    entry: Entry,
    cells: BTreeMap<String, Cell>,
    items: Vec<ChangeItem>,
    title: String,
}

/// The dictionary texts of `key` (`ui.changes.*`, `table.filter.invalid`) in `locale`.
fn text(key: &str, locale: &str) -> String {
    let uk = locale == "uk" || locale.starts_with("uk-");
    let (en, uk_text) = match key {
        "ui.changes.title" => ("Changes", "Зміни"),
        "ui.changes.entry" => ("Entry", "Запис"),
        "ui.changes.causer.someone" => ("Someone", "Хтось"),
        "ui.changes.causer.system" => ("System", "Система"),
        "ui.changes.column.at" => ("Time", "Час"),
        "ui.changes.column.causer" => ("By", "Автор"),
        "ui.changes.column.event" => ("Event", "Подія"),
        "ui.changes.column.fields" => ("Changed fields", "Змінені поля"),
        "ui.changes.column.origin" => ("Source", "Джерело"),
        "ui.changes.column.subject" => ("Record", "Запис"),
        "ui.changes.event.created" => ("Created", "Створено"),
        "ui.changes.event.deleted" => ("Deleted", "Видалено"),
        "ui.changes.event.updated" => ("Updated", "Змінено"),
        "ui.changes.filter.event" => ("Event", "Подія"),
        "ui.changes.filter.log" => ("Log", "Журнал"),
        "ui.changes.filter.origin" => ("Source", "Джерело"),
        "ui.changes.filter.subject" => ("Record", "Запис"),
        "ui.changes.filter.type" => ("Record type", "Тип запису"),
        "ui.changes.origin.api" => ("API", "API"),
        "ui.changes.origin.console" => ("Console", "Консоль"),
        "ui.changes.origin.mcp" => ("MCP", "MCP"),
        "ui.changes.origin.queue" => ("Queue", "Черга"),
        "ui.changes.origin.system" => ("System", "Система"),
        "ui.changes.origin.ui" => ("Interface", "Інтерфейс"),
        "table.filter.invalid" => ("{filter}: invalid value.", "{filter}: недійсне значення."),
        other => return other.to_owned(),
    };
    (if uk { uk_text } else { en }).to_owned()
}

impl<A> ChangeLog<A> {
    /// The change log of table [`DEFAULT_TABLE`] at [`DEFAULT_URL`], read by actors `ability`
    /// lets through (the D249 default ability is `changelog.view`).
    pub fn new(ability: impl Fn(&A) -> bool + Send + Sync + 'static) -> Self {
        Self {
            table: DEFAULT_TABLE.into(),
            url: DEFAULT_URL.into(),
            per_page: DEFAULT_PER_PAGE,
            ability: Arc::new(ability),
            unregistered: None,
            subjects: Vec::new(),
            causers: None,
            logs: Vec::new(),
            events: Vec::new(),
            reach: None,
        }
    }

    /// The activity table, [`DEFAULT_TABLE`] by default.
    pub fn table(mut self, table: impl Into<String>) -> Self {
        self.table = table.into();
        self
    }

    /// The list URL, [`DEFAULT_URL`] by default: the routes are `GET {url}` and `GET {url}/{id}`.
    pub fn url(mut self, url: impl Into<String>) -> Self {
        self.url = url.into();
        self
    }

    /// Rows per page, [`DEFAULT_PER_PAGE`] by default.
    pub fn per_page(mut self, per_page: u32) -> Self {
        self.per_page = per_page;
        self
    }

    /// Who reads entries of unregistered types and of records gone without a matching
    /// snapshot, every attribute masked (D249 item 7.2). Nobody without it.
    pub fn unregistered(mut self, ability: impl Fn(&A) -> bool + Send + Sync + 'static) -> Self {
        self.unregistered = Some(Arc::new(ability));
        self
    }

    /// Register a subject; the `type` filter lists them in this order.
    pub fn subject(mut self, subject: ChangeLogSubject<A>) -> Self {
        self.subjects.push(subject);
        self
    }

    /// The causer store; without it every causer is "someone".
    pub fn causers(mut self, causers: ChangeLogCausers<A>) -> Self {
        self.causers = Some(causers);
        self
    }

    /// Read only the entries of log `name` (the `log_name` column); call it again for more
    /// logs. With two or more, the list has a `log` filter whose options are the `title`s, in
    /// this order. The limit is part of the query on every surface, so an entry of another log
    /// (or of none) is the same `404` as an unknown one. Without it every log is read.
    ///
    /// # Panics
    ///
    /// When `name` is not lower-case letters, digits and `_` starting with a letter, at most 64
    /// characters ([`xitekit_core::change_log_name`], D250 item 6): a configuration error.
    pub fn log(mut self, name: impl Into<String>, title: impl Into<String>) -> Self {
        let name = name.into();
        assert!(
            xitekit_core::change_log_name(&name),
            "change log: the log name {name:?} is not lower-case letters, digits and `_`, starting with a letter, at most 64 characters (D250)"
        );
        declare(&mut self.logs, name, title.into());
        self
    }

    /// The title of the application's own event `name` (such as `published`), shown in the
    /// list, on the entry page and in the history, and an option of the `event` filter. An
    /// event that is not declared shows its stored name. `created`, `updated` and `deleted`
    /// keep their own texts.
    ///
    /// # Panics
    ///
    /// When `name` is not lower-case letters, digits and `_` starting with a letter, at most 64
    /// characters ([`xitekit_core::change_log_name`], D250 item 1): a configuration error.
    pub fn event(mut self, name: impl Into<String>, title: impl Into<String>) -> Self {
        let name = name.into();
        assert!(
            xitekit_core::change_log_name(&name),
            "change log: the event name {name:?} is not lower-case letters, digits and `_`, starting with a letter, at most 64 characters (D250)"
        );
        if ChangeEvent::parse(&name).is_none() {
            declare(&mut self.events, name, title.into());
        }
        self
    }

    /// The entries `actor` reaches by columns of the activity table itself, such as a tenant
    /// column the application added to it. It narrows every surface on top of the subjects'
    /// own reach, entries of unregistered types included. Without it nothing is narrowed.
    pub fn reach(mut self, reach: impl Fn(&A) -> Reach + Send + Sync + 'static) -> Self {
        self.reach = Some(Arc::new(reach));
        self
    }

    /// Whether `actor` reads the log.
    pub fn allows(&self, actor: &A) -> bool {
        (self.ability)(actor)
    }

    fn sees_unregistered(&self, actor: &A) -> bool {
        self.unregistered.as_ref().is_some_and(|check| check(actor))
    }

    fn readable<'s>(&'s self, actor: &A) -> Vec<&'s ChangeLogSubject<A>> {
        self.subjects
            .iter()
            .filter(|s| (s.ability)(actor))
            .collect()
    }

    /// The list table for `actor` (D249 item 8).
    pub fn list_table(&self, actor: &A, locale: &str) -> Table {
        let readable = self.readable(actor);
        let column = |name: &str, column: Column| {
            column.title(text(&format!("ui.changes.column.{name}"), locale))
        };
        let mut table = Table::new("change-log")
            .title(text("ui.changes.title", locale))
            .endpoint("/_xk/table/change-log")
            .column(column(
                "at",
                Column::formatted("at", TextFormat::Datetime).sortable(),
            ))
            .column(column("event", Column::badge("event")))
            .column(column("subject", Column::text("subject")))
            .column(column("causer", Column::text("causer")))
            .column(column("origin", Column::badge("origin")))
            .column(column("fields", Column::text("fields")))
            .sort("-at", ["at"])
            .per_page(self.per_page);
        let select = |name: &str| {
            Filter::select(name)
                .title(text(&format!("ui.changes.filter.{name}"), locale))
                .strategy(FilterStrategy::Exact)
        };
        if !readable.is_empty() {
            let mut filter = select("type");
            for subject in &readable {
                filter = filter.option(subject.kind.clone(), subject.title.clone());
            }
            table = table.filter(filter);
        }
        let mut events = select("event");
        for event in ["created", "updated", "deleted"] {
            events = events.option(event, text(&format!("ui.changes.event.{event}"), locale));
        }
        for (name, title) in &self.events {
            events = events.option(name.clone(), title.clone());
        }
        let mut origins = select("origin");
        for origin in ORIGINS {
            origins = origins.option(origin, text(&format!("ui.changes.origin.{origin}"), locale));
        }
        if self.logs.len() > 1 {
            let mut logs = select("log");
            for (name, title) in &self.logs {
                logs = logs.option(name.clone(), title.clone());
            }
            table = table.filter(logs);
        }
        table.filter(events).filter(origins).filter(
            Filter::text("subject")
                .title(text("ui.changes.filter.subject", locale))
                .strategy(FilterStrategy::Exact),
        )
    }

    /// The SQL condition of D249 item 7: the entries `actor` may see.
    fn visible(&self, actor: &A, driver: db::Driver) -> Condition {
        let log = self.table.as_str();
        // An update shows only with a field the actor sees (D249 item 7.5). So does an
        // application's own event that stores changes; one that stores none is a plain note.
        // An empty side (`{}`, PHP's `[]`) stores nothing.
        let side = |path: &str| {
            col(path).json_has_key() & !col(path).is_in(vec!["{}".to_owned(), "[]".to_owned()])
        };
        let no_field_needed = col(format!("{log}.event")).is_in(vec!["created", "deleted"])
            | (col(format!("{log}.event")).ne("updated")
                & !side("attribute_changes->old")
                & !side("attribute_changes->attributes")
                & !col("properties->xitekit->secretChanged").json_has_key());
        let mut shown = Vec::new();
        let unregistered = self.sees_unregistered(actor);
        for subject in self.readable(actor) {
            let reach = subject.reach_of(actor);
            let record = subject.record(log, driver);
            let in_reach = db::exists(record.clone().filter(reach.conditions(&subject.table)));
            let gone = !db::exists(record);
            let gone_shown = subject.gone_shown(&reach);
            let names: Vec<&str> = subject
                .fields
                .iter()
                .filter(|f| f.seen_by(actor))
                .map(|f| f.name.as_str())
                .collect();
            let has_field = db::any(names.iter().flat_map(|name| {
                [
                    col(format!("attribute_changes->old->{name}")).json_has_key(),
                    col(format!("attribute_changes->attributes->{name}")).json_has_key(),
                    col("properties->xitekit->secretChanged").json_contains(*name),
                ]
            }));
            let kind = col(format!("{log}.subject_type")).eq(subject.kind.clone());
            shown.push(
                kind.clone()
                    & (in_reach | (gone.clone() & gone_shown.clone()))
                    & (no_field_needed.clone() | has_field),
            );
            if unregistered {
                shown.push(kind & gone & !gone_shown);
            }
        }
        if unregistered {
            let kinds: Vec<String> = self.subjects.iter().map(|s| s.kind.clone()).collect();
            shown.push(if kinds.is_empty() {
                db::all(Vec::<Condition>::new())
            } else {
                !col(format!("{log}.subject_type")).is_in(kinds)
            });
        }
        db::any(shown)
    }

    fn base(&self, actor: &A) -> laravel::Result<db::Builder> {
        let driver = db::default_connection()?.driver();
        let mut query = db::table(self.table.as_str()).filter(self.visible(actor, driver));
        if !self.logs.is_empty() {
            let names: Vec<String> = self.logs.iter().map(|(name, _)| name.clone()).collect();
            let column = format!("{}.log_name", self.table);
            query = query.filter(log_name(&column, driver).is_in(names));
        }
        if let Some(reach) = &self.reach {
            query = query.filter(reach(actor).conditions(&self.table));
        }
        Ok(query)
    }

    /// The text of an entry's event: the dictionary's for the three of D249, else the declared
    /// title or the stored name.
    fn event_text(&self, entry: &Entry, locale: &str) -> String {
        match &entry.named {
            None => text(
                &format!("ui.changes.event.{}", entry.event.as_str()),
                locale,
            ),
            Some(name) => self
                .events
                .iter()
                .find(|(declared, _)| declared == name)
                .map_or_else(|| name.clone(), |(_, title)| title.clone()),
        }
    }

    async fn entries(&self, query: db::Builder) -> laravel::Result<Vec<Entry>> {
        let rows = query.into_query().select().await?;
        rows.iter().map(read_entry).collect()
    }

    /// How `actor` sees `entries` (all of them visible by the SQL filter).
    async fn view(
        &self,
        actor: &A,
        entries: Vec<Entry>,
        locale: &str,
    ) -> laravel::Result<Vec<Seen>> {
        let driver = db::default_connection()?.driver();
        let mut records: BTreeMap<&str, (BTreeSet<String>, BTreeSet<String>)> = BTreeMap::new();
        for subject in self.readable(actor) {
            let ids: Vec<String> = entries
                .iter()
                .filter(|e| e.kind == subject.kind)
                .map(|e| e.subject_id.clone())
                .collect();
            if ids.is_empty() {
                continue;
            }
            let key = format!("{}.{}", subject.table, subject.key);
            let mut all = db::table(subject.table.as_str()).filter(key_in(&key, &ids, driver));
            if let Some(trashed) = &subject.trashed {
                all = all.filter(col(format!("{}.{trashed}", subject.table)).is_null());
            }
            let reach = subject.reach_of(actor);
            let reached = all.clone().filter(reach.conditions(&subject.table));
            let read = |query: db::Builder| {
                let key = key.clone();
                async move {
                    let rows = query.select([key.as_str()]).into_query().select().await?;
                    rows.iter()
                        .map(|row| key_text(row, 0))
                        .collect::<laravel::Result<BTreeSet<String>>>()
                }
            };
            records.insert(
                subject.kind.as_str(),
                (read(all).await?, read(reached).await?),
            );
        }
        let names = self.causer_names(actor, &entries).await?;
        let mut seen = Vec::with_capacity(entries.len());
        for entry in entries {
            let subject = self
                .subjects
                .iter()
                .find(|s| s.kind == entry.kind)
                .filter(|s| (s.ability)(actor));
            let registered = subject.is_some_and(|subject| {
                let (existing, reached) = &records[subject.kind.as_str()];
                if existing.contains(&entry.subject_id) {
                    reached.contains(&entry.subject_id)
                } else {
                    subject.gone_shown_row(&subject.reach_of(actor), entry.scope.as_ref())
                }
            });
            let item = |name: &str, label: &str, masked: bool| {
                if masked {
                    ChangeItem::masked(name, label)
                } else {
                    ChangeItem::shown(
                        name,
                        label,
                        entry.old.get(name).and_then(change_log_text),
                        entry.new.get(name).and_then(change_log_text),
                    )
                }
            };
            let (items, title) = match subject.filter(|_| registered) {
                Some(subject) => (
                    subject
                        .fields
                        .iter()
                        .filter(|f| {
                            f.seen_by(actor)
                                && (entry.old.contains_key(&f.name)
                                    || entry.new.contains_key(&f.name)
                                    || entry.secret_changed.contains(&f.name))
                        })
                        .map(|f| {
                            item(
                                &f.name,
                                &f.label,
                                f.masked_for(actor, &entry.secret_changed),
                            )
                        })
                        .collect::<Vec<_>>(),
                    subject.title.clone(),
                ),
                None => {
                    let stored: BTreeSet<&String> = entry
                        .old
                        .keys()
                        .chain(entry.new.keys())
                        .chain(entry.secret_changed.iter())
                        .collect();
                    (
                        stored
                            .into_iter()
                            .map(|name| item(name, name, true))
                            .collect::<Vec<_>>(),
                        entry.kind.clone(),
                    )
                }
            };
            let causer = match &entry.causer {
                None => Cell::null().text(text("ui.changes.causer.system", locale)),
                Some(causer) => match names.get(causer) {
                    Some(name) => Cell::new(name.clone()),
                    None => Cell::null().text(text("ui.changes.causer.someone", locale)),
                },
            };
            let subject_text = format!("{title} #{}", entry.subject_id);
            let mut cells = BTreeMap::new();
            cells.insert(
                "at".to_owned(),
                Cell::new(entry.at.clone()).format(TextFormat::Datetime),
            );
            cells.insert(
                "event".to_owned(),
                Cell::new(
                    entry
                        .named
                        .clone()
                        .unwrap_or_else(|| entry.event.as_str().to_owned()),
                )
                .text(self.event_text(&entry, locale)),
            );
            cells.insert(
                "subject".to_owned(),
                Cell::new(format!("{}:{}", entry.kind, entry.subject_id))
                    .text(subject_text.clone()),
            );
            cells.insert("causer".to_owned(), causer);
            cells.insert(
                "origin".to_owned(),
                Cell::new(entry.origin)
                    .text(text(&format!("ui.changes.origin.{}", entry.origin), locale)),
            );
            let labels: Vec<Scalar> = items
                .iter()
                .map(|item: &ChangeItem| Scalar::from(item.label.clone()))
                .collect();
            cells.insert("fields".to_owned(), Cell::new(CellValue::List(labels)));
            seen.push(Seen {
                entry,
                cells,
                items,
                title: subject_text,
            });
        }
        Ok(seen)
    }

    /// The names of the causers `actor` may see, by `(type, id)`.
    async fn causer_names(
        &self,
        actor: &A,
        entries: &[Entry],
    ) -> laravel::Result<BTreeMap<(String, String), String>> {
        let Some(causers) = &self.causers else {
            return Ok(BTreeMap::new());
        };
        let ids: BTreeSet<String> = entries
            .iter()
            .filter_map(|e| e.causer.as_ref())
            .filter(|(kind, _)| *kind == causers.kind)
            .map(|(_, id)| id.clone())
            .collect();
        if ids.is_empty() {
            return Ok(BTreeMap::new());
        }
        let ids: Vec<String> = ids.into_iter().collect();
        let key = format!("{}.{}", causers.table, causers.key);
        let reach = causers
            .reach
            .as_ref()
            .map_or_else(Reach::none, |reach| reach(actor));
        let rows = db::table(causers.table.as_str())
            .filter(key_in(&key, &ids, db::default_connection()?.driver()))
            .filter(reach.conditions(&causers.table))
            .select([
                key.as_str(),
                format!("{}.{}", causers.table, causers.label).as_str(),
            ])
            .into_query()
            .select()
            .await?;
        let mut names = BTreeMap::new();
        for row in &rows {
            if let Some(name) = row.try_get::<Option<String>>(1)? {
                names.insert((causers.kind.clone(), key_text(row, 0)?), name);
            }
        }
        Ok(names)
    }

    /// `GET {url}`: the list page for a visit, its rows for a plain-JSON data call (D249
    /// item 8); a bare `403` without the log's ability.
    ///
    /// # Errors
    ///
    /// A database error; a `422` (D41) for a `select` filter value outside the actor's options.
    pub async fn index(
        &self,
        request: &Request,
        actor: &A,
        locale: &str,
    ) -> laravel::Result<Response> {
        if !self.allows(actor) {
            return Ok(bare_refusal(StatusCode::FORBIDDEN));
        }
        let table = self.list_table(actor, locale);
        let query = match crate::table_query(request, &table) {
            Ok(query) => query,
            Err(error) => return Ok(cache_control(error.into_response(), "no-store")),
        };
        let data = self.rows(actor, &query, locale).await?;
        let response = if crate::Client::of(request) == crate::Client::Json {
            let visible = table
                .visible_data(&data)
                .map_err(|error| laravel::Error::new(500, error))?;
            let body =
                serde_json::to_value(&visible).map_err(|error| laravel::Error::new(500, error))?;
            (StatusCode::OK, Json(body)).into_response()
        } else {
            crate::render(Page::table(table, data).query_errors(&query)).into_response()
        };
        Ok(cache_control(response, "no-store"))
    }

    /// The rows of one page of the list for `actor`.
    async fn rows(
        &self,
        actor: &A,
        query: &TableQuery,
        locale: &str,
    ) -> laravel::Result<TableData> {
        let log = self.table.as_str();
        let driver = db::default_connection()?.driver();
        let mut base = self.base(actor)?;
        let readable: Vec<String> = self
            .readable(actor)
            .iter()
            .map(|s| s.kind.clone())
            .collect();
        for (name, input) in &query.filters {
            let value = match input {
                FilterInput::Text(text) => text.clone(),
                FilterInput::Choice(Scalar::String(text)) => text.clone(),
                _ => continue,
            };
            base = match name.as_str() {
                "type" => base.filter(col(format!("{log}.subject_type")).eq(value)),
                "event" => base.filter(col(format!("{log}.event")).eq(value)),
                "log" => base.filter(log_name(&format!("{log}.log_name"), driver).eq(value)),
                "origin" => base.filter(origin_is(&value)),
                "subject" => match value
                    .split_once(':')
                    .filter(|(kind, id)| readable.iter().any(|k| k == kind) && !id.is_empty())
                {
                    Some((kind, id)) => base
                        .filter(col(format!("{log}.subject_type")).eq(kind.to_owned()))
                        .filter(key_in(
                            &format!("{log}.subject_id"),
                            &[id.to_owned()],
                            driver,
                        )),
                    // D249 item 8: matches nothing, no hint.
                    _ => base.filter(db::any(Vec::<Condition>::new())),
                },
                _ => base,
            };
        }
        let total = base.count().await?;
        let descending = query.sort.first().is_none_or(|key| key.descending);
        let (at, id) = (col(format!("{log}.created_at")), col(format!("{log}.id")));
        let ordered = if descending {
            base.order_by(at.desc()).order_by(id.desc())
        } else {
            base.order_by(at.asc()).order_by(id.asc())
        };
        let page = ordered.limit(query.per_page).offset(query.offset());
        let entries = self.entries(page).await?;
        let rows = self
            .view(actor, entries, locale)
            .await?
            .into_iter()
            .map(|seen| {
                let mut row = Row::new(Key::from(seen.entry.id));
                for (name, cell) in seen.cells {
                    row = row.cell(name, cell);
                }
                row
            })
            .collect();
        Ok(TableData::new(rows, query.meta(total)))
    }

    /// `GET {url}/{id}`: the entry page (D249 item 9); a bare `403` without the log's
    /// ability, the same bare `404` for an id that is unknown, malformed or hidden.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn show(&self, actor: &A, id: &str, locale: &str) -> laravel::Result<Response> {
        if !self.allows(actor) {
            return Ok(bare_refusal(StatusCode::FORBIDDEN));
        }
        let not_found = || Ok(bare_refusal(StatusCode::NOT_FOUND));
        let valid = !id.is_empty()
            && id.len() <= 16
            && !id.starts_with('0')
            && id.bytes().all(|b| b.is_ascii_digit());
        let Some(id) = id.parse::<i64>().ok().filter(|_| valid) else {
            return not_found();
        };
        let log = self.table.as_str();
        let entries = self
            .entries(self.base(actor)?.filter(col(format!("{log}.id")).eq(id)))
            .await?;
        let Some(seen) = self.view(actor, entries, locale).await?.into_iter().next() else {
            return not_found();
        };
        let mut fields = FieldsBlock::new("entry").title(text("ui.changes.entry", locale));
        for name in ["at", "event", "subject", "causer", "origin"] {
            fields = fields.item(DetailItem::new(
                name,
                text(&format!("ui.changes.column.{name}"), locale),
                seen.cells[name].clone(),
            ));
        }
        let mut detail = Detail::new(
            "change-log.show",
            seen.title,
            format!("/_xk/change-log/{id}"),
            id,
        )
        .block(fields);
        // The block's `event` has only the three names of D249: an application's own event
        // sends its changes as an update, and no block when it stores none.
        if seen.entry.named.is_none() || !seen.items.is_empty() {
            detail = detail.block(
                ChangesBlock::new("changes", seen.entry.event)
                    .title(text("ui.changes.title", locale))
                    .items(seen.items),
            );
        }
        Ok(cache_control(
            crate::render(Page::detail(detail)).into_response(),
            "no-store",
        ))
    }

    /// The history of one record for its page's `activity` block (D249 item 11): a loader for
    /// [`crate::ActivityPaging::block`] and [`crate::ActivityPaging::answer`], the entries of
    /// subject `kind` with key `key` that `actor` may see now, newest first (keyset: the entry
    /// id). `None` when `actor` does not read the log: leave the block out.
    pub fn history<'a>(
        &'a self,
        actor: &'a A,
        kind: &'a str,
        key: &'a str,
        locale: &'a str,
    ) -> Option<impl FnMut(Option<String>, usize) -> HistoryPage<'a> + 'a>
    where
        A: Sync,
    {
        if !self.allows(actor) {
            return None;
        }
        Some(move |after: Option<String>, limit: usize| {
            Box::pin(async move {
                let log = self.table.as_str();
                let driver = db::default_connection()?.driver();
                let mut query = self
                    .base(actor)?
                    .filter(col(format!("{log}.subject_type")).eq(kind.to_owned()))
                    .filter(key_in(
                        &format!("{log}.subject_id"),
                        &[key.to_owned()],
                        driver,
                    ));
                if let Some(after) = after.and_then(|after| after.parse::<i64>().ok()) {
                    query = query.filter(col(format!("{log}.id")).lt(after));
                }
                let entries = self
                    .entries(
                        query
                            .order_by(col(format!("{log}.id")).desc())
                            .limit(limit as u64),
                    )
                    .await?;
                Ok(self
                    .view(actor, entries, locale)
                    .await?
                    .into_iter()
                    .map(|seen| {
                        let event = self.event_text(&seen.entry, locale);
                        let labels: Vec<&str> =
                            seen.items.iter().map(|i| i.label.as_str()).collect();
                        let line = if labels.is_empty() {
                            event
                        } else {
                            format!("{event}: {}", labels.join(", "))
                        };
                        let mut entry = ActivityEntry::new(seen.entry.at.clone(), line);
                        if let Some(name) = seen.cells["causer"].v.as_ref().and_then(|v| match v {
                            CellValue::Scalar(Scalar::String(name)) => Some(name.clone()),
                            _ => None,
                        }) {
                            entry = entry.actor(name);
                        } else if let Some(text) = &seen.cells["causer"].text {
                            entry = entry.actor(text.clone());
                        }
                        (seen.entry.id.to_string(), entry)
                    })
                    .collect())
            }) as HistoryPage<'a>
        })
    }

    /// `{url}?filter[subject]=<kind>:<key>`: the full history link of a record page.
    pub fn history_href(&self, kind: &str, key: &str) -> String {
        format!("{}?filter%5Bsubject%5D={kind}%3A{key}", self.url)
    }
}

/// The condition `properties.xitekit.origin` reads as `origin` (unknown or missing: `system`).
fn origin_is(origin: &str) -> Condition {
    let path = col("properties->xitekit->origin");
    if origin == "system" {
        let known: Vec<&str> = ORIGINS.iter().copied().filter(|o| *o != "system").collect();
        path.clone().is_null() | !path.is_in(known)
    } else {
        path.eq(origin.to_owned())
    }
}

/// `expression` as text, so keys of any column type compare (PostgreSQL compares no text
/// with an integer). Expressions are the application's declared table and column names.
fn as_text(expression: &str, driver: db::Driver) -> String {
    let text = if matches!(driver, db::Driver::MySql | db::Driver::MariaDb) {
        "CHAR"
    } else {
        "TEXT"
    };
    format!("CAST({expression} AS {text})")
}

/// A log name compared byte for byte (D250 item 6): a case-insensitive MySQL collation would
/// read log `Orders` for `orders`.
fn log_name(column: &str, driver: db::Driver) -> db::Expr {
    if matches!(driver, db::Driver::MySql | db::Driver::MariaDb) {
        db::expr(db::raw!(db::AssertSqlSafe(format!(
            "CAST({column} AS BINARY)"
        ))))
    } else {
        db::expr(db::raw!(db::AssertSqlSafe(column.to_owned())))
    }
}

/// `column` (as text) is one of `ids`.
fn key_in(column: &str, ids: &[String], driver: db::Driver) -> Condition {
    db::expr(db::raw!(db::AssertSqlSafe(as_text(column, driver)))).is_in(ids.to_vec())
}

/// A key column as text: integers in decimal.
fn key_text(row: &db::Row, index: usize) -> laravel::Result<String> {
    match row.try_get::<i64>(index) {
        Ok(number) => Ok(number.to_string()),
        Err(_) => Ok(row.try_get::<String>(index)?),
    }
}

fn json_column(row: &db::Row, column: &str) -> laravel::Result<JsonValue> {
    match row.try_get::<Option<JsonValue>>(column) {
        Ok(value) => Ok(value.unwrap_or(JsonValue::Null)),
        Err(_) => Ok(row
            .try_get::<Option<String>>(column)?
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(JsonValue::Null)),
    }
}

/// Add `(name, title)`; a name declared again takes the new title.
fn declare(list: &mut Vec<(String, String)>, name: String, title: String) {
    match list.iter_mut().find(|(held, _)| *held == name) {
        Some(held) => held.1 = title,
        None => list.push((name, title)),
    }
}

fn read_entry(row: &db::Row) -> laravel::Result<Entry> {
    let changes = json_column(row, "attribute_changes")?;
    let properties = json_column(row, "properties")?;
    let xitekit = &properties["xitekit"];
    let object = |value: &JsonValue| value.as_object().cloned().unwrap_or_default();
    let at = match row.try_get::<laravel::time::Timestamp>("created_at") {
        Ok(at) => at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string(),
        Err(_) => row.try_get::<String>("created_at")?,
    };
    let causer = match row.try_get::<Option<String>>("causer_type")? {
        Some(kind) => {
            let index = row
                .column_names()
                .iter()
                .position(|name| *name == "causer_id")
                .ok_or_else(|| laravel::Error::msg("change log: no causer_id column"))?;
            match row.try_get::<Option<i64>>(index) {
                Ok(Some(id)) => Some((kind, id.to_string())),
                Ok(None) => None,
                Err(_) => row.try_get::<Option<String>>(index)?.map(|id| (kind, id)),
            }
        }
        None => None,
    };
    let subject_index = row
        .column_names()
        .iter()
        .position(|name| *name == "subject_id")
        .ok_or_else(|| laravel::Error::msg("change log: no subject_id column"))?;
    let stored = row.try_get::<Option<String>>("event")?;
    let event = stored.as_deref().and_then(ChangeEvent::parse);
    Ok(Entry {
        id: row.try_get::<i64>("id")?,
        kind: row
            .try_get::<Option<String>>("subject_type")?
            .unwrap_or_default(),
        subject_id: key_text(row, subject_index)?,
        event: event.unwrap_or(ChangeEvent::Updated),
        named: stored.filter(|name| event.is_none() && !name.is_empty()),
        causer,
        old: object(&changes["old"]),
        new: object(&changes["attributes"]),
        origin: ORIGINS
            .iter()
            .copied()
            .find(|origin| xitekit["origin"] == *origin)
            .unwrap_or("system"),
        secret_changed: xitekit["secretChanged"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|name| name.as_str().map(str::to_owned))
            .collect(),
        scope: xitekit["scope"].as_object().cloned(),
        at,
    })
}

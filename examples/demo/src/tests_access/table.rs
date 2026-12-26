//! The SEC-1 table cases (subject `table`: `access/scoping`, `access/masked-sort-blocked`,
//! `access/relation-counts`): the case's `input.table` on xitekit's `Table`, authorized for the
//! signed-in actor, its rows read inside the case scope and answered through `table_query`,
//! `Table::row_confirm`, `Table::visible_data` and `render(Page::table(..))`, as in an
//! application.

use std::cmp::Ordering;

use laravel::db::{self, Values, col};
use laravel::http::{IntoResponse, Json, Request, Response, StatusCode};
use serde_json::{Map, Value};
use xitekit_core::{
    Cell, CellValue, Column, Command, CommandKind, CommandScope, Filter, FilterInput,
    FilterStrategy, FilterValue, Key, LocalHref, Mask, Money, Page, Phone, Row, RunId, RunProgress,
    RunStarted, Scalar, SearchNormalizer, SearchSpec, SelectedRows, Selection, Table, TableData,
    TableQuery, TextFormat,
};
use xitekit_laravel_rust::Client;
use xitekit_laravel_rust::testing::cases::{CaseActor, CaseScope, ResourceCase};

use laravel::testing::MakesHttpRequests;
use xitekit_laravel_rust::testing::cases::{ResourceCaseBackend, run_resource_case};

use super::{Adapter, Records, actor, case, conditions, scope_conditions, scoped};

/// `input.table` of the case.
fn spec(case: &ResourceCase) -> &Value {
    &case.input["table"]
}

fn texts(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item.as_str().map(str::to_owned))
        .collect()
}

fn ability<'v>(column: &'v Value, kind: &str) -> Option<&'v str> {
    column["sensitive"][kind].as_str()
}

/// Whether the actor receives `column` masked: a sensitive column without its `unmask`.
fn masked_for(column: &Value, actor: &CaseActor, adapter: Adapter) -> Option<Mask> {
    if adapter == Adapter::Unmasked || column.get("sensitive").is_none() {
        return None;
    }
    let unmasked = ability(column, "unmask").is_some_and(|unmask| actor.can(unmask));
    (!unmasked).then(|| {
        serde_json::from_value(column["sensitive"]["mask"].clone()).expect("a sensitive mask")
    })
}

trait Abilities {
    fn can(&self, ability: &str) -> bool;
}

impl Abilities for CaseActor {
    fn can(&self, ability: &str) -> bool {
        self.abilities.iter().any(|held| held == ability)
    }
}

/// The values of `column` over the actor's rows, in their first-appearance order: the options
/// of a `select` filter, labelled by the column's `labels`.
fn options(column: &Value, rows: &[Map<String, Value>]) -> Vec<(String, String)> {
    let mut seen: Vec<(String, String)> = Vec::new();
    let name = column["name"].as_str().expect("column name");
    for row in rows {
        let Some(value) = row.get(name).and_then(Value::as_str) else {
            continue;
        };
        if seen.iter().any(|(known, _)| known == value) {
            continue;
        }
        let label = column["labels"][value].as_str().unwrap_or(value).to_owned();
        seen.push((value.to_owned(), label));
    }
    seen
}

/// The columns that hold cells: every column, a stack replaced by its children (XIT-515).
fn leaves(columns: &Value) -> Vec<&Value> {
    columns
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|column| {
            if column["type"] == "stack" {
                leaves(&column["columns"])
            } else {
                vec![column]
            }
        })
        .collect()
}

fn column_spec<'v>(case: &'v ResourceCase, name: &str) -> Option<&'v Value> {
    leaves(&spec(case)["columns"])
        .into_iter()
        .find(|column| column["name"] == name)
}

/// The case table for `actor`, authorized: select filters list the values of the actor's own
/// rows, and a column or filter with `see` is gated with `.can(see)`.
fn table(
    case: &ResourceCase,
    actor: &CaseActor,
    adapter: Adapter,
    rows: &[Map<String, Value>],
) -> Table {
    build(case, actor, adapter, rows, true)
}

/// The case table as declared for the resource, its commands whatever the actor may do: the
/// command endpoints check the ability themselves (`403`), after the row's scope (`404`).
fn declared(
    case: &ResourceCase,
    actor: &CaseActor,
    adapter: Adapter,
    rows: &[Map<String, Value>],
) -> Table {
    build(case, actor, adapter, rows, false)
}

/// One case column, built for `actor` (`None` for a media column the actor may not see).
fn build_column(
    case: &ResourceCase,
    input: &Value,
    column: &Value,
    actor: &CaseActor,
    adapter: Adapter,
) -> Option<Column> {
    let name = column["name"].as_str().expect("column name");
    let mut built = match (column["type"].as_str(), column["format"].as_str()) {
        (Some("text"), Some(format)) => Column::formatted(
            name,
            serde_json::from_value::<TextFormat>(Value::from(format)).expect("a text format"),
        ),
        (Some("text"), None) => Column::text(name),
        (Some("badge"), _) => Column::badge(name),
        (Some("relation"), _) if column["count"] == true => Column::relation_count(name),
        (Some("relation"), _) if column["many"] == true => {
            Column::relation_many(name, many_limit(column))
        }
        (Some("relation"), _) => Column::relation(name),
        (Some("actions"), _) => Column::actions(name),
        (Some("drag_handle"), _) => Column::drag_handle(name),
        // D165 item 2: only with `media.see` too; the column's own `see` gates it below.
        (Some("media"), _) => {
            if !media_see(case, actor, adapter) {
                return None;
            }
            let mut column = Column::media(name, xitekit_core::MediaDisplay::Gallery);
            column.display = None;
            column
        }
        // XIT-515: a stack's children are built like columns; its own `see` gates them all.
        (Some("stack"), _) => Column::stack(
            name,
            column["columns"]
                .as_array()
                .expect("stack children")
                .iter()
                .filter_map(|child| build_column(case, input, child, actor, adapter)),
        ),
        (other, _) => panic!("the adapter does not build `{other:?}` columns yet"),
    };
    if let Some(title) = column["title"].as_str() {
        built = built.title(title);
    }
    // Sensitive for every actor, also one who may unmask it (D124 item 4).
    if column.get("sensitive").is_some() {
        built = built.sensitive();
        // D245: an export holds a sensitive column only as its mask, for every actor.
        if let Some(mask) = column["sensitive"].get("mask") {
            built = built
                .sensitive_mask(serde_json::from_value(mask.clone()).expect("a sensitive mask"));
        }
    }
    if let Some(see) = column["see"].as_str()
        && adapter != Adapter::NoSee
    {
        built = built.can(see);
    }
    if let Some(mask) = masked_for(column, actor, adapter) {
        built = built.masked(mask);
        if adapter == Adapter::RevealsToAll
            || ability(column, "reveal").is_some_and(|reveal| actor.can(reveal))
        {
            built = built.revealable();
        }
    } else {
        if column["sortable"] == true {
            built = built.sortable();
        }
        if column["filterable"] == true {
            built = built.filterable();
        }
        // On an engine table only the engine fields are searchable (D124 item 4).
        let engine = input["search"]["driver"] == "engine";
        if column["searchable"] == true
            && (!engine || engine_fields(case).iter().any(|field| field == name))
        {
            built = built.searchable();
        }
    }
    Some(built)
}

fn build(
    case: &ResourceCase,
    actor: &CaseActor,
    adapter: Adapter,
    rows: &[Map<String, Value>],
    gate_commands: bool,
) -> Table {
    let input = spec(case);
    // A masked column is never sorted, filtered or searched by (§6a.3): declaring it so fails
    // the table, so the declarations leave it out for this actor.
    let masked: Vec<&str> = leaves(&input["columns"])
        .into_iter()
        .filter(|column| masked_for(column, actor, adapter).is_some())
        .filter_map(|column| column["name"].as_str())
        .collect();
    let open = |names: Vec<String>| -> Vec<String> {
        names
            .into_iter()
            .filter(|name| !masked.contains(&name.as_str()))
            .collect()
    };
    let id = input["id"].as_str().expect("table id");
    let mut table = Table::new(id)
        .endpoint(input["endpoint"].as_str().expect("table endpoint"))
        .title(input["title"].as_str().expect("table title"));
    for column in input["columns"].as_array().expect("table columns") {
        if let Some(built) = build_column(case, input, column, actor, adapter) {
            table = table.column(built);
        }
    }
    for filter in input["filters"].as_array().into_iter().flatten() {
        let name = filter["name"].as_str().expect("filter name");
        let over = filter["column"].as_str().expect("filter column");
        if masked.contains(&over) {
            continue;
        }
        // A filter may read a stored column the table does not show (`updated_at`).
        let column = column_spec(case, over);
        let mut built = match filter["type"].as_str() {
            Some("select") => options(column.expect("a select over a column"), rows)
                .into_iter()
                .fold(Filter::select(name), |built, (value, label)| {
                    built.option(value, label)
                }),
            Some("text") => Filter::text(name),
            Some("date_range") => Filter::date_range(name),
            other => panic!("the adapter does not build `{other:?}` filters yet"),
        };
        if let Some(title) = filter["title"]
            .as_str()
            .or_else(|| column.and_then(|column| column["title"].as_str()))
        {
            built = built.title(title);
        }
        match filter["strategy"].as_str() {
            Some("exact") => built = built.strategy(FilterStrategy::Exact),
            Some("prefix") => built = built.strategy(FilterStrategy::Prefix),
            _ => {}
        }
        if let Some(default) = filter.get("default") {
            built = built.default_value(FilterValue::Scalar(
                serde_json::from_value(default.clone()).expect("a scalar default"),
            ));
        }
        if let Some(see) = filter["see"].as_str()
            && adapter != Adapter::NoSee
        {
            built = built.can(see);
        }
        table = table.filter(built);
    }
    if let Some(search) = input
        .get("search")
        .filter(|search| search["enabled"] == true)
    {
        let engine = search["driver"] == "engine";
        let mut built = if engine {
            let mut built = SearchSpec::fields(engine_fields(case)).engine();
            if let Some(mode) = search.get("mode") {
                built.mode = Some(serde_json::from_value(mode.clone()).expect("a search mode"));
            }
            built
        } else {
            SearchSpec::fields(open(texts(&search["fields"])))
        };
        if search.get("allowlist").is_some() {
            built = built.allowlist(open(texts(&search["allowlist"])));
        }
        if let Some(normalize) = search["normalize"].as_object().filter(|normalize| {
            normalize
                .keys()
                .any(|field| !masked.contains(&field.as_str()))
        }) {
            built.normalize = Some(
                normalize
                    .iter()
                    .filter(|(field, _)| !masked.contains(&field.as_str()))
                    .map(|(field, how)| {
                        let how: SearchNormalizer =
                            serde_json::from_value(how.clone()).expect("a normalizer");
                        (field.clone(), how)
                    })
                    .collect(),
            );
        }
        table = table.search(built);
    }
    let sort = &input["sort"];
    table = table.sort(
        sort["default"].as_str().expect("sort default"),
        open(texts(&sort["allowed"])),
    );
    if let Some(order) = input["reorder"]["column"].as_str() {
        table = table.sortable_rows_by(order);
    }
    if let Some(per_page) = input["perPage"].as_u64() {
        table = table.per_page(u32::try_from(per_page).expect("perPage"));
    }
    if let Some(options) = input["perPageOptions"].as_array() {
        table = table.per_page_options(
            options
                .iter()
                .map(|option| u32::try_from(option.as_u64().expect("a page size")).expect("u32")),
        );
    }
    if input["selectable"] == true {
        table = table.selectable();
    }
    for include in input["includes"].as_array().into_iter().flatten() {
        let mut offered =
            xitekit_core::TableInclude::new(include["name"].as_str().expect("include name"));
        if let Some(see) = include["see"].as_str()
            && adapter != Adapter::NoSee
        {
            offered = offered.can(see);
        }
        table = table.include(offered);
    }
    for command in input["commands"].as_array().into_iter().flatten() {
        let key = command["key"].as_str().expect("command key");
        let title = command["title"].as_str().expect("command title");
        let mut built = match (command["scope"].as_str(), command["kind"].as_str()) {
            (Some("row"), Some("action")) => {
                Command::row_action(key, title).icon_from_payload(command["icon"].as_str())
            }
            (Some("bulk"), Some("action")) => {
                Command::new(key, CommandScope::Bulk, CommandKind::Action)
                    .icon_from_payload(command["icon"].as_str())
                    .title(title)
            }
            other => panic!("the adapter does not build {other:?} commands"),
        };
        if let Some(ability) = command["ability"].as_str()
            && gate_commands
        {
            built = built.can(ability);
        }
        table = table.command(built);
    }
    // D245: the export, gated by its own ability (never implied by the table's).
    if let Some(export) = input.get("export") {
        let formats = export["formats"]
            .as_array()
            .expect("export formats")
            .iter()
            .map(|format| {
                xitekit_core::ExportFormat::parse(format.as_str().unwrap_or_default())
                    .expect("an export format")
            });
        let mut built = xitekit_core::TableExport::new(formats);
        if let Some(max) = export["maxRows"].as_u64() {
            built = built.max_rows(u32::try_from(max).expect("maxRows"));
        }
        if let Some(delimiter) = export.get("delimiter") {
            built = built
                .delimiter(serde_json::from_value(delimiter.clone()).expect("an export delimiter"));
        }
        if let Some(filename) = export["filename"].as_str() {
            built = built.filename(filename);
        }
        built = match export["ability"].as_str() {
            Some(ability) => built.can(ability),
            None => built.open_to_table_viewers(),
        };
        table = table.export(built);
    }
    if let Some(views) = input.get("views") {
        let mut built = xitekit_core::TableViews::new();
        if let Some(max) = views["max"].as_u64() {
            built = built.max(u8::try_from(max).expect("views max"));
        }
        table = table.views(built);
    }
    table.authorize(actor.abilities.as_slice())
}

/// A row of the case table as plain JSON values (integers, strings, null).
fn values(row: &db::Row) -> laravel::Result<Map<String, Value>> {
    let mut values = Map::new();
    for column in row.column_names() {
        let value = match row.try_get::<Option<i64>>(column) {
            Ok(number) => number.map_or(Value::Null, Value::from),
            Err(_) => row
                .try_get::<Option<String>>(column)?
                .map_or(Value::Null, Value::String),
        };
        values.insert(column.to_owned(), value);
    }
    Ok(values)
}

/// The case resource's rows in the actor's scope, by key.
async fn rows(
    case: &ResourceCase,
    scope: &[(String, Value)],
) -> laravel::Result<Vec<Map<String, Value>>> {
    let key = case.resource.key.as_str();
    scoped(&case.resource.table, scope)
        .order_by(col(key).asc())
        .into_query()
        .select()
        .await?
        .iter()
        .map(values)
        .collect()
}

/// The stored column a table column reads.
fn source(column: &Value) -> &str {
    column["source"]
        .as_str()
        .or_else(|| column["name"].as_str())
        .expect("column name")
}

fn as_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

/// Whether `row`'s `field` contains `term`: by digits with a `digits` normalizer, else
/// case-insensitively.
fn contains(
    case: &ResourceCase,
    row: &Map<String, Value>,
    field: &str,
    term: &str,
    digits_only: bool,
) -> bool {
    let Some(value) = column_spec(case, field)
        .and_then(|column| row.get(source(column)))
        .and_then(as_text)
    else {
        return false;
    };
    if digits_only {
        let term = digits(term);
        !term.is_empty() && digits(&value).contains(&term)
    } else {
        value.to_lowercase().contains(&term.to_lowercase())
    }
}

/// Whether `row` meets the applied filters and search. The search reads the fields of the
/// actor's own `table` (a masked column is not among them), never the case's declaration: a
/// global term matched against a masked value would confirm it through `meta.total`.
fn matches(
    case: &ResourceCase,
    adapter: Adapter,
    table: &Table,
    query: &TableQuery,
    row: &Map<String, Value>,
) -> bool {
    let filters = query.filters.iter().all(|(name, input)| {
        let filter = spec(case)["filters"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|filter| filter["name"] == name.as_str())
            .expect("an applied filter is declared");
        let over = filter["column"].as_str().expect("filter column");
        let column = column_spec(case, over).map_or(over, source);
        let stored = row.get(column).and_then(as_text);
        match input {
            FilterInput::Text(text) if filter["strategy"] == "prefix" => {
                stored.is_some_and(|stored| stored.to_lowercase().starts_with(&text.to_lowercase()))
            }
            FilterInput::Text(text) => stored.as_deref() == Some(text.as_str()),
            FilterInput::Choice(Scalar::String(choice)) => stored.as_deref() == Some(choice),
            FilterInput::DateRange { from, to } => stored.is_some_and(|stored| {
                // The dataset stores UTC instants as ISO text, so the day is its first 10.
                let day = stored.get(..10).unwrap_or_default();
                from.is_none_or(|from| day >= from.to_string().as_str())
                    && to.is_none_or(|to| day <= to.to_string().as_str())
            }),
            other => panic!("the adapter does not apply {other:?}"),
        }
    });
    let search = table.search.as_ref();
    // Only the fields of columns sent to the actor: a hidden one is not searched either.
    let declared = || -> Vec<String> {
        spec(case)["search"]["fields"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    };
    let fields: Vec<String> = if adapter == Adapter::SearchesMasked {
        declared()
    } else {
        search
            .and_then(|search| search.fields.clone())
            .unwrap_or_default()
    }
    .into_iter()
    .filter(|field| {
        adapter == Adapter::SearchesHidden
            || adapter == Adapter::SearchesMasked
            || sent(table, field)
    })
    .collect();
    let digits_only = |field: &str| {
        search
            .and_then(|search| search.normalize.as_ref())
            .and_then(|normalize| normalize.get(field))
            .is_some_and(|how| *how == SearchNormalizer::Digits)
    };
    let term = query.search.term.trim();
    let term_matches = term.is_empty()
        || fields
            .iter()
            .any(|field| contains(case, row, field, term, digits_only(field)));
    let fields_match = query
        .search
        .fields
        .iter()
        .all(|(field, term)| contains(case, row, field, term, digits_only(field)));
    filters && term_matches && fields_match
}

/// The related records of relation `name` (D120 items 3 and 4): for a `has_many` relation those
/// of the row `parent`, for a `belongs_to` relation the one whose key is `parent` (the parent's
/// foreign key, D194); only those inside the relation's own scope for `actor`, ordered by key,
/// their cells as the related columns are authorized for the actor (hidden ones dropped,
/// sensitive ones masked).
async fn related_rows(
    case: &ResourceCase,
    name: &str,
    actor: &CaseActor,
    adapter: Adapter,
    parent: i64,
) -> laravel::Result<Vec<xitekit_core::RelatedRow>> {
    let relation = &case.resource.rest["relations"][name];
    // A `has_many` relation's rows point at the parent; a `belongs_to` relation's one row is
    // the one the parent points at (`parent` is then that foreign key, D194).
    let column = match relation["kind"].as_str() {
        Some("has_many") => relation["foreignKey"]
            .as_str()
            .expect("relation foreignKey"),
        Some("belongs_to") => {
            assert!(
                relation["ownerKey"]
                    .as_str()
                    .is_none_or(|owner| owner == "id"),
                "the adapter reads belongs_to includes on the related id"
            );
            "id"
        }
        other => panic!("the adapter includes has_many and belongs_to relations, not {other:?}"),
    };
    let include = spec(case)["includes"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|include| include["name"] == name)
        .expect("a declared include");
    let related_scope: CaseScope =
        serde_json::from_value(relation["scope"].clone()).expect("the relation scope");
    let conditions = if adapter == Adapter::NoScope {
        Vec::new()
    } else {
        conditions(&related_scope, actor, adapter)
    };
    let columns = include["columns"].as_array().expect("include columns");
    let mut related = Table::new(name);
    for column in columns {
        let column_name = column["name"].as_str().expect("column name");
        let mut built = match column["format"].as_str() {
            Some(format) => Column::formatted(
                column_name,
                serde_json::from_value::<TextFormat>(Value::from(format)).expect("a text format"),
            ),
            None => Column::text(column_name),
        };
        if let Some(see) = column["see"].as_str()
            && adapter != Adapter::NoSee
        {
            built = built.can(see);
        }
        if let Some(mask) = masked_for(column, actor, adapter) {
            built = built.masked(mask);
        }
        related = related.column(built);
    }
    let related = related.authorize(actor.abilities.as_slice());
    let rows = scoped(
        relation["table"].as_str().expect("relation table"),
        &conditions,
    )
    .filter(col(column).eq(parent))
    .order_by(col("id").asc())
    .into_query()
    .select()
    .await?;
    // The control for D186: the first 100 related rows before the scope, then the scope (the
    // manager gets 70 of its 100 rows). The demo fetches per parent without a limit; a real
    // application cuts per parent in one batched query (see `Included::many`).
    let capped_first: Option<Vec<i64>> = if adapter == Adapter::IncludeCapBeforeScope {
        let first = scoped(relation["table"].as_str().expect("relation table"), &[])
            .filter(col(column).eq(parent))
            .order_by(col("id").asc())
            .into_query()
            .select()
            .await?;
        let mut keys = Vec::new();
        for row in first.iter().take(xitekit_core::MAX_INCLUDED) {
            keys.push(values(row)?["id"].as_i64().expect("an integer key"));
        }
        Some(keys)
    } else {
        None
    };
    let mut out = Vec::new();
    for row in &rows {
        let row = values(row)?;
        let id = row["id"].as_i64().expect("an integer key");
        if capped_first
            .as_ref()
            .is_some_and(|keys| !keys.contains(&id))
        {
            continue;
        }
        let cells = columns.iter().map(|column| {
            let column_name = column["name"].as_str().expect("column name");
            let stored = row.get(column_name).cloned().unwrap_or(Value::Null);
            let cell = if let Some(mask) = masked_for(column, actor, adapter) {
                mask.cell(&stored)
            } else {
                match stored {
                    Value::Null => Cell::null(),
                    Value::String(number) if column["format"] == "phone" => phone_cell(&number),
                    Value::String(text) => Cell::new(text),
                    Value::Number(number) => Cell::new(number.as_i64().expect("an integer")),
                    other => panic!("unsupported stored value {other}"),
                }
            };
            (column_name.to_owned(), cell)
        });
        out.push(
            xitekit_core::RelatedRow::for_table(&related, id, cells)
                .map_err(|error| laravel::Error::new(500, error))?,
        );
    }
    Ok(out)
}

/// The engine fields of the case table (D124 item 4, D140): the declared search fields that
/// are columns without `see` or `sensitive`, whoever asks, so no actor's match or rank proves a
/// value another actor may not see.
fn engine_fields(case: &ResourceCase) -> Vec<String> {
    texts(&spec(case)["search"]["fields"])
        .into_iter()
        .filter(|field| {
            column_spec(case, field).is_some_and(|column| {
                column.get("see").is_none() && column.get("sensitive").is_none()
            })
        })
        .collect()
}

/// The demo's in-memory search engine of the cases (D140 allows a conforming one): one JSON
/// document per row in this table of the case database, which the case rows never join.
pub(super) const ENGINE_INDEX: &str = "xk_case_engine";

/// The document the demo's indexer writes for `row`: its key, the scope columns as engine
/// filter attributes (D124 item 2), and the text of the engine fields only.
fn engine_document(case: &ResourceCase, adapter: Adapter, row: &Map<String, Value>) -> Value {
    let scope: Map<String, Value> = case
        .scope
        .iter()
        .flat_map(|scope| &scope.conditions)
        .map(|condition| {
            (
                condition.column.clone(),
                row.get(&condition.column).cloned().unwrap_or(Value::Null),
            )
        })
        .collect();
    // `OptionsEngineAnyField` indexes every search field too, so a picker matching beyond its
    // label has other text to match.
    let fields = if matches!(
        adapter,
        Adapter::EngineIndexesAll | Adapter::OptionsEngineAnyField
    ) {
        texts(&spec(case)["search"]["fields"])
    } else {
        engine_fields(case)
    };
    let text: Map<String, Value> = fields
        .into_iter()
        .map(|field| {
            let value = row.get(&field).cloned().unwrap_or(Value::Null);
            (field, value)
        })
        .collect();
    serde_json::json!({
        "key": row[case.resource.key.as_str()],
        "scope": scope,
        "text": text,
    })
}

/// Index the seed through the demo's indexer, then write the document of each `engine.stale`
/// row as the indexer would, replacing the one with its key or adding it, without touching the
/// rows (D140 item 1).
pub(super) async fn build_engine_index(
    case: &ResourceCase,
    adapter: Adapter,
) -> laravel::Result<()> {
    db::default_connection()?
        .query(db::AssertSqlSafe(format!(
            "CREATE TABLE {ENGINE_INDEX} (doc_key INTEGER NOT NULL, doc TEXT NOT NULL)"
        )))
        .unprepared()
        .await?;
    let key = case.resource.key.as_str();
    let seeded = rows(case, &[]).await?;
    let stale = case.input["engine"]["stale"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| row.as_object().cloned().expect("a stale row"));
    for row in seeded.into_iter().chain(stale) {
        let id = row[key].as_i64().expect("an integer key");
        db::table(ENGINE_INDEX)
            .filter(col("doc_key").eq(id))
            .delete()
            .await?;
        db::table(ENGINE_INDEX)
            .insert(
                Values::new()
                    .set("doc_key", id)
                    .set("doc", engine_document(case, adapter, &row).to_string()),
            )
            .await?;
    }
    Ok(())
}

/// `rows` with the text the index holds for them (the `EngineCells` control).
async fn from_index(rows: Vec<Map<String, Value>>) -> laravel::Result<Vec<Map<String, Value>>> {
    let mut docs = Vec::new();
    for row in db::table(ENGINE_INDEX).into_query().select().await? {
        let doc: Value =
            serde_json::from_str(&row.try_get::<String>("doc")?).expect("an engine document");
        docs.push(doc);
    }
    Ok(rows
        .into_iter()
        .map(|mut row| {
            if let Some(doc) = docs.iter().find(|doc| Some(&doc["key"]) == row.get("id")) {
                for (field, value) in doc["text"].as_object().into_iter().flatten() {
                    row.insert(field.clone(), value.clone());
                }
            }
            row
        })
        .collect())
}

/// The engine's answer to `term`: up to `limit` keys whose document has a word (letters and
/// digits) the term prefixes, case-insensitively, among the documents whose scope attributes
/// hold the actor's scope values; best first, here by key.
pub(super) async fn engine_query(
    adapter: Adapter,
    conditions: &[(String, Value)],
    term: &str,
    limit: u64,
) -> laravel::Result<Vec<i64>> {
    engine_query_in(adapter, conditions, None, term, limit).await
}

/// [`engine_query`] over the document field `only` (an options picker searches its label,
/// D152), or every indexed field.
pub(super) async fn engine_query_in(
    adapter: Adapter,
    conditions: &[(String, Value)],
    only: Option<&str>,
    term: &str,
    limit: u64,
) -> laravel::Result<Vec<i64>> {
    let conditions = if adapter == Adapter::EngineUnscoped {
        &[][..]
    } else {
        conditions
    };
    let term = term.to_lowercase();
    let mut keys: Vec<i64> = Vec::new();
    for row in db::table(ENGINE_INDEX).into_query().select().await? {
        let doc: Value =
            serde_json::from_str(&row.try_get::<String>("doc")?).expect("an engine document");
        let in_scope = conditions
            .iter()
            .all(|(column, value)| doc["scope"].get(column) == Some(value));
        let found = doc["text"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(field, _)| only.is_none_or(|only| only == field.as_str()))
            .any(|(_, value)| {
                value.as_str().is_some_and(|text| {
                    text.to_lowercase()
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|word| word.starts_with(&term))
                })
            });
        if in_scope && found {
            keys.push(doc["key"].as_i64().expect("an integer key"));
        }
    }
    keys.sort_unstable();
    keys.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    Ok(keys)
}

/// Whether `table` sends the column `name` to its actor.
fn sent(table: &Table, name: &str) -> bool {
    fn within(columns: &[Column], name: &str) -> bool {
        columns.iter().any(|column| {
            column.is_visible()
                && (column.name == name
                    || within(column.columns.as_deref().unwrap_or_default(), name))
        })
    }
    within(&table.columns, name)
}

/// D247: `listed` in the query's order, NULLs last in both directions unless the column sorts
/// them first, and the resource key ascending as the last sort key.
fn ordered(
    case: &ResourceCase,
    table: &Table,
    query: &xitekit_core::TableQuery,
    listed: &mut [&Map<String, Value>],
) {
    let order = query.order(table, &case.resource.key);
    listed.sort_by(|a, b| {
        for key in &order {
            let source = column_spec(case, &key.key).map_or(key.key.as_str(), source);
            let present = |row: &Map<String, Value>| {
                row.get(source).filter(|value| !value.is_null()).cloned()
            };
            let by = match (present(a), present(b)) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) if key.nulls_first => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) if key.nulls_first => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(x), Some(y)) if key.descending => compare(Some(&x), Some(&y)).reverse(),
                (Some(x), Some(y)) => compare(Some(&x), Some(&y)),
            };
            if by != Ordering::Equal {
                return by;
            }
        }
        Ordering::Equal
    });
}

fn compare(a: Option<&Value>, b: Option<&Value>) -> Ordering {
    match (a, b) {
        (Some(Value::Number(a)), Some(Value::Number(b))) => a
            .as_f64()
            .partial_cmp(&b.as_f64())
            .unwrap_or(Ordering::Equal),
        (Some(Value::String(a)), Some(Value::String(b))) => {
            match (a.parse::<f64>(), b.parse::<f64>()) {
                (Ok(a), Ok(b)) => a.partial_cmp(&b).unwrap_or(Ordering::Equal),
                _ => a.cmp(b),
            }
        }
        (None | Some(Value::Null), None | Some(Value::Null)) => Ordering::Equal,
        (None | Some(Value::Null), _) => Ordering::Less,
        (_, None | Some(Value::Null)) => Ordering::Greater,
        _ => Ordering::Equal,
    }
}

/// `amount` in `currency` as the spec's dataset shows it (`$12.50`, `¥1,200`, `€40.00`).
pub(super) fn money_text(amount: &str, currency: &str) -> String {
    let symbol = match currency {
        "USD" => "$",
        "EUR" => "€",
        "JPY" => "¥",
        other => panic!("the adapter does not format {other}"),
    };
    let (whole, fraction) = amount.split_once('.').unwrap_or((amount, ""));
    let mut grouped = String::new();
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    if fraction.is_empty() {
        format!("{symbol}{grouped}")
    } else {
        format!("{symbol}{grouped}.{fraction}")
    }
}

/// A phone cell for the numbers of the spec's dataset: NANP (`+1 202 555 0199`) and Ukrainian
/// mobile (`+380 50 123 4567`) ones.
pub(super) fn phone_cell(number: &str) -> Cell {
    let (country, formatted) = phone_parts(number);
    let mut cell =
        Cell::new(CellValue::Phone(Phone::new(number, country))).format(TextFormat::Phone);
    cell.formatted = Some(formatted);
    cell
}

/// The country and the formatted number of a phone number of the spec's dataset.
fn phone_parts(number: &str) -> (&'static str, String) {
    if let Some(national) = number.strip_prefix("+1").filter(|rest| rest.len() == 10) {
        (
            "US",
            format!(
                "+1 {} {} {}",
                &national[..3],
                &national[3..6],
                &national[6..]
            ),
        )
    } else if let Some(national) = number.strip_prefix("+380").filter(|rest| rest.len() == 9) {
        (
            "UA",
            format!(
                "+380 {} {} {}",
                &national[..2],
                &national[2..5],
                &national[5..]
            ),
        )
    } else {
        panic!("the adapter does not format {number}")
    }
}

/// The related rows' count of the `relation` column for record `key`, inside the actor's
/// scope of the related resource, linked to the related page for actors with the link's `see`.
async fn count_cell(
    case: &ResourceCase,
    column: &Value,
    actor: &CaseActor,
    adapter: Adapter,
    key: i64,
) -> laravel::Result<Cell> {
    let relation_name = column["relation"].as_str().expect("relation name");
    let relation = &case.resource.rest["relations"][relation_name];
    assert_eq!(
        relation["kind"], "has_many",
        "the adapter counts has_many relations"
    );
    let related_scope: CaseScope =
        serde_json::from_value(relation["scope"].clone()).expect("the relation scope");
    let foreign_key = relation["foreignKey"]
        .as_str()
        .expect("relation foreignKey");
    let count = scoped(
        relation["table"].as_str().expect("relation table"),
        &conditions(&related_scope, actor, adapter),
    )
    .filter(col(foreign_key).eq(key))
    .count()
    .await?;
    let href = related_link(column, actor, adapter, key)?;
    Ok(Cell::count(
        u32::try_from(count).expect("a small count"),
        href,
    ))
}

/// The related-table link of a counter or many relation for record `key` (D90 item 4, D145):
/// `filter[x]=key` (`filter[x][]=key` for a list filter) plus a blank `filter[name]=` for each
/// defaulted filter in `link.blank`, on every row, for actors with the link's `see`.
fn related_link(
    column: &Value,
    actor: &CaseActor,
    adapter: Adapter,
    key: i64,
) -> laravel::Result<Option<LocalHref>> {
    let link = &column["link"];
    if link.is_null() {
        return Ok(None);
    }
    let see = link["see"].as_str();
    if !(see.is_none_or(|see| actor.can(see)) || adapter == Adapter::NoSee) {
        return Ok(None);
    }
    let page = LocalHref::new(link["page"].as_str().expect("link page"));
    let filter = link["filter"].as_str().expect("link filter");
    // The case declares no table for the related page, so this stands in for it. An
    // application passes its real related table, built and authorized for the actor: that
    // drops the link when the actor is not sent the filter, and adds its defaulted filters.
    let scalar = adapter == Adapter::RelationLinkScalar;
    let mut related = Table::new("related").filter(if link["list"] == true && !scalar {
        Filter::async_select(filter, format!("/_xk/options/{filter}")).multiple()
    } else {
        Filter::number(filter)
    });
    for blank in link["blank"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|_| adapter != Adapter::RelationLinkNoBlank)
    {
        let name = blank.as_str().expect("a blank filter name");
        related = related.filter(
            Filter::select(name)
                .option("any", "Any")
                .default_value(xitekit_core::FilterValue::Scalar("any".into())),
        );
    }
    related
        .authorize(actor.abilities.as_slice())
        .related_href(&page, filter, key)
        .map_err(|error| laravel::Error::new(500, error))
}

/// The rows of relation `name` that `actor` may see, by key: the query, inside the related
/// resource's own scope, and the related key column. For a `has_many` relation those of record
/// `key` (the case DSL keys related rows by `id`), for a `belongs_to` the one whose `ownerKey`
/// is `key`.
fn relation_query(
    case: &ResourceCase,
    name: &str,
    actor: &CaseActor,
    adapter: Adapter,
    key: i64,
) -> (laravel::db::Builder, String) {
    let relation = &case.resource.rest["relations"][name];
    let related_scope: CaseScope =
        serde_json::from_value(relation["scope"].clone()).expect("the relation scope");
    let (column, related_key) = match relation["kind"].as_str() {
        Some("has_many") => (
            relation["foreignKey"]
                .as_str()
                .expect("relation foreignKey"),
            "id".to_owned(),
        ),
        Some("belongs_to") => {
            let owner = relation["ownerKey"].as_str().expect("relation ownerKey");
            (owner, owner.to_owned())
        }
        other => panic!("the adapter does not read `{other:?}` relations"),
    };
    let query = scoped(
        relation["table"].as_str().expect("relation table"),
        &conditions(&related_scope, actor, adapter),
    )
    .filter(col(column).eq(key))
    .order_by(col(related_key.as_str()).asc());
    (query, related_key)
}

/// At most `limit` rows of [`relation_query`] as `(key, label)`; a row without a label gets
/// an empty one.
async fn relation_rows(
    case: &ResourceCase,
    name: &str,
    actor: &CaseActor,
    adapter: Adapter,
    key: i64,
    limit: u32,
) -> laravel::Result<Vec<(i64, String)>> {
    let label = case.resource.rest["relations"][name]["label"]
        .as_str()
        .expect("relation label");
    let (query, related_key) = relation_query(case, name, actor, adapter, key);
    query
        .limit(u64::from(limit))
        .into_query()
        .select()
        .await?
        .iter()
        .map(|row| {
            Ok((
                row.try_get::<i64>(related_key.as_str())?,
                row.try_get::<Option<String>>(label)?.unwrap_or_default(),
            ))
        })
        .collect()
}

/// The items a many relation lists (default 5).
fn many_limit(column: &Value) -> u32 {
    u32::try_from(column["limit"].as_u64().unwrap_or(5)).expect("a small limit")
}

/// The related record's page for actors with the column's `item.see` (D90 item 3).
fn item_page(column: &Value, actor: &CaseActor, adapter: Adapter, id: i64) -> Option<LocalHref> {
    let item = &column["item"];
    let page = item["page"].as_str()?;
    let may = item["see"].as_str().is_none_or(|see| actor.can(see)) || adapter == Adapter::NoSee;
    may.then(|| LocalHref::new(page.replace("{key}", &id.to_string())))
}

/// A many relation of record `key` (D145): the first `limit` related rows inside the relation's
/// scope by key, the rest counted in `more`, linked to the related table.
async fn many_cell(
    case: &ResourceCase,
    column: &Value,
    actor: &CaseActor,
    adapter: Adapter,
    key: i64,
) -> laravel::Result<Cell> {
    let name = column["relation"].as_str().expect("relation name");
    // One page of parents reads this per row; an application loads it per page (D120).
    let limit = many_limit(column);
    let rows = relation_rows(case, name, actor, adapter, key, limit).await?;
    let (query, _) = relation_query(case, name, actor, adapter, key);
    let total = if adapter == Adapter::RelationMoreUnscoped {
        let relation = &case.resource.rest["relations"][name];
        db::table(relation["table"].as_str().expect("relation table"))
            .filter(col(relation["foreignKey"].as_str().expect("foreignKey")).eq(key))
            .count()
            .await?
    } else {
        query.count().await?
    };
    let items = rows.iter().map(|(id, label)| {
        let item = xitekit_core::CellItem::new(label.clone()).id(*id);
        match item_page(column, actor, adapter, *id) {
            Some(page) => item.href(page),
            None => item,
        }
    });
    let shown = u64::try_from(rows.len()).expect("a small count");
    let more = u32::try_from(total.saturating_sub(shown)).expect("a small count");
    Ok(Cell::items(
        items,
        more,
        related_link(column, actor, adapter, key)?,
    ))
}

/// A single relation (D145): `{id, v: label, href?}` when the related record is inside the
/// actor's scope; `None` (no cell at all) when it is outside or there is none, alike.
async fn single_cell(
    case: &ResourceCase,
    column: &Value,
    actor: &CaseActor,
    adapter: Adapter,
    row: &Map<String, Value>,
) -> laravel::Result<Option<Cell>> {
    let name = column["relation"].as_str().expect("relation name");
    let relation = &case.resource.rest["relations"][name];
    assert_eq!(
        relation["kind"], "belongs_to",
        "a single relation reads a belongs_to relation"
    );
    let foreign_key = relation["foreignKey"]
        .as_str()
        .expect("relation foreignKey");
    // No integer key (null or other) is no related record: the same absent cell.
    let Some(related) = row.get(foreign_key).and_then(Value::as_i64) else {
        return Ok(None);
    };
    let neutral = (adapter == Adapter::RelationNeutralCell)
        .then(|| Cell::relation_outside_scope("Not available"));
    let Some((id, label)) = relation_rows(case, name, actor, adapter, related, 1)
        .await?
        .into_iter()
        .next()
    else {
        return Ok(neutral);
    };
    let mut cell = Cell::relation(label, item_page(column, actor, adapter, id));
    cell.id = Some(xitekit_core::Key::from(id));
    Ok(Some(cell))
}

/// D165 item 2: whether the actor holds the case's `media.see`.
fn media_see(case: &ResourceCase, actor: &CaseActor, adapter: Adapter) -> bool {
    adapter == Adapter::BlocksUnfiltered
        || case.input["media"]["see"]
            .as_str()
            .is_none_or(|see| actor.abilities.iter().any(|held| held == see))
}

/// D165 item 2: the row's own media in id order at the checked endpoint; none is no cell.
async fn media_cell(
    case: &ResourceCase,
    adapter: Adapter,
    request: &Request,
    actor: &CaseActor,
    key: i64,
) -> laravel::Result<Option<Cell>> {
    let media = &case.input["media"];
    // D210: with `media.signed` each URL is signed for this actor and login session.
    let signer = media["signed"]["ttlMinutes"]
        .as_u64()
        .map(|minutes| super::media::signer(adapter, minutes));
    let files = db::table(media["table"].as_str().expect("media table"))
        .filter(col(media["foreignKey"].as_str().expect("media foreign key")).eq(key))
        .order_by(col("id"))
        .into_query()
        .select()
        .await?;
    let url = media["url"].as_str().expect("media url");
    let mut items = Vec::new();
    for file in &files {
        let id: i64 = file.try_get("id")?;
        let path = url.replace("{id}", &id.to_string());
        let href = match &signer {
            Some(signer) if adapter != Adapter::CellsUnsigned => {
                signer.url(request, &actor.name_in_case, &path)?
            }
            // The control's URL keeps a query, so the run reaches its signed steps.
            Some(_) => format!("{path}?expires=0"),
            None => path,
        };
        let mut item = xitekit_core::Media::new(id, href);
        item.name = Some(file.try_get("name")?);
        item.mime = Some(file.try_get("mime")?);
        items.push(item);
    }
    if items.is_empty() {
        return Ok(None);
    }
    let mut cell = Cell::default();
    cell.media = Some(items);
    Ok(Some(cell))
}

async fn cells(
    case: &ResourceCase,
    table: &Table,
    actor: &CaseActor,
    adapter: Adapter,
    request: &Request,
    row: &Map<String, Value>,
    key: i64,
) -> laravel::Result<Row> {
    let mut built = Row::new(key);
    for column in leaves(&spec(case)["columns"]) {
        let name = column["name"].as_str().expect("column name");
        if !sent(table, name) || column["type"] == "actions" {
            continue;
        }
        if column["type"] == "media" {
            if let Some(cell) = media_cell(case, adapter, request, actor, key).await? {
                built = built.cell(name, cell);
            }
            continue;
        }
        let stored = row.get(source(column)).cloned().unwrap_or(Value::Null);
        let cell = if let Some(mask) = masked_for(column, actor, adapter) {
            let mut cell = mask.cell(&stored);
            if adapter == Adapter::TableEnumMaskedWithLabel && !stored.is_null() {
                cell.text = column["labels"][stored.to_string().trim_matches('"')]
                    .as_str()
                    .map(str::to_owned);
            }
            cell
        } else if column["count"] == true {
            count_cell(case, column, actor, adapter, key).await?
        } else if column["type"] == "relation" && column["many"] == true {
            many_cell(case, column, actor, adapter, key).await?
        } else if column["type"] == "relation" {
            match single_cell(case, column, actor, adapter, row).await? {
                Some(cell) => cell,
                None => continue,
            }
        } else if stored.is_null() {
            Cell::null()
        } else {
            match column["format"].as_str() {
                Some("money") => {
                    let amount = stored.as_str().expect("an amount");
                    let currency = row[column["currency"].as_str().expect("currency column")]
                        .as_str()
                        .expect("a currency");
                    Cell::money(
                        Money::parse(amount, currency).expect("a money value"),
                        money_text(amount, currency),
                    )
                }
                Some("phone") => phone_cell(stored.as_str().expect("a phone number")),
                // D207: the stored value with its declared label.
                Some("enum") if column.get("labels").is_some() => {
                    let label = column["labels"][stored
                        .as_str()
                        .map_or_else(|| stored.to_string(), str::to_owned)]
                    .as_str()
                    .expect("a label");
                    let cell = match &stored {
                        Value::Number(number) => Cell::new(number.as_i64().expect("an integer")),
                        Value::String(text) => Cell::new(text.as_str()),
                        other => panic!("unsupported enum value {other}"),
                    };
                    if adapter == Adapter::TableEnumWithoutLabel {
                        cell
                    } else {
                        cell.text(label)
                    }
                }
                _ if column["type"] == "badge" => {
                    let value = stored.as_str().expect("a badge value");
                    let mut cell = Cell::new(value);
                    if let Some(label) = column["labels"][value].as_str() {
                        cell = cell.text(label);
                    }
                    if let Some(color) = column["colors"][value].as_str() {
                        cell = cell.color(color);
                    }
                    cell
                }
                _ => match stored {
                    Value::Number(number) => Cell::new(number.as_i64().expect("an integer")),
                    Value::String(text) => Cell::new(text),
                    other => panic!("unsupported stored value {other}"),
                },
            }
        };
        built = built.cell(name, cell);
    }
    Ok(built)
}

/// Whether the row policy of command `key` (its `rows` conditions) allows it on `row`.
fn row_allows(case: &ResourceCase, key: &str, row: &Map<String, Value>) -> bool {
    spec(case)["commands"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|command| command["key"] == key)
        .flat_map(|command| command["rows"].as_array().into_iter().flatten())
        .all(|condition| {
            let column = condition["column"].as_str().expect("condition column");
            condition["in"]
                .as_array()
                .is_some_and(|values| values.contains(row.get(column).unwrap_or(&Value::Null)))
        })
}

/// The session key of the selection of `table` by `actor`: by table id and actor, as the
/// library asks, so another sign-in on the same browser never inherits it.
fn selection_key(table: &Table, actor: &CaseActor) -> String {
    format!("_case_selection.{}.{}", table.id, actor.name_in_case)
}

/// The selection stored for this table and the signed-in actor.
fn stored_selection(
    request: &Request,
    table: &Table,
    actor: &CaseActor,
) -> laravel::Result<SelectedRows> {
    Ok(request
        .session()?
        .get::<SelectedRows>(&selection_key(table, actor))
        .unwrap_or_default())
}

/// `message` with each `{column}` replaced by the row's sent unmasked text; `None` when a
/// column is not available to the confirmation (D96).
fn confirm_text(message: &str, names: &xitekit_core::RowNames<'_>) -> Option<String> {
    let mut out = String::new();
    let mut rest = message;
    while let Some(start) = rest.find('{') {
        let end = start + rest[start..].find('}')?;
        out.push_str(&rest[..start]);
        out.push_str(&names.text(&rest[start + 1..end])?);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// The `filter[name]=value` pairs of the request's query, percent-decoded (the
/// `FiltersMasked` bug reads them past `TableQuery`).
fn raw_filters(request: &Request) -> Vec<(String, String)> {
    let decode = |text: &str| {
        let bytes = text.replace('+', " ").into_bytes();
        let mut out = Vec::new();
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%'
                && let Some(byte) =
                    std::str::from_utf8(bytes.get(index + 1..index + 3).unwrap_or_default())
                        .ok()
                        .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            {
                out.push(byte);
                index += 3;
            } else {
                out.push(bytes[index]);
                index += 1;
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    };
    request
        .uri()
        .query()
        .unwrap_or_default()
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .filter_map(|(name, value)| {
            let name = decode(name);
            let column = name.strip_prefix("filter[")?.strip_suffix(']')?.to_owned();
            Some((column, decode(value)))
        })
        .collect()
}

/// `GET {table.url}`: the table data for a plain-JSON call, the table page for an Inertia
/// visit; rows inside the actor's scope (`404`-free: a table lists, it never names a row).
pub(super) async fn index(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
) -> laravel::Result<Response> {
    let access = actor(adapter, request, case).await?;
    let actor = &*access;
    let scope = scope_of(case, actor, adapter);
    let mut all = rows(case, &scope).await?;
    if adapter == Adapter::SecretOnList {
        // The control for D195: a list that shows each plain stored key beside its name.
        let label = case.resource.label.as_deref().expect("a label column");
        for row in &mut all {
            if let Some(secret) = row
                .get("secret_hash")
                .and_then(Value::as_str)
                .filter(|stored| !stored.starts_with("sha256:"))
                .map(str::to_owned)
            {
                let name = row.get(label).and_then(Value::as_str).unwrap_or_default();
                row.insert(label.to_owned(), Value::from(format!("{name} {secret}")));
            }
        }
    }
    let all = all;
    let mut table = table(case, actor, adapter, &all);
    if let Some(views) = table.views.take() {
        let stored = xitekit_laravel_rust::views::default_view_state(
            &xitekit_laravel_rust::views::DbViews,
            &view_owner(actor),
            &table.id,
        )
        .await?;
        table.views = Some(views.default_state(&table, &stored));
    }
    let full_visit = request.header("x-inertia-partial-data").is_none()
        && request.header("x-inertia-partial-component").is_none();
    let query = if (Client::of(request) == Client::Inertia
        && (adapter == Adapter::InertiaReadsInclude
            || (adapter == Adapter::VisitReadsInclude && full_visit)))
        || (Client::of(request) == Client::Document && adapter == Adapter::DocumentReadsInclude)
    {
        xitekit_core::TableQuery::parse_json(&table, request.uri().query().unwrap_or_default())
            .map_err(|error| laravel::Error::new(500, error))?
    } else if adapter == Adapter::AsciiTrimsInclude && Client::of(request) == Client::Json {
        // An ASCII-only trim keeps U+00A0; U+200B (no White_Space) stands in for it.
        let query = request
            .uri()
            .query()
            .unwrap_or_default()
            .replace("%C2%A0", "%E2%80%8B");
        xitekit_core::TableQuery::parse_json(&table, &query)
            .map_err(|error| laravel::Error::new(500, error))?
    } else {
        xitekit_laravel_rust::table_query(request, &table)?
    };
    let key = case.resource.key.as_str();
    // D124, D140: an engine only proposes keys, filtered by the actor's scope on the engine
    // side; `all` is this request's SQL read with the full scope, so a candidate outside it is
    // dropped, and the cells and `meta.total` come from it, never from the index.
    let mut candidates = 0;
    let engine = match table.search.as_ref().filter(|search| search.is_engine()) {
        Some(_) => match xitekit_laravel_rust::search::engine_term(&table, &query)? {
            Some(term) => {
                let reached: Vec<i64> = all.iter().filter_map(|row| row[key].as_i64()).collect();
                let trusted = adapter == Adapter::EngineTrusted;
                if adapter == Adapter::EngineCountsEarly {
                    candidates = engine_query(adapter, &scope, term, 1000).await?.len();
                }
                let ranked = xitekit_laravel_rust::search::rank(
                    xitekit_laravel_rust::search::MAX_ENGINE_CAP,
                    |limit| engine_query(adapter, &scope, term, limit),
                    |keys: Vec<i64>| {
                        let kept = keys
                            .into_iter()
                            .filter(|key| trusted || reached.contains(key))
                            .collect();
                        async move { Ok(kept) }
                    },
                )
                .await?;
                Some(ranked)
            }
            None => None,
        },
        None => None,
    };
    let unscoped;
    let all = if adapter == Adapter::EngineTrusted && engine.is_some() {
        unscoped = rows(case, &[]).await?;
        &unscoped
    } else if adapter == Adapter::EngineCells && engine.is_some() {
        unscoped = from_index(all).await?;
        &unscoped
    } else {
        &all
    };
    let mut unsearched = query.clone();
    // An engine table never searches in SQL, a term below `minLength` included.
    if table
        .search
        .as_ref()
        .is_some_and(xitekit_core::SearchSpec::is_engine)
    {
        unsearched.search.term.clear();
    }
    let mut listed: Vec<&Map<String, Value>> = all
        .iter()
        .filter(|row| {
            engine.as_ref().is_none_or(|ranked| {
                row[key]
                    .as_i64()
                    .is_some_and(|id| ranked.keys().contains(&id))
            })
        })
        .filter(|row| matches(case, adapter, &table, &unsearched, row))
        .collect();
    if adapter == Adapter::FiltersMasked {
        for (column, value) in raw_filters(request) {
            if column_spec(case, &column)
                .is_some_and(|spec| masked_for(spec, actor, adapter).is_some())
            {
                listed.retain(|row| row.get(&column).and_then(as_text).as_deref() == Some(&value));
            }
        }
    }
    ordered(case, &table, &query, &mut listed);
    if adapter == Adapter::SortsMasked {
        let sort = request
            .uri()
            .query()
            .unwrap_or_default()
            .split('&')
            .find_map(|pair| pair.strip_prefix("sort="))
            .map(str::to_owned);
        if let Some(sort) = sort {
            let column = sort.trim_start_matches('-').to_owned();
            if column_spec(case, &column)
                .is_some_and(|spec| masked_for(spec, actor, adapter).is_some())
            {
                listed.sort_by(|a, b| {
                    let order = compare(a.get(&column), b.get(&column));
                    if sort.starts_with('-') {
                        order.reverse()
                    } else {
                        order
                    }
                });
            }
        }
    }
    let total = if adapter == Adapter::EngineCountsEarly && engine.is_some() {
        candidates as u64
    } else {
        listed.len() as u64
    };
    let buttons = table.row_button_keys();
    let mut built = Vec::new();
    for row in listed
        .into_iter()
        .skip(usize::try_from(query.offset()).unwrap_or(usize::MAX))
        .take(usize::try_from(query.per_page).unwrap_or(usize::MAX))
    {
        let id = row[key].as_i64().expect("an integer key");
        let mut built_row = cells(case, &table, actor, adapter, request, row, id).await?;
        if !buttons.is_empty() {
            built_row = built_row.buttons(
                buttons
                    .iter()
                    .filter(|key| row_allows(case, key, row))
                    .cloned(),
            );
        }
        if table.selectable == Some(true) {
            built_row.selectable = Some(true);
        }
        let mut row = built_row;
        for command in spec(case)["commands"].as_array().into_iter().flatten() {
            let Some(message) = command["rowConfirm"]["message"].as_str() else {
                continue;
            };
            let key = command["key"].as_str().expect("command key");
            row = table
                .row_confirm(row, key, |names| {
                    confirm_text(message, names).map(Into::into)
                })
                .map_err(|error| laravel::Error::new(500, error))?;
        }
        built.push(row);
    }
    let mut meta = query.meta(total);
    if table.has_selection() {
        meta.selection = Some(stored_selection(request, &table, actor)?.selection(total));
    }
    let mut data = TableData::new(built, meta);
    // D120, D141: `query.includes` holds only relations this actor is offered, read on a
    // plain-JSON call only.
    for name in &query.includes {
        let relation = &case.resource.rest["relations"][name.as_str()];
        let mut entries = Vec::new();
        for row in &data.rows {
            let Key::Int(parent) = &row.key else {
                panic!("the adapter includes for integer keys only");
            };
            if relation["kind"] == "belongs_to" {
                // D120 item 4, D194: the record the parent points at, `null` outside the scope
                // exactly as when there is none.
                let foreign_key = relation["foreignKey"]
                    .as_str()
                    .expect("relation foreignKey");
                let target = all
                    .iter()
                    .find(|r| r[key].as_i64() == Some(parent.get()))
                    .and_then(|r| r[foreign_key].as_i64());
                let one = match target {
                    Some(target) => {
                        let reader = if adapter == Adapter::ToOneUnscoped {
                            Adapter::NoScope
                        } else {
                            adapter
                        };
                        related_rows(case, name, actor, reader, target)
                            .await?
                            .into_iter()
                            .next()
                    }
                    None => None,
                };
                entries.push((row.key.clone(), xitekit_core::Included::one(one)));
                continue;
            }
            let related = related_rows(case, name, actor, adapter, parent.get()).await?;
            entries.push((row.key.clone(), xitekit_core::Included::many(related)));
        }
        data = data.include(name.clone(), entries);
    }
    // Only a plain-JSON call gets the data alone; a visit or a document gets the page.
    if Client::of(request) != Client::Json {
        return Ok(
            xitekit_laravel_rust::render(if adapter == Adapter::NoQueryErrors {
                Page::table(table, data)
            } else {
                Page::table(table, data).query_errors(&query)
            })
            .into_response(),
        );
    }
    let visible = table
        .visible_data(&data)
        .map_err(|error| laravel::Error::new(500, error))?;
    if adapter == Adapter::IncludeEveryParent && !query.includes.is_empty() {
        // `TableData` refuses an entry for a key that is not a row, so the control writes the
        // other parents' related rows into the JSON itself.
        let mut body =
            serde_json::to_value(&visible).map_err(|error| laravel::Error::new(500, error))?;
        let many = query
            .includes
            .iter()
            .filter(|name| case.resource.rest["relations"][name.as_str()]["kind"] == "has_many");
        for name in many {
            for parent in all.iter().filter_map(|row| row[key].as_i64()) {
                let related = related_rows(case, name, actor, adapter, parent).await?;
                body["included"][name][parent.to_string()] =
                    serde_json::to_value(xitekit_core::Included::many(related))
                        .map_err(|error| laravel::Error::new(500, error))?;
            }
        }
        return Ok(Json(body).into_response());
    }
    let mut answer = Json(visible).into_response();
    // D210: rows that carry signed media URLs are never stored by a cache.
    if case.input["media"]["signed"].is_object() && adapter != Adapter::RowsStored {
        answer.headers_mut().insert(
            laravel::http::header::CACHE_CONTROL,
            laravel::http::HeaderValue::from_static("no-store"),
        );
    }
    Ok(answer)
}

/// The case resource's rows in the actor's scope, as the command endpoints reach them.
struct ScopedRows<'c> {
    case: &'c ResourceCase,
    conditions: &'c [(String, Value)],
}

impl xitekit_core::Scope for ScopedRows<'_> {
    type Record = Map<String, Value>;
    type Error = laravel::Error;

    async fn reach(&self, key: &Key) -> laravel::Result<Option<Map<String, Value>>> {
        let Key::Int(id) = key else {
            return Ok(None);
        };
        let key_column = self.case.resource.key.as_str();
        scoped(&self.case.resource.table, self.conditions)
            .filter(col(key_column).eq(id.get()))
            .limit(1)
            .into_query()
            .select()
            .await?
            .first()
            .map(values)
            .transpose()
    }
}

/// The case conditions of `actor`; none for a case without a scope.
fn scope_of(case: &ResourceCase, actor: &CaseActor, adapter: Adapter) -> Vec<(String, Value)> {
    if case.scope.is_some() {
        scope_conditions(case, actor, adapter)
    } else {
        Vec::new()
    }
}

fn command_spec<'v>(case: &'v ResourceCase, key: &str) -> &'v Value {
    spec(case)["commands"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|command| command["key"] == key)
        .expect("a declared command")
}

/// The command's `effect.set` on row `id`, still inside the actor's scope and the command's
/// row policy when it is written (a row that moved out since it was reached is left alone).
async fn apply(
    case: &ResourceCase,
    command: &Value,
    conditions: &[(String, Value)],
    id: i64,
) -> laravel::Result<()> {
    let mut set = Values::new();
    for (column, value) in command["effect"]["set"].as_object().expect("an effect") {
        set = set.set(
            column.as_str(),
            value.as_str().expect("a text value").to_owned(),
        );
    }
    let mut rows =
        scoped(&case.resource.table, conditions).filter(col(case.resource.key.as_str()).eq(id));
    for condition in command["rows"].as_array().into_iter().flatten() {
        let column = condition["column"].as_str().expect("condition column");
        let allowed: Vec<String> = texts(&condition["in"]);
        rows = rows.filter(col(column).is_in(allowed));
    }
    rows.update(set).await?;
    Ok(())
}

fn row_id(case: &ResourceCase, row: &Map<String, Value>) -> i64 {
    row[case.resource.key.as_str()]
        .as_i64()
        .expect("an integer key")
}

/// `POST {endpoint}/buttons/{key}` of a row action: the row through the scope (`404`), then
/// the ability and the row policy (`403`), then the effect (`204`).
pub(super) async fn button(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
    key: &str,
) -> laravel::Result<Response> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let conditions = scope_of(case, actor, adapter);
    let all = rows(case, &conditions).await?;
    let table = declared(case, actor, adapter, &all);
    let records = ScopedRows {
        case,
        conditions: &conditions,
    };
    let page = spec(case)["url"].as_str().expect("table url");
    let button =
        match xitekit_laravel_rust::button_request(&mut request, &table, key, page, &records).await
        {
            Ok(button) => button,
            Err(answer) => return Ok(answer.into_response()),
        };
    let command = command_spec(case, key);
    let row = button.row().expect("a row action").record();
    let held = adapter == Adapter::NoAbility
        || command["ability"]
            .as_str()
            .is_none_or(|ability| actor.can(ability));
    if !held || (adapter != Adapter::NoRowPolicy && !row_allows(case, key, row)) {
        return Ok(button.forbidden().into_response());
    }
    apply(case, command, &conditions, row_id(case, row)).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST {endpoint}/selection`: kept in the actor's session for this table.
pub(super) async fn select(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
) -> laravel::Result<Json<Selection>> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let conditions = scope_of(case, actor, adapter);
    let all = rows(case, &conditions).await?;
    let table = table(case, actor, adapter, &all);
    let records = ScopedRows {
        case,
        conditions: &conditions,
    };
    let select = xitekit_laravel_rust::selection_request(&mut request, &table, &records).await?;
    let mut stored = stored_selection(&request, &table, actor)?;
    stored.apply(&select);
    request
        .session()?
        .put(&selection_key(&table, actor), &stored);
    Ok(Json(stored.selection(all.len() as u64)))
}

/// `POST {endpoint}/actions/{key}`: the ability (`403`), then the stored selection reached
/// again through the scope, the row policy checked on every row (`failed`).
pub(super) async fn run(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
    key: &str,
) -> laravel::Result<Json<RunStarted>> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let conditions = scope_of(case, actor, adapter);
    let all = rows(case, &conditions).await?;
    let table = declared(case, actor, adapter, &all);
    xitekit_laravel_rust::run_request(&mut request, &table, key).await?;
    let command = command_spec(case, key);
    if adapter != Adapter::NoAbility
        && command["ability"]
            .as_str()
            .is_some_and(|ability| !actor.can(ability))
    {
        return Err(xitekit_laravel_rust::forbidden());
    }
    let records = ScopedRows {
        case,
        conditions: &conditions,
    };
    // "Select all" takes the rows under the current filters; the case table has none, so
    // that is every row in scope. An application rebuilds them from the filters it stored
    // with the selection.
    let candidates: Vec<Key> = all.iter().map(|row| Key::from(row_id(case, row))).collect();
    let selection = stored_selection(&request, &table, actor)?;
    let reached = xitekit_laravel_rust::reach_selected(&records, &selection, &candidates).await?;
    let (mut done, mut failed) = (0, 0);
    for row in &reached {
        if adapter == Adapter::NoRowPolicy || row_allows(case, key, row.record()) {
            apply(case, command, &conditions, row_id(case, row.record())).await?;
            done += 1;
        } else {
            failed += 1;
        }
    }
    // A run id names a channel: 128 bits or more, bound to this actor and login session.
    let id = RunId::new(laravel::str::random(32)).expect("a run id");
    let progress = RunProgress::new(done, reached.len() as u64, failed, true);
    xitekit_laravel_rust::bind_run(&request, &actor.name_in_case, &id)?;
    if matches!(adapter, Adapter::GlobalRuns | Adapter::GlobalRunChannels) {
        GLOBAL_RUNS
            .lock()
            .expect("the run store")
            .insert(id.as_str().to_owned(), progress);
    }
    // A finished case run fits the session; a real run is updated by a queued job and keeps
    // its progress in the database, by table, actor and run id, never in the session.
    request
        .session()?
        .put(&run_key(&table.id, &actor.name_in_case, &id), progress);
    Ok(Json(RunStarted::finished(id, progress)))
}

/// The `GlobalRuns` and `GlobalRunChannels` bugs: runs kept by id alone, for whoever names one.
static GLOBAL_RUNS: std::sync::Mutex<std::collections::BTreeMap<String, RunProgress>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Where the case keeps a run's progress: by table, actor and run. The login session half
/// of D132 is the binding ([`xitekit_laravel_rust::run_is_bound`]), checked first.
fn run_key(table_id: &str, actor: &str, run: &RunId) -> String {
    format!("_case_runs.{table_id}.{actor}.{}", run.as_str())
}

/// `GET {endpoint}/actions/runs/{runId}` (D132): the progress only for the actor and login
/// session that started the run, `no-store`; any other id is the same bare `404`.
pub(super) async fn run_poll(
    adapter: Adapter,
    case: &ResourceCase,
    request: Request,
    run: &str,
) -> laravel::Result<Response> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let conditions = scope_of(case, actor, adapter);
    let all = rows(case, &conditions).await?;
    let table = declared(case, actor, adapter, &all);
    let id = xitekit_laravel_rust::run_id(&request, &table, run)?;
    let progress = if adapter == Adapter::GlobalRuns {
        GLOBAL_RUNS
            .lock()
            .expect("the run store")
            .get(id.as_str())
            .copied()
    } else if xitekit_laravel_rust::run_is_bound(&request, &actor.name_in_case, &id)? {
        request
            .session()?
            .get::<RunProgress>(&run_key(&table.id, &actor.name_in_case, &id))
    } else {
        None
    };
    let Some(progress) = progress else {
        return Err(xitekit_laravel_rust::not_found());
    };
    let mut response = Json(progress).into_response();
    response.headers_mut().insert(
        laravel::http::header::CACHE_CONTROL,
        laravel::http::HeaderValue::from_static("no-store"),
    );
    Ok(response)
}

/// `private-xk.run.{run}` (D132): only for the actor and login session that started the run,
/// and only while its progress is still there.
pub(super) async fn run_channel(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
    run: &str,
) -> laravel::Result<bool> {
    let Ok(access) = actor(adapter, request, case).await else {
        return Ok(false);
    };
    let actor = &*access;
    if adapter == Adapter::GlobalRunChannels {
        return Ok(GLOBAL_RUNS.lock().expect("the run store").contains_key(run));
    }
    let table_id = spec(case)["id"].as_str().expect("table id");
    xitekit_laravel_rust::authorize_run_channel(
        request,
        Some(&actor.name_in_case),
        run,
        async |id| {
            let key = run_key(table_id, &actor.name_in_case, id);
            Ok(request.session()?.get::<RunProgress>(&key).is_some())
        },
    )
    .await
}

/// `POST {table.endpoint}/reveal` (contract 6a.5, 8.16): `reveal_request` against the table as declared (every
/// sensitive column with a `reveal` ability masked and revealable whoever asks) answers its
/// `400`s and the `404`s (column, then the row through the scope); then the column's reveal
/// ability (`403`); then the value, after its audit entry is written.
pub(super) async fn reveal(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
) -> laravel::Result<Json<xitekit_core::RevealResponse>> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let conditions = scope_of(case, actor, adapter);
    let input = spec(case);
    let declared = input["columns"]
        .as_array()
        .expect("table columns")
        .iter()
        .filter(|column| ability(column, "reveal").is_some())
        .fold(
            Table::new(input["id"].as_str().expect("table id")),
            |table, column| {
                let mask: Mask = serde_json::from_value(column["sensitive"]["mask"].clone())
                    .expect("a sensitive mask");
                table.column(
                    Column::text(column["name"].as_str().expect("column name"))
                        .masked(mask)
                        .revealable(),
                )
            },
        );
    let records = ScopedRows {
        case,
        conditions: &conditions,
    };
    let reveal = xitekit_laravel_rust::reveal_request(&mut request, &declared, &records).await?;
    let name = reveal.request().column.clone();
    let column = column_spec(case, &name).expect("a declared column");
    if !ability(column, "reveal").is_some_and(|reveal| actor.can(reveal)) {
        return Err(xitekit_laravel_rust::forbidden());
    }
    let value = match &reveal.row().record()[&name] {
        Value::String(number) if column["format"] == "phone" => {
            Phone::new(number.as_str(), phone_parts(number).0).into()
        }
        Value::String(text) => xitekit_core::RevealValue::from(text.clone()),
        _ => xitekit_core::RevealValue::Null,
    };
    let actor_key = actor.id.as_i64().expect("an integer actor id");
    reveal
        .answer(
            actor_key,
            &case.resource.name,
            &super::now(),
            value,
            async |entry| {
                if adapter == Adapter::NoAudit {
                    return Ok(());
                }
                super::write_audit(&entry).await
            },
        )
        .await
}

/// `POST {table.endpoint}/reorder` (D52, D93): `reorder_request` answers its `400`s, the `404`
/// without `sortableRows` and the `404` for a key outside the scope; then the reorder ability
/// (`403`), then the move inside the scope.
pub(super) async fn reorder(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
) -> laravel::Result<StatusCode> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let scope = scope_of(case, actor, adapter);
    // The table as declared: whether the actor may reorder is the ability check below. Select
    // filters read no rows here, so none are loaded.
    let declared = declared(case, actor, adapter, &[]);
    let records = Records {
        case,
        conditions: scope.clone(),
    };
    let reorder = xitekit_laravel_rust::reorder_request(&mut request, &declared, &records).await?;
    if !actor.can(
        case.input["table"]["reorder"]["ability"]
            .as_str()
            .unwrap_or(""),
    ) {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    super::dashboard::move_rows(case, &scope, &reorder, None).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[laravel::test]
async fn scoping_d52() {
    run_resource_case(&Adapter::Sound, case("scoping")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: list: body")]
async fn a_table_outside_the_scope_fails_the_case() {
    run_resource_case(&Adapter::NoScope, case("scoping")).await;
}

#[laravel::test]
async fn masked_sort_blocked_d96() {
    run_resource_case(&Adapter::Sound, case("masked-sort-blocked")).await;
}

/// D209: a global search term matched against a column the actor gets masked fails the case.
#[laravel::test]
#[should_panic(expected = "manager: search: body")]
async fn searching_a_masked_column_fails_the_case_d209() {
    run_resource_case(&Adapter::SearchesMasked, case("masked-sort-blocked")).await;
}

/// D208: a sort on a masked enum applied for an actor who gets it masked fails the case.
#[laravel::test]
#[should_panic(expected = "manager: tier: body")]
async fn sorting_by_a_masked_enum_fails_the_case_d208() {
    run_resource_case(&Adapter::SortsMasked, case("masked-sort-blocked")).await;
}

/// D207: a masked enum cell that carries its label never leaves the server: the library
/// refuses a masked cell with `text` (D113), so the list answers 500.
#[laravel::test]
#[should_panic(expected = "manager: sort-search: status 500")]
async fn a_masked_table_enum_cell_with_its_label_fails_the_case_d207() {
    run_resource_case(
        &Adapter::TableEnumMaskedWithLabel,
        case("masked-sort-blocked"),
    )
    .await;
}

/// D207: an enum cell without its label fails the case.
#[laravel::test]
#[should_panic(expected = "admin: sort-search: body")]
async fn a_table_enum_cell_without_its_label_fails_the_case_d207() {
    run_resource_case(&Adapter::TableEnumWithoutLabel, case("masked-sort-blocked")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: sort-search: leak")]
async fn an_unmasked_column_fails_the_case() {
    run_resource_case(&Adapter::Unmasked, case("masked-sort-blocked")).await;
}

#[laravel::test]
async fn relation_counts_d90() {
    run_resource_case(&Adapter::Sound, case("relation-counts")).await;
}

#[laravel::test]
#[should_panic(expected = "readonly: teams: body")]
async fn a_counter_link_without_see_fails_the_case() {
    run_resource_case(&Adapter::NoSee, case("relation-counts")).await;
}

#[laravel::test]
#[should_panic(expected = "\"lead\":{\"v\":\"Not available\"}")]
async fn a_neutral_cell_for_a_hidden_relation_fails_the_case() {
    run_resource_case(&Adapter::RelationNeutralCell, case("relation-counts")).await;
}

#[laravel::test]
#[should_panic(expected = "\"href\":\"/items?filter%5Bteam%5D=10&filter%5Bstatus%5D=\"")]
async fn a_related_link_without_its_list_form_fails_the_case() {
    run_resource_case(&Adapter::RelationLinkScalar, case("relation-counts")).await;
}

#[laravel::test]
#[should_panic(expected = "\"href\":\"/items?filter%5Bteam%5D%5B%5D=10\"")]
async fn a_related_link_without_its_blank_filters_fails_the_case() {
    run_resource_case(&Adapter::RelationLinkNoBlank, case("relation-counts")).await;
}

#[laravel::test]
#[should_panic(expected = "\"more\":4")]
async fn more_counted_outside_the_related_scope_fails_the_case() {
    run_resource_case(&Adapter::RelationMoreUnscoped, case("relation-counts")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: teams: body")]
async fn counts_outside_the_related_scope_fail_the_case() {
    run_resource_case(&Adapter::NoScope, case("relation-counts")).await;
}

#[laravel::test]
#[should_panic(expected = "readonly: page /items: schema")]
async fn a_column_revealable_without_reveal_fails_the_case() {
    run_resource_case(&Adapter::RevealsToAll, case("masked-sort-blocked")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: filter: body")]
async fn filtering_by_a_masked_value_fails_the_case() {
    run_resource_case(&Adapter::FiltersMasked, case("masked-sort-blocked")).await;
}

/// The global search term never matches a column the actor gets masked: its total would
/// confirm the hidden value. The admin, who gets the column unmasked, finds the row.
#[laravel::test]
async fn the_search_term_skips_masked_columns() {
    let case = ResourceCase::load(case("masked-sort-blocked"));
    let app = Adapter::Sound.application(&case).await;
    for (name, total) in [("manager", 0), ("readonly", 0), ("admin", 1)] {
        let session = Adapter::Sound
            .sign_in(&app, &case, &case.actors[name])
            .await
            .remove(0);
        let body: Value = app
            .get("/items?search=2025550143")
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .with_cookies_from(&session)
            .await
            .assert_ok()
            .json();
        assert_eq!(body["meta"]["total"], total, "{name}");
    }
}

/// A document request of the table page gets the page, never the bare table data.
#[laravel::test]
async fn a_document_request_gets_the_page_not_the_data() {
    let case = ResourceCase::load(case("scoping"));
    let app = Adapter::Sound.application(&case).await;
    let session = Adapter::Sound
        .sign_in(&app, &case, &case.actors["manager"])
        .await
        .remove(0);
    let page = app.get("/items").with_cookies_from(&session).await;
    page.assert_ok();
    assert!(
        !page.text().trim_start().starts_with("{\"rows\""),
        "{}",
        page.text()
    );
}

#[laravel::test]
async fn column_hidden() {
    run_resource_case(&Adapter::Sound, case("column-hidden")).await;
}

/// XIT-515: a gated stack child takes its filter, sort and search keys with it.
#[laravel::test]
async fn column_hidden_stack_child() {
    run_resource_case(&Adapter::Sound, case("column-hidden-stack-child")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: list: body")]
async fn a_stack_child_without_its_see_gate_fails_the_case() {
    run_resource_case(&Adapter::NoSee, case("column-hidden-stack-child")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: list: body")]
async fn a_column_without_its_see_gate_fails_the_case() {
    run_resource_case(&Adapter::NoSee, case("column-hidden")).await;
}

#[laravel::test]
async fn table_query_rules_d36_d42() {
    run_resource_case(&Adapter::Sound, case("table-query-rules")).await;
}

#[laravel::test]
async fn filter_invalid_422_d41() {
    run_resource_case(&Adapter::Sound, case("filter-invalid-422")).await;
}

#[laravel::test]
async fn action_per_row_policy_d39() {
    run_resource_case(&Adapter::Sound, case("action-per-row-policy")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: publish-published: status")]
async fn a_row_action_without_its_row_policy_fails_the_case() {
    run_resource_case(&Adapter::NoRowPolicy, case("action-per-row-policy")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: publish-foreign: status")]
async fn a_row_action_outside_the_scope_fails_the_case() {
    run_resource_case(&Adapter::NoScope, case("action-per-row-policy")).await;
}

/// The global search term never matches a column the actor may not see: its total would
/// confirm the hidden value. The admin, who sees the column, finds the row.
async fn hidden_search_totals(adapter: Adapter) {
    let case = ResourceCase::load(case("column-hidden"));
    let app = adapter.application(&case).await;
    for (name, total) in [("manager", 0), ("readonly", 0), ("admin", 1)] {
        let session = adapter
            .sign_in(&app, &case, &case.actors[name])
            .await
            .remove(0);
        let body: Value = app
            .get("/items?search=AC-001")
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .with_cookies_from(&session)
            .await
            .assert_ok()
            .json();
        assert_eq!(body["meta"]["total"], total, "{name}");
    }
}

#[laravel::test]
async fn the_search_term_skips_hidden_columns() {
    hidden_search_totals(Adapter::Sound).await;
}

#[laravel::test]
#[should_panic(expected = "manager")]
async fn searching_a_hidden_column_is_caught() {
    hidden_search_totals(Adapter::SearchesHidden).await;
}

#[laravel::test]
#[should_panic(expected = "manager: bad-filter-visit: body")]
async fn a_visit_without_the_filter_errors_fails_the_case() {
    run_resource_case(&Adapter::NoQueryErrors, case("table-query-rules")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: bad-date: body")]
async fn a_422_without_the_filter_errors_fails_the_case() {
    run_resource_case(&Adapter::NoQueryErrors, case("filter-invalid-422")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: run: body")]
async fn a_bulk_run_without_the_row_policy_fails_the_case() {
    run_resource_case(&Adapter::NoRowPolicy, case("action-per-row-policy")).await;
}

/// Forged keys in a run request are `access/locked-selection`'s subject (adapter tests); this
/// case sends none.
#[laravel::test]
#[should_panic(expected = "readonly: run: status")]
async fn actions_without_their_ability_fail_the_case() {
    run_resource_case(&Adapter::NoAbility, case("action-per-row-policy")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: run-poll-new-session: status")]
async fn a_run_poll_outside_its_session_fails_the_case() {
    run_resource_case(&Adapter::GlobalRuns, case("action-per-row-policy")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: run-channel-new-session: status")]
async fn a_run_channel_outside_its_session_fails_the_case() {
    run_resource_case(&Adapter::GlobalRunChannels, case("action-per-row-policy")).await;
}

/// A second sign-in on the same browser starts a new login session, also for the same actor:
/// the earlier run's poll and channel then answer as for an unknown run (D132). The case's
/// `restart` drops the whole cookie jar, so it cannot show this.
#[laravel::test]
async fn a_new_sign_in_on_the_same_cookie_loses_the_run() {
    let case = ResourceCase::load(case("action-per-row-policy"));
    let app = Adapter::Sound.application(&case).await;
    let manager = &case.actors["manager"];
    let first = Adapter::Sound.sign_in(&app, &case, manager).await.remove(0);
    app.post("/_xk/table/items/selection")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .with_cookies_from(&first)
        .json(serde_json::json!({"op": "all"}))
        .await
        .assert_ok();
    let started: Value = app
        .post("/_xk/table/items/actions/publish-selected")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .with_cookies_from(&first)
        .json(serde_json::json!({"background": false, "fields": {}}))
        .await
        .assert_ok()
        .json();
    let run = started["runId"].as_str().expect("a run id").to_owned();
    let poll = format!("/_xk/table/items/actions/runs/{run}");
    let channel = serde_json::json!({"channel_name": format!("private-xk.run.{run}"),
        "socket_id": "1234.5678"});
    app.get(&poll)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .with_cookies_from(&first)
        .await
        .assert_ok();
    let again = app
        .post(super::SIGN_IN.replace("{actor}", &manager.name_in_case))
        .with_cookies_from(&first)
        .await;
    again.assert_ok();
    app.get(&poll)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .with_cookies_from(&again)
        .await
        .assert_status(404);
    app.post("/broadcasting/auth")
        .header("Accept", "application/json")
        .with_cookies_from(&again)
        .json(channel)
        .await
        .assert_status(403);
}

#[laravel::test]
async fn security_headers_d133() {
    run_resource_case(&Adapter::Sound, case("security-headers")).await;
}

#[laravel::test]
#[should_panic(expected = "page: header Cache-Control None")]
async fn security_headers_missing_fail_the_case() {
    run_resource_case(&Adapter::NoSecurityHeaders, case("security-headers")).await;
}

#[laravel::test]
#[should_panic(expected = "json-no-csrf: status 200, expected 419")]
async fn a_call_without_csrf_fails_d225() {
    run_resource_case(&Adapter::XkWithoutCsrf, case("security-headers")).await;
}

/// D230: a sign-out that skips the CSRF check fails the case.
#[laravel::test]
#[should_panic(expected = "sign-out-no-csrf: status 303, expected 419")]
async fn a_sign_out_without_csrf_fails_d230() {
    run_resource_case(&Adapter::SignOutWithoutCsrf, case("security-headers")).await;
}

#[laravel::test]
#[should_panic(expected = "page: the CSP is not strict: script-src has no wildcard")]
async fn a_loose_csp_fails_the_case() {
    run_resource_case(&Adapter::LooseCsp, case("security-headers")).await;
}

#[laravel::test]
#[should_panic(expected = "page: header Access-Control-Allow-Origin")]
async fn a_cors_grant_fails_the_case() {
    run_resource_case(&Adapter::CorsGrant, case("security-headers")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: preflight-xk: header Access-Control-Allow-Credentials")]
async fn a_preflight_grant_fails_the_case() {
    run_resource_case(&Adapter::PreflightGrant, case("security-headers")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: json-no-header: header Referrer-Policy None")]
async fn a_bare_refusal_fails_the_case() {
    run_resource_case(&Adapter::HeadersAfterGate, case("security-headers")).await;
}

/// D169 item 2: CSRF before the session gives the cookieless call another status.
#[laravel::test]
#[should_panic(expected = "admin: json-cookieless: status 419, expected 401")]
async fn csrf_before_the_session_fails_the_case_d169() {
    run_resource_case(&Adapter::CsrfBeforeSession, case("security-headers")).await;
}

/// D169 item 1: the `null` origin is never granted.
#[laravel::test]
#[should_panic(expected = "admin: json-null-origin: header Access-Control-Allow-Origin")]
async fn a_null_origin_grant_fails_the_case_d169() {
    run_resource_case(&Adapter::NullOriginGrant, case("security-headers")).await;
}

/// D168: a page of the signed-out session must redirect to the sign-in page.
#[laravel::test]
#[should_panic(expected = "admin: page-signed-out: status 401, expected 302")]
async fn a_signed_out_page_without_the_redirect_fails_the_case_d168() {
    run_resource_case(&Adapter::SignedOutPage401, case("security-headers")).await;
}

#[laravel::test]
#[should_panic(expected = "page: header X-Robots-Tag None")]
async fn pages_without_robots_rules_fail_the_case() {
    run_resource_case(&Adapter::NoDocumentHead, case("security-headers")).await;
}

#[laravel::test]
async fn media_cells_d165() {
    run_resource_case(&Adapter::Sound, case("media-cells")).await;
}

/// D165 item 2: a media column for an actor with the column's `see` alone fails the case.
#[laravel::test]
#[should_panic(expected = "viewer: page /items: leak")]
async fn media_cells_without_both_abilities_fail_the_case_d165() {
    run_resource_case(&Adapter::BlocksUnfiltered, case("media-cells")).await;
}

#[laravel::test]
async fn signed_media_cells_d210() {
    run_resource_case(&Adapter::Sound, case("signed-media-cells")).await;
}

/// D210: media cells sent with the plain endpoint URL in a signed case fail the case.
#[laravel::test]
#[should_panic(expected = "manager: signed-png: status 404, expected 200")]
async fn unsigned_media_cells_fail_the_case_d210() {
    run_resource_case(&Adapter::CellsUnsigned, case("signed-media-cells")).await;
}

/// D210: a media cell for an actor without `media.see` fails the case.
#[laravel::test]
#[should_panic(expected = "viewer: list")]
async fn signed_media_cells_without_media_see_fail_the_case_d210() {
    run_resource_case(&Adapter::BlocksUnfiltered, case("signed-media-cells")).await;
}

/// D210: a rows answer carrying signed URLs without `no-store` fails the case.
#[laravel::test]
#[should_panic(expected = "manager: list")]
async fn stored_media_cell_rows_fail_the_case_d210() {
    run_resource_case(&Adapter::RowsStored, case("signed-media-cells")).await;
}

/// D246: whose views a call reads: the case actor, without a tenant (an access change keeps
/// the actor's views; the tenant binding is pinned by the adapter's own tests).
fn view_owner(actor: &CaseActor) -> xitekit_laravel_rust::views::ViewOwner {
    xitekit_laravel_rust::views::ViewOwner::new("case-actor", actor.id.to_string())
}

/// `{endpoint}/views` and `{endpoint}/views/{id}` (D246), on the table as authorized for the
/// actor.
pub(super) async fn views(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
    id: Option<&str>,
) -> laravel::Result<Response> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let scope = scope_of(case, actor, adapter);
    let all = rows(case, &scope).await?;
    let table = table(case, actor, adapter, &all);
    xitekit_laravel_rust::views::views_answer(
        &mut request,
        &table,
        &view_owner(actor),
        &xitekit_laravel_rust::views::DbViews,
        id,
    )
    .await
}

/// `GET {endpoint}/export` (D245): the rows of the actor's table under the same scope and
/// query (and the selection, read again through both), every one of them, as a file.
pub(super) async fn export(
    adapter: Adapter,
    case: &ResourceCase,
    request: Request,
) -> laravel::Result<Response> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let scope = scope_of(case, actor, adapter);
    let all = rows(case, &scope).await?;
    let table = table(case, actor, adapter, &all);
    let export =
        xitekit_laravel_rust::export_request(&request, &table, &actor.id.to_string()).await?;
    let selected = if export.selection {
        Some(stored_selection(&request, &table, actor)?)
    } else {
        None
    };
    let mut listed: Vec<&Map<String, Value>> = all
        .iter()
        .filter(|row| matches(case, adapter, &table, &export.query, row))
        .filter(|row| {
            selected
                .as_ref()
                .is_none_or(|selected| selected.is_selected(&Key::from(row_id(case, row))))
        })
        .collect();
    let total = listed.len() as u64;
    export.check_count(&table, total)?;
    ordered(case, &table, &export.query, &mut listed);
    let mut built = Vec::new();
    for row in listed {
        built.push(
            cells(
                case,
                &table,
                actor,
                adapter,
                &request,
                row,
                row_id(case, row),
            )
            .await?,
        );
    }
    let mut file = export.file(&table)?;
    file.push(&TableData::new(built, export.query.meta(total)))
        .map_err(|error| laravel::Error::new(500, error))?;
    Ok(export.answer(file))
}

//! The SEC-1 table cases (subject `table`: `access/scoping`, `access/masked-sort-blocked`,
//! `access/relation-counts`): the case's `input.table` on xitekit's `Table`, authorized for the
//! signed-in actor, its rows read inside the case scope and answered through `table_query`,
//! `Table::row_confirm`, `Table::visible_data` and `render(Page::table(..))`, as in an
//! application.

use std::cmp::Ordering;

use laravel::db::{self, col};
use laravel::http::{IntoResponse, Json, Request, Response, StatusCode};
use serde_json::{Map, Value};
use xitekit_core::{
    Cell, CellValue, Column, Command, Filter, FilterInput, FilterStrategy, LocalHref, Mask, Money,
    Page, Phone, Row, Scalar, SearchNormalizer, SearchSpec, Table, TableData, TableQuery,
    TextFormat,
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

fn column_spec<'v>(case: &'v ResourceCase, name: &str) -> Option<&'v Value> {
    spec(case)["columns"]
        .as_array()?
        .iter()
        .find(|column| column["name"] == name)
}

/// The case table for `actor` (before `authorize`): select filters list the values of the
/// actor's own rows.
fn table(
    case: &ResourceCase,
    actor: &CaseActor,
    adapter: Adapter,
    rows: &[Map<String, Value>],
) -> Table {
    let input = spec(case);
    // A masked column is never sorted, filtered or searched by (§6a.3): declaring it so fails
    // the table, so the declarations leave it out for this actor.
    let masked: Vec<&str> = input["columns"]
        .as_array()
        .expect("table columns")
        .iter()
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
        let name = column["name"].as_str().expect("column name");
        let mut built = match (column["type"].as_str(), column["format"].as_str()) {
            (Some("text"), Some(format)) => Column::formatted(
                name,
                serde_json::from_value::<TextFormat>(Value::from(format)).expect("a text format"),
            ),
            (Some("text"), None) => Column::text(name),
            (Some("badge"), _) => Column::badge(name),
            (Some("relation"), _) if column["count"] == true => Column::relation_count(name),
            (other, _) => panic!("the adapter does not build `{other:?}` columns yet"),
        };
        if let Some(title) = column["title"].as_str() {
            built = built.title(title);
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
            if column["searchable"] == true {
                built = built.searchable();
            }
        }
        table = table.column(built);
    }
    for filter in input["filters"].as_array().into_iter().flatten() {
        let name = filter["name"].as_str().expect("filter name");
        let over = filter["column"].as_str().expect("filter column");
        if masked.contains(&over) {
            continue;
        }
        let column = column_spec(case, over).expect("a filter over a declared column");
        let mut built = match filter["type"].as_str() {
            Some("select") => options(column, rows)
                .into_iter()
                .fold(Filter::select(name), |built, (value, label)| {
                    built.option(value, label)
                }),
            Some("text") => Filter::text(name),
            other => panic!("the adapter does not build `{other:?}` filters yet"),
        };
        if let Some(title) = column["title"].as_str() {
            built = built.title(title);
        }
        if filter["strategy"] == "exact" {
            built = built.strategy(FilterStrategy::Exact);
        }
        table = table.filter(built);
    }
    if let Some(search) = input
        .get("search")
        .filter(|search| search["enabled"] == true)
    {
        let mut built = SearchSpec::fields(open(texts(&search["fields"])));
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
    if let Some(per_page) = input["perPage"].as_u64() {
        table = table.per_page(u32::try_from(per_page).expect("perPage"));
    }
    for command in input["commands"].as_array().into_iter().flatten() {
        assert_eq!(
            (command["scope"].as_str(), command["kind"].as_str()),
            (Some("row"), Some("action")),
            "the adapter builds row actions only"
        );
        let mut built = Command::row_action(
            command["key"].as_str().expect("command key"),
            command["title"].as_str().expect("command title"),
        );
        if let Some(ability) = command["ability"].as_str() {
            built = built.can(ability);
        }
        table = table.command(built);
    }
    table.authorize(actor.abilities.as_slice())
}

/// A row of the case table as plain JSON values (integers, strings, null).
fn values(row: &db::AnyRow) -> laravel::Result<Map<String, Value>> {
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
    table: &Table,
    query: &TableQuery,
    row: &Map<String, Value>,
) -> bool {
    let filters = query.filters.iter().all(|(name, input)| {
        let column = spec(case)["filters"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|filter| filter["name"] == name.as_str())
            .and_then(|filter| filter["column"].as_str())
            .and_then(|column| column_spec(case, column))
            .map(source)
            .expect("an applied filter is declared");
        let stored = row.get(column).and_then(as_text);
        match input {
            FilterInput::Text(text) => stored.as_deref() == Some(text.as_str()),
            FilterInput::Choice(Scalar::String(choice)) => stored.as_deref() == Some(choice),
            other => panic!("the adapter does not apply {other:?}"),
        }
    });
    let search = table.search.as_ref();
    let fields = search
        .and_then(|search| search.fields.clone())
        .unwrap_or_default();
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
fn money_text(amount: &str, currency: &str) -> String {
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
fn phone_cell(number: &str) -> Cell {
    let (country, formatted) =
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
        };
    let mut cell =
        Cell::new(CellValue::Phone(Phone::new(number, country))).format(TextFormat::Phone);
    cell.formatted = Some(formatted);
    cell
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
    let link = &column["link"];
    let see = link["see"].as_str();
    let href = if see.is_none_or(|see| actor.can(see)) || adapter == Adapter::NoSee {
        let page = LocalHref::new(link["page"].as_str().expect("link page"));
        let filter = link["filter"].as_str().expect("link filter");
        // The case declares no table for the related page, so this stands in for it. An
        // application passes its real related table, built and authorized for the actor:
        // that drops the link when the actor is not sent the filter.
        Table::new("related")
            .filter(Filter::number(filter))
            .authorize(actor.abilities.as_slice())
            .related_href(&page, filter, key)
            .map_err(|error| laravel::Error::new(500, error))?
    } else {
        None
    };
    Ok(Cell::count(
        u32::try_from(count).expect("a small count"),
        href,
    ))
}

async fn cells(
    case: &ResourceCase,
    actor: &CaseActor,
    adapter: Adapter,
    row: &Map<String, Value>,
    key: i64,
) -> laravel::Result<Row> {
    let mut built = Row::new(key);
    for column in spec(case)["columns"].as_array().expect("table columns") {
        let name = column["name"].as_str().expect("column name");
        let stored = row.get(source(column)).cloned().unwrap_or(Value::Null);
        let cell = if let Some(mask) = masked_for(column, actor, adapter) {
            mask.cell(&stored)
        } else if column["count"] == true {
            count_cell(case, column, actor, adapter, key).await?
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
    let actor = actor(request, case)?;
    let scope = if case.scope.is_some() {
        scope_conditions(case, actor, adapter)
    } else {
        Vec::new()
    };
    let all = rows(case, &scope).await?;
    let table = table(case, actor, adapter, &all);
    let query = xitekit_laravel_rust::table_query(request, &table)?;
    let mut listed: Vec<&Map<String, Value>> = all
        .iter()
        .filter(|row| matches(case, &table, &query, row))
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
    let key = case.resource.key.as_str();
    for sort in query.sort.iter().rev() {
        let source = column_spec(case, &sort.key).map_or(sort.key.as_str(), source);
        listed.sort_by(|a, b| {
            let order = compare(a.get(source), b.get(source));
            if sort.descending {
                order.reverse()
            } else {
                order
            }
        });
    }
    let total = listed.len() as u64;
    let buttons = table.row_button_keys();
    let mut built = Vec::new();
    for row in listed
        .into_iter()
        .skip(usize::try_from(query.offset()).unwrap_or(usize::MAX))
        .take(usize::try_from(query.per_page).unwrap_or(usize::MAX))
    {
        let id = row[key].as_i64().expect("an integer key");
        let mut row = cells(case, actor, adapter, row, id).await?;
        if !buttons.is_empty() {
            row = row.buttons(buttons.clone());
        }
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
    let data = TableData::new(built, query.meta(total));
    // Only a plain-JSON call gets the data alone; a visit or a document gets the page.
    if Client::of(request) != Client::Json {
        return Ok(xitekit_laravel_rust::render(Page::table(table, data)).into_response());
    }
    Ok(Json(
        table
            .visible_data(&data)
            .map_err(|error| laravel::Error::new(500, error))?,
    )
    .into_response())
}

/// `POST {table.endpoint}/reorder`: through `reorder_request`, which answers `404` for a table
/// without `sortableRows` (D93) whoever asks.
pub(super) async fn reorder(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
) -> laravel::Result<StatusCode> {
    let actor = actor(&request, case)?;
    let scope = if case.scope.is_some() {
        scope_conditions(case, actor, adapter)
    } else {
        Vec::new()
    };
    let all = rows(case, &scope).await?;
    let table = table(case, actor, adapter, &all);
    let records = Records {
        case,
        conditions: scope,
    };
    // The cases' tables declare no order column, so this is never reached.
    let _reorder = xitekit_laravel_rust::reorder_request(&mut request, &table, &records).await?;
    Err(laravel::abort_with(403, "Forbidden"))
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

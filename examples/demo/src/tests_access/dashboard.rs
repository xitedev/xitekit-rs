//! The SEC-1 dashboard case (subject `dashboard`: `access/dashboard-widgets`): the case's
//! `input.dashboard` on xitekit's `Dashboard`, authorized for the signed-in actor, its figures
//! counted inside the case scope, and its lazy widgets and the owner-scoped modal form served
//! as an application serves them: the `X-Xitekit` check first (`RequireXitekitHeader`), then
//! the widget or owner lookup (`404`), then the `see` ability (`403`), on every load.

use std::time::Duration;

use laravel::db::{self, Values, col};
use laravel::http::{IntoResponse, Json, Request, Response};

use laravel::testing::MakesHttpRequests;
use serde_json::{Map, Value};
use xitekit_core::{
    ChartData, ChartKind, ChartWidgetResponse, Column, Command, Currency, Dashboard, Decimal,
    FieldType, Form, FormRef, Money, NoRecords, OptionsResponse, Page, ResolveResponse, Row,
    SaveResponse, SaveStatus, SelectOption, StatContent, Table, TableData, TableWidgetResponse,
    TextFormat, ValidationError, Widget,
};
use xitekit_laravel_rust::testing::cases::{
    CaseActor, ResourceCase, ResourceCaseBackend, run_resource_case,
};

use super::form::{column_value, is_upload, uploads};
use super::{Adapter, actor, case, rule_errors, scope_conditions, scoped, sent_shape_error, slug};

fn no_store(mut response: Response) -> Response {
    response.headers_mut().insert(
        laravel::http::header::CACHE_CONTROL,
        laravel::http::HeaderValue::from_static("no-store"),
    );
    response
}

fn spec(case: &ResourceCase) -> &Value {
    &case.input["dashboard"]
}

fn can(actor: &CaseActor, ability: Option<&str>) -> bool {
    ability.is_none_or(|ability| actor.abilities.iter().any(|held| held == ability))
}

/// The case resource's rows in the actor's scope that meet a widget's `where`. The scope is in
/// SQL; the case's few rows are then filtered in memory, where an application puts the `where`,
/// order and limit in the query too.
async fn scoped_rows(
    case: &ResourceCase,
    actor: &CaseActor,
    adapter: Adapter,
    conditions_of: &Value,
) -> laravel::Result<Vec<serde_json::Map<String, Value>>> {
    let mut rows = Vec::new();
    let query = scoped(
        &case.resource.table,
        &scope_conditions(case, actor, adapter),
    )
    .order_by(col(case.resource.key.as_str()).asc())
    .into_query()
    .select()
    .await?;
    for row in &query {
        let mut values = serde_json::Map::new();
        for column in row.column_names() {
            let value = match row.try_get::<Option<i64>>(column) {
                Ok(number) => number.map_or(Value::Null, Value::from),
                Err(_) => row
                    .try_get::<Option<String>>(column)?
                    .map_or(Value::Null, Value::String),
            };
            values.insert(column.to_owned(), value);
        }
        let meets = conditions_of
            .as_array()
            .into_iter()
            .flatten()
            .all(|condition| {
                let column = condition["column"].as_str().expect("where column");
                condition["in"]
                    .as_array()
                    .is_some_and(|allowed| allowed.contains(&values[column]))
            });
        if meets {
            rows.push(values);
        }
    }
    Ok(rows)
}

/// An embedded stat's figure: `count`, or `sum` of a decimal column in one currency.
async fn stat_value(
    case: &ResourceCase,
    actor: &CaseActor,
    adapter: Adapter,
    value: &Value,
) -> laravel::Result<StatContent> {
    let rows = scoped_rows(case, actor, adapter, &value["where"]).await?;
    Ok(match value["fn"].as_str() {
        Some("count") => StatContent::number(rows.len()),
        Some("sum") => {
            let column = value["column"].as_str().expect("sum column");
            let total: Decimal = rows
                .iter()
                .map(|row| {
                    row[column]
                        .as_str()
                        .and_then(|amount| amount.parse::<Decimal>().ok())
                        .expect("a decimal amount")
                })
                .sum();
            let currency: Currency =
                serde_json::from_value(value["currency"].clone()).expect("a sum currency");
            StatContent::number(Money::new(total, currency).expect("a money total"))
        }
        other => panic!("the adapter does not compute `{other:?}`"),
    })
}

fn refresh(widget: &Value) -> Option<Duration> {
    widget["refreshMs"].as_u64().map(Duration::from_millis)
}

fn lazy_chart(widget: &Value) -> Widget {
    let kind: ChartKind = serde_json::from_value(widget["chart"].clone()).expect("a chart kind");
    let mut built = Widget::lazy_chart(
        widget["id"].as_str().expect("widget id"),
        widget["title"].as_str().expect("chart title"),
        kind,
        widget["url"].as_str().expect("chart url"),
    );
    if let Some(interval) = refresh(widget) {
        built = built.refresh_every(interval);
    }
    built
}

/// The case table as the widget `widget` shows it at `endpoint` (a detail widget's, with the
/// record key filled in), sortable when the widget enables `reorder`.
pub(super) fn widget_table_at(case: &ResourceCase, widget: &Value, endpoint: &str) -> Table {
    let input = &case.input["table"];
    let id = widget["tableId"]
        .as_str()
        .or_else(|| widget["id"].as_str())
        .expect("tableId");
    let mut table = Table::new(id)
        .endpoint(endpoint)
        .title(input["title"].as_str().expect("table title"));
    // The widget lists the table's plain columns, as the cases pin its answer.
    let plain = |column: &&Value| column.get("see").is_none() && column.get("sensitive").is_none();
    for column in input["columns"]
        .as_array()
        .expect("table columns")
        .iter()
        .filter(plain)
    {
        let name = column["name"].as_str().expect("column name");
        if column["type"] == "drag_handle" {
            table = table.column(Column::drag_handle(name));
            continue;
        }
        let mut built = match column["format"].as_str() {
            Some(format) => Column::formatted(
                name,
                serde_json::from_value::<TextFormat>(Value::from(format)).expect("a text format"),
            ),
            None => Column::text(name),
        };
        if let Some(title) = column["title"].as_str() {
            built = built.title(title);
        }
        if column["sortable"] == true {
            built = built.sortable();
        }
        table = table.column(built);
    }
    let sort = &input["sort"];
    let allowed: Vec<&str> = sort["allowed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    table = table.sort(sort["default"].as_str().expect("sort default"), allowed);
    // As declared for the resource, whatever the actor may do (D93).
    if let Some(order) = order_column(case).filter(|_| widget["features"]["reorder"] == true) {
        table = table.sortable_rows_by(order);
    }
    table.per_page(u32::try_from(input["perPage"].as_u64().expect("perPage")).expect("perPage"))
}

/// The recent-items table of the table widget, with its id (`tableId`, D17).
fn widget_table(case: &ResourceCase, widget: &Value) -> Table {
    widget_table_at(
        case,
        widget,
        widget["endpoint"].as_str().expect("widget table endpoint"),
    )
}

fn order_column(case: &ResourceCase) -> Option<&str> {
    case.input["table"]["reorder"]["column"].as_str()
}

fn widget_spec<'c>(case: &'c ResourceCase, id: &str) -> Option<&'c Value> {
    spec(case)["widgets"]
        .as_array()?
        .iter()
        .find(|widget| widget["id"] == id)
}

/// The page command of `button` (D100), gated by its `see`.
fn command(button: &Value, adapter: Adapter) -> Command {
    let declared = &button["button"];
    let key = declared["key"].as_str().expect("button key");
    let title = declared["title"].as_str().expect("button title");
    let built = match declared["kind"].as_str() {
        Some("link") => Command::link(key, title, declared["href"].as_str().expect("href"))
            .icon_from_payload(declared["icon"].as_str()),
        Some("modal") => {
            let modal = &declared["modal"];
            let mut form = FormRef::new(modal["form"].as_str().expect("modal form"))
                .endpoint(modal["endpoint"].as_str().expect("modal endpoint"));
            if modal["keyless"] == true {
                form = form.keyless();
            }
            Command::global_modal(key, title, form).icon_from_payload(declared["icon"].as_str())
        }
        other => panic!("the adapter does not build `{other:?}` page commands"),
    };
    match button["see"].as_str().filter(|_| adapter != Adapter::NoSee) {
        Some(see) => built.can(see),
        None => built,
    }
}

/// `GET {dashboard.url}`: the dashboard for the actor. Gated widgets and commands are absent
/// for an actor without their `see`; embedded figures are counted inside the actor's scope;
/// lazy widgets carry only their URL.
pub(super) async fn page(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
) -> laravel::Result<Response> {
    let access = actor(adapter, request, case).await?;
    let actor = &*access;
    let input = spec(case);
    let mut dashboard = Dashboard::new(input["id"].as_str().expect("dashboard id"))
        .title(input["title"].as_str().expect("dashboard title"))
        .grid(u8::try_from(input["grid"]["cols"].as_u64().expect("grid cols")).expect("cols"));
    for button in input["buttons"].as_array().into_iter().flatten() {
        dashboard = dashboard.button(command(button, adapter));
    }
    for widget in input["widgets"].as_array().expect("widgets") {
        let id = widget["id"].as_str().expect("widget id");
        if !columns_visible(case, actor, adapter, widget) {
            continue;
        }
        let mut built = match (widget["type"].as_str(), widget.get("url")) {
            (Some("stat"), None) => {
                // An embedded figure is computed only for an actor who may see it.
                if !can(actor, widget["see"].as_str()) && adapter != Adapter::NoSee {
                    continue;
                }
                Widget::stat_content(
                    id,
                    widget["label"].as_str().expect("stat label"),
                    stat_value(case, actor, adapter, &widget["value"]).await?,
                )
            }
            (Some("stat"), Some(url)) => {
                let mut built = Widget::lazy_stat(
                    id,
                    widget["label"].as_str().expect("stat label"),
                    url.as_str().expect("stat url"),
                );
                if let Some(interval) = refresh(widget) {
                    built = built.refresh_every(interval);
                }
                built
            }
            (Some("chart"), Some(_)) => lazy_chart(widget),
            (Some("table"), Some(url)) => {
                let mut built = Widget::lazy_table(id, url.as_str().expect("url"))
                    .title(widget["title"].as_str().expect("table title"));
                if widget["features"]["reorder"] == true {
                    let order = order_column(case).expect("a reorderable table");
                    built = built.features(
                        xitekit_core::TableFeatures::new()
                            .reorder_for(&widget_table(case, widget), order),
                    );
                }
                built
            }
            other => panic!("the adapter does not build `{other:?}` widgets"),
        };
        if let Some(span) = widget["span"].as_u64() {
            built = built.span(u8::try_from(span).expect("span"));
        }
        if let Some(see) = widget["see"].as_str().filter(|_| adapter != Adapter::NoSee) {
            built = built.can(see);
        }
        dashboard = dashboard.widget(built);
    }
    let dashboard = dashboard.authorize(actor.abilities.as_slice());
    Ok(xitekit_laravel_rust::render(Page::dashboard(dashboard)).into_response())
}

/// D78 item 8, D167: whether the actor may see, unmasked, every column the widget's figures
/// read (its `groupBy`, `where` and summed columns).
fn columns_visible(
    case: &ResourceCase,
    actor: &CaseActor,
    adapter: Adapter,
    widget: &Value,
) -> bool {
    if adapter == Adapter::WidgetsIgnoreColumns {
        return true;
    }
    let value = &widget["value"];
    let read = std::iter::once(&widget["groupBy"]["column"])
        .chain(
            value["where"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|condition| &condition["column"]),
        )
        .chain(std::iter::once(&value["column"]))
        .filter_map(Value::as_str);
    let columns = case.input["table"]["columns"].as_array();
    read.into_iter().all(|name| {
        let Some(column) = columns
            .into_iter()
            .flatten()
            .find(|column| column["name"] == name)
        else {
            // Not a table column (the scope or key column a figure filters on): no `see` or
            // mask to inherit.
            return true;
        };
        can(actor, column["see"].as_str())
            && column.get("sensitive").is_none_or(|sensitive| {
                sensitive["unmask"]
                    .as_str()
                    .is_some_and(|unmask| can(actor, Some(unmask)))
            })
    })
}

/// `GET /_xk/dashboard/{dashboard}/widgets/{id}`: a lazy widget's figures. An unknown widget
/// is `404`, a widget the actor may not see `403` (a URL on the wire is not a grant), then the
/// figures inside the actor's scope.
pub(super) async fn widget(
    adapter: Adapter,
    case: &ResourceCase,
    request: Request,
    page: &str,
    id: &str,
) -> laravel::Result<Response> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    // A widget belongs to its own dashboard: another dashboard's URL never reaches it (nor its
    // gate).
    if spec(case)["id"] != page {
        return Err(xitekit_laravel_rust::not_found());
    }
    let Some(widget) = widget_spec(case, id).filter(|widget| widget.get("url").is_some()) else {
        return Err(xitekit_laravel_rust::not_found());
    };
    if (!can(actor, widget["see"].as_str()) && adapter != Adapter::NoSee)
        || !columns_visible(case, actor, adapter, widget)
    {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    match widget["type"].as_str() {
        Some("stat") => {
            let figure = stat_value(case, actor, adapter, &widget["value"]).await?;
            let mut answer =
                xitekit_laravel_rust::stat_answer(&figure, refresh(widget).unwrap_or_default())?;
            if adapter == Adapter::FiguresCachedPrivately {
                answer.headers_mut().insert(
                    laravel::http::header::CACHE_CONTROL,
                    laravel::http::HeaderValue::from_static("private, max-age=59"),
                );
            }
            Ok(answer)
        }
        Some("chart") => {
            let group = &widget["groupBy"];
            let column = group["column"].as_str().expect("groupBy column");
            let rows = scoped_rows(case, actor, adapter, &Value::Null).await?;
            let labels: Vec<&str> = group["values"]
                .as_array()
                .expect("groupBy values")
                .iter()
                .filter_map(Value::as_str)
                .collect();
            let values: Vec<usize> = labels
                .iter()
                .map(|label| rows.iter().filter(|row| row[column] == *label).count())
                .collect();
            let series = &widget["series"];
            let data = ChartData::categories(labels.clone()).values(
                series["key"].as_str().expect("series key"),
                series["label"].as_str().expect("series label"),
                values,
            );
            let answer = ChartWidgetResponse::for_widget(&lazy_chart(widget), data);
            xitekit_laravel_rust::chart_answer(&answer, refresh(widget).unwrap_or_default())
        }
        Some("table") => {
            let table = widget_table(case, widget);
            // The widget enables no features: every table parameter is ignored as `disabled`.
            let query = xitekit_laravel_rust::table_widget_query(&request, &table, None)?;
            // The case's widget sorts by `-id` only: newest key first.
            let mut rows = scoped_rows(case, actor, adapter, &Value::Null).await?;
            assert_eq!(
                table.sort.as_ref().and_then(|sort| sort.default.as_deref()),
                Some("-id")
            );
            rows.reverse();
            let total = rows.len() as u64;
            let built: Vec<Row> = rows
                .iter()
                .take(usize::try_from(query.per_page).unwrap_or(usize::MAX))
                .map(|row| {
                    let key = row[case.resource.key.as_str()]
                        .as_i64()
                        .expect("an integer key");
                    Row::new(key).cell("id", xitekit_core::Cell::new(key)).cell(
                        "name",
                        xitekit_core::Cell::new(row["name"].as_str().expect("a name")),
                    )
                })
                .collect();
            // Rows of the actor's scope: never stored (docs/dashboard.md).
            Ok(no_store(
                Json(TableWidgetResponse::new(
                    table,
                    TableData::new(built, query.meta(total)),
                ))
                .into_response(),
            ))
        }
        other => panic!("the adapter does not answer `{other:?}` widgets"),
    }
}

/// `POST {widget.endpoint}/reorder` (D92, D136): checked like a page table's reorder
/// (`reorder_request`: `400`s, `404` without `sortableRows`, `404` for the whole call when a
/// key is outside the actor's scope), then the widget's `see` and the reorder ability (`403`),
/// then the order values of the named rows reassigned inside the scope.
pub(super) async fn reorder(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
    endpoint: &str,
) -> laravel::Result<laravel::http::StatusCode> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let widget = spec(case)["widgets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|widget| widget["endpoint"] == endpoint)
        .ok_or_else(xitekit_laravel_rust::not_found)?;
    let table = widget_table(case, widget);
    let conditions = scope_conditions(case, actor, adapter);
    let records = super::Records {
        case,
        conditions: conditions.clone(),
    };
    let reorder = xitekit_laravel_rust::reorder_request(&mut request, &table, &records).await?;
    let ability = case.input["table"]["reorder"]["ability"].as_str();
    let may_see = can(actor, widget["see"].as_str()) || adapter == Adapter::NoSee;
    if !may_see || !can(actor, ability) {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    move_rows(case, &conditions, &reorder, None).await?;
    Ok(laravel::http::StatusCode::NO_CONTENT)
}

/// Reassigns the order values of the rows a valid reorder call names, inside the actor's scope.
/// With `record` (the actor's scope conditions and a record key), the record must still be in
/// that scope inside the same transaction, or nothing moves (`404`).
pub(super) async fn move_rows<R>(
    case: &ResourceCase,
    conditions: &[(String, serde_json::Value)],
    reorder: &xitekit_laravel_rust::Reorder<R>,
    record: Option<(&[(String, serde_json::Value)], i64)>,
) -> laravel::Result<()> {
    let order = order_column(case).expect("a reorderable table");
    let key_column = case.resource.key.as_str();
    let table_name = case.resource.table.as_str();
    let key_of = |key: &xitekit_core::Key| match key {
        xitekit_core::Key::Int(id) => Some(id.get()),
        xitekit_core::Key::Str(text) => match xitekit_core::Key::from_url(text) {
            Some(xitekit_core::Key::Int(id)) => Some(id.get()),
            _ => None,
        },
    };
    // Read and move in one transaction, every statement inside the actor's scope: a row that
    // left the scope since `reorder_request` reached it is not moved.
    laravel::db::transaction(async |_| {
        if let Some((scope, id)) = record
            && scoped(table_name, scope)
                .filter(col(key_column).eq(id))
                .count()
                .await?
                == 0
        {
            return Err(xitekit_laravel_rust::not_found());
        }
        // Every row of the scope by position, then key: the neighbours of `up` and `down`.
        let rows: Vec<(i64, i64)> = scoped(table_name, conditions)
            .order_by(col(order).asc())
            .order_by(col(key_column).asc())
            .into_query()
            .select()
            .await?
            .iter()
            .map(|row| Ok((row.try_get::<i64>(key_column)?, row.try_get::<i64>(order)?)))
            .collect::<laravel::Result<_>>()?;
        let mut moves: Vec<(i64, i64)> = Vec::new();
        match reorder.request() {
            xitekit_core::ReorderRequest::Order(keys) => {
                let keys: Vec<i64> = keys.iter().filter_map(key_of).collect();
                let mut positions: Vec<i64> = rows
                    .iter()
                    .filter(|(key, _)| keys.contains(key))
                    .map(|(_, position)| *position)
                    .collect();
                if positions.len() != keys.len() {
                    return Err(xitekit_laravel_rust::not_found());
                }
                positions.sort_unstable();
                moves.extend(keys.into_iter().zip(positions));
            }
            xitekit_core::ReorderRequest::Up(key) | xitekit_core::ReorderRequest::Down(key) => {
                let at = key_of(key)
                    .and_then(|key| rows.iter().position(|(row, _)| *row == key))
                    .ok_or_else(xitekit_laravel_rust::not_found)?;
                let up = matches!(reorder.request(), xitekit_core::ReorderRequest::Up(_));
                let neighbour = if up {
                    at.checked_sub(1)
                } else {
                    Some(at + 1).filter(|next| *next < rows.len())
                };
                if let Some(neighbour) = neighbour {
                    moves.push((rows[at].0, rows[neighbour].1));
                    moves.push((rows[neighbour].0, rows[at].1));
                }
            }
            other => panic!("the adapter does not move `{other:?}`"),
        }
        for (key, position) in &moves {
            scoped(table_name, conditions)
                .filter(col(key_column).eq(*key))
                .update(laravel::db::Values::new().set(order, *position))
                .await?;
        }
        Ok(())
    })
    .await?;
    Ok(())
}

/// `GET /_xk/form/{form}/{owner}`: the owner-scoped modal form of a page command (D95, D100),
/// its endpoint naming that owner.
pub(super) async fn owner_form(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
    form: &str,
    owner: &str,
) -> laravel::Result<Response> {
    let access = actor(adapter, request, case).await?;
    let actor = &*access;
    let (button, owner) = owner_button(adapter, case, actor, form, owner)?;
    Ok(no_store(Json(owner_built(button, owner)).into_response()))
}

/// The owner-scoped button of `form` and the owner `owner` names, checked the same way on every
/// call of the form (D95 item 5, D147): an unknown owner, a non-canonical id (`010`, `1e1`) or
/// one the actor cannot reach is a bare `404`, before the command's `see` (`403`). The owner
/// comes from the path only, never from values or the query.
fn owner_button<'c>(
    adapter: Adapter,
    case: &'c ResourceCase,
    actor: &CaseActor,
    form: &str,
    owner: &str,
) -> laravel::Result<(&'c Value, i64)> {
    let Some(button) = spec(case)["buttons"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|button| button["form"]["id"] == form && button.get("owner").is_some())
    else {
        return Err(xitekit_laravel_rust::not_found());
    };
    let may = can(actor, button["see"].as_str()) || adapter == Adapter::NoSee;
    if adapter == Adapter::AbilityFirst && !may {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let declared = &button["owner"];
    // Only the canonical form of an id names it (`010` and `+10` are not team 10).
    let known = owner
        .parse::<i64>()
        .ok()
        .filter(|id| id.to_string() == owner || adapter == Adapter::OwnerAnyForm)
        .filter(|id| {
            declared["ids"]
                .as_array()
                .is_some_and(|ids| ids.contains(&Value::from(*id)))
        });
    let Some(owner) = known else {
        return Err(xitekit_laravel_rust::not_found());
    };
    // An owner out of reach answers exactly like an unknown one.
    if !reaches(case, actor, adapter, declared, owner) {
        if adapter == Adapter::TellsOwners {
            return Err(laravel::abort_with(404, "Not your team."));
        }
        return Err(xitekit_laravel_rust::not_found());
    }
    if !may {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    Ok((button, owner))
}

/// The owner check of a call other than the load: skipped by [`Adapter::OwnerLoadOnly`], which
/// re-checks only the ability there.
fn owner_call<'c>(
    adapter: Adapter,
    case: &'c ResourceCase,
    actor: &CaseActor,
    form: &str,
    owner: &str,
) -> laravel::Result<(&'c Value, i64)> {
    if adapter != Adapter::OwnerLoadOnly {
        return owner_button(adapter, case, actor, form, owner);
    }
    let button = spec(case)["buttons"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|button| button["form"]["id"] == form && button.get("owner").is_some())
        .ok_or_else(xitekit_laravel_rust::not_found)?;
    if !can(actor, button["see"].as_str()) {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let owner = owner
        .parse()
        .map_err(|_| xitekit_laravel_rust::not_found())?;
    Ok((button, owner))
}

/// The button's form for `owner`: the case form, its endpoint naming the owner.
fn owner_built(button: &Value, owner: i64) -> Form {
    let mut form: Form = serde_json::from_value(button["form"].clone()).expect("the case form");
    let base = form
        .endpoint
        .rsplit_once('/')
        .map(|(base, _)| base.to_owned())
        .expect("an owner endpoint");
    form.endpoint = format!("{base}/{owner}");
    form
}

/// `GET {base}/{owner}/options/{field}` (D147): an `async_select` of the form, no options here.
pub(super) async fn owner_options(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
    (form, owner, field): (&str, &str, &str),
) -> laravel::Result<Response> {
    let access = actor(adapter, request, case).await?;
    let actor = &*access;
    let (button, owner) = owner_call(adapter, case, actor, form, owner)?;
    let built = owner_built(button, owner);
    if !built
        .fields
        .iter()
        .any(|candidate| candidate.name == field && candidate.field_type == FieldType::AsyncSelect)
    {
        return Err(xitekit_laravel_rust::not_found());
    }
    Ok(no_store(
        Json(OptionsResponse::last(Vec::<SelectOption>::new())).into_response(),
    ))
}

/// `POST {base}/{owner}/resolve` (D147): no field of this form depends on another.
pub(super) async fn owner_resolve(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
    (form, owner): (&str, &str),
) -> laravel::Result<Response> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    owner_call(adapter, case, actor, form, owner)?;
    xitekit_laravel_rust::resolve_create_request(&mut request).await?;
    Ok(no_store(Json(ResolveResponse::empty()).into_response()))
}

/// `POST {base}/{owner}/validate` (D147): the field's rules, after the owner and the ability.
pub(super) async fn owner_validate(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
    (form, owner): (&str, &str),
) -> laravel::Result<Response> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let (button, owner) = owner_call(adapter, case, actor, form, owner)?;
    let built = owner_built(button, owner);
    let live = xitekit_laravel_rust::validate_create_request(&mut request).await?;
    let Some(field) = live.target(&built) else {
        return xitekit_laravel_rust::validate_answer(&live.field, &ValidationError::new());
    };
    let values = live.values_for_rules(&built, &Map::new());
    xitekit_laravel_rust::validate_answer(&field.name, &rule_errors(field, &values))
}

/// `POST {base}/{owner}/generate/{field}` (D147): a slug of the email.
pub(super) async fn owner_generate(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
    (form, owner, name): (&str, &str, &str),
) -> laravel::Result<Response> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let (button, owner) = owner_call(adapter, case, actor, form, owner)?;
    let built = owner_built(button, owner);
    let generation = xitekit_laravel_rust::generate_request(&mut request, &NoRecords).await?;
    let field = generation
        .request()
        .target(&built, name)
        .ok_or_else(xitekit_laravel_rust::not_found)?;
    let values = generation
        .request()
        .values_for_generator(&built, &Map::new());
    match generation.request().input(&built, &values, "email") {
        Ok(email) => xitekit_laravel_rust::generate_answer(field, slug(email)),
        Err(errors) => xitekit_laravel_rust::generate_invalid("email", &errors),
    }
}

/// `POST {base}/{owner}/upload/{field}` (D147): `Uploads::receive` after the owner and the
/// ability.
pub(super) async fn owner_upload(
    adapter: Adapter,
    case: &ResourceCase,
    request: Request,
    (form, owner, name): (&str, &str, &str),
) -> laravel::Result<Response> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let (button, owner) = owner_call(adapter, case, actor, form, owner)?;
    let built = owner_built(button, owner);
    let may_save = can(actor, button["see"].as_str());
    uploads(actor)
        .receive(&request, &built, name, may_save)
        .await
}

/// `POST {base}/{owner}` (D147): the rules of the written fields and the upload tokens
/// (`422`), then one row in `owner.store` with the owner from the path, answered exactly
/// `{status: "created"}`.
pub(super) async fn owner_save(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
    (form, owner): (&str, &str),
) -> laravel::Result<Response> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let (button, owner) = owner_call(adapter, case, actor, form, owner)?;
    let built = owner_built(button, owner);
    let save = xitekit_laravel_rust::save_lock(&mut request).await?;
    let values = save.values_for_rules(&built, &Map::new());
    let mut errors = ValidationError::new();
    let uploads = uploads(actor);
    let mut files = Vec::new();
    for field in built.fields.iter().filter(|field| field.is_written()) {
        let field_errors = if is_upload(field) {
            match uploads
                .sent(&request, &built, &field.name, &save.values)
                .await
            {
                Ok(sent) => {
                    files.extend(sent.into_iter().flatten());
                    ValidationError::new()
                }
                Err(refused) => refused,
            }
        } else {
            sent_shape_error(field, save.values.get(&field.name))
                .unwrap_or_else(|| rule_errors(field, &values))
        };
        for (name, messages) in field_errors.errors {
            for message in messages {
                errors = errors.error(name.clone(), message);
            }
        }
    }
    let store = &button["owner"]["store"];
    let column = store["column"].as_str().expect("owner.store.column");
    let written = save.values_to_write(&built, &Map::new());
    let mut row = Values::new();
    // The owner column is never a form value: the path names the owner (D147).
    for field in built
        .fields
        .iter()
        .filter(|field| field.is_written() && !is_upload(field) && field.name != column)
    {
        match column_value(written.get(&field.name).unwrap_or(&Value::Null), false) {
            Some(value) => row = row.set(field.name.as_str(), value),
            None if !errors.errors.contains_key(&field.name) => {
                let label = field.label.clone().unwrap_or_else(|| field.name.clone());
                errors = errors.error(field.name.clone(), format!("{label} is invalid."));
            }
            None => {}
        }
    }
    if !errors.is_empty() {
        return Err(xitekit_laravel_rust::invalid(&errors));
    }
    let owner = match save.values.get(column).and_then(Value::as_i64) {
        Some(sent) if adapter == Adapter::OwnerFromValues => sent,
        _ => owner,
    };
    let row = row.set(column, owner);
    let table = store["table"].as_str().expect("owner.store.table");
    // The row and the single use of its upload tokens commit together (D69 item 5).
    laravel::db::transaction(async |_| {
        db::table(table).insert(row).await?;
        uploads.consume(&request, &files).await?;
        Ok(())
    })
    .await?;
    Ok(Json(SaveResponse::new(SaveStatus::Created)).into_response())
}

/// Whether the actor reaches `owner`: the case scope's bypass ability, or the actor's own owner
/// attribute.
fn reaches(
    case: &ResourceCase,
    actor: &CaseActor,
    adapter: Adapter,
    declared: &Value,
    owner: i64,
) -> bool {
    let scope = case
        .scope
        .as_ref()
        .expect("an owner-scoped form needs a case scope");
    if adapter == Adapter::NoScope || can_bypass(scope, actor) {
        return true;
    }
    let attribute = declared["actor"].as_str().expect("owner actor attribute");
    actor.attribute(attribute).and_then(Value::as_i64) == Some(owner)
}

fn can_bypass(scope: &xitekit_laravel_rust::testing::cases::CaseScope, actor: &CaseActor) -> bool {
    scope
        .bypass
        .as_deref()
        .is_some_and(|bypass| can(actor, Some(bypass)))
}

#[laravel::test]
async fn dashboard_widgets_d100() {
    run_resource_case(&Adapter::Sound, case("dashboard-widgets")).await;
}

#[laravel::test]
async fn widget_reorder_d136() {
    run_resource_case(&Adapter::Sound, case("widget-reorder")).await;
}

#[laravel::test]
#[should_panic(expected = "outsider: order-own: status 204, expected 403")]
async fn a_widget_reorder_without_the_widgets_see_fails_the_case() {
    run_resource_case(&Adapter::NoSee, case("widget-reorder")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: order-forged: status 204, expected 404")]
async fn a_widget_reorder_outside_the_scope_fails_the_case() {
    run_resource_case(&Adapter::NoScope, case("widget-reorder")).await;
}

#[laravel::test]
async fn owner_form_calls_d147() {
    run_resource_case(&Adapter::Sound, case("owner-form-calls")).await;
}

/// Every call but the load is caught, not only the first one the run reaches.
#[laravel::test]
async fn owner_form_calls_checking_the_owner_on_the_load_only_fail_the_case() {
    fails_in(
        Adapter::OwnerLoadOnly,
        "owner-form-calls",
        &[
            "manager: options-other: status 200, expected 404",
            "manager: resolve-other: status 200, expected 404",
            "manager: validate-other: status 422, expected 404",
            "manager: generate-other: status 422, expected 404",
            "manager: upload-other: status 422, expected 404",
            "manager: save-other: status 422, expected 404",
            "manager: save-unknown: status 200, expected 404",
        ],
    )
    .await;
}

#[laravel::test]
#[should_panic(expected = "manager: save-leading-zero: status 200, expected 404")]
async fn an_owner_named_in_another_form_of_its_id_fails_the_case() {
    run_resource_case(&Adapter::OwnerAnyForm, case("owner-form-calls")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: effects: invitations row 2: team_id 20, expected 10")]
async fn an_owner_taken_from_the_saved_values_fails_the_case() {
    run_resource_case(&Adapter::OwnerFromValues, case("owner-form-calls")).await;
}

#[laravel::test]
#[should_panic(expected = "readonly: options-other: status 403, expected 404")]
async fn owner_form_calls_checking_the_ability_first_fail_the_case() {
    run_resource_case(&Adapter::AbilityFirst, case("owner-form-calls")).await;
}

/// A future's panic as a value, so one failing run can be checked for several problems.
struct CatchUnwind<F>(std::pin::Pin<Box<F>>);

impl<F: Future> Future for CatchUnwind<F> {
    type Output = Result<F::Output, Box<dyn std::any::Any + Send>>;

    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        let inner = self.0.as_mut();
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| inner.poll(cx))) {
            Ok(std::task::Poll::Ready(output)) => std::task::Poll::Ready(Ok(output)),
            Ok(std::task::Poll::Pending) => std::task::Poll::Pending,
            Err(panic) => std::task::Poll::Ready(Err(panic)),
        }
    }
}

/// Run the case with `adapter` and require every `expected` problem in its failure.
async fn fails_with(adapter: Adapter, expected: &[&str]) {
    fails_in(adapter, "dashboard-widgets", expected).await;
}

/// Run case `name` with `adapter` and require every `expected` problem in its failure.
async fn fails_in(adapter: Adapter, name: &str, expected: &[&str]) {
    let failure = CatchUnwind(Box::pin(run_resource_case(&adapter, case(name))))
        .await
        .expect_err("the case must fail");
    let message = failure
        .downcast_ref::<String>()
        .cloned()
        .unwrap_or_default();
    for problem in expected {
        assert!(
            message.contains(problem),
            "`{problem}` missing from:\n{message}"
        );
    }
}

#[laravel::test]
async fn dashboard_parts_without_their_see_fail_the_case() {
    fails_with(
        Adapter::NoSee,
        &[
            "readonly: page: body",
            "readonly: widget: status 200",
            "readonly: chart: status 200",
            "readonly: invite-form: status 200",
        ],
    )
    .await;
}

#[laravel::test]
async fn dashboard_figures_outside_the_scope_fail_the_case() {
    fails_with(
        Adapter::NoScope,
        &[
            "manager: page: body",
            "manager: widget: body",
            "manager: stat: body",
            "manager: chart: body",
            "manager: invite-form-other-team: status 200",
        ],
    )
    .await;
}

#[laravel::test]
async fn an_owner_form_checking_the_ability_first_fails_the_case() {
    fails_with(
        Adapter::AbilityFirst,
        &["readonly: invite-form-other-team: status 403"],
    )
    .await;
}

#[laravel::test]
async fn an_owner_out_of_reach_unlike_an_unknown_one_fails_the_case() {
    fails_with(
        Adapter::TellsOwners,
        &[
            "invite-form-unknown-team: answers",
            "out of reach must answer like unknown",
        ],
    )
    .await;
}

/// Only the canonical form of an owner id names it, and every other form answers like an
/// unknown owner; another dashboard's widget URL is not found.
#[laravel::test]
async fn owner_ids_and_widget_urls_are_exact() {
    let case = ResourceCase::load(case("dashboard-widgets"));
    let app = Adapter::Sound.application(&case).await;
    let manager = Adapter::Sound
        .sign_in(&app, &case, &case.actors["manager"])
        .await
        .remove(0);
    let get = async |url: &str| {
        app.get(url)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .with_cookies_from(&manager)
            .await
    };
    get("/_xk/form/admin.invitations.form/10").await.assert_ok();
    let unknown = get("/_xk/form/admin.invitations.form/99").await;
    unknown.assert_status(404);
    for owner in ["010", "+10", "10.0", "-0", "%2010"] {
        let answer = get(&format!("/_xk/form/admin.invitations.form/{owner}")).await;
        answer.assert_status(404);
        assert_eq!(answer.text(), unknown.text(), "{owner}");
    }
    get("/_xk/dashboard/admin.dashboard/widgets/open-items")
        .await
        .assert_ok();
    get("/_xk/dashboard/other.dashboard/widgets/open-items")
        .await
        .assert_status(404);
}

#[laravel::test]
async fn idle_session_d161() {
    run_resource_case(&Adapter::Sound, case("idle-session")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: page-ended: status 200, expected 302")]
async fn an_idle_session_that_never_ends_fails_the_case_d161() {
    run_resource_case(&Adapter::NoIdleTimeout, case("idle-session")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: page-ended: status 200, expected 302")]
async fn widget_loads_that_extend_the_session_fail_the_case_d161() {
    run_resource_case(&Adapter::WidgetsExtendIdle, case("idle-session")).await;
}

/// D167: a widget over a hidden or masked column must be absent and refused.
#[laravel::test]
#[should_panic(expected = "readonly: coded: status 200, expected 403")]
async fn widgets_over_hidden_columns_fail_the_case_d167() {
    run_resource_case(&Adapter::WidgetsIgnoreColumns, case("dashboard-widgets")).await;
}

/// D167: a refreshing figure cached privately below its refresh still fails: `no-store` only.
#[laravel::test]
#[should_panic(
    expected = "admin: stat: header Cache-Control Some(\"private, max-age=59\"), expected \"no-store\""
)]
async fn refreshing_figures_cached_privately_fail_the_case_d167() {
    run_resource_case(&Adapter::FiguresCachedPrivately, case("dashboard-widgets")).await;
}

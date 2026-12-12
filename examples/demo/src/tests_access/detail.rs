//! The SEC-1 detail case (subject `detail`: `access/detail-activity`): the case's
//! `input.detail` on xitekit's `Detail` with its activity blocks paged by `activity_paging`
//! (D99, D157). The page ability comes first (a bare `403`, before the record), then the record
//! inside the case scope (a bare `404` outside it), then the block's `see` (a bare `404`, as for
//! an unknown block); entries about a column the actor does not get (`see`) or gets masked
//! (`sensitive` without `unmask`) are filtered in the loader, so the embedded page and every
//! older page leave them out; the cursor is sealed to the actor, the login session, the record
//! and the block.

use laravel::db::col;
use laravel::http::{IntoResponse, Request, Response, StatusCode};
use laravel::testing::MakesHttpRequests;
use serde_json::Value;
use xitekit_core::{ActivityBlock, ActivityEntry, Detail, Page};
use xitekit_laravel_rust::activity_paging;
use xitekit_laravel_rust::testing::cases::{
    CaseActor, ResourceCase, ResourceCaseBackend, run_resource_case,
};

use super::{Adapter, Records, actor, case, cursor_lifetime, scope_conditions, scoped};

fn spec(case: &ResourceCase) -> &Value {
    &case.input["detail"]
}

/// The activity blocks of the page: `activity`, then `activities` (D157).
fn blocks(case: &ResourceCase) -> Vec<&Value> {
    let input = spec(case);
    input
        .get("activity")
        .into_iter()
        .chain(input["activities"].as_array().into_iter().flatten())
        .collect()
}

/// Whether the actor may see `block` (D157 `see`).
fn sees(actor: &CaseActor, adapter: Adapter, block: &Value) -> bool {
    adapter == Adapter::EveryBlock || block["see"].as_str().is_none_or(|see| can(actor, see))
}

/// Whether the actor holds the page ability (D157 `ability`; none declared: every actor).
fn may_open(case: &ResourceCase, actor: &CaseActor) -> bool {
    spec(case)["ability"]
        .as_str()
        .is_none_or(|ability| can(actor, ability))
}

/// A refusal of the page or an activity call: bare (D157), or the framework's `{message}` for
/// the control that renders it.
fn refuse(adapter: Adapter, status: StatusCode) -> laravel::Result<Response> {
    if adapter == Adapter::RefusalWithBody {
        return Err(laravel::abort_with(status.as_u16(), "Refused"));
    }
    Ok(xitekit_laravel_rust::bare_refusal(status))
}

fn can(actor: &CaseActor, ability: &str) -> bool {
    actor.abilities.iter().any(|held| held == ability)
}

/// The columns whose changes the actor may read in the history: declared on the screen, not
/// hidden (`see`) and not masked (`sensitive` without `unmask`). An entry about any other
/// column is left out, so a column the screen does not declare never leaks through it.
fn readable(case: &ResourceCase, actor: &CaseActor, adapter: Adapter) -> Vec<String> {
    case.input["table"]["columns"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|column| {
            let hidden = adapter != Adapter::NoSee
                && column["see"].as_str().is_some_and(|see| !can(actor, see));
            let masked = adapter != Adapter::Unmasked
                && column.get("sensitive").is_some()
                && !column["sensitive"]["unmask"]
                    .as_str()
                    .is_some_and(|unmask| can(actor, unmask));
            !hidden && !masked
        })
        .filter_map(|column| column["name"].as_str().map(str::to_owned))
        .collect()
}

/// The record `key` inside the actor's scope, as its row; `None` for one out of reach,
/// unknown or not in its canonical form.
async fn reach(
    case: &ResourceCase,
    actor: &CaseActor,
    adapter: Adapter,
    key: &str,
) -> laravel::Result<Option<Record>> {
    let Some(id) = key.parse::<i64>().ok().filter(|id| id.to_string() == key) else {
        return Ok(None);
    };
    let rows = scoped(
        &case.resource.table,
        &scope_conditions(case, actor, adapter),
    )
    .filter(col(case.resource.key.as_str()).eq(id))
    .limit(1)
    .into_query()
    .select()
    .await?;
    Ok(rows.first().map(|row| {
        let mut label = row
            .try_get::<String>(spec(case)["title"].as_str().expect("detail title column"))
            .unwrap_or_default();
        // The control for D200: a created key's page titled with its stored plain key.
        if adapter == Adapter::SecretOnDetail
            && let Ok(secret) = row.try_get::<String>("secret_hash")
            && !secret.starts_with("sha256:")
        {
            label = format!("{label} {secret}");
        }
        Record { id, label }
    }))
}

/// A reached record: its key and title.
struct Record {
    id: i64,
    label: String,
}

fn url(template: &Value, key: i64) -> String {
    template
        .as_str()
        .expect("a URL template")
        .replace("{key}", &key.to_string())
}

/// Entries of record `id` older than the keyset value `after` (`at|event id`), newest first,
/// only those about readable columns (or none), at most `limit`. The case's few events are read in
/// one query and cut here; an application puts the filter, the keyset and the limit in SQL.
async fn entries(
    block: &Value,
    readable: &[String],
    id: i64,
    after: Option<String>,
    limit: usize,
) -> laravel::Result<Vec<(String, ActivityEntry)>> {
    let rows = laravel::db::table(block["table"].as_str().expect("activity table"))
        .filter(col(block["foreignKey"].as_str().expect("activity foreignKey")).eq(id))
        .order_by(col("at").desc())
        .order_by(col("id").desc())
        .into_query()
        .select()
        .await?;
    let after = match after {
        None => None,
        Some(after) => {
            let parsed = after
                .split_once('|')
                .and_then(|(at, event)| Some((at.to_owned(), event.parse::<i64>().ok()?)));
            // A keyset that does not read is the end of the list, never the newest entries.
            let Some(parsed) = parsed else {
                return Ok(Vec::new());
            };
            Some(parsed)
        }
    };
    let mut out = Vec::new();
    for row in &rows {
        let event: i64 = row.try_get("id")?;
        let at: String = row.try_get("at")?;
        let field: Option<String> = row.try_get("field")?;
        if after
            .as_ref()
            .is_some_and(|(after_at, after_id)| (&at, &event) >= (after_at, after_id))
        {
            continue;
        }
        if field
            .as_ref()
            .is_some_and(|field| !readable.contains(field))
        {
            continue;
        }
        let text: String = row.try_get("text")?;
        out.push((format!("{at}|{event}"), ActivityEntry::new(at, text)));
        if out.len() == limit {
            break;
        }
    }
    Ok(out)
}

fn paging(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
    actor: &CaseActor,
    id: i64,
    block: &Value,
) -> laravel::Result<xitekit_laravel_rust::ActivityPaging> {
    // The record (and the URL naming it) is associated data of the cursor: a cursor of one
    // record never opens for another. The broken adapter seals every record as record 1.
    let id = if adapter == Adapter::CursorAnyRecord {
        1
    } else {
        id
    };
    let record = id.to_string();
    Ok(activity_paging(
        request,
        &format!("case:{}", actor.id),
        &record,
        block["id"].as_str().expect("activity id"),
        &url(&block["url"], id),
    )?
    .page_size(usize::try_from(block["pageSize"].as_u64().expect("pageSize")).expect("pageSize"))
    .cursor_lifetime(cursor_lifetime(
        adapter,
        spec(case)["cursorMinutes"].as_u64(),
    )))
}

/// How the actor gets a column of the case table (D165): hidden (`None`), masked with the
/// column's mask, or plain.
enum Shown {
    Plain,
    Masked(xitekit_core::Mask),
}

fn shown(case: &ResourceCase, actor: &CaseActor, adapter: Adapter, name: &str) -> Option<Shown> {
    let column = case.input["table"]["columns"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|column| column["name"] == name)?;
    if adapter == Adapter::BlocksUnfiltered {
        return Some(Shown::Plain);
    }
    if !column["see"].as_str().is_none_or(|see| can(actor, see)) {
        return None;
    }
    match column.get("sensitive") {
        Some(sensitive)
            if !sensitive["unmask"]
                .as_str()
                .is_some_and(|unmask| can(actor, unmask)) =>
        {
            Some(Shown::Masked(
                serde_json::from_value(sensitive["mask"].clone()).expect("a mask"),
            ))
        }
        _ => Some(Shown::Plain),
    }
}

/// The declared blocks and header of a detail page (D165, D183).
#[derive(Default)]
struct Declared {
    blocks: Vec<xitekit_core::DetailBlock>,
    /// D212: the sections layout, listed like fields blocks.
    sections: Vec<xitekit_core::DetailSection>,
    meta: Vec<xitekit_core::DetailItem>,
    status: Option<xitekit_core::Badge>,
}

/// D165: the `fields`, `media` and `component` blocks of `detail.blocks`, from the values the
/// actor may see: a fields block lists its visible columns (masked ones masked) and is absent
/// when none is left; a media block lists the record's own files to an actor holding
/// `media.see` and is absent when there are none; a component block's props leave out hidden
/// and masked columns. A block whose `see` the actor lacks is absent.
async fn declared_blocks(
    case: &ResourceCase,
    actor: &CaseActor,
    adapter: Adapter,
    request: &Request,
    id: i64,
) -> laravel::Result<Declared> {
    // D212: a section is a fields block without a type.
    let sectioned = spec(case)["sections"].is_array();
    let declared: Vec<Value> = if sectioned {
        spec(case)["sections"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|section| {
                let mut block = section.clone();
                block["type"] = Value::from("fields");
                block
            })
            .collect()
    } else {
        spec(case)["blocks"].as_array().cloned().unwrap_or_default()
    };
    if declared.is_empty() {
        return Ok(Declared::default());
    }
    let rows = laravel::db::table(case.resource.table.as_str())
        .filter(col(case.resource.key.as_str()).eq(id))
        .into_query()
        .select()
        .await?;
    let row = rows.first().ok_or_else(xitekit_laravel_rust::not_found)?;
    // The case seeds keep detail columns as text or, for booleans and ids (D198), integers.
    let stored = |name: &str| -> Value {
        match row.try_get::<Option<String>>(name) {
            Ok(text) => text.map_or(Value::Null, Value::String),
            Err(_) => row
                .try_get::<Option<i64>>(name)
                .expect("a text or integer column")
                .map_or(Value::Null, Value::from),
        }
    };
    let column_of = |name: &str| -> Value {
        case.input["table"]["columns"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|column| column["name"] == name)
            .cloned()
            .unwrap_or(Value::Null)
    };
    let label = |name: &str| -> String {
        case.input["table"]["columns"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|column| column["name"] == name)
            .and_then(|column| column["title"].as_str())
            .unwrap_or(name)
            .to_owned()
    };
    // D165, D183: a fields block item and a header meta item are built alike.
    let item_of = |name: &str| -> Option<xitekit_core::DetailItem> {
        let how = shown(case, actor, adapter, name)?;
        let column = column_of(name);
        let value = stored(column["source"].as_str().unwrap_or(name));
        let cell = match how {
            Shown::Masked(mask)
                if !value.is_null()
                    && adapter == Adapter::EnumMaskedWithLabel
                    && column["format"] == "enum" =>
            {
                let label = column["labels"][value.to_string().trim_matches('"')]
                    .as_str()
                    .expect("a label");
                let mut cell = xitekit_core::Cell::masked(mask.apply(&value).unwrap_or_default());
                cell.text = Some(label.to_owned());
                cell
            }
            Shown::Masked(mask) if !value.is_null() => {
                xitekit_core::Cell::masked(mask.apply(&value).unwrap_or_default())
            }
            _ if value.is_null() => xitekit_core::Cell::null(),
            // D181, D182: a formatted item is the table cell of its format.
            _ => {
                let text = value.as_str().unwrap_or_default();
                match column["format"].as_str() {
                    _ if adapter == Adapter::DetailCellsPlain => {
                        xitekit_core::Cell::new(text.to_owned())
                    }
                    Some("money") => {
                        let currency =
                            stored(column["currency"].as_str().expect("currency column"));
                        let currency = currency.as_str().expect("a currency");
                        xitekit_core::Cell::money(
                            xitekit_core::Money::parse(text, currency).expect("a money value"),
                            super::table::money_text(text, currency),
                        )
                    }
                    Some("phone") => super::table::phone_cell(text),
                    // D182: a date, an instant or a number as its canonical `v`.
                    Some("date") => xitekit_core::Cell::new(text.to_owned())
                        .format(xitekit_core::TextFormat::Date),
                    Some("datetime") => xitekit_core::Cell::new(text.to_owned())
                        .format(xitekit_core::TextFormat::Datetime),
                    Some("number") => xitekit_core::Cell::new(
                        text.parse::<xitekit_core::Decimal>().expect("a number"),
                    )
                    .format(xitekit_core::TextFormat::Number),
                    // D198: a percent in percent units, a wall-clock time, a boolean, an
                    // email, a lowercase UUID and an id as their canonical `v`.
                    Some("percent") if adapter == Adapter::PercentAsFraction => {
                        let fraction = text.parse::<f64>().expect("a percent") / 100.0;
                        xitekit_core::Cell::new(fraction.to_string())
                            .format(xitekit_core::TextFormat::Percent)
                    }
                    Some("percent") => xitekit_core::Cell::new(
                        text.parse::<xitekit_core::Decimal>().expect("a percent"),
                    )
                    .format(xitekit_core::TextFormat::Percent),
                    Some("time") => xitekit_core::Cell::new(text.to_owned())
                        .format(xitekit_core::TextFormat::Time),
                    Some("email") => xitekit_core::Cell::new(text.to_owned())
                        .format(xitekit_core::TextFormat::Email),
                    Some("uuid") => xitekit_core::Cell::new(text.to_ascii_lowercase())
                        .format(xitekit_core::TextFormat::Uuid),
                    Some("boolean") => {
                        let flag = match value.as_i64() {
                            Some(1) => true,
                            Some(0) => false,
                            _ => panic!("a boolean stored as 1 or 0"),
                        };
                        xitekit_core::Cell::new(flag).format(xitekit_core::TextFormat::Boolean)
                    }
                    // D206: the stored value in `v`, its declared label in `text`.
                    Some("enum") => {
                        let raw = value
                            .as_str()
                            .map_or_else(|| value.to_string(), str::to_owned);
                        let text = if adapter == Adapter::EnumValueAsLabel {
                            raw.clone()
                        } else {
                            column["labels"][&raw].as_str().expect("a label").to_owned()
                        };
                        let cell = match value.as_i64() {
                            Some(stored) => xitekit_core::Cell::new(stored),
                            None => xitekit_core::Cell::new(raw),
                        };
                        cell.text(text).format(xitekit_core::TextFormat::Enum)
                    }
                    Some("id") => {
                        let id = value
                            .as_i64()
                            .or_else(|| text.parse().ok())
                            .and_then(|id| u64::try_from(id).ok())
                            .expect("a non-negative id");
                        xitekit_core::Cell::new(id).format(xitekit_core::TextFormat::Id)
                    }
                    _ => xitekit_core::Cell::new(text.to_owned()),
                }
            }
        };
        Some(xitekit_core::DetailItem::new(name, label(name), cell))
    };
    let mut blocks = Vec::new();
    let mut sections = Vec::new();
    for block in &declared {
        if !sees(actor, adapter, block) {
            continue;
        }
        let block_id = block["id"].as_str().expect("block id");
        let title = block["title"].as_str().expect("block title");
        match block["type"].as_str() {
            Some("fields") if sectioned => {
                let mut built = xitekit_core::DetailSection::new(block_id).title(title);
                let mut any = false;
                for name in block["fields"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    let Some(item) = item_of(name) else {
                        continue;
                    };
                    built = built.item(item);
                    any = true;
                }
                if any {
                    sections.push(built);
                }
            }
            Some("fields") => {
                let mut built = xitekit_core::FieldsBlock::new(block_id).title(title);
                let mut any = false;
                for name in block["fields"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    let Some(item) = item_of(name) else {
                        continue;
                    };
                    built = built.item(item);
                    any = true;
                }
                if any {
                    blocks.push(built.into());
                }
            }
            Some("media") => {
                let media = &case.input["media"];
                let may = adapter == Adapter::BlocksUnfiltered
                    || media["see"].as_str().is_none_or(|see| can(actor, see));
                if !may {
                    continue;
                }
                let files = laravel::db::table(media["table"].as_str().expect("media table"))
                    .filter(col(media["foreignKey"].as_str().expect("media foreign key")).eq(id))
                    .order_by(col("id"))
                    .into_query()
                    .select()
                    .await?;
                let url = media["url"].as_str().expect("media url");
                // D211: with `media.signed` each URL is signed for this actor and login session.
                let signer = media["signed"]["ttlMinutes"]
                    .as_u64()
                    .map(|minutes| super::media::signer(adapter, minutes));
                let mut items = Vec::new();
                for file in &files {
                    let file_id: i64 = file.try_get("id")?;
                    let path = url.replace("{id}", &file_id.to_string());
                    let href = match &signer {
                        Some(signer) if adapter != Adapter::BlocksUnsigned => {
                            signer.url(request, &actor.name_in_case, &path)?
                        }
                        // The control's URL keeps a query, so the run reaches its signed steps.
                        Some(_) => format!("{path}?expires=0"),
                        None => path,
                    };
                    let mut item = xitekit_core::Media::new(file_id, href);
                    item.name = Some(file.try_get("name")?);
                    item.mime = Some(file.try_get("mime")?);
                    items.push(item);
                }
                if !items.is_empty() {
                    blocks.push(
                        xitekit_core::MediaBlock::new(block_id)
                            .title(title)
                            .items(items)
                            .into(),
                    );
                }
            }
            Some("component") => {
                let mut props = serde_json::Map::new();
                for (prop, column) in block["props"].as_object().into_iter().flatten() {
                    let column = column.as_str().expect("a prop column");
                    if matches!(shown(case, actor, adapter, column), Some(Shown::Plain)) {
                        props.insert(prop.clone(), stored(column));
                    }
                }
                blocks.push(
                    xitekit_core::ComponentBlock::new(
                        block_id,
                        block["component"].as_str().expect("component"),
                    )
                    .title(title)
                    .props(props)
                    .into(),
                );
            }
            other => panic!("the adapter does not build `{other:?}` detail blocks"),
        }
    }
    // D183: the header meta lists columns like a fields block; the status is one column's
    // badge, behind its `see` and the column's. D185: a badge has no masked form, so a status
    // the actor sees masked is left out.
    let meta = spec(case)["meta"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(item_of)
        .collect();
    let status = spec(case)["status"].as_object().and_then(|status| {
        let name = status["column"].as_str().expect("status column");
        let may = (adapter == Adapter::HeaderUnfiltered
            || status
                .get("see")
                .and_then(Value::as_str)
                .is_none_or(|see| can(actor, see)))
            && match shown(case, actor, adapter, name) {
                Some(Shown::Plain) => true,
                Some(Shown::Masked(_)) => adapter == Adapter::HeaderMaskedStatus,
                None => false,
            };
        // The status column has no `source` (the case DSL refuses one).
        let text = stored(name);
        let text = text.as_str().filter(|text| may && !text.is_empty())?;
        let badge = xitekit_core::Badge::new(text);
        Some(
            match status
                .get("colors")
                .and_then(|colors| colors[text].as_str())
            {
                Some(color) => badge.color(color),
                None => badge,
            },
        )
    });
    Ok(Declared {
        blocks,
        sections,
        meta,
        status,
    })
}

/// `GET {detail.url}`: the record's detail page with the newest readable entries of each block
/// the actor may see, and a cursor. A bare `403` without the page ability (before the record),
/// a bare `404` outside the scope.
pub(super) async fn page(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
    key: &str,
) -> laravel::Result<Response> {
    let access = actor(adapter, request, case).await?;
    let actor = &*access;
    if adapter != Adapter::AbilityAfterRecord && !may_open(case, actor) {
        return refuse(adapter, StatusCode::FORBIDDEN);
    }
    let Some(record) = reach(case, actor, adapter, key).await? else {
        return refuse(adapter, StatusCode::NOT_FOUND);
    };
    if adapter == Adapter::AbilityAfterRecord && !may_open(case, actor) {
        return refuse(adapter, StatusCode::FORBIDDEN);
    }
    let input = spec(case);
    let mut detail = Detail::new(
        input["id"].as_str().expect("detail id"),
        record.label,
        url(&input["endpoint"], record.id),
        record.id,
    );
    let declared = declared_blocks(case, actor, adapter, request, record.id).await?;
    for block in declared.blocks {
        detail = detail.block(block);
    }
    for section in declared.sections {
        detail = detail.section(section);
    }
    for item in declared.meta {
        detail = detail.meta(item);
    }
    if let Some(status) = declared.status {
        detail = detail.status(status);
    }
    // `detail.activity` is optional (D144).
    let readable = readable(case, actor, adapter);
    for block in blocks(case)
        .into_iter()
        .filter(|block| sees(actor, adapter, block))
    {
        let filled = paging(adapter, case, request, actor, record.id, block)?
            .block(
                ActivityBlock::new(block["id"].as_str().expect("activity id"))
                    .title(block["title"].as_str().expect("activity title")),
                |after, limit| entries(block, &readable, record.id, after, limit),
            )
            .await?;
        detail = detail.block(filled);
    }
    let detail = detail.authorize(actor.abilities.as_slice());
    let answer = xitekit_laravel_rust::render(Page::detail(detail));
    // D211: a page that carries signed media URLs is never stored by a cache.
    if !case.input["media"]["signed"].is_object() {
        return Ok(answer.into_response());
    }
    if adapter == Adapter::SignedCacheable {
        let mut answer = answer.into_response();
        answer.headers_mut().insert(
            laravel::http::header::CACHE_CONTROL,
            laravel::http::HeaderValue::from_static("private, max-age=600"),
        );
        return Ok(answer);
    }
    Ok(xitekit_laravel_rust::SignedMedia::answer(answer))
}

/// `GET {activity.url}?cursor=`: older entries of block `block_id`. `400` without `X-Xitekit`
/// comes first (also for a record out of reach), then a bare `403` without the page ability,
/// a bare `404` outside the scope, a bare `404` for a block the actor may not see or an unknown
/// one, then the page; a cursor that does not open for this actor, login session, record and
/// block ends the list.
pub(super) async fn older(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
    key: &str,
    block_id: &str,
) -> laravel::Result<Response> {
    // `RequireXitekitHeader` answers `400` before any handler; `activity_page_request` repeats
    // it for an endpoint outside its prefix.
    let cursor = xitekit_laravel_rust::activity_page_request(request)?;
    let access = actor(adapter, request, case).await?;
    let actor = &*access;
    if adapter != Adapter::AbilityAfterRecord && !may_open(case, actor) {
        return refuse(adapter, StatusCode::FORBIDDEN);
    }
    let Some(record) = reach(case, actor, adapter, key).await? else {
        return refuse(adapter, StatusCode::NOT_FOUND);
    };
    if adapter == Adapter::AbilityAfterRecord && !may_open(case, actor) {
        return refuse(adapter, StatusCode::FORBIDDEN);
    }
    let known = blocks(case)
        .into_iter()
        .find(|block| block["id"] == block_id);
    if known.is_none() && adapter == Adapter::UnknownBlockNotFound {
        return Err(xitekit_laravel_rust::not_found());
    }
    let readable = readable(case, actor, adapter);
    if let Some(block) = known.filter(|block| !sees(actor, adapter, block)) {
        if adapter == Adapter::TrustsBlockCursor {
            // Broken: a cursor this block issued opens it, whatever the actor may see now.
            let opened = std::sync::atomic::AtomicBool::new(false);
            let answer = paging(adapter, case, request, actor, record.id, block)?
                .answer(&cursor, true, |after, limit| {
                    opened.store(true, std::sync::atomic::Ordering::Relaxed);
                    entries(block, &readable, record.id, after, limit)
                })
                .await?;
            if opened.load(std::sync::atomic::Ordering::Relaxed) {
                return Ok(answer);
            }
        }
        if adapter == Adapter::UnseenBlockTells {
            let mut refusal = xitekit_laravel_rust::bare_refusal(StatusCode::NOT_FOUND);
            refusal
                .headers_mut()
                .insert("x-block", laravel::http::HeaderValue::from_static("hidden"));
            return Ok(refusal);
        }
    }
    let Some(block) = known.filter(|block| sees(actor, adapter, block)) else {
        return refuse(adapter, StatusCode::NOT_FOUND);
    };
    if adapter == Adapter::CursorAnyBlock {
        // Broken: a cursor that opens for any block of the record continues this block's list
        // from its keyset.
        for issuer in blocks(case) {
            let opened = std::sync::atomic::AtomicBool::new(false);
            let answer = paging(adapter, case, request, actor, record.id, issuer)?
                .answer(&cursor, true, |after, limit| {
                    opened.store(true, std::sync::atomic::Ordering::Relaxed);
                    entries(block, &readable, record.id, after, limit)
                })
                .await?;
            if opened.load(std::sync::atomic::Ordering::Relaxed) {
                return Ok(answer);
            }
        }
    }
    paging(adapter, case, request, actor, record.id, block)?
        .answer(&cursor, true, |after, limit| {
            entries(block, &readable, record.id, after, limit)
        })
        .await
}

/// The rows a detail widget's reorder may name: rows of the reached record inside the actor's
/// scope; none at all when the record is out of reach, so that call is the same bare `404`.
struct RecordRows<'c>(Option<Records<'c>>);

impl xitekit_core::Scope for RecordRows<'_> {
    type Record = serde_json::Map<String, Value>;
    type Error = laravel::Error;

    async fn reach(&self, key: &xitekit_core::Key) -> laravel::Result<Option<Self::Record>> {
        match &self.0 {
            Some(records) => records.reach(key).await,
            None => Ok(None),
        }
    }
}

/// `POST {widget.endpoint}/reorder` of a detail page (D144): `reorder_request`'s `400`s, then
/// the record through the actor's scope and every named row among that record's rows inside
/// the scope (one bare `404` for the whole call), then the widget's `see` and the reorder
/// ability (`403`); `up` and `down` move among the record's rows in the scope only.
pub(super) async fn widget_reorder(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
    widget_id: &str,
    key: &str,
) -> laravel::Result<laravel::http::StatusCode> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let widget = spec(case)["widgets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|widget| widget["id"] == widget_id)
        .ok_or_else(xitekit_laravel_rust::not_found)?;
    let record = if adapter == Adapter::DetailRecordUnchecked {
        key.parse::<i64>().ok().map(|id| Record {
            id,
            label: String::new(),
        })
    } else {
        reach(case, actor, adapter, key).await?
    };
    let scope = scope_conditions(case, actor, adapter);
    let mut conditions = scope.clone();
    if let Some(record) = &record
        && adapter != Adapter::DetailRowsAnyRecord
    {
        let foreign_key = widget["foreignKey"].as_str().expect("widget foreignKey");
        conditions.push((foreign_key.to_owned(), Value::from(record.id)));
    }
    let endpoint = widget["endpoint"]
        .as_str()
        .expect("widget endpoint")
        .replace("{key}", key);
    let table = super::dashboard::widget_table_at(case, widget, &endpoint);
    let rows = RecordRows(record.as_ref().map(|_| Records {
        case,
        conditions: conditions.clone(),
    }));
    let may_see =
        adapter == Adapter::NoSee || widget["see"].as_str().is_none_or(|see| can(actor, see));
    let ability = case.input["table"]["reorder"]["ability"].as_str();
    let allowed = may_see && ability.is_some_and(|ability| can(actor, ability));
    if adapter == Adapter::AbilityFirst && !allowed {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let reorder = xitekit_laravel_rust::reorder_request(&mut request, &table, &rows).await?;
    let Some(record) = record else {
        return Err(xitekit_laravel_rust::not_found());
    };
    if !allowed {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    // The record is reached again in the transaction that moves its rows.
    let (moved, guard) = match adapter {
        Adapter::DetailMovesAcrossRecords => (&scope, Some((scope.as_slice(), record.id))),
        Adapter::DetailRecordUnchecked => (&conditions, None),
        _ => (&conditions, Some((scope.as_slice(), record.id))),
    };
    super::dashboard::move_rows(case, moved, &reorder, guard).await?;
    Ok(laravel::http::StatusCode::NO_CONTENT)
}

#[laravel::test]
async fn detail_widget_reorder_d144() {
    run_resource_case(&Adapter::Sound, case("detail-widget-reorder")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: other-record-row: status 204, expected 404")]
async fn a_widget_reorder_across_records_fails_the_case() {
    run_resource_case(&Adapter::DetailRowsAnyRecord, case("detail-widget-reorder")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: foreign-team-row: status 204, expected 404")]
async fn a_detail_widget_reorder_outside_the_scope_fails_the_case() {
    run_resource_case(&Adapter::NoScope, case("detail-widget-reorder")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: record-outside: status 204, expected 404")]
async fn a_detail_widget_reorder_without_the_record_check_fails_the_case() {
    run_resource_case(
        &Adapter::DetailRecordUnchecked,
        case("detail-widget-reorder"),
    )
    .await;
}

#[laravel::test]
#[should_panic(expected = "manager: effects: items row 14: position 21, expected 14")]
async fn moving_among_other_records_rows_fails_the_case() {
    run_resource_case(
        &Adapter::DetailMovesAcrossRecords,
        case("detail-widget-reorder"),
    )
    .await;
}

#[laravel::test]
#[should_panic(expected = "readonly: other-record-row: status 403, expected 404")]
async fn a_detail_widget_reorder_checking_the_ability_first_fails_the_case() {
    run_resource_case(&Adapter::AbilityFirst, case("detail-widget-reorder")).await;
}

#[laravel::test]
#[should_panic(expected = "outsider: order-own: status 204, expected 403")]
async fn a_detail_widget_reorder_without_its_see_fails_the_case() {
    run_resource_case(&Adapter::NoSee, case("detail-widget-reorder")).await;
}

#[laravel::test]
async fn detail_activity_d99() {
    run_resource_case(&Adapter::Sound, case("detail-activity")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: page: body")]
async fn entries_about_masked_columns_fail_the_case() {
    run_resource_case(&Adapter::Unmasked, case("detail-activity")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: more: body")]
async fn entries_about_hidden_columns_fail_the_case() {
    run_resource_case(&Adapter::NoSee, case("detail-activity")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: out-of-scope: status 200")]
async fn a_record_outside_the_scope_fails_the_case() {
    run_resource_case(&Adapter::NoScope, case("detail-activity")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: history-cross: body")]
async fn a_cursor_for_any_block_fails_the_case_d157() {
    run_resource_case(&Adapter::CursorAnyBlock, case("detail-activity")).await;
}

#[laravel::test]
#[should_panic(expected = "outsider: out-of-scope: status 404")]
async fn the_page_ability_after_the_record_fails_the_case_d157() {
    run_resource_case(&Adapter::AbilityAfterRecord, case("detail-activity")).await;
}

#[laravel::test]
#[should_panic(expected = "readonly: notes-more: status 200")]
async fn a_block_served_without_its_see_fails_the_case_d157() {
    run_resource_case(&Adapter::EveryBlock, case("detail-activity")).await;
}

/// D175: an unseen block's `404` that differs from an unknown block's fails the pair.
#[laravel::test]
#[should_panic(
    expected = "admin: unknown-unseen: answers unlike its twin notes-unseen: header x-block"
)]
async fn an_unseen_block_told_apart_from_an_unknown_one_fails_the_case_d175() {
    run_resource_case(&Adapter::UnseenBlockTells, case("detail-activity")).await;
}

/// D175: a block whose `see` was taken away after the page issued its cursor refuses it.
#[laravel::test]
#[should_panic(expected = "admin: notes-unseen: status 200")]
async fn a_cursor_trusted_after_the_block_became_unseen_fails_the_case_d175() {
    run_resource_case(&Adapter::TrustsBlockCursor, case("detail-activity")).await;
}

#[laravel::test]
#[should_panic(expected = "outsider: page: a refusal is not bare: body")]
async fn a_refusal_with_a_body_fails_the_case_d157() {
    run_resource_case(&Adapter::RefusalWithBody, case("detail-activity")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: unknown-block: a refusal is not bare")]
async fn an_unknown_block_with_a_body_fails_the_case_d157() {
    run_resource_case(&Adapter::UnknownBlockNotFound, case("detail-activity")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: other-record: body")]
async fn a_cursor_for_any_record_fails_the_case() {
    run_resource_case(&Adapter::CursorAnyRecord, case("detail-activity")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: page: /blocks/0/cursor is missing")]
async fn a_sign_in_without_the_login_secret_fails_the_case() {
    run_resource_case(&Adapter::NoLoginSecret, case("detail-activity")).await;
}

/// The case asks for no record outside the scope on the page, nor for an unknown one: both
/// are the same `404`, on the page and on its activity endpoint. (Session binding and forged
/// cursors cannot be broken from an adapter; `adapter/tests/activity.rs` covers them.)
#[laravel::test]
async fn records_out_of_reach_answer_like_unknown_ones() {
    let case = ResourceCase::load(case("detail-activity"));
    let app = Adapter::Sound.application(&case).await;
    let manager = Adapter::Sound
        .sign_in(&app, &case, &case.actors["manager"])
        .await
        .remove(0);
    let page = async |key: &str| {
        xitekit_laravel_rust::testing::inertia_visit(app.get(format!("/items/{key}")), "")
            .with_cookies_from(&manager)
            .await
    };
    page("1").await.assert_ok();
    let unknown = page("999").await;
    unknown.assert_status(404);
    for key in ["3", "01", "+1"] {
        let answer = page(key).await;
        answer.assert_status(404);
        assert_eq!(answer.text(), unknown.text(), "{key}");
    }
    let older = async |key: &str| {
        app.get(format!(
            "/_xk/detail/admin.items.show/{key}/activity/history"
        ))
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .with_cookies_from(&manager)
        .await
    };
    older("1").await.assert_ok();
    let unknown = older("999").await;
    unknown.assert_status(404);
    let outside = older("3").await;
    outside.assert_status(404);
    assert_eq!(outside.text(), unknown.text());
}

#[laravel::test]
#[should_panic(expected = "admin: expired-more: body")]
async fn an_activity_cursor_that_never_expires_fails_the_case_d161() {
    run_resource_case(&Adapter::CursorNoExpiry, case("detail-activity")).await;
}

#[laravel::test]
async fn detail_blocks_d165() {
    run_resource_case(&Adapter::Sound, case("detail-blocks")).await;
}

/// D165: blocks built from every column, hidden and masked ones raw, fail the case.
#[laravel::test]
#[should_panic(expected = "manager: page: body")]
async fn unfiltered_detail_blocks_fail_the_case_d165() {
    run_resource_case(&Adapter::BlocksUnfiltered, case("detail-blocks")).await;
}

/// D183: a header status sent without checking its `see` fails the case.
#[laravel::test]
#[should_panic(expected = "readonly: page: body")]
async fn unchecked_header_status_fails_the_case_d183() {
    run_resource_case(&Adapter::HeaderUnfiltered, case("detail-blocks")).await;
}

/// D185: a header status sent to an actor who sees its column masked fails the case.
#[laravel::test]
#[should_panic(expected = "manager: page: body")]
async fn masked_header_status_fails_the_case_d185() {
    run_resource_case(&Adapter::HeaderMaskedStatus, case("detail-blocks")).await;
}

/// D206: an enum item with its stored value as its text, not its label, fails the case.
#[laravel::test]
#[should_panic(expected = "admin: page: body")]
async fn an_enum_value_as_its_label_fails_the_case_d206() {
    run_resource_case(&Adapter::EnumValueAsLabel, case("detail-blocks")).await;
}

/// D206: a masked enum item that carries its label never leaves the server: the
/// library refuses the masked cell with `text` (D113), so the page answers 500.
#[laravel::test]
#[should_panic(expected = "readonly: page: status 500")]
async fn a_masked_enum_with_its_label_fails_the_case_d206() {
    run_resource_case(&Adapter::EnumMaskedWithLabel, case("detail-blocks")).await;
}

/// D198: a percent item sent as a fraction (`0.125` for 12.5 %) fails the case.
#[laravel::test]
#[should_panic(expected = "admin: page: body")]
async fn a_percent_sent_as_a_fraction_fails_the_case_d198() {
    run_resource_case(&Adapter::PercentAsFraction, case("detail-blocks")).await;
}

/// D181, D182: money, phone, date, datetime and number items sent as plain text fail the case.
#[laravel::test]
#[should_panic(expected = "admin: page: body")]
async fn plain_formatted_items_fail_the_case_d181_d182() {
    run_resource_case(&Adapter::DetailCellsPlain, case("detail-blocks")).await;
}

#[laravel::test]
async fn signed_media_blocks_d211() {
    run_resource_case(&Adapter::Sound, case("signed-media-blocks")).await;
}

/// D211: media blocks sent with the plain endpoint URL in a signed case fail the case.
#[laravel::test]
#[should_panic(expected = "manager: signed-png: status 404, expected 200")]
async fn unsigned_media_blocks_fail_the_case_d211() {
    run_resource_case(&Adapter::BlocksUnsigned, case("signed-media-blocks")).await;
}

/// D211: a media block for an actor without `media.see` fails the case.
#[laravel::test]
#[should_panic(expected = "viewer: page: body")]
async fn signed_media_blocks_without_media_see_fail_the_case_d211() {
    run_resource_case(&Adapter::BlocksUnfiltered, case("signed-media-blocks")).await;
}

/// D211: a page carrying signed URLs without `no-store` fails the case.
#[laravel::test]
#[should_panic(expected = "manager: page: header Cache-Control")]
async fn stored_media_block_pages_fail_the_case_d211() {
    run_resource_case(&Adapter::SignedCacheable, case("signed-media-blocks")).await;
}

/// D212: the header and values of a detail page in the sections layout.
#[laravel::test]
async fn detail_sections_d212() {
    run_resource_case(&Adapter::Sound, case("detail-sections")).await;
}

/// D212: sections that ignore the columns' `see` and masks fail the case.
#[laravel::test]
#[should_panic(expected = "readonly: page: body")]
async fn unfiltered_detail_sections_fail_the_case_d212() {
    run_resource_case(&Adapter::BlocksUnfiltered, case("detail-sections")).await;
}

/// D212: a header status sent without its own `see` fails the sections case.
#[laravel::test]
#[should_panic(expected = "readonly: page: body")]
async fn unfiltered_section_header_fails_the_case_d212() {
    run_resource_case(&Adapter::HeaderUnfiltered, case("detail-sections")).await;
}

/// D212: a header status over a column the actor gets masked fails the sections case.
#[laravel::test]
#[should_panic(expected = "manager: page: body")]
async fn masked_section_header_fails_the_case_d212() {
    run_resource_case(&Adapter::HeaderMaskedStatus, case("detail-sections")).await;
}

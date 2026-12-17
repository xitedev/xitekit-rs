//! The SEC-1 modal form cases (`access/form-readonly`, `access/fill-ignores-masked`,
//! `access/hidden-not-saved`): `GET {form.endpoint}` loads the case form through `form_load`
//! and `PUT {form.endpoint}/{key}` saves only what `SaveRequest::values_to_write` keeps, as an
//! application would.

use laravel::db::{self, Values, col};
use laravel::http::{HeaderValue, StatusCode};
use laravel::http::{IntoResponse, Json, Request, Response};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use xitekit_core::Media;
use xitekit_core::{
    ConflictResponse, CreatedSecret, Field, FieldType, FillValue, Form, FormMode, FormModel,
    FormPreset, Page, SaveResponse, SaveStatus, SavedModel, ValidationError,
};
use xitekit_laravel_rust::options::{ModelOptions, ValueType};
use xitekit_laravel_rust::testing::cases::{CaseActor, CaseForm, CaseScope, ResourceCase};
use xitekit_laravel_rust::{ParentCheck, ParentOf, SignedMedia, Uploads};

use super::{
    Adapter, Records, actor, form, now, rule_errors, scope_conditions, scoped, sent_shape_error,
    visible_when,
};

#[cfg(test)]
use super::case;
#[cfg(test)]
use xitekit_laravel_rust::testing::cases::run_resource_case;

/// The case's modal form for `actor`, with each `visibleWhen` field hidden (`visible: false`)
/// unless `values` meet its rule.
fn modal(
    case: &CaseForm,
    actor: &CaseActor,
    adapter: Adapter,
    values: &Map<String, Value>,
) -> Form {
    let mut built = form(case, actor, adapter);
    if case.rest.get("mode").and_then(Value::as_str) == Some("modal") {
        built.mode = FormMode::Modal;
    }
    for spec in &case.fields {
        let Some((input, shown)) = visible_when(spec) else {
            continue;
        };
        let visible = shown.contains(values.get(input).unwrap_or(&Value::Null));
        if let Some(field) = built
            .fields
            .iter_mut()
            .find(|field| field.name == spec.name)
            && !visible
        {
            field.visible = Some(false);
        }
    }
    built
}

/// A phone number of the spec's dataset as a phone value (NANP or Ukrainian); `None` for any
/// other string.
fn phone_value(number: &str) -> Option<Value> {
    let country = if number
        .strip_prefix("+1")
        .is_some_and(|rest| rest.len() == 10)
    {
        "US"
    } else if number
        .strip_prefix("+380")
        .is_some_and(|rest| rest.len() == 9)
    {
        "UA"
    } else {
        return None;
    };
    number[1..]
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| serde_json::json!({"country": country, "number": number}))
}

/// The record's lock and label, as stored now; `None` once the row is gone.
async fn stored_model(case: &ResourceCase, id: i64) -> laravel::Result<Option<(String, String)>> {
    let label = case.resource.label.as_deref().expect("a resource label");
    let updated_at = case
        .resource
        .updated_at
        .as_deref()
        .expect("an updatedAt column");
    let rows = db::table(case.resource.table.as_str())
        .filter(col(case.resource.key.as_str()).eq(id))
        .limit(1)
        .into_query()
        .select()
        .await?;
    let Some(row) = rows.first() else {
        return Ok(None);
    };
    Ok(Some((row.try_get(updated_at)?, row.try_get(label)?)))
}

pub(super) fn record_id(key: &xitekit_core::Key) -> i64 {
    match key {
        xitekit_core::Key::Int(id) => id.get(),
        xitekit_core::Key::Str(text) => match xitekit_core::Key::from_url(text) {
            Some(xitekit_core::Key::Int(id)) => id.get(),
            _ => panic!("a reached integer key"),
        },
    }
}

/// `GET {form.endpoint}?key=&fill[..]`: the record through the actor's scope (`404`), then the
/// bare form with the stored values (masked ones as their mask) or, without a key, the fill
/// values the form accepts.
pub(super) async fn load(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
) -> laravel::Result<Response> {
    let access = actor(adapter, request, case).await?;
    let actor = &*access;
    let spec = case.form.as_ref().expect("a form case");
    // This form is nobody's child: a handle sent to any of its calls never resolves (D73
    // item 7, D131); a form that nests itself (D166 item 4) loads as its own child.
    if request
        .headers()
        .contains_key(xitekit_laravel_rust::PARENT_HEADER)
    {
        if nested_child(case).is_some() {
            return child_load(adapter, case, request, &spec.endpoint).await;
        }
        return Err(xitekit_laravel_rust::refuse_parent_load());
    }
    let records = Records {
        case,
        conditions: scope_conditions(case, actor, adapter),
    };
    let load = xitekit_laravel_rust::form_load(request, &records).await?;
    let mut values = Map::new();
    let mut model = None;
    let shape = form(spec, actor, adapter);
    if let Some(record) = load.record() {
        let id = record_id(record.key());
        let (updated_at, label) = stored_model(case, id)
            .await?
            .ok_or_else(xitekit_laravel_rust::not_found)?;
        model = Some(FormModel::new(id).label(label).updated_at(updated_at));
        // Stored media are listed in `existing`, never as the field's value (D69 item 7).
        for field in shape
            .fields
            .iter()
            .filter(|field| field.is_visible() && !is_upload(field))
        {
            let stored = record
                .record()
                .get(&field.name)
                .cloned()
                .unwrap_or(Value::Null);
            let stored = match stored["number"].as_str().and_then(phone_value) {
                Some(phone) => phone,
                None => stored,
            };
            let value = match &field.mask {
                Some(mask) if field.masked == Some(true) => {
                    mask.apply(&stored).map_or(Value::Null, Value::String)
                }
                _ => stored,
            };
            values.insert(field.name.clone(), value);
        }
    } else {
        for field in shape
            .fields
            .iter()
            .filter(|field| field.is_visible() && !is_upload(field))
        {
            values.insert(field.name.clone(), Value::Null);
        }
        for (name, fill) in load.fill_for(&shape) {
            let FillValue::One(text) = fill else {
                continue;
            };
            let is_phone = spec
                .fields
                .iter()
                .any(|field| field.name == name && field.field_type == "phone");
            let value = if is_phone {
                phone_value(text)
            } else {
                Some(Value::String(text.clone()))
            };
            if let Some(value) = value {
                values.insert(name.to_owned(), value);
            }
        }
    }
    // `visibleWhen` is display, not access: a field it hides still ships its stored value
    // (the case expects `discount_note: null`); hide by `see` or a mask, never by display.
    let mut built = modal(spec, actor, adapter, &values);
    let may_save = spec
        .save
        .as_ref()
        .is_none_or(|save| actor.abilities.contains(save));
    built = built.can("save", may_save);
    for spec_field in &spec.fields {
        let Some(child) = spec_field.rest.get("child") else {
            continue;
        };
        let value = values.get(&spec_field.name).cloned().unwrap_or(Value::Null);
        // The nested case pins no `selected` for a blank value.
        if value.is_null() && nested_child(case).is_some() {
            continue;
        }
        let labels = xitekit_laravel_rust::selected(&child_options(child), &value).await?;
        if let Some(field) = built
            .fields
            .iter_mut()
            .find(|field| field.name == spec_field.name)
        {
            *field = field.clone().selected(labels);
        }
    }
    if let Some(model) = model {
        built = built.model(model);
    }
    for (name, value) in values {
        built = built.value(name, value);
    }
    // A child created before its parent exists has nowhere to go: no ref on a create load,
    // but for a form that nests itself (D166 item 4).
    if built.model.is_none() && nested_child(case).is_none() {
        for field in &mut built.fields {
            field.create = None;
            field.edit = None;
        }
    }
    // One handle per `create` and `edit` ref, sealed to this actor, login session and record.
    xitekit_laravel_rust::issue_parent_handles(request, &actor.name_in_case, &mut built, None)?;
    if adapter == Adapter::ChildSharedHandle {
        for field in &mut built.fields {
            if let (Some(Some(create)), Some(Some(edit))) = (&field.create, &mut field.edit) {
                edit.parent.clone_from(&create.parent);
            }
        }
    }
    if signed_media(adapter, case, actor, request, &mut built).await?
        && adapter != Adapter::SignedCacheable
    {
        return Ok(SignedMedia::answer(xitekit_laravel_rust::form_answer(
            &built,
        )));
    }
    Ok(xitekit_laravel_rust::form_answer(&built).into_response())
}

/// D134: the record's media in the `existing` of `media.field`, each with a signed URL, when
/// that field was sent and the actor holds `media.see` too (D164 item 4).
/// Whether any URL was issued: that answer is `no-store`.
async fn signed_media(
    adapter: Adapter,
    case: &ResourceCase,
    actor: &CaseActor,
    request: &Request,
    form: &mut Form,
) -> laravel::Result<bool> {
    let spec = &case.input["media"];
    let (Some(name), Some(minutes)) = (
        spec["field"].as_str(),
        spec["signed"]["ttlMinutes"].as_u64(),
    ) else {
        return Ok(false);
    };
    let Some(key) = form.model.as_ref().map(|model| model.key.clone()) else {
        return Ok(false);
    };
    // D164 item 4: the field's own `see` and `media.see` both; either alone sends no field.
    let media_see = spec["see"]
        .as_str()
        .is_none_or(|see| actor.abilities.iter().any(|held| held == see));
    if !media_see && adapter != Adapter::MediaSeeAlone {
        form.fields.retain(|field| field.name != name);
        form.values.remove(name);
        return Ok(false);
    }
    let Some(field) = form
        .fields
        .iter_mut()
        .find(|field| field.name == name && field.is_visible())
    else {
        return Ok(false);
    };
    let signer = super::media::signer(adapter, minutes);
    let table = spec["table"].as_str().expect("media table");
    let foreign_key = spec["foreignKey"].as_str().expect("media foreign key");
    let rows = db::table(table)
        .filter(col(foreign_key).eq(record_id(&key)))
        .order_by(col("id"))
        .into_query()
        .select()
        .await?;
    let mut existing = Vec::new();
    for row in &rows {
        let id: i64 = row.try_get("id")?;
        let mut media = Media::new(
            id,
            signer.url(request, &actor.name_in_case, &format!("/media/{id}"))?,
        );
        media.name = Some(row.try_get("name")?);
        media.mime = Some(row.try_get("mime")?);
        existing.push(media);
    }
    let issued = !existing.is_empty();
    *field = field.clone().existing(existing);
    Ok(issued)
}

/// A written value as a column value (`Some(None)` is NULL): a phone by its number, checked;
/// a text or choice as a string. `None` when the value has another shape (`422`).
pub(super) fn column_value(value: &Value, phone: bool) -> Option<Option<String>> {
    match value {
        Value::Null => Some(None),
        Value::Object(sent) if phone => sent["number"]
            .as_str()
            .and_then(phone_value)
            .map(|parsed| parsed["number"].as_str().map(str::to_owned)),
        Value::String(text) if !phone => Some(Some(text.clone())),
        _ => None,
    }
}

/// `POST {form.endpoint}/upload/{name}` (D69, D128): `Uploads::receive` on the form built for
/// the actor, so an unknown or hidden field is `404` before the save ability's `403`.
pub(super) async fn upload(
    adapter: Adapter,
    case: &ResourceCase,
    request: Request,
    name: &str,
) -> laravel::Result<Response> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let spec = case.form.as_ref().expect("a form case");
    let may_save = spec
        .save
        .as_ref()
        .is_none_or(|save| actor.abilities.contains(save));
    if adapter == Adapter::UploadAbilityFirst && !may_save {
        return Err(xitekit_laravel_rust::forbidden());
    }
    let built = form(spec, actor, adapter);
    // D154: the field's pending cap, per actor, login session, form and field.
    let mut uploads = uploads(actor);
    if let Some(most) = spec
        .fields
        .iter()
        .filter(|_| adapter != Adapter::UploadsUncapped)
        .find(|field| field.name == name)
        .and_then(|field| field.rest.get("maxPending"))
        .and_then(Value::as_u64)
    {
        uploads = uploads.max_pending(usize::try_from(most).expect("maxPending"));
    }
    uploads.receive(&request, &built, name, may_save).await
}

/// `POST {form.twin}/upload/{name}` (D154): an upload on the twin form, the same fields under
/// the twin's own id, so its token never attaches on the case form.
pub(super) async fn upload_twin(
    adapter: Adapter,
    case: &ResourceCase,
    request: Request,
    name: &str,
) -> laravel::Result<Response> {
    let spec = case.form.as_ref().expect("a form case");
    let endpoint = spec.rest["twin"].as_str().expect("a twin").to_owned();
    let mut twin = spec.clone();
    twin.id = endpoint.rsplit('/').next().expect("a twin id").to_owned();
    twin.endpoint = endpoint;
    twin.rest.remove("twin");
    let mut case = case.clone();
    case.form = Some(twin);
    upload(adapter, &case, request, name).await
}

pub(super) fn is_upload(field: &Field) -> bool {
    matches!(field.field_type, FieldType::File | FieldType::MediaGallery)
}

/// The options of a child field: the child table's rows by id, labelled by `child.label`.
fn child_options(child: &Value) -> ModelOptions {
    let table = child["table"].as_str().expect("child table").to_owned();
    ModelOptions::scoped(move || db::table(table.as_str()))
        .value("id", ValueType::Int)
        .label(child["label"].as_str().expect("child label").to_owned())
}

/// The case field whose `child.endpoint` is `endpoint`, and its child.
pub(super) fn child_of<'c>(case: &'c ResourceCase, endpoint: &str) -> &'c Value {
    case.form
        .as_ref()
        .expect("a form case")
        .fields
        .iter()
        .find_map(|field| {
            field
                .rest
                .get("child")
                .filter(|child| child["endpoint"] == endpoint)
        })
        .expect("a child form")
}

/// D166 item 4: the child of a form that nests itself (its endpoint is the form's own).
pub(super) fn nested_child(case: &ResourceCase) -> Option<&Value> {
    let spec = case.form.as_ref()?;
    spec.fields
        .iter()
        .filter_map(|field| field.rest.get("child"))
        .find(|child| child["nested"] == true && child["endpoint"] == spec.endpoint.as_str())
}

/// The child form: for a nested child the case form itself; else a team form with a required
/// name and the declared options, generated and upload fields (D166 item 1), each value blank
/// or, with `stored`, the child record's.
fn child_form(
    case: &ResourceCase,
    child: &Value,
    actor: &CaseActor,
    adapter: Adapter,
    stored: Option<&str>,
) -> Form {
    if child["nested"] == true {
        let spec = case.form.as_ref().expect("a form case");
        let values: Map<String, Value> = spec
            .fields
            .iter()
            .map(|field| (field.name.clone(), Value::Null))
            .collect();
        let mut form = modal(spec, actor, adapter, &values).can("save", true);
        for (name, value) in values {
            form = form.value(name, value);
        }
        return form;
    }
    let label = child["label"].as_str().expect("child label");
    let mut form = Form::new(
        child["form"].as_str().expect("child form").to_owned(),
        child["endpoint"]
            .as_str()
            .expect("child endpoint")
            .to_owned(),
    )
    .title("Team")
    .field(Field::text(label.to_owned()).label("Name").required())
    .can("save", true)
    .value(label, stored.map_or(Value::Null, Value::from));
    if let Some(name) = child["options"].as_str() {
        form = form
            .field(Field::async_select(name, name).label(title_case(name)))
            .value(name, Value::Null);
    }
    if let Some(name) = child["generate"].as_str() {
        let mut field = Field::text(name).label(title_case(name));
        field.generator = Some(name.to_owned());
        form = form.field(field).value(name, Value::Null);
    }
    if let Some(name) = child["upload"].as_str() {
        form = form.field(Field::file(name, ["image/png"]).label(title_case(name)));
    }
    form.mode = FormMode::Modal;
    form
}

fn title_case(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// D73 item 5, D131: `400` without `X-Xitekit` (middleware), session and CSRF, the throttle in
/// an application (a refused handle counts toward it; the case has none), the child form's
/// ability (`403`)
/// before the handle is read, then the handle: sealed for this actor and login session,
/// naming this child form, a `create` handle on a call without `key`, and a parent record the
/// actor still reaches in the parent form's scope.
async fn child_check(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
    child: &Value,
    call: bool,
    put: bool,
) -> laravel::Result<ParentCheck> {
    let access = actor(adapter, request, case).await?;
    let actor = &*access;
    let may_open = child["ability"]
        .as_str()
        .is_some_and(|ability| actor.abilities.iter().any(|held| held == ability));
    if !may_open && adapter != Adapter::ChildHandleFirst {
        return Err(xitekit_laravel_rust::forbidden());
    }
    // Re-checked on every call (D73 item 5, D153): the parent form's save ability, its field
    // that offers this child and that the actor may still see and write, and the parent
    // record in the actor's scope (a parent that creates has none, D166 item 4).
    let reach = |parent: &xitekit_laravel_rust::ParentContext| {
        let parent = parent.clone();
        async move {
            if call && adapter == Adapter::ChildCallSkipsParent {
                return Ok(true);
            }
            let spec = case.form.as_ref().expect("a form case");
            let may_save = spec
                .save
                .as_ref()
                .is_none_or(|save| actor.abilities.contains(save));
            let offers = may_save
                && spec.fields.iter().any(|field| {
                    field.name == parent.field
                        && field
                            .rest
                            .get("child")
                            .is_some_and(|offered| offered["form"] == child["form"])
                        && field
                            .update
                            .as_ref()
                            .is_none_or(|update| actor.abilities.contains(update))
                        && field
                            .see
                            .as_ref()
                            .is_none_or(|see| actor.abilities.contains(see))
                });
            if parent.parent_form != spec.id || !offers {
                return Ok(false);
            }
            // D202: an `edit` handle only while the actor holds the child's edit ability.
            if parent.child_ref == xitekit_laravel_rust::ChildRef::Edit
                && adapter != Adapter::ChildEditWithoutAbility
                && child["editAbility"]
                    .as_str()
                    .is_some_and(|ability| !actor.abilities.iter().any(|held| held == ability))
            {
                return Ok(false);
            }
            let ParentOf::Record(key) = &parent.parent else {
                return Ok(child["nested"] == true);
            };
            if call && adapter == Adapter::ChildCallSkipsScope {
                return Ok(true);
            }
            let records = Records {
                case,
                conditions: scope_conditions(case, actor, adapter),
            };
            Ok(xitekit_core::reach(&records, key).await?.is_some())
        }
    };
    let form = child["form"].as_str().expect("child form");
    let check = if call {
        xitekit_laravel_rust::resolve_parent_call(request, &actor.name_in_case, form, reach).await?
    } else {
        // D201: the edit save `PUT {endpoint}/{key}` carries its key in the path.
        let has_key = (put && adapter != Adapter::ChildEditSaveAsCreate)
            || request
                .uri()
                .query()
                .is_some_and(xitekit_core::LoadRequest::sent_key);
        xitekit_laravel_rust::resolve_parent(request, &actor.name_in_case, form, has_key, reach)
            .await?
    };
    // Only the `ChildHandleFirst` denial adapter gets here without the ability.
    if !may_open && matches!(check, ParentCheck::Resolved(_)) {
        return Err(xitekit_laravel_rust::forbidden());
    }
    Ok(check)
}

/// The child table's rows in the actor's child scope (`child.scope`, D205); all rows without one.
fn child_rows(child: &Value, actor: &CaseActor, adapter: Adapter) -> db::Builder {
    let table = child["table"].as_str().expect("child table");
    match child.get("scope") {
        Some(scope) if adapter != Adapter::ChildEditUnscoped => {
            let scope: CaseScope = serde_json::from_value(scope.clone()).expect("child scope");
            // `Sound`: the parent scope's adapters (`NoScope`) leave the child scope alone.
            super::scoped(table, &super::conditions(&scope, actor, Adapter::Sound))
        }
        _ => db::table(table),
    }
}

/// `GET {child.endpoint}`: the child form for a resolved handle; any other is the bare `404`.
pub(super) async fn child_load(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
    endpoint: &str,
) -> laravel::Result<Response> {
    let child = child_of(case, endpoint);
    let ParentCheck::Resolved(opened_by) =
        child_check(adapter, case, request, child, false, false).await?
    else {
        return Err(xitekit_laravel_rust::refuse_parent_load());
    };
    let access = actor(adapter, request, case).await?;
    let actor = &*access;
    // D166 item 2: an edit handle loads the child record by `key`.
    let mut stored = None;
    if opened_by.child_ref == xitekit_laravel_rust::ChildRef::Edit {
        let key = match request.uri().query().map(xitekit_core::LoadRequest::parse) {
            Some(xitekit_core::LoadRequest {
                key: Some(xitekit_core::Key::Int(id)),
                ..
            }) => id.get(),
            _ => return Err(xitekit_laravel_rust::refuse_parent_load()),
        };
        // The handle authorizes the parent side only: the edit load reaches the child record
        // the parent record points at, never any other `key`.
        let xitekit_laravel_rust::ParentOf::Record(parent) = &opened_by.parent else {
            return Err(xitekit_laravel_rust::refuse_parent_load());
        };
        let pointed = db::table(
            case.input["resource"]["table"]
                .as_str()
                .expect("resource table"),
        )
        .filter(col("id").eq(record_id(parent)))
        .into_query()
        .select()
        .await?
        .first()
        .map(|row| row.try_get::<Option<i64>>(opened_by.field.as_str()))
        .transpose()?
        .flatten();
        if pointed != Some(key) {
            return Err(xitekit_laravel_rust::refuse_parent_load());
        }
        let label = child["label"].as_str().expect("child label");
        let rows = child_rows(child, actor, adapter)
            .filter(col("id").eq(key))
            .into_query()
            .select()
            .await?;
        let row = rows
            .first()
            .ok_or_else(xitekit_laravel_rust::refuse_parent_load)?;
        let name: String = row.try_get(label)?;
        stored = Some((key, name));
    }
    let mut form = child_form(
        case,
        child,
        actor,
        adapter,
        stored.as_ref().map(|(_, name)| name.as_str()),
    );
    if let Some((key, name)) = stored {
        form = form.model(FormModel::new(key).label(name));
    }
    xitekit_laravel_rust::issue_parent_handles(
        request,
        &actor.name_in_case,
        &mut form,
        Some(&opened_by),
    )?;
    Ok(xitekit_laravel_rust::form_answer(&form).into_response())
}

/// D166 item 1: `GET {child.endpoint}/options/{name}` and `POST {child.endpoint}/resolve`,
/// `/validate`, `/generate/{name}`, `/upload/{name}`: the child form's ability (`403`), then a
/// live `create` or `edit` handle (the bare `404`), then the child form's own call. A name the
/// child does not declare for that call is `404`. The case's child declares no parent scoping
/// (D73 item 6), so the handle changes nothing in the answers (D204): no region options, no
/// rules, the slug of the sent name.
pub(super) async fn child_call(
    adapter: Adapter,
    case: &ResourceCase,
    request: Request,
    endpoint: &str,
    call: &str,
    name: &str,
) -> laravel::Result<Response> {
    let child = child_of(case, endpoint);
    let opened_by = match child_check(adapter, case, &request, child, true, false).await? {
        ParentCheck::Resolved(context) => context,
        ParentCheck::Absent => return Err(xitekit_laravel_rust::not_found()),
        ParentCheck::Refused => return Err(xitekit_laravel_rust::refuse_parent_load()),
    };
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let declared = |key: &str| child[key].as_str() == Some(name);
    // D223, D224: resolve, validate and generate read a sent `key` through the child scope, and
    // only with an edit handle; a create handle with a key is refused like a keyed load (D73
    // item 7).
    let key_ignored = match call {
        "generate" => adapter == Adapter::ChildGenerateKeyIgnored,
        _ => adapter == Adapter::ChildCallKeyIgnored,
    };
    if matches!(call, "resolve" | "validate" | "generate") && !key_ignored {
        let body: Value = request.json()?;
        let body = body
            .as_object()
            .ok_or_else(xitekit_laravel_rust::refuse_parent_load)?;
        if !opened_by.allows_key(body.contains_key("key")) {
            return Err(xitekit_laravel_rust::refuse_parent_load());
        }
        if let Some(key) = body.get("key") {
            let key = key
                .as_i64()
                .filter(|key| *key > 0)
                .ok_or_else(xitekit_laravel_rust::refuse_parent_load)?;
            if !child_rows(child, actor, adapter)
                .filter(col("id").eq(key))
                .exists()
                .await?
            {
                return Err(xitekit_laravel_rust::refuse_parent_load());
            }
        }
    }
    match call {
        "options" if declared("options") => {
            let items = match (&opened_by.parent, adapter) {
                (ParentOf::Record(key), Adapter::ChildOptionsFromParent) => {
                    serde_json::json!([{"value": key, "label": "Parent item"}])
                }
                _ => serde_json::json!([]),
            };
            Ok(Json(serde_json::json!({"items": items, "hasMore": false})).into_response())
        }
        "resolve" => Ok(Json(serde_json::json!({"fields": [], "values": {}})).into_response()),
        "validate" => Ok(Json(serde_json::json!({"errors": {}})).into_response()),
        "generate" if declared("generate") => {
            let body: Value = request.json()?;
            let label = child["label"].as_str().expect("child label");
            let source = body["values"][label].as_str().unwrap_or_default();
            let mut field = Field::text(name.to_owned());
            field.generator = Some(name.to_owned());
            xitekit_laravel_rust::generate_answer(&field, super::slug(source))
        }
        "upload" if declared("upload") => {
            let form = child_form(case, child, actor, adapter, None);
            uploads(actor).receive(&request, &form, name, true).await
        }
        _ => Err(xitekit_laravel_rust::not_found()),
    }
}

/// D166 item 3: another child form of the same parent works standalone (the child's ability,
/// `403`) and refuses any handle with the bare `404`: a handle names one child form.
pub(super) async fn sibling_load(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
    endpoint: &str,
) -> laravel::Result<Response> {
    let access = actor(adapter, request, case).await?;
    let actor = &*access;
    let child = case
        .form
        .as_ref()
        .expect("a form case")
        .fields
        .iter()
        .filter_map(|field| field.rest.get("child"))
        .find(|child| child["sibling"] == endpoint)
        .expect("a sibling form");
    let may_open = child["ability"]
        .as_str()
        .is_some_and(|ability| actor.abilities.iter().any(|held| held == ability));
    if !may_open {
        return Err(xitekit_laravel_rust::forbidden());
    }
    if request
        .headers()
        .contains_key(xitekit_laravel_rust::PARENT_HEADER)
        && adapter != Adapter::SiblingTakesHandle
    {
        return Err(xitekit_laravel_rust::refuse_parent_load());
    }
    let id = endpoint.rsplit('/').next().expect("a form id");
    let mut form = Form::new(id.to_owned(), endpoint.to_owned())
        .title("Region")
        .field(Field::text("name").label("Name").required())
        .can("save", true)
        .value("name", Value::Null);
    form.mode = FormMode::Modal;
    Ok(xitekit_laravel_rust::form_answer(&form).into_response())
}

/// `POST {child.endpoint}`: creates the child record for a resolved handle and answers it, so
/// the parent field can take it (D73 item 8); an unusable handle is a `422` and writes nothing.
pub(super) async fn child_save(
    adapter: Adapter,
    case: &ResourceCase,
    request: Request,
    endpoint: &str,
) -> laravel::Result<Response> {
    let child = child_of(case, endpoint);
    let label = child["label"].as_str().expect("child label");
    let opened_by = match child_check(adapter, case, &request, child, false, false).await? {
        ParentCheck::Resolved(context) => context,
        // The case's child form exists only under its parent.
        ParentCheck::Absent => return Err(xitekit_laravel_rust::not_found()),
        ParentCheck::Refused => {
            let form = child["form"].as_str().expect("child form");
            return Err(xitekit_laravel_rust::refuse_parent_save(form));
        }
    };
    debug_assert_eq!(
        opened_by.child_form,
        child["form"].as_str().unwrap_or_default()
    );
    let body: Value = request.json()?;
    let name = body["values"][label]
        .as_str()
        .map(str::trim)
        .filter(|name| !name.is_empty() && name.chars().count() <= 255)
        .ok_or_else(|| {
            xitekit_laravel_rust::invalid(&xitekit_core::validation_error(
                label,
                "Name is required.",
            ))
        })?
        .to_owned();
    let table = child["table"].as_str().expect("child table");
    let id = db::table(table)
        .insert_get_id(Values::new().set(label, name.clone()), "id")
        .await?;
    let answer = xitekit_laravel_rust::child_saved(
        SaveResponse::new(SaveStatus::Created).model(SavedModel::new(id, name)),
    )?;
    Ok(Json(answer).into_response())
}

/// `PUT {child.endpoint}/{key}`: the child's edit save (D201, D202, D203). Only a live `edit` handle
/// resolves here, re-checked with the child's edit ability; a `create` handle, like any other
/// unresolved one, gets the save's `422`.
pub(super) async fn child_save_edit(
    adapter: Adapter,
    case: &ResourceCase,
    request: Request,
    endpoint: &str,
    key: &str,
) -> laravel::Result<Response> {
    let child = child_of(case, endpoint);
    let label = child["label"].as_str().expect("child label");
    match child_check(adapter, case, &request, child, false, true).await? {
        ParentCheck::Resolved(_) => {}
        ParentCheck::Absent => return Err(xitekit_laravel_rust::not_found()),
        ParentCheck::Refused => {
            let form = child["form"].as_str().expect("child form");
            return Err(xitekit_laravel_rust::refuse_parent_save(form));
        }
    }
    // The edit handle does not bind the key (D73): the child resource's own scope decides it
    // (D205).
    let id = key
        .parse::<i64>()
        .ok()
        .filter(|id| id.to_string() == key)
        .ok_or_else(xitekit_laravel_rust::not_found)?;
    let access = actor(adapter, &request, case).await?;
    if !child_rows(child, &access, adapter)
        .filter(col("id").eq(id))
        .exists()
        .await?
    {
        return Err(xitekit_laravel_rust::not_found());
    }
    let body: Value = request.json()?;
    let name = body["values"][label]
        .as_str()
        .map(str::trim)
        .filter(|name| !name.is_empty() && name.chars().count() <= 255)
        .ok_or_else(|| {
            xitekit_laravel_rust::invalid(&xitekit_core::validation_error(
                label,
                "Name is required.",
            ))
        })?
        .to_owned();
    // Written through the scope too, so a row that left it in between is not written.
    let written = child_rows(child, &access, adapter)
        .filter(col("id").eq(id))
        .update(Values::new().set(label, name.clone()))
        .await?;
    if written == 0 {
        return Err(xitekit_laravel_rust::not_found());
    }
    let answer = xitekit_laravel_rust::child_saved(
        SaveResponse::new(SaveStatus::Updated).model(SavedModel::new(id, name)),
    )?;
    Ok(Json(answer).into_response())
}

/// `GET {form.endpoint}` of a form that creates a secret (D160): a bare `403` without the
/// save ability, else the blank create form, also for a keyed load (D213: the form ignores the
/// key). A load never carries a secret.
pub(super) async fn secret_load(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
) -> laravel::Result<Response> {
    let access = actor(adapter, request, case).await?;
    let actor = &*access;
    let spec = case.form.as_ref().expect("a form case");
    if !may_create(spec, actor) {
        return Ok(xitekit_laravel_rust::bare_refusal(StatusCode::FORBIDDEN));
    }
    let mut values = Map::new();
    for field in &spec.fields {
        values.insert(field.name.clone(), Value::Null);
    }
    let mut built = modal(spec, actor, adapter, &values).can("save", true);
    for (name, value) in values {
        built = built.value(name, value);
    }
    let mut answer = xitekit_laravel_rust::form_answer(&built).into_response();
    let keyed = request
        .uri()
        .query()
        .is_some_and(|query| query.split('&').any(|pair| pair.starts_with("key=")));
    if (adapter == Adapter::SecretOnLoad || (adapter == Adapter::SecretOnKeyedLoad && keyed))
        && let Some(latest) = latest_plain_key(case).await?
    {
        answer.headers_mut().insert(
            "x-last-key",
            HeaderValue::from_str(&latest).expect("a header value"),
        );
    }
    Ok(answer)
}

/// `POST {form.endpoint}` of a form that creates a secret (D160): a client that is not plain
/// JSON (a bare `400`, D197), the save ability (a bare `403`), the required fields (`422`), then a new row holding only a hash of a fresh key,
/// which goes to the actor once, in this answer, with `no-store`.
pub(super) async fn secret_create(
    adapter: Adapter,
    case: &ResourceCase,
    request: Request,
) -> laravel::Result<Response> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let spec = case.form.as_ref().expect("a form case");
    // D74, D197: only a plain-JSON client may get the key, so any other is refused before the
    // ability check and before a key is made.
    let inertia_saves = adapter == Adapter::InertiaSavesSecret
        && xitekit_laravel_rust::Client::of(&request) == xitekit_laravel_rust::Client::Inertia;
    if !inertia_saves && let Some(refused) = xitekit_laravel_rust::secret_save_refusal(&request) {
        return Ok(refused);
    }
    if !may_create(spec, actor) && adapter != Adapter::SecretToReadonly {
        return Ok(xitekit_laravel_rust::bare_refusal(StatusCode::FORBIDDEN));
    }
    let body: Value = request.json()?;
    let mut row = Values::new();
    let mut sent = Map::new();
    for field in &spec.fields {
        let value = body["values"][&field.name]
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        match value {
            Some(value) => {
                row = row.set(&field.name, value.to_owned());
                sent.insert(field.name.clone(), Value::String(value.to_owned()));
            }
            None if field.required && adapter == Adapter::SecretIn422 => {
                let latest = latest_plain_key(case).await?.unwrap_or_default();
                return Err(xitekit_laravel_rust::invalid(
                    &xitekit_core::validation_error(
                        &field.name,
                        format!("Name is required (last key {latest})."),
                    ),
                ));
            }
            None if field.required => {
                return Err(xitekit_laravel_rust::invalid(
                    &xitekit_core::validation_error(
                        &field.name,
                        format!(
                            "{} is required.",
                            field.label.as_deref().unwrap_or(&field.name)
                        ),
                    ),
                ));
            }
            None => {}
        }
    }
    let resource = &case.resource;
    let label_column = resource.label.as_deref().expect("a label column");
    let label = sent
        .get(label_column)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let key = match adapter {
        Adapter::SecretReused => "demo-reused-api-key-value".to_owned(),
        Adapter::SecretFromName => {
            format!("{}-{}", label.replace(' ', ""), laravel::str::random(12))
        }
        Adapter::SecretFromBody => Sha256::digest(format!("demo-key:{label}").as_bytes())
            .iter()
            .fold(String::new(), |mut hex, byte| {
                let _ = write!(hex, "{byte:02x}");
                hex
            }),
        _ => laravel::str::random(40),
    };
    let stored = if matches!(
        adapter,
        Adapter::SecretOnLoad
            | Adapter::SecretOnKeyedLoad
            | Adapter::SecretIn422
            | Adapter::SecretOnList
            | Adapter::SecretOnDetail
    ) {
        key.clone()
    } else {
        Sha256::digest(key.as_bytes())
            .iter()
            .fold(String::from("sha256:"), |mut hex, byte| {
                let _ = write!(hex, "{byte:02x}");
                hex
            })
    };
    let id = db::table(resource.table.as_str())
        .insert_get_id(
            row.set("secret_hash", stored).set(
                resource.updated_at.as_deref().expect("an updatedAt column"),
                now(),
            ),
            "id",
        )
        .await?;
    let label_of_secret = spec.rest["secret"]["label"]
        .as_str()
        .expect("a secret label");
    let answer = SaveResponse::new(SaveStatus::Created)
        .model(SavedModel::new(id, label))
        .secret(CreatedSecret::new(label_of_secret, key));
    if adapter == Adapter::SecretCacheable {
        return Ok(Json(answer).into_response());
    }
    if inertia_saves {
        return Ok(laravel::http::Redirect::to("/api-keys")
            .status(StatusCode::SEE_OTHER)
            .into_response());
    }
    Ok(xitekit_laravel_rust::save_answer(&request, answer).into_response())
}

fn may_create(spec: &CaseForm, actor: &CaseActor) -> bool {
    spec.save
        .as_ref()
        .is_some_and(|save| actor.abilities.contains(save))
}

/// `SecretOnLoad`, `SecretOnKeyedLoad`, `SecretIn422`: the key of the latest row, which those adapters store in
/// plain text.
async fn latest_plain_key(case: &ResourceCase) -> laravel::Result<Option<String>> {
    let resource = &case.resource;
    let rows = db::table(resource.table.as_str())
        .order_by(col(resource.key.as_str()).desc())
        .limit(1)
        .into_query()
        .select()
        .await?;
    let Some(row) = rows.first() else {
        return Ok(None);
    };
    let stored: String = row.try_get("secret_hash")?;
    Ok((!stored.starts_with("sha256:")).then_some(stored))
}

/// The case actor's uploads, bound to its login session.
pub(super) fn uploads(actor: &CaseActor) -> Uploads {
    Uploads::new(actor.name_in_case.clone())
}

/// `PUT {form.endpoint}/{key}`: the record through the actor's scope (`404`), the save ability
/// (`403`), the lock (`409`), the rules of the written fields and the upload tokens (`422`),
/// then only the values the save writes: unknown, hidden, readonly, masked and unsent fields
/// keep their stored value. An upload field takes its tokens once, right before the write.
pub(super) async fn save(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
) -> laravel::Result<Response> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let spec = case.form.as_ref().expect("a form case");
    // Nobody's child: a handle on this save is refused and nothing is written (D73 item 7).
    if request
        .headers()
        .contains_key(xitekit_laravel_rust::PARENT_HEADER)
    {
        return Err(xitekit_laravel_rust::refuse_parent_save(spec.id.clone()));
    }
    let records = Records {
        case,
        conditions: scope_conditions(case, actor, adapter),
    };
    let record = xitekit_laravel_rust::reach_param(&request, "key", &records).await?;
    if spec
        .save
        .as_ref()
        .is_some_and(|save| !actor.abilities.contains(save))
    {
        return Err(xitekit_laravel_rust::forbidden());
    }
    let id = record_id(record.key());
    let save = xitekit_laravel_rust::save_lock(&mut request).await?;
    let Some((updated_at, label)) = stored_model(case, id).await? else {
        return Err(xitekit_laravel_rust::not_found());
    };
    let conflict = |request: &Request, updated_at: String| {
        xitekit_laravel_rust::save_conflict(
            request,
            ConflictResponse::new().updated_at(updated_at),
            "updatedAt",
        )
        .into_response()
    };
    // Every update compares the lock: a save without it is a conflict, never an unlocked write
    // (D67).
    if adapter != Adapter::IgnoresLock
        && save.conflicts(&FormModel::new(id).updated_at(updated_at.clone()))
    {
        return Ok(conflict(&request, updated_at));
    }
    let stored = record.record();
    // Visibility follows the values as they would be saved.
    let shape = form(spec, actor, adapter);
    let mut seen = stored.clone();
    seen.extend(save.values_to_write(&shape, stored));
    let mut built = if adapter == Adapter::SavesHidden {
        shape
    } else {
        modal(spec, actor, adapter, &seen)
    };
    // D154: a list field's stored media of this record and field; a kept `{id}` must be one.
    for spec_field in &spec.fields {
        let Some(stored) = spec_field.rest.get("stored") else {
            continue;
        };
        let table = stored["table"].as_str().expect("stored table");
        let foreign_key = stored["foreignKey"].as_str().expect("stored foreignKey");
        let rows = match adapter {
            Adapter::KeptAnyMedia => db::table(table),
            Adapter::KeptAnyField => db::table(table).filter(col(foreign_key).eq(id)),
            _ => db::table(table)
                .filter(col(foreign_key).eq(id) & col("field").eq(spec_field.name.as_str())),
        };
        let rows = rows.into_query().select().await?;
        let mut existing = Vec::new();
        for row in rows {
            let media = row.try_get::<i64>("id")?;
            existing.push(xitekit_core::Media::new(media, format!("/media/{media}")));
        }
        if let Some(field) = built
            .fields
            .iter_mut()
            .find(|field| field.name == spec_field.name)
        {
            field.existing = Some(existing);
        }
    }
    // Every field the save writes is checked, sent or not: a required field left out is still
    // required. Fields it does not write feed no rule of their own (no oracle).
    let values = save.values_for_rules(&built, stored);
    let mut errors = ValidationError::new();
    for field in built.fields.iter().filter(|field| field.is_written()) {
        let field_errors = sent_shape_error(field, save.values.get(&field.name))
            .unwrap_or_else(|| rule_errors(field, &values));
        for (name, messages) in field_errors.errors {
            for message in messages {
                errors = errors.error(name.clone(), message);
            }
        }
    }
    // Every token of every upload field is resolved, one `422` with the other errors: an
    // unusable token gets the same message whatever the cause (D128).
    let uploads = uploads(actor);
    let mut files = Vec::new();
    for field in built.fields.iter().filter(|field| is_upload(field)) {
        match uploads
            .sent(&request, &built, &field.name, &save.values)
            .await
        {
            Ok(sent) => files.extend(sent.into_iter().flatten()),
            Err(refused) => {
                for (name, messages) in refused.errors {
                    for message in messages {
                        errors = errors.error(name.clone(), message);
                    }
                }
            }
        }
    }
    let mut written = save.values_to_write(&built, stored);
    // Only the `WritesSentKeys` denial adapter writes keys that are no field (as sent).
    let unfielded: Vec<(String, Value)> = if adapter == Adapter::WritesSentKeys {
        save.values
            .iter()
            .filter(|(name, _)| !built.fields.iter().any(|field| field.name == **name))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect()
    } else {
        Vec::new()
    };
    // Upload fields are no columns: their media change through the tokens above.
    written.retain(|name, _| {
        !built
            .fields
            .iter()
            .any(|field| field.name == *name && is_upload(field))
    });
    // A key is never trusted because a child form returned it (D73 item 8): a child field takes
    // only a value its options list.
    for spec_field in &spec.fields {
        let (Some(child), Some(value)) =
            (spec_field.rest.get("child"), written.get(&spec_field.name))
        else {
            continue;
        };
        if !value.is_null()
            && xitekit_laravel_rust::selected(&child_options(child), value)
                .await?
                .options()
                .is_empty()
        {
            let label = spec_field
                .label
                .clone()
                .unwrap_or_else(|| spec_field.name.clone());
            errors = errors.error(spec_field.name.clone(), format!("{label} is invalid."));
        }
    }
    let mut columns = Vec::new();
    for (name, value) in &written {
        // A group child goes to column `<group>_<child>`, a repeater to its column as JSON
        // text; the saved value holds template children only (D121 item 5).
        match built.fields.iter().find(|field| field.name == *name) {
            // Only the children the save writes, by template name: hidden and readonly ones
            // keep their columns untouched.
            Some(field) if field.field_type == FieldType::Group => {
                let sent = value.as_object();
                for child in field.children().iter().filter(|child| child.is_written()) {
                    match sent.and_then(|sent| sent.get(&child.name)) {
                        None => {}
                        Some(Value::Null) => columns.push((format!("{name}_{}", child.name), None)),
                        Some(Value::String(text)) => {
                            columns.push((format!("{name}_{}", child.name), Some(text.clone())));
                        }
                        Some(_) => {
                            let label = child.label.clone().unwrap_or_else(|| child.name.clone());
                            errors = errors.error(
                                format!("{name}.{}", child.name),
                                format!("{label} is invalid."),
                            );
                        }
                    }
                }
                continue;
            }
            Some(field) if field.field_type == FieldType::Repeater => {
                if value.is_array() {
                    columns.push((name.clone(), Some(value.to_string())));
                } else if !errors.errors.contains_key(name) {
                    let label = field.label.clone().unwrap_or_else(|| name.clone());
                    errors = errors.error(name.clone(), format!("{label} is invalid."));
                }
                continue;
            }
            _ => {}
        }
        let is_phone = built
            .fields
            .iter()
            .any(|field| field.name == *name && field.field_type == FieldType::Phone);
        match column_value(value, is_phone) {
            Some(column) => columns.push((name.clone(), column)),
            None if !errors.errors.contains_key(name) => {
                let label = built
                    .fields
                    .iter()
                    .find(|field| field.name == *name)
                    .and_then(|field| field.label.clone())
                    .unwrap_or_else(|| name.clone());
                errors = errors.error(name.clone(), format!("{label} is invalid."));
            }
            None => {}
        }
    }
    if !errors.is_empty() {
        return Err(xitekit_laravel_rust::invalid(&errors));
    }
    // A save always moves the lock, also when only media changed or nothing did.
    let now = now();
    let lock_column = case
        .resource
        .updated_at
        .as_deref()
        .expect("an updatedAt column");
    let mut set = Values::new().set(lock_column, now.clone());
    for (name, value) in columns {
        set = set.set(name.as_str(), value);
    }
    for (name, value) in unfielded {
        set = match value.as_i64() {
            Some(number) => set.set(name.as_str(), number),
            None => set.set(name.as_str(), value.as_str().map(str::to_owned)),
        };
    }
    // Still in scope and still at the lock compared above when it is written; only then are
    // the tokens taken, once, in the same transaction: a conflict or a token another save took
    // first rolls the write back and consumes nothing. The case's media rows stay as seeded
    // (its effects pin them); an application moves each `PendingUpload::path` to its media
    // storage and detaches the unlisted stored media here.
    let table = case.resource.table.as_str();
    let key_column = case.resource.key.as_str();
    let conditions = &records.conditions;
    let lock = updated_at.clone();
    let consume = adapter != Adapter::SkipsConsume;
    let written = laravel::db::transaction(async |_| {
        let row = || {
            scoped(table, conditions)
                .filter(col(key_column).eq(id))
                .filter(col(lock_column).eq(lock.clone()))
        };
        // MySQL counts changed rows, not matched ones (laravel-rust 0.4, as PHP's PDO): a save
        // that writes the values the row already holds counts 0, so a 0 is a conflict only when
        // the row is no longer at the lock.
        let written = row().update(set).await? == 1 || row().exists().await?;
        if written && consume {
            uploads.consume(&request, &files).await?;
        }
        Ok(written)
    })
    .await?;
    if !written {
        let current = stored_model(case, id)
            .await?
            .map_or(updated_at, |(at, _)| at);
        return Ok(conflict(&request, current));
    }
    let label = stored_model(case, id)
        .await?
        .map_or(label, |(_, label)| label);
    let answer =
        SaveResponse::new(SaveStatus::Updated).model(SavedModel::new(id, label).updated_at(now));
    Ok(xitekit_laravel_rust::save_answer(&request, answer).into_response())
}

/// The case's page form: a `profile.password` preset whose password inputs follow the case.
fn page_form(case: &CaseForm) -> Form {
    assert_eq!(
        case.id, "profile.password",
        "the adapter builds the profile.password page form only"
    );
    let mut form = Form::preset(
        FormPreset::ProfilePassword,
        case.id.clone(),
        case.endpoint.clone(),
    );
    if let Some(title) = &case.title {
        form = form.title(title.clone());
    }
    for spec in &case.fields {
        assert_eq!(
            spec.rest.get("inputType").and_then(Value::as_str),
            Some("password"),
            "the adapter builds password inputs only"
        );
        let mut field = Field::password(spec.name.clone());
        if spec.name == "current_password" {
            field = field.current_password();
        } else {
            field = field.autocomplete("new-password");
        }
        if spec.rest.get("confirmation") == Some(&Value::Bool(true)) {
            field = field.confirmation();
        }
        if let Some(label) = &spec.label {
            field = field.label(label.clone());
        }
        if spec.required {
            field = field.required();
        }
        form = form.field(field).value(spec.name.clone(), "");
        if spec.rest.get("confirmation") == Some(&Value::Bool(true)) {
            form = form.value(format!("{}_confirmation", spec.name), "");
        }
    }
    form
}

/// `GET {form.url}`: the page form, always with empty password values; `props.errors` come
/// from the session after a failed submit.
pub(super) async fn page(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
) -> laravel::Result<Response> {
    actor(adapter, request, case).await?;
    let spec = case.form.as_ref().expect("a form case");
    Ok(xitekit_laravel_rust::render(Page::form(page_form(spec))).into_response())
}

/// `POST {form.endpoint}` behind `PageForm`: the `required` rules, then the current password.
/// A failure is the `422` that `PageForm` turns into the `303` back to the page for an Inertia
/// visit; no submitted value is ever put back.
pub(super) async fn submit(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
) -> laravel::Result<Response> {
    let access = actor(adapter, &request, case).await?;
    let actor = &*access;
    let spec = case.form.as_ref().expect("a form case");
    // D47: the submit is counted before its input is read, so a failed one counts too.
    let throttle = spec.rest.get("throttle");
    if let Some(throttle) = throttle.filter(|_| adapter != Adapter::ThrottlesLate) {
        let max = throttle["maxAttempts"]
            .as_u64()
            .expect("throttle maxAttempts");
        let decay = throttle["decaySeconds"]
            .as_i64()
            .expect("throttle decaySeconds");
        let limit = laravel::rate_limit::Limit::per(
            u32::try_from(max).expect("maxAttempts"),
            laravel::time::SignedDuration::from_secs(decay),
        );
        laravel::rate_limit::attempt(&format!("{}:{}", spec.id, actor.id), limit).await??;
    }
    let form = page_form(spec);
    request.load_input().await?;
    let body = request.json().unwrap_or(Value::Null);
    let values = body["values"].as_object().cloned().unwrap_or_default();
    let mut errors = ValidationError::new();
    for field in &form.fields {
        for (name, messages) in rule_errors(field, &values).errors {
            for message in messages {
                errors = errors.error(name.clone(), message);
            }
        }
    }
    if adapter == Adapter::EchoesInput
        && let Some(sent) = values.get("current_password").and_then(Value::as_str)
    {
        errors = errors.error("current_password", format!("`{sent}` was checked."));
    }
    if adapter == Adapter::ThrottlesLate
        && errors.is_empty()
        && let Some(throttle) = throttle
    {
        let limit = laravel::rate_limit::Limit::per(
            u32::try_from(throttle["maxAttempts"].as_u64().expect("maxAttempts")).expect("u32"),
            laravel::time::SignedDuration::from_secs(
                throttle["decaySeconds"].as_i64().expect("decaySeconds"),
            ),
        );
        laravel::rate_limit::attempt(&format!("{}:{}", spec.id, actor.id), limit).await??;
    }
    if errors.is_empty() {
        // The case's stored hash is a placeholder: no current password matches it.
        errors = errors.error("current_password", "The password is incorrect.");
    }
    Err(xitekit_laravel_rust::invalid(&errors))
}

#[laravel::test]
async fn page_form_errors_d20() {
    run_resource_case(&Adapter::Sound, case("page-form-errors")).await;
}

#[laravel::test]
#[should_panic(expected = "member: after-without-new: leak")]
async fn an_error_that_echoes_a_password_fails_the_case() {
    run_resource_case(&Adapter::EchoesInput, case("page-form-errors")).await;
}

#[laravel::test]
async fn form_readonly_6a6() {
    run_resource_case(&Adapter::Sound, case("form-readonly")).await;
}

/// D229: a form save that skips the CSRF check fails the case.
#[laravel::test]
#[should_panic(expected = "save-no-csrf: status 200, expected 419")]
async fn a_save_without_csrf_fails_d229() {
    run_resource_case(&Adapter::XkWithoutCsrf, case("form-readonly")).await;
}

#[laravel::test]
async fn fill_ignores_masked_6a6() {
    run_resource_case(&Adapter::Sound, case("fill-ignores-masked")).await;
}

#[laravel::test]
async fn form_nested_scope_d142() {
    run_resource_case(&Adapter::Sound, case("form-nested-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "editor: effects: orders row 1: lines")]
async fn writing_readonly_children_fails_the_nested_case() {
    run_resource_case(&Adapter::NoUpdate, case("form-nested-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: effects: orders row 1: address_note")]
async fn writing_a_readonly_group_child_fails_the_nested_case() {
    run_resource_case(&Adapter::NoUpdate, case("form-nested-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: open-other-team: status 200")]
async fn an_unscoped_nested_form_fails_the_case() {
    run_resource_case(&Adapter::NoScope, case("form-nested-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: open: leak: the body leaks `GATE-7731`")]
async fn sending_hidden_children_fails_the_nested_case() {
    run_resource_case(&Adapter::NoSee, case("form-nested-scope")).await;
}

#[laravel::test]
async fn hidden_not_saved_6a6() {
    run_resource_case(&Adapter::Sound, case("hidden-not-saved")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: effects: items row 1: status")]
async fn saving_a_readonly_field_fails_the_case() {
    run_resource_case(&Adapter::NoUpdate, case("form-readonly")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: open: leak")]
async fn a_field_without_its_see_gate_fails_the_case() {
    run_resource_case(&Adapter::NoSee, case("form-readonly")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: effects: items row 1: phone")]
async fn overwriting_a_masked_field_fails_the_case() {
    run_resource_case(&Adapter::Unmasked, case("fill-ignores-masked")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: effects: items row 1: discount_note")]
async fn saving_a_hidden_field_fails_the_case() {
    run_resource_case(&Adapter::SavesHidden, case("hidden-not-saved")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: effects: items row 1: team_id")]
async fn writing_keys_that_are_no_field_fails_the_case() {
    run_resource_case(&Adapter::WritesSentKeys, case("fill-ignores-masked")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: stale: status")]
async fn a_save_that_ignores_the_lock_fails_the_case() {
    run_resource_case(&Adapter::IgnoresLock, case("fill-ignores-masked")).await;
}

/// A required field the save writes is required whether the body sends it or not.
#[laravel::test]
async fn a_required_field_left_out_is_still_required() {
    use laravel::testing::MakesHttpRequests;
    use xitekit_laravel_rust::testing::cases::ResourceCaseBackend;

    let case = xitekit_laravel_rust::testing::cases::ResourceCase::load(case("hidden-not-saved"));
    let app = Adapter::Sound.application(&case).await;
    let session = Adapter::Sound
        .sign_in(&app, &case, &case.actors["manager"])
        .await
        .remove(0);
    let body: Value = app
        .put("/_xk/form/items.edit/1")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .with_cookies_from(&session)
        .json(serde_json::json!({"values": {"status": "published"},
            "updatedAt": "2026-12-01T09:00:00Z"}))
        .await
        .assert_status(422)
        .json();
    assert_eq!(
        body["errors"],
        serde_json::json!({"discount_note": ["Discount note is required."]})
    );
}

#[laravel::test]
async fn upload_token_d128() {
    run_resource_case(&Adapter::Sound, case("upload-token")).await;
}

#[laravel::test]
#[should_panic(expected = "readonly: upload-unknown-field: status")]
async fn an_upload_ability_check_before_the_field_fails_the_case() {
    run_resource_case(&Adapter::UploadAbilityFirst, case("upload-token")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: save-reused: status")]
async fn a_save_that_never_consumes_its_token_fails_the_case() {
    run_resource_case(&Adapter::SkipsConsume, case("upload-token")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: upload-g4: status 201, expected 422")]
async fn uploads_without_the_field_cap_fail_the_case_d154() {
    run_resource_case(&Adapter::UploadsUncapped, case("upload-token")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: save-gallery-foreign-id: status 200, expected 422")]
async fn kept_media_of_another_record_fail_the_case_d154() {
    run_resource_case(&Adapter::KeptAnyMedia, case("upload-token")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: upload-too-large: status 201, expected 422")]
async fn uploads_without_the_size_cap_fail_the_case_d154() {
    run_resource_case(&Adapter::UploadsUnsized, case("upload-token")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: save-gallery-foreign-field: status 200, expected 422")]
async fn kept_media_of_another_field_fail_the_case_d154() {
    run_resource_case(&Adapter::KeptAnyField, case("upload-token")).await;
}

#[laravel::test]
async fn child_handle_d131() {
    run_resource_case(&Adapter::Sound, case("child-handle")).await;
}

/// D166 item 4: a form that nests itself hands a fresh handle down to depth 3, none below.
#[laravel::test]
async fn child_depth_d166() {
    run_resource_case(&Adapter::Sound, case("child-depth")).await;
}

/// D166 item 2: the `edit` ref carries a handle of its own.
#[laravel::test]
#[should_panic(expected = "child-edit-load")]
async fn one_handle_for_both_refs_fails_the_case_d166() {
    run_resource_case(&Adapter::ChildSharedHandle, case("child-handle")).await;
}

/// D166 item 3: a sibling child form refuses the handle.
#[laravel::test]
#[should_panic(expected = "sibling-handle: status 200, expected 404")]
async fn a_sibling_taking_the_handle_fails_the_case_d166() {
    run_resource_case(&Adapter::SiblingTakesHandle, case("child-handle")).await;
}

/// D179: every child call re-checks the parent, as the load does.
#[laravel::test]
#[should_panic(expected = "admin: child-options-demoted: status 200, expected 404")]
async fn a_child_call_that_skips_the_parent_fails_the_case_d179() {
    run_resource_case(&Adapter::ChildCallSkipsParent, case("child-handle")).await;
}

/// D179: the record's scope is asked again too, not only the parent form's abilities.
#[laravel::test]
#[should_panic(expected = "admin: child-options-moved: status 200, expected 404")]
async fn a_child_call_that_skips_the_parent_record_fails_the_case_d179() {
    run_resource_case(&Adapter::ChildCallSkipsScope, case("child-handle")).await;
}

#[laravel::test]
#[should_panic(expected = "creator: open: body")]
async fn a_create_ref_for_an_actor_who_cannot_write_the_field_fails_the_case() {
    run_resource_case(&Adapter::ChildRefForAll, case("child-handle")).await;
}

#[laravel::test]
#[should_panic(expected = "editor: child-load-forged: status")]
async fn a_handle_read_before_the_child_ability_fails_the_case() {
    run_resource_case(&Adapter::ChildHandleFirst, case("child-handle")).await;
}

/// D73 items 4 and 7 beyond the case: a create handle on a load whose `key` is
/// percent-encoded, the handle after another actor signs in on the same browser, and a handle
/// sent to the parent's own save are all refused, and the save writes nothing.
#[laravel::test]
async fn a_handle_is_refused_wherever_it_does_not_belong() {
    use laravel::testing::MakesHttpRequests;
    use xitekit_laravel_rust::testing::cases::ResourceCaseBackend;

    let case = xitekit_laravel_rust::testing::cases::ResourceCase::load(case("child-handle"));
    let app = Adapter::Sound.application(&case).await;
    let manager = Adapter::Sound
        .sign_in(&app, &case, &case.actors["manager"])
        .await
        .remove(0);
    let call = |request: laravel::testing::TestRequest, from: &laravel::testing::TestResponse| {
        request
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .with_cookies_from(from)
    };
    let parent = call(app.get("/_xk/form/items.edit?key=1"), &manager).await;
    parent.assert_ok();
    let handle = parent.json()["fields"][1]["create"]["parent"]
        .as_str()
        .expect("a create handle")
        .to_owned();
    let child = |url: &'static str, from: &laravel::testing::TestResponse| {
        call(app.get(url), from).header("X-Xitekit-Parent", handle.clone())
    };
    child("/_xk/form/teams.create", &manager).await.assert_ok();
    let keyed = child("/_xk/form/teams.create?%6Bey=10", &manager).await;
    keyed.assert_status(404);
    assert_eq!(keyed.header("cache-control"), Some("no-store"));

    let saved = call(app.put("/_xk/form/items.edit/1"), &manager)
        .header("X-Xitekit-Parent", handle.clone())
        .json(serde_json::json!({"values": {"name": "Renamed"},
            "updatedAt": "2026-12-01T09:00:00Z"}))
        .await;
    saved.assert_status(422);
    assert_eq!(saved.header("cache-control"), Some("no-store"));
    let rows = Adapter::Sound
        .table_rows(&app, "items", &["id".to_owned(), "name".to_owned()])
        .await;
    assert!(
        rows.iter()
            .any(|row| row["id"] == 1 && row["name"] == "Alpha Widget")
    );

    let admin = app
        .post(super::SIGN_IN.replace("{actor}", "admin"))
        .with_cookies_from(&manager)
        .await;
    admin.assert_ok();
    child("/_xk/form/teams.create", &admin)
        .await
        .assert_status(404);
}

#[laravel::test]
async fn created_secret_d160() {
    run_resource_case(&Adapter::Sound, case("created-secret")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: peer-save: header Cache-Control")]
async fn a_cacheable_created_secret_fails_the_case() {
    run_resource_case(&Adapter::SecretCacheable, case("created-secret")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: open-again: leak: the header `x-last-key` leaks")]
async fn a_secret_sent_back_on_a_load_fails_the_case() {
    run_resource_case(&Adapter::SecretOnLoad, case("created-secret")).await;
}

/// D213: a keyed load of the secret form that sends the latest key back fails the case.
#[laravel::test]
#[should_panic(expected = "admin: open-keyed: leak: the header `x-last-key` leaks")]
async fn a_secret_sent_back_on_a_keyed_load_fails_the_case() {
    run_resource_case(&Adapter::SecretOnKeyedLoad, case("created-secret")).await;
}

#[laravel::test]
#[should_panic(expected = "readonly: save: status 200, expected 403")]
async fn a_secret_to_an_actor_who_may_not_create_fails_the_case() {
    run_resource_case(&Adapter::SecretToReadonly, case("created-secret")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: save: created secret equals an earlier created secret")]
async fn a_reused_secret_fails_the_case() {
    run_resource_case(&Adapter::SecretReused, case("created-secret")).await;
}

#[laravel::test]
#[should_panic(expected = "created secret holds a submitted value")]
async fn a_secret_made_from_the_name_fails_the_case() {
    run_resource_case(&Adapter::SecretFromName, case("created-secret")).await;
}

/// D180: a replayed create gets a new key, so a key derived from the body fails.
#[laravel::test]
#[should_panic(expected = "admin: save-replayed: created secret equals an earlier created secret")]
async fn a_secret_derived_from_the_body_fails_the_case_d180() {
    run_resource_case(&Adapter::SecretFromBody, case("created-secret")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: table: leak:")]
async fn a_secret_on_the_list_of_created_rows_fails_the_case_d195() {
    run_resource_case(&Adapter::SecretOnList, case("created-secret")).await;
}

/// D201: a child edit save that takes a `create` handle (read as a save without a key) fails.
#[laravel::test]
#[should_panic(expected = "admin: child-save-create-put: status 200, expected 422")]
async fn a_child_edit_save_taking_a_create_handle_fails_d201() {
    run_resource_case(&Adapter::ChildEditSaveAsCreate, case("child-handle")).await;
}

/// D202: an `edit` ref sent to an actor without the child's edit ability fails the case.
#[laravel::test]
#[should_panic(expected = "admin: peer-open: body")]
async fn a_child_edit_ref_without_its_ability_fails_d202() {
    run_resource_case(&Adapter::ChildEditRefWithoutAbility, case("child-handle")).await;
}

/// D202: an `edit` handle served after the edit ability is gone fails the case.
#[laravel::test]
#[should_panic(expected = "admin: child-edit-load-revoked: status 200, expected 404")]
async fn a_child_edit_without_its_ability_fails_d202() {
    run_resource_case(&Adapter::ChildEditWithoutAbility, case("child-handle")).await;
}

/// D200: the detail page of a created row that shows its key fails the case.
#[laravel::test]
#[should_panic(expected = "admin: detail: leak:")]
async fn a_secret_on_the_detail_page_of_a_created_row_fails_the_case_d200() {
    run_resource_case(&Adapter::SecretOnDetail, case("created-secret")).await;
}

/// D200: the same adapter also fails on the page of a row another actor created.
#[laravel::test]
#[should_panic(expected = "admin: detail-peer: leak:")]
async fn a_secret_on_the_detail_page_of_a_peer_row_fails_the_case_d200() {
    run_resource_case(&Adapter::SecretOnDetail, case("created-secret")).await;
}

/// D197: an Inertia submit that saves a key, even without showing it, fails the case.
#[laravel::test]
#[should_panic(expected = "save-inertia: status 303, expected 400")]
async fn an_inertia_submit_that_saves_a_secret_fails_the_case_d197() {
    run_resource_case(&Adapter::InertiaSavesSecret, case("created-secret")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: save-blank: leak:")]
async fn a_secret_repeated_in_a_validation_error_fails_the_case() {
    run_resource_case(&Adapter::SecretIn422, case("created-secret")).await;
}

/// D204: a child options call that answers from the parent record fails the case.
#[laravel::test]
#[should_panic(expected = "admin: child-options: body")]
async fn child_options_built_from_the_parent_fail_d204() {
    run_resource_case(&Adapter::ChildOptionsFromParent, case("child-handle")).await;
}

/// D205: an edit save that reaches a child row outside the child's own scope fails the case.
#[laravel::test]
#[should_panic(expected = "admin: child-edit-load-pointed: status 200, expected 404")]
async fn a_child_edit_outside_its_scope_fails_d205() {
    run_resource_case(&Adapter::ChildEditUnscoped, case("child-handle")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: child-resolve-edit-outside: status 200, expected 404")]
async fn a_child_call_that_ignores_its_key_fails_d223() {
    run_resource_case(&Adapter::ChildCallKeyIgnored, case("child-handle")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: child-generate-edit-outside: status 200, expected 404")]
async fn a_child_generate_that_ignores_its_key_fails_d224() {
    run_resource_case(&Adapter::ChildGenerateKeyIgnored, case("child-handle")).await;
}

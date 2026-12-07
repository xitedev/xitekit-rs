//! The SEC-1 modal form cases (`access/form-readonly`, `access/fill-ignores-masked`,
//! `access/hidden-not-saved`): `GET {form.endpoint}` loads the case form through `form_load`
//! and `PUT {form.endpoint}/{key}` saves only what `SaveRequest::values_to_write` keeps, as an
//! application would.

use laravel::db::{self, Values, col};
use laravel::http::{IntoResponse, Request, Response};
use serde_json::{Map, Value};
use xitekit_core::{
    ConflictResponse, Field, FieldType, FillValue, Form, FormMode, FormModel, FormPreset, Page,
    SaveResponse, SaveStatus, SavedModel, ValidationError,
};
use xitekit_laravel_rust::Uploads;
use xitekit_laravel_rust::testing::cases::{CaseActor, CaseForm, ResourceCase};

use super::{
    Adapter, Records, actor, form, now, rule_errors, scope_conditions, scoped, visible_when,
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

fn record_id(key: &xitekit_core::Key) -> i64 {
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
    let actor = actor(request, case)?;
    let spec = case.form.as_ref().expect("a form case");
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
        for field in shape.fields.iter().filter(|field| field.is_visible()) {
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
        for field in shape.fields.iter().filter(|field| field.is_visible()) {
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
    if let Some(model) = model {
        built = built.model(model);
    }
    for (name, value) in values {
        built = built.value(name, value);
    }
    Ok(xitekit_laravel_rust::form_answer(&built).into_response())
}

/// A written value as a column value (`Some(None)` is NULL): a phone by its number, checked;
/// a text or choice as a string. `None` when the value has another shape (`422`).
fn column_value(value: &Value, phone: bool) -> Option<Option<String>> {
    match value {
        Value::Null => Some(None),
        Value::Object(sent) if phone => sent["number"]
            .as_str()
            .and_then(phone_value)
            .map(|parsed| parsed["number"].as_str().map(str::to_owned)),
        Value::String(text) if !phone => Some(Some(text.clone())),
        // Only the `WritesSentKeys` denial adapter writes keys that are no field.
        Value::Number(number) => Some(Some(number.to_string())),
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
    let actor = actor(&request, case)?;
    let spec = case.form.as_ref().expect("a form case");
    let may_save = spec
        .save
        .as_ref()
        .is_none_or(|save| actor.abilities.contains(save));
    if adapter == Adapter::UploadAbilityFirst && !may_save {
        return Err(xitekit_laravel_rust::forbidden());
    }
    let built = form(spec, actor, adapter);
    uploads(actor)
        .receive(&request, &built, name, may_save)
        .await
}

fn is_upload(field: &Field) -> bool {
    matches!(field.field_type, FieldType::File | FieldType::MediaGallery)
}

/// The case actor's uploads, bound to its login session.
fn uploads(actor: &CaseActor) -> Uploads {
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
    let actor = actor(&request, case)?;
    let spec = case.form.as_ref().expect("a form case");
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
    let built = if adapter == Adapter::SavesHidden {
        shape
    } else {
        modal(spec, actor, adapter, &seen)
    };
    // Every field the save writes is checked, sent or not: a required field left out is still
    // required. Fields it does not write feed no rule of their own (no oracle).
    let values = save.values_for_rules(&built, stored);
    let mut errors = ValidationError::new();
    for field in built.fields.iter().filter(|field| field.is_written()) {
        for (name, messages) in rule_errors(field, &values).errors {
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
    let mut written = if adapter == Adapter::WritesSentKeys {
        save.values.clone()
    } else {
        save.values_to_write(&built, stored)
    };
    // Upload fields are no columns: their media change through the tokens above.
    written.retain(|name, _| {
        !built
            .fields
            .iter()
            .any(|field| field.name == *name && is_upload(field))
    });
    let mut columns = Vec::new();
    for (name, value) in &written {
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
    // Still in scope and still at the lock compared above when it is written.
    // Still in scope and still at the lock compared above when it is written; only then are
    // the tokens taken, once, in the same transaction: a conflict or a token another save took
    // first rolls the write back and consumes nothing. The case keeps no media table; an
    // application moves each `PendingUpload::path` to its media storage here.
    let table = case.resource.table.as_str();
    let key_column = case.resource.key.as_str();
    let conditions = &records.conditions;
    let lock = updated_at.clone();
    let consume = adapter != Adapter::SkipsConsume;
    let changed = laravel::db::transaction(async |_| {
        let changed = scoped(table, conditions)
            .filter(col(key_column).eq(id))
            .filter(col(lock_column).eq(lock))
            .update(set)
            .await?;
        if changed == 1 && consume {
            uploads.consume(&request, &files).await?;
        }
        Ok(changed)
    })
    .await?;
    if changed == 0 {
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
pub(super) async fn page(case: &ResourceCase, request: &Request) -> laravel::Result<Response> {
    actor(request, case)?;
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
    actor(&request, case)?;
    let spec = case.form.as_ref().expect("a form case");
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

#[laravel::test]
async fn fill_ignores_masked_6a6() {
    run_resource_case(&Adapter::Sound, case("fill-ignores-masked")).await;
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

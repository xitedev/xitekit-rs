//! The spec's SEC-1 resource access cases (D101 and later) against a test adapter built on
//! xitekit's own builders: the case's form is a xitekit `Form`, its `async_select` fields are
//! `ModelOptions` over the case resource inside the case scope, live validation reaches its
//! record through a `Scope` over the same rows, and the answers go through
//! `field_options_request`, `options_answer`, `validate_request` and `validate_answer` as in an
//! application.

use std::sync::Arc;

use laravel::Application;
use laravel::db::{self, Builder, Direction, col};
use laravel::http::{Json, Request, Response};
use laravel::routing::Params;
use laravel::testing::{MakesHttpRequests, TestResponse};
use serde_json::{Map, Value};
use xitekit_core::{
    Field, FieldType, Form, Key, Mask, OptionsResponse, ResolveRequest, ResolveResponse,
    SelectOption, ValidationError,
};
use xitekit_laravel_rust::options::{ModelOptions, ValueType};
use xitekit_laravel_rust::testing::cases::{
    CaseActor, CaseField, CaseForm, ResourceCase, ResourceCaseBackend, run_resource_case,
};

use crate::tests::support;

const ACTOR_KEY: &str = "_case_actor";
const SIGN_IN: &str = "/_case/sign-in/{actor}";

/// The adapter, or one with a deliberate access bug, to show the runner catches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Adapter {
    Sound,
    /// Options ignore the case scope.
    NoScope,
    /// Fields are built without their `see` gate.
    NoSee,
    /// Sensitive fields are never masked, so they stay writable without `unmask`.
    Unmasked,
    /// Live validation checks the save ability before it reaches the record.
    AbilityFirst,
    /// Fields are editable without their `update` ability.
    NoUpdate,
    /// Live validation checks the save ability only when a key reached a record.
    AbilityOnRecord,
    /// Live validation answers a `422` with a top-level `message` (Laravel's own rendering).
    WithMessage,
    /// Resolve re-evaluates a dependent on every change, from the sent values.
    ResolvesAnything,
    /// Resolve lists a `visibleWhen` dependent without its visibility.
    NoVisibility,
}

/// The signed-in case actor; `401` without one.
fn actor<'c>(request: &Request, case: &'c ResourceCase) -> laravel::Result<&'c CaseActor> {
    let name = request
        .session()?
        .get::<String>(ACTOR_KEY)
        .ok_or_else(|| laravel::abort_with(401, "Unauthenticated."))?;
    case.actors
        .get(&name)
        .ok_or_else(|| laravel::abort_with(401, "Unauthenticated."))
}

/// The case form on xitekit's builders, authorized for `actor`: a field with `see` is gated
/// with `.can(see)`, so it is not sent to an actor without it.
fn form(case: &CaseForm, actor: &CaseActor, adapter: Adapter) -> Form {
    let mut form = Form::new(case.id.clone(), case.endpoint.clone());
    if let Some(title) = &case.title {
        form = form.title(title.clone());
    }
    for field in &case.fields {
        let mut built = match field.field_type.as_str() {
            "async_select" => Field::async_select(field.name.clone(), field.name.clone()),
            "text" => Field::text(field.name.clone()),
            "textarea" => Field::textarea(field.name.clone()),
            "phone" => Field::phone(field.name.clone()),
            "select" => {
                let options: Vec<SelectOption> =
                    serde_json::from_value(field.rest["options"].clone()).expect("select options");
                Field::select(field.name.clone(), options)
            }
            other => panic!("the adapter does not build `{other}` fields yet"),
        };
        if let Some(label) = &field.label {
            built = built.label(label.clone());
        }
        if field.required {
            built = built.required();
        }
        if let Some(depends_on) = field.rest.get("dependsOn") {
            built.depends_on =
                Some(serde_json::from_value(depends_on.clone()).expect("`dependsOn` names"));
        }
        if let Some(see) = field.see.as_ref().filter(|_| adapter != Adapter::NoSee) {
            built = built.can(see.clone());
        }
        if let Some(update) = field
            .update
            .as_ref()
            .filter(|_| adapter != Adapter::NoUpdate)
        {
            built = built.readonly_unless(actor.abilities.contains(update));
        }
        if let Some(sensitive) = field.rest.get("sensitive")
            && adapter != Adapter::Unmasked
            && !sensitive["unmask"]
                .as_str()
                .is_some_and(|unmask| actor.abilities.iter().any(|ability| ability == unmask))
        {
            assert_eq!(sensitive["mask"]["kind"], "phone", "only phone masks");
            let keep = sensitive["mask"]["keep"].as_u64().expect("mask keep");
            built = built.masked(Mask::phone(u8::try_from(keep).expect("mask keep")));
        }
        form = form.field(built);
    }
    form.authorize(&actor.abilities)
}

/// The case scope's conditions for `actor`: none when the actor bypasses the scope.
fn scope_conditions(
    case: &ResourceCase,
    actor: &CaseActor,
    adapter: Adapter,
) -> Vec<(String, Value)> {
    let scope = case.scope.as_ref().expect("a scoped case");
    let bypass = adapter == Adapter::NoScope
        || scope
            .bypass
            .as_ref()
            .is_some_and(|ability| actor.abilities.contains(ability));
    if bypass {
        Vec::new()
    } else {
        scope
            .conditions
            .iter()
            .map(|condition| {
                let value = actor
                    .attribute(&condition.actor)
                    .cloned()
                    .unwrap_or_else(|| panic!("actor without `{}`", condition.actor));
                assert!(
                    value.is_i64() || value.is_string(),
                    "scope value of `{}` is neither an integer nor a string",
                    condition.actor
                );
                (condition.column.clone(), value)
            })
            .collect()
    }
}

/// The rows of `table` that meet `conditions`.
fn scoped(table: &str, conditions: &[(String, Value)]) -> Builder {
    let mut query = db::table(table);
    for (column, value) in conditions {
        query = match value {
            Value::Number(number) => query.filter(col(column.as_str()).eq(number.as_i64())),
            Value::String(text) => query.filter(col(column.as_str()).eq(text.clone())),
            other => panic!("unsupported scope value {other}"),
        };
    }
    query
}

/// The case resource's rows in `actor`'s scope, by key, labelled by `label` (D101 item 1).
fn source(case: &ResourceCase, actor: &CaseActor, label: &str, adapter: Adapter) -> ModelOptions {
    let conditions = scope_conditions(case, actor, adapter);
    let table = case.resource.table.clone();
    ModelOptions::scoped(move || scoped(&table, &conditions))
        .value(case.resource.key.clone(), ValueType::Int)
        .label(label.to_owned())
        .order(case.resource.key.clone(), Direction::Asc)
}

/// `GET {form.endpoint}/options/{name}`: a sent `key` through the actor's scope (`404`, D94,
/// D102), the form ability (`403`) before any field lookup, then the field the actor is sent
/// (`404`), then options in the actor's scope.
async fn options(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
    name: &str,
) -> laravel::Result<Json<OptionsResponse>> {
    let actor = actor(request, case)?;
    let spec = case.form.as_ref().expect("a form case");
    let records = Records {
        case,
        conditions: scope_conditions(case, actor, adapter),
    };
    let options = xitekit_laravel_rust::field_options_request(request, &records).await?;
    if spec
        .save
        .as_ref()
        .is_some_and(|save| !actor.abilities.contains(save))
    {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let form = form(spec, actor, adapter);
    let field = options.field(&form, name)?;
    let query = options.query();
    let label = spec
        .fields
        .iter()
        .find(|case_field| case_field.name == field.name)
        .and_then(|case_field| case_field.source.as_ref())
        .map(|source| source.label.clone())
        .ok_or_else(xitekit_laravel_rust::not_found)?;
    xitekit_laravel_rust::options_answer(&source(case, actor, &label, adapter), query).await
}

/// The case resource's records in the actor's scope, with the stored values of the form's
/// fields (D70, D102). The key column is an integer one, as in the spec's dataset; a decimal
/// string key reads as that integer, as `PUT {endpoint}/{key}` would.
struct Records<'c> {
    case: &'c ResourceCase,
    conditions: Vec<(String, Value)>,
}

impl xitekit_core::Scope for Records<'_> {
    type Record = Map<String, Value>;
    type Error = laravel::Error;

    async fn reach(&self, key: &Key) -> laravel::Result<Option<Map<String, Value>>> {
        let id = match key {
            Key::Int(id) => id.get(),
            Key::Str(text) => match Key::from_url(text) {
                Some(Key::Int(id)) => id.get(),
                _ => return Ok(None),
            },
        };
        let fields: Vec<&CaseField> = self
            .case
            .form
            .iter()
            .flat_map(|form| &form.fields)
            .collect();
        let key_column = self.case.resource.key.as_str();
        let rows = scoped(&self.case.resource.table, &self.conditions)
            .filter(col(key_column).eq(id))
            .limit(1)
            .into_query()
            .select()
            .await?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let mut stored = Map::new();
        let columns = row.column_names();
        for field in fields {
            let name = field.name.as_str();
            if !columns.contains(&name) {
                continue;
            }
            let value = match field.field_type.as_str() {
                "async_select" => row.try_get::<Option<i64>>(name)?.map(Value::from),
                "phone" => row
                    .try_get::<Option<String>>(name)?
                    .map(|number| serde_json::json!({"number": number})),
                _ => row.try_get::<Option<String>>(name)?.map(Value::String),
            };
            stored.insert(field.name.clone(), value.unwrap_or(Value::Null));
        }
        Ok(Some(stored))
    }
}

/// The adapter's rules (the case's DSL): `required`, a `select` value among its options, a
/// phone number that is E.164-shaped.
fn rule_errors(field: &Field, values: &Map<String, Value>) -> ValidationError {
    let label = field.label.clone().unwrap_or_else(|| field.name.clone());
    let value = values.get(&field.name).unwrap_or(&Value::Null);
    let blank = match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        _ => false,
    };
    let errors = ValidationError::new();
    if blank {
        return if field.required == Some(true) {
            errors.error(field.name.clone(), format!("{label} is required."))
        } else {
            errors
        };
    }
    let valid = match field.field_type {
        FieldType::Select => field
            .options
            .iter()
            .flatten()
            .any(|option| option.value == *value),
        FieldType::Phone => value["number"].as_str().is_some_and(|number| {
            number.strip_prefix('+').is_some_and(|digits| {
                (8..=15).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
            })
        }),
        _ => true,
    };
    if valid {
        errors
    } else {
        errors.error(field.name.clone(), format!("{label} is invalid."))
    }
}

/// `POST {form.endpoint}/validate` (D70, D102): a sent key is reached through the actor's
/// scope (`404`) before the save ability (`403`), with or without a key; a field the actor's
/// save would not write answers `{errors: {}}` whatever was sent.
async fn validate(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
) -> laravel::Result<Response> {
    let actor = actor(&request, case)?;
    let spec = case.form.as_ref().expect("a form case");
    let may_save = spec
        .save
        .as_ref()
        .is_none_or(|save| actor.abilities.contains(save));
    if adapter == Adapter::AbilityFirst && !may_save {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let records = Records {
        case,
        conditions: scope_conditions(case, actor, adapter),
    };
    let live = xitekit_laravel_rust::validate_request(&mut request, &records).await?;
    let checked = adapter != Adapter::AbilityOnRecord || live.record().is_some();
    if checked && !may_save {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let form = form(spec, actor, adapter);
    let Some(field) = live.request().target(&form) else {
        return xitekit_laravel_rust::validate_answer(
            &live.request().field,
            &ValidationError::new(),
        );
    };
    let stored = live
        .record()
        .map(|record| record.record().clone())
        .unwrap_or_default();
    let values = live.request().values_for_rules(&form, &stored);
    let errors = rule_errors(field, &values);
    if adapter == Adapter::WithMessage && !errors.is_empty() {
        return Err(xitekit_laravel_rust::invalid(&errors));
    }
    xitekit_laravel_rust::validate_answer(&field.name, &errors)
}

/// A case field's `visibleWhen` (the case DSL's `displayIf`): the field it reads and the values
/// that show it.
fn visible_when(field: &CaseField) -> Option<(&str, &[Value])> {
    let rule = field.rest.get("visibleWhen")?;
    Some((
        rule["field"].as_str().expect("`visibleWhen.field`"),
        rule["in"].as_array().expect("`visibleWhen.in`"),
    ))
}

/// The inputs of a case field's rules: its `dependsOn` and its `visibleWhen` field.
fn inputs(field: &CaseField) -> Vec<&str> {
    let mut inputs: Vec<&str> = field
        .rest
        .get("dependsOn")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if let Some((name, _)) = visible_when(field)
        && !inputs.contains(&name)
    {
        inputs.push(name);
    }
    inputs
}

/// `POST {form.endpoint}/resolve` (D94, D103): the key and ability order of live validation;
/// then nothing for a change the actor cannot write; else every dependent of the change the
/// actor is sent whose other inputs it sees unmasked (a readonly input reads the stored
/// value), a `visibleWhen` dependent of the change with the visibility the sent value gives
/// it, each cleared to `null`.
async fn resolve(
    adapter: Adapter,
    case: &ResourceCase,
    mut request: Request,
) -> laravel::Result<Json<ResolveResponse>> {
    let actor = actor(&request, case)?;
    let spec = case.form.as_ref().expect("a form case");
    let records = Records {
        case,
        conditions: scope_conditions(case, actor, adapter),
    };
    let may_save = spec
        .save
        .as_ref()
        .is_none_or(|save| actor.abilities.contains(save));
    if adapter == Adapter::AbilityFirst && !may_save {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let live = xitekit_laravel_rust::resolve_request(&mut request, &records).await?;
    if !may_save {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let mut form = form(spec, actor, adapter);
    let resolve = live.request();
    let stored = live
        .record()
        .map(|record| record.record().clone())
        .unwrap_or_default();
    let changed = resolve.changed.as_str();
    if let Some(field) = spec.fields.iter().find(|field| field.name == changed) {
        assert!(
            visible_when(field).is_none(),
            "a change of a field with its own `visibleWhen` is not modelled (D103)"
        );
    }
    let values = if adapter == Adapter::ResolvesAnything {
        resolve.values.clone()
    } else {
        resolve.values_for_rules(&form, &stored)
    };
    let mut listed = Vec::new();
    let mut displayed = Vec::new();
    let mut cleared = Map::new();
    for dependent in &spec.fields {
        if dependent.name == changed || !inputs(dependent).contains(&changed) {
            continue;
        }
        match visible_when(dependent) {
            Some((name, shown)) if name == changed => {
                if adapter != Adapter::NoVisibility {
                    let visible = values.get(name).is_some_and(|value| shown.contains(value));
                    for field in &mut form.fields {
                        if field.name == dependent.name {
                            field.visible = (!visible).then_some(false);
                        }
                    }
                }
                displayed.push(dependent.name.as_str());
            }
            Some((name, _)) if !ResolveRequest::reads(&form, name) => continue,
            _ => listed.push(dependent.name.as_str()),
        }
        cleared.insert(dependent.name.clone(), Value::Null);
    }
    if adapter == Adapter::ResolvesAnything {
        listed.extend(displayed);
        return Ok(Json(ResolveResponse::for_form(&form, listed, cleared)));
    }
    Ok(Json(resolve.answer(&form, listed, displayed, cleared)))
}

impl ResourceCaseBackend for Adapter {
    async fn application(&self, case: &ResourceCase) -> Application {
        let directory = tempfile::TempDir::new().unwrap().keep();
        let url = format!(
            "sqlite://{}?mode=rwc",
            directory.join("case.sqlite").display()
        );
        let case = Arc::new(case.clone());
        let routes = Arc::clone(&case);
        let adapter = *self;
        let app = Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs([("APP_DEBUG", "false")])
            .with_env("DB_CONNECTION", "sqlite")
            .with_env("DATABASE_URL", url)
            .with_middleware(|middleware, _| {
                middleware.append(xitekit_laravel_rust::RequireXitekitHeader::under("/_xk/"));
            })
            .with_routing(move |routing, _| {
                let case = Arc::clone(&routes);
                routing.web(move |route| {
                    route.post(
                        SIGN_IN,
                        async |Params(name): Params<String>,
                               request: Request|
                               -> laravel::Result<&'static str> {
                            let session = request.session()?;
                            let _ = session.regenerate();
                            session.put(ACTOR_KEY, &name);
                            Ok("ok")
                        },
                    );
                    if let Some(form) = &case.form {
                        let validating = Arc::clone(&case);
                        let resolving = Arc::clone(&case);
                        let case = Arc::clone(&case);
                        route.get(
                            format!("{}/options/{{name}}", form.endpoint).leak(),
                            move |Params(name): Params<String>, request: Request| {
                                let case = Arc::clone(&case);
                                async move { options(adapter, &case, &request, &name).await }
                            },
                        );
                        route.post(
                            format!("{}/validate", form.endpoint).leak(),
                            move |request: Request| {
                                let case = Arc::clone(&validating);
                                async move { validate(adapter, &case, request).await }
                            },
                        );
                        route.post(
                            format!("{}/resolve", form.endpoint).leak(),
                            move |request: Request| {
                                let case = Arc::clone(&resolving);
                                async move { resolve(adapter, &case, request).await }
                            },
                        );
                    }
                });
            })
            .create();
        let seed = case.seed.clone();
        app.scope(async || {
            db::default_connection()?
                .query(db::sqlx::AssertSqlSafe(seed))
                .unprepared()
                .await
                .map(|_| ())
        })
        .await
        .expect("the case seed");
        app
    }

    async fn sign_in(
        &self,
        app: &Application,
        _case: &ResourceCase,
        actor: &CaseActor,
    ) -> Vec<TestResponse> {
        let response = app
            .post(SIGN_IN.replace("{actor}", &actor.name_in_case))
            .await;
        response.assert_ok();
        vec![response]
    }

    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        let (file, def) = schema.split_once("#/$defs/").unwrap_or((schema, ""));
        let short = file.strip_suffix(".schema.json").unwrap_or(file);
        let errors = support::errors(short, (!def.is_empty()).then_some(def), body);
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }
}

fn case(name: &str) -> std::path::PathBuf {
    support::spec_dir().join("fixtures/access").join(name)
}

#[laravel::test]
async fn options_scope_d101() {
    run_resource_case(&Adapter::Sound, case("options-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: related: body")]
async fn options_outside_the_scope_fail_the_case() {
    run_resource_case(&Adapter::NoScope, case("options-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: internal: status 200, expected 404")]
async fn options_of_a_hidden_field_fail_the_case() {
    run_resource_case(&Adapter::NoSee, case("options-scope")).await;
}

#[laravel::test]
async fn validate_scope_d102() {
    run_resource_case(&Adapter::Sound, case("validate-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: other-team: status 200, expected 404")]
async fn validation_outside_the_scope_fails_the_case() {
    run_resource_case(&Adapter::NoScope, case("validate-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: phone: status 422, expected 200")]
async fn validation_of_a_masked_field_fails_the_case() {
    run_resource_case(&Adapter::Unmasked, case("validate-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "readonly: other-team: status 403, expected 404")]
async fn validation_checking_the_ability_first_fails_the_case() {
    run_resource_case(&Adapter::AbilityFirst, case("validate-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: status-invalid: status 422, expected 200")]
async fn validation_of_a_readonly_field_fails_the_case() {
    run_resource_case(&Adapter::NoUpdate, case("validate-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "readonly: no-key: status 200, expected 403")]
async fn validation_without_a_key_and_the_ability_fails_the_case() {
    run_resource_case(&Adapter::AbilityOnRecord, case("validate-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: status-invalid: body")]
async fn a_validation_422_with_a_message_fails_the_case() {
    run_resource_case(&Adapter::WithMessage, case("validate-scope")).await;
}

#[laravel::test]
async fn resolve_scope_d103() {
    run_resource_case(&Adapter::Sound, case("resolve-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: other-team: status 200, expected 404")]
async fn resolve_outside_the_scope_fails_the_case() {
    run_resource_case(&Adapter::NoScope, case("resolve-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: status-published: body")]
async fn resolve_of_a_readonly_change_fails_the_case() {
    run_resource_case(&Adapter::ResolvesAnything, case("resolve-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "admin: status-draft: body")]
async fn resolve_without_visibility_fails_the_case() {
    run_resource_case(&Adapter::NoVisibility, case("resolve-scope")).await;
}

#[laravel::test]
#[should_panic(expected = "readonly: other-team: status 403, expected 404")]
async fn resolve_checking_the_ability_first_fails_the_case() {
    run_resource_case(&Adapter::AbilityFirst, case("resolve-scope")).await;
}

/// D103 item 2, which the case has no dependent for: a dependent with a second input moves
/// only for an actor who sees that input unmasked.
#[laravel::test]
async fn a_dependent_with_a_hidden_input_never_moves() {
    let mut case = ResourceCase::load(case("resolve-scope"));
    let form = case.form.as_mut().unwrap();
    let audit: CaseField = serde_json::from_value(serde_json::json!({
        "name": "review_note", "type": "text", "label": "Audit",
        "dependsOn": ["name", "internal_code"], "update": "items.update"
    }))
    .unwrap();
    form.fields.retain(|field| field.name != "review_note");
    form.fields.push(audit);
    for (actor, listed) in [("admin", true), ("manager", false)] {
        let app = Adapter::Sound.application(&case).await;
        let session = Adapter::Sound
            .sign_in(&app, &case, &case.actors[actor])
            .await
            .remove(0);
        let body = app
            .post("/_xk/form/items.edit/resolve")
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .with_cookies_from(&session)
            .json(serde_json::json!({
                "changed": "name", "key": 1,
                "values": {"name": "Alpha Prime", "internal_code": "AC-001"}
            }))
            .await
            .assert_ok()
            .json();
        let fields = body["fields"].as_array().unwrap();
        assert_eq!(fields.len(), usize::from(listed), "{actor}: {body}");
        assert!(
            !body.to_string().contains("internal_code") || listed,
            "{body}"
        );
    }
}

/// The case cannot tell a hidden text field without rules from a shown one (both answer
/// `{errors: {}}`), so the `see` gate of live validation is checked here: the field the
/// manager is not sent is never a target.
#[test]
fn a_hidden_field_is_never_a_validation_target() {
    let case = ResourceCase::load(case("validate-scope"));
    let spec = case.form.as_ref().unwrap();
    let request = |field: &str| {
        xitekit_core::ValidateRequest::read(
            format!(r#"{{"field": "{field}", "values": {{}}, "key": 1}}"#).as_bytes(),
        )
        .unwrap()
    };
    let manager = form(spec, &case.actors["manager"], Adapter::Sound);
    assert!(request("internal_code").target(&manager).is_none());
    assert!(request("name").target(&manager).is_some());
    let admin = form(spec, &case.actors["admin"], Adapter::Sound);
    assert!(request("internal_code").target(&admin).is_some());
    let leaky = form(spec, &case.actors["manager"], Adapter::NoSee);
    assert!(request("internal_code").target(&leaky).is_some());
}

/// A sent options `key` is reached through the scope (D102): another team's record is `404`
/// for the manager, a record in scope answers.
#[laravel::test]
async fn options_with_a_key_outside_the_scope_are_not_found() {
    let case = ResourceCase::load(case("options-scope"));
    let manager = case.actors["manager"].clone();
    let app = Adapter::Sound.application(&case).await;
    let session = Adapter::Sound
        .sign_in(&app, &case, &manager)
        .await
        .remove(0);
    for (key, status) in [("1", 200), ("3", 404), ("999", 404), ("..", 404)] {
        app.get(format!("/_xk/form/items.edit/options/related_id?key={key}"))
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .with_cookies_from(&session)
            .await
            .assert_status(status);
    }
}

/// D94 order, which the case has no actor for: without the form ability every name is `403`
/// before any field lookup.
#[laravel::test]
async fn options_without_the_form_ability_are_forbidden_first() {
    let mut case = ResourceCase::load(case("options-scope"));
    let manager = case.actors.get_mut("manager").unwrap();
    manager
        .abilities
        .retain(|ability| ability != "items.update");
    let manager = manager.clone();
    let app = Adapter::Sound.application(&case).await;
    let session = Adapter::Sound
        .sign_in(&app, &case, &manager)
        .await
        .remove(0);
    for name in ["related_id", "internal_ref_id", "team_id"] {
        app.get(format!("/_xk/form/items.edit/options/{name}"))
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .with_cookies_from(&session)
            .await
            .assert_status(403);
    }
}

/// Every resource case of the pinned spec loads, so later SEC-1 cases only need an adapter.
#[test]
fn every_resource_case_loads() {
    let mut loaded = 0;
    for entry in std::fs::read_dir(support::spec_dir().join("fixtures/access")).unwrap() {
        let dir = entry.unwrap().path();
        let case: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("case.json")).unwrap()).unwrap();
        if case["subject"] != "auth" {
            let _ = ResourceCase::load(&dir);
            loaded += 1;
        }
    }
    assert!(loaded >= 10, "{loaded}");
}

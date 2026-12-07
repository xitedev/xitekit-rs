//! The spec's SEC-1 resource access cases (D101 and later) against a test adapter built on
//! xitekit's own builders: the case's form is a xitekit `Form`, its `async_select` fields are
//! `ModelOptions` over the case resource inside the case scope, live validation reaches its
//! record through a `Scope` over the same rows, and the answers go through `field_options`,
//! `options_answer` and `validate_request` as in an application.

use std::sync::Arc;

use laravel::Application;
use laravel::db::{self, Builder, Direction, col};
use laravel::http::{Json, Request};
use laravel::routing::Params;
use laravel::testing::{MakesHttpRequests, TestResponse};
use serde_json::{Map, Value};
use xitekit_core::{
    Field, FieldType, Form, Key, Mask, OptionsResponse, SelectOption, ValidateResponse,
    ValidationError,
};
use xitekit_laravel_rust::options::{ModelOptions, ValueType};
use xitekit_laravel_rust::testing::cases::{
    CaseActor, CaseForm, ResourceCase, ResourceCaseBackend, run_resource_case,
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
        if let Some(see) = field.see.as_ref().filter(|_| adapter != Adapter::NoSee) {
            built = built.can(see.clone());
        }
        if let Some(update) = &field.update {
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
            other => query.filter(col(column.as_str()).eq(other.as_str().map(str::to_owned))),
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

/// `GET {form.endpoint}/options/{name}`: the form ability (`403`) before any field lookup
/// (D94), then the field the actor is sent (`404`), then options in the actor's scope.
async fn options(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
    name: &str,
) -> laravel::Result<Json<OptionsResponse>> {
    let actor = actor(request, case)?;
    let spec = case.form.as_ref().expect("a form case");
    if spec
        .save
        .as_ref()
        .is_some_and(|save| !actor.abilities.contains(save))
    {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let form = form(spec, actor, adapter);
    let (field, query) = xitekit_laravel_rust::field_options(request, &form, name)?;
    let label = spec
        .fields
        .iter()
        .find(|case_field| case_field.name == field.name)
        .and_then(|case_field| case_field.source.as_ref())
        .map(|source| source.label.clone())
        .ok_or_else(xitekit_laravel_rust::not_found)?;
    xitekit_laravel_rust::options_answer(&source(case, actor, &label, adapter), &query).await
}

/// The case resource's records in the actor's scope, with the stored values of the form's
/// fields (D70, D102).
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
            Key::Str(text) => match text.parse::<i64>() {
                Ok(id) if id.to_string() == *text => id,
                _ => return Ok(None),
            },
        };
        let columns: Vec<String> = self
            .case
            .form
            .iter()
            .flat_map(|form| &form.fields)
            .map(|field| field.name.clone())
            .collect();
        let key_column = self.case.resource.key.as_str();
        let rows = scoped(&self.case.resource.table, &self.conditions)
            .filter(col(key_column).eq(id))
            .select(
                columns
                    .iter()
                    .map(|column| col(column.as_str()))
                    .collect::<Vec<_>>(),
            )
            .limit(1)
            .into_query()
            .select()
            .await?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let mut stored = Map::new();
        for (index, column) in columns.iter().enumerate() {
            let value = row.try_get::<Option<String>>(index)?;
            stored.insert(column.clone(), value.map_or(Value::Null, Value::String));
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
) -> laravel::Result<Json<ValidateResponse>> {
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
    if !may_save {
        return Err(laravel::abort_with(403, "Forbidden"));
    }
    let form = form(spec, actor, adapter);
    let Some(field) = live.request().target(&form) else {
        return Ok(Json(ValidateResponse::valid()));
    };
    let stored = live
        .record()
        .map(|record| record.record().clone())
        .unwrap_or_default();
    let values = live.request().values_for_rules(&form, &stored);
    let errors = rule_errors(field, &values);
    if errors.is_empty() {
        Ok(Json(ValidateResponse::valid()))
    } else {
        Err(xitekit_laravel_rust::invalid(&errors))
    }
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

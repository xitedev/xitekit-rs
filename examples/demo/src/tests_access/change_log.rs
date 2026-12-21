//! The D249 change-log case (subject `changeLog`, `access/change-log`): the case's registry on
//! xitekit's `ChangeLog`, answered through `ChangeLog::index` and `ChangeLog::show` for the
//! signed-in actor, as in an application.

use laravel::http::{Request, Response};
use serde_json::Value;
use xitekit_laravel_rust::change_log::{
    ChangeLog, ChangeLogCausers, ChangeLogField, ChangeLogSubject, Reach,
};
use xitekit_laravel_rust::testing::cases::{CaseActor, CaseScope, ResourceCase, run_resource_case};

use super::{Adapter, actor, case};

fn holds(actor: &CaseActor, ability: &str) -> bool {
    actor.abilities.iter().any(|held| held == ability)
}

fn open_or_held(ability: Option<String>) -> impl Fn(&CaseActor) -> bool + Send + Sync + 'static {
    move |actor| {
        ability
            .as_deref()
            .is_none_or(|ability| holds(actor, ability))
    }
}

/// The actor's reach of a case scope: all rows with the bypass, else the `where` pairs.
fn reach(
    scope: Option<CaseScope>,
    adapter: Adapter,
) -> impl Fn(&CaseActor) -> Reach + Send + Sync + 'static {
    move |actor| match &scope {
        None => Reach::All,
        Some(_) if adapter == Adapter::NoScope => Reach::All,
        Some(scope)
            if scope
                .bypass
                .as_deref()
                .is_some_and(|bypass| holds(actor, bypass)) =>
        {
            Reach::All
        }
        Some(scope) => Reach::Where(
            scope
                .conditions
                .iter()
                .map(|w| {
                    (
                        w.column.clone(),
                        actor.attribute(&w.actor).cloned().unwrap_or(Value::Null),
                    )
                })
                .collect(),
        ),
    }
}

fn registry(case: &ResourceCase, adapter: Adapter) -> ChangeLog<CaseActor> {
    let spec = case.change_log.clone().expect("a changeLog case");
    let ability = spec.ability.clone();
    let mut log = ChangeLog::new(move |actor: &CaseActor| holds(actor, &ability))
        .table(spec.table.clone())
        .url(spec.url.clone())
        .per_page(
            spec.per_page
                .unwrap_or(xitekit_laravel_rust::change_log::DEFAULT_PER_PAGE),
        );
    if let Some(unregistered) = spec.unregistered.clone() {
        log = log.unregistered(move |actor: &CaseActor| holds(actor, &unregistered));
    }
    let causers = spec.causers.clone();
    log = log.causers(
        ChangeLogCausers::new(causers.kind, causers.table, causers.label)
            .reach(reach(causers.scope, adapter)),
    );
    for subject in spec.subjects {
        let mut registered = ChangeLogSubject::new(
            subject.kind,
            subject.title,
            subject.table,
            open_or_held(subject.ability),
        )
        .reach(reach(subject.scope, adapter));
        if let Some(snapshot) = subject.scope_snapshot {
            registered = registered.snapshot(snapshot);
        }
        for field in subject.fields {
            let mut declared = ChangeLogField::new(field.name, field.label);
            if let Some(see) = field.see {
                declared = declared.see(move |actor: &CaseActor| holds(actor, &see));
            }
            if adapter != Adapter::Unmasked
                && let Some(sensitive) = field.sensitive
            {
                declared = match sensitive.unmask {
                    Some(unmask) => {
                        declared.sensitive(move |actor: &CaseActor| holds(actor, &unmask))
                    }
                    None => declared.always_masked(),
                };
            }
            if field.secret {
                declared = declared.secret();
            }
            registered = registered.field(declared);
        }
        log = log.subject(registered);
    }
    log
}

pub(super) async fn index(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
) -> laravel::Result<Response> {
    let access = actor(adapter, request, case).await?;
    registry(case, adapter).index(request, &access, "en").await
}

pub(super) async fn show(
    adapter: Adapter,
    case: &ResourceCase,
    request: &Request,
    id: &str,
) -> laravel::Result<Response> {
    let access = actor(adapter, request, case).await?;
    registry(case, adapter).show(&access, id, "en").await
}

#[laravel::test]
async fn change_log_d249() {
    run_resource_case(&Adapter::Sound, case("change-log")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: entry-out-of-scope: leak: the body leaks `Gamma Tool`")]
async fn a_change_log_outside_the_scope_fails_the_case() {
    run_resource_case(&Adapter::NoScope, case("change-log")).await;
}

#[laravel::test]
#[should_panic(expected = "manager: entry-sensitive: leak: the body leaks `5.00`")]
async fn an_unmasked_change_log_fails_the_case() {
    run_resource_case(&Adapter::Unmasked, case("change-log")).await;
}

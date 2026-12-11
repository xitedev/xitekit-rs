//! D73 parent handles of child forms, and the D73 / D74 response headers.

use laravel::Application;
use laravel::http::{Json, Request};
use laravel::routing::Router;
use laravel::testing::{MakesHttpRequests, TestResponse};
use serde_json::{Value, json};
use xitekit_core::{Field, Form, FormModel, FormRef};
use xitekit_laravel_rust::{
    ChildRef, MAX_CHILD_DEPTH, ParentCheck, ParentContext, ParentOf, issue_parent_handles,
    refuse_parent_load, refuse_parent_save, resolve_parent, resolve_parent_call,
    revoke_locked_states,
};

fn order_form(record: Option<i64>) -> Form {
    let mut form = Form::new("orders", "/_xk/form/orders")
        .field(Field::number("quantity"))
        .field(
            Field::async_select("customer_id", "customers")
                .create(FormRef::new("customers").fill_from("quantity", "quantity"))
                .edit(FormRef::new("customers")),
        );
    if let Some(record) = record {
        form = form.model(FormModel::new(record));
    }
    form
}

fn actor(request: &Request) -> String {
    request.header("X-Actor").unwrap_or("7").to_owned()
}

/// Whether the test's parent is reachable: `X-Gone: 1` says it is not.
fn reachable(request: &Request) -> bool {
    request.header("X-Gone").is_none()
}

fn describe(context: &ParentContext) -> Value {
    json!({
        "parentForm": context.parent_form,
        "field": context.field,
        "ref": match context.child_ref { ChildRef::Create => "create", ChildRef::Edit => "edit" },
        "childForm": context.child_form,
        "parent": match &context.parent {
            ParentOf::Load => json!("load"),
            ParentOf::Record(key) => json!(key),
        },
        "depth": context.depth,
    })
}

async fn check(request: &Request, child: &str, has_key: bool) -> laravel::Result<ParentCheck> {
    let reach = reachable(request);
    resolve_parent(request, &actor(request), child, has_key, |_| async move {
        Ok(reach)
    })
    .await
}

fn routes(route: &mut Router) {
    route.get(
        "/orders/create",
        async |request: Request| -> laravel::Result<Json<Form>> {
            let mut form = order_form(None);
            issue_parent_handles(&request, &actor(&request), &mut form, None)?;
            Ok(Json(form))
        },
    );
    route.get(
        "/orders/12/edit",
        async |request: Request| -> laravel::Result<Json<Form>> {
            let mut form = order_form(Some(12));
            issue_parent_handles(&request, &actor(&request), &mut form, None)?;
            Ok(Json(form))
        },
    );
    // A child that is itself a parent: its refs get the next depth, none at the limit.
    route.get(
        "/_xk/form/customers",
        async |request: Request| -> laravel::Result<Json<Value>> {
            let has_key = request
                .uri()
                .query()
                .is_some_and(xitekit_core::LoadRequest::sent_key);
            let opened_by = match check(&request, "customers", has_key).await? {
                ParentCheck::Refused => return Err(refuse_parent_load()),
                ParentCheck::Resolved(context) => Some(context),
                ParentCheck::Absent => None,
            };
            let mut form = Form::new("customers", "/_xk/form/customers").field(
                Field::async_select("region_id", "regions").create(FormRef::new("customers")),
            );
            issue_parent_handles(&request, &actor(&request), &mut form, opened_by.as_ref())?;
            Ok(Json(json!({
                "form": form,
                "openedBy": opened_by.as_ref().map(describe),
            })))
        },
    );
    route.post(
        "/_xk/form/customers",
        async |request: Request| -> laravel::Result<Json<Value>> {
            match check(&request, "customers", false).await? {
                ParentCheck::Refused => Err(refuse_parent_save("customers")),
                check => Ok(Json(
                    json!({ "resolved": matches!(check, ParentCheck::Resolved(_)) }),
                )),
            }
        },
    );
    // D201, D203: the child's edit save carries its key in the path.
    route.put(
        "/_xk/form/customers/{key}",
        async |request: Request| -> laravel::Result<Json<Value>> {
            match check(&request, "customers", true).await? {
                ParentCheck::Resolved(_) => Ok(Json(json!({ "status": "updated" }))),
                _ => Err(refuse_parent_save("customers")),
            }
        },
    );
    // D166 item 1: a child call takes the field's `create` or `edit` handle alike.
    route.post(
        "/_xk/form/customers/validate",
        async |request: Request| -> laravel::Result<Json<Value>> {
            let reach = reachable(&request);
            let check =
                resolve_parent_call(&request, &actor(&request), "customers", |_| async move {
                    Ok(reach)
                })
                .await?;
            match check {
                ParentCheck::Refused => Err(refuse_parent_load()),
                ParentCheck::Resolved(context) => {
                    Ok(Json(json!({"ref": describe(&context)["ref"]})))
                }
                ParentCheck::Absent => Ok(Json(json!({}))),
            }
        },
    );
    route.get(
        "/_xk/form/suppliers",
        async |request: Request| -> laravel::Result<Json<Value>> {
            match check(&request, "suppliers", false).await? {
                ParentCheck::Refused => Err(refuse_parent_load()),
                _ => Ok(Json(json!({}))),
            }
        },
    );
    route.get(
        "/_xk/form/root-only",
        async |request: Request| -> laravel::Result<Json<Form>> {
            let mut form = order_form(None);
            issue_parent_handles(&request, &actor(&request), &mut form, None)?;
            Ok(Json(form))
        },
    );
    route.get("/upload", async || -> laravel::http::Response {
        let mut response = laravel::http::IntoResponse::into_response("<svg/>");
        xitekit_laravel_rust::untrusted_file(response.headers_mut());
        response
    });
    route.post(
        "/revoke",
        async |request: Request| -> laravel::Result<Json<Value>> {
            revoke_locked_states(&request)?;
            Ok(Json(json!({})))
        },
    );
    route.get("/stat", async || -> laravel::http::Response {
        let mut response = laravel::http::IntoResponse::into_response(Json(json!({"value": 1})));
        response.headers_mut().insert(
            "cache-control",
            laravel::http::header::HeaderValue::from_static("private, max-age=60"),
        );
        response
    });
}

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_middleware(|middleware, _| {
            middleware.append(xitekit_laravel_rust::SecurityHeaders::new());
        })
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create()
}

/// Without `SecurityHeaders`: `ChildCallNoStore` alone.
fn app_with_child_no_store() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_middleware(|middleware, _| {
            middleware.append(xitekit_laravel_rust::ChildCallNoStore);
        })
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create()
}

fn json_get(app: &Application, uri: &str) -> laravel::testing::TestRequest {
    app.get(uri)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
}

fn handles(form: &Value) -> (Option<String>, Option<String>) {
    let field = &form["fields"][1];
    let handle = |which: &str| field[which]["parent"].as_str().map(str::to_owned);
    (handle("create"), handle("edit"))
}

async fn child_load(
    app: &Application,
    handle: &str,
    key: bool,
    from: &TestResponse,
) -> TestResponse {
    let uri = if key {
        "/_xk/form/customers?key=5"
    } else {
        "/_xk/form/customers"
    };
    json_get(app, uri)
        .header("X-Xitekit-Parent", handle)
        .with_cookies_from(from)
        .await
}

#[laravel::test]
async fn a_child_form_resolves_its_parent_from_the_header() {
    let app = app();
    let parent = json_get(&app, "/orders/12/edit").await;
    parent.assert_ok();
    let form = parent.json();
    let (create, edit) = handles(&form);
    let (create, edit) = (create.unwrap(), edit.unwrap());
    assert_ne!(create, edit);
    assert_eq!(
        form["fields"][1]["create"]["fillFrom"],
        json!({"quantity": "quantity"})
    );

    let child = child_load(&app, &create, false, &parent).await;
    child.assert_ok();
    assert_eq!(child.header("cache-control"), Some("no-store"));
    assert_eq!(
        child.json()["openedBy"],
        json!({"parentForm": "orders", "field": "customer_id", "ref": "create",
               "childForm": "customers", "parent": 12, "depth": 1})
    );
    let child = child_load(&app, &edit, true, &parent).await;
    child.assert_ok();
    assert_eq!(child.json()["openedBy"]["ref"], "edit");

    // Without the header the child works standalone.
    let alone = json_get(&app, "/_xk/form/customers")
        .with_cookies_from(&parent)
        .await;
    alone.assert_ok();
    assert_eq!(alone.json()["openedBy"], Value::Null);
}

#[laravel::test]
async fn every_unresolvable_handle_gets_the_same_answer() {
    let app = app();
    let parent = json_get(&app, "/orders/create").await;
    let (create, edit) = handles(&parent.json());
    let (create, edit) = (create.unwrap(), edit.unwrap());

    let mut refused = Vec::new();
    // A create handle with a key, an edit handle without one.
    refused.push(child_load(&app, &create, true, &parent).await);
    refused.push(child_load(&app, &edit, false, &parent).await);
    // Malformed, foreign alphabet, changed, too long.
    for junk in ["short", "a/b/c/d/e/f/g/h/i/j/k/l/m", &"A".repeat(300)] {
        refused.push(child_load(&app, junk, false, &parent).await);
    }
    let mut changed = create.clone().into_bytes();
    let at = changed.len() / 2;
    changed[at] = if changed[at] == b'A' { b'B' } else { b'A' };
    refused.push(child_load(&app, &String::from_utf8(changed).unwrap(), false, &parent).await);
    // Another actor in the same session, another session, a parent no longer reachable.
    refused.push(
        json_get(&app, "/_xk/form/customers")
            .header("X-Xitekit-Parent", &create)
            .header("X-Actor", "8")
            .with_cookies_from(&parent)
            .await,
    );
    refused.push(
        json_get(&app, "/_xk/form/customers")
            .header("X-Xitekit-Parent", &create)
            .await,
    );
    refused.push(
        json_get(&app, "/_xk/form/customers")
            .header("X-Xitekit-Parent", &create)
            .header("X-Gone", "1")
            .with_cookies_from(&parent)
            .await,
    );
    // Presented to another form.
    refused.push(
        json_get(&app, "/_xk/form/suppliers")
            .header("X-Xitekit-Parent", &create)
            .with_cookies_from(&parent)
            .await,
    );
    let first = (refused[0].status(), refused[0].text());
    for answer in &refused {
        assert_eq!((answer.status(), answer.text()), first);
        assert_eq!(answer.header("cache-control"), Some("no-store"));
    }
    assert_eq!(first.0, 404);
}

/// A repeated header folded into one value by a proxy (the test client sets one value per name;
/// `resolve_parent` also refuses two separate header lines).
#[laravel::test]
async fn a_folded_header_is_refused() {
    let app = app();
    let parent = json_get(&app, "/orders/create").await;
    let create = handles(&parent.json()).0.unwrap();
    let answer = json_get(&app, "/_xk/form/customers")
        .header("X-Xitekit-Parent", format!("{create}, {create}"))
        .with_cookies_from(&parent)
        .await;
    answer.assert_status(404);
}

#[laravel::test]
async fn a_refused_save_is_a_422_never_a_409() {
    let app = app();
    let parent = json_get(&app, "/orders/create").await;
    let edit = handles(&parent.json()).1.unwrap();
    let answer = app
        .post("/_xk/form/customers")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .header("X-Xitekit-Parent", &edit)
        .with_cookies_from(&parent)
        .await;
    answer.assert_status(422);
    assert_eq!(
        answer.json()["errors"]["customers"][0],
        xitekit_laravel_rust::PARENT_REFUSED_MESSAGE
    );
}

#[laravel::test]
async fn handles_end_with_the_login_session() {
    let app = app();
    let parent = json_get(&app, "/orders/create").await;
    let create = handles(&parent.json()).0.unwrap();
    child_load(&app, &create, false, &parent).await.assert_ok();
    let revoked = app
        .post("/revoke")
        .header("Accept", "application/json")
        .with_cookies_from(&parent)
        .await;
    child_load(&app, &create, false, &revoked)
        .await
        .assert_status(404);
}

#[laravel::test]
async fn the_stack_stops_at_the_depth_limit() {
    let app = app();
    let parent = json_get(&app, "/orders/create").await;
    let mut handle = handles(&parent.json()).0.unwrap();
    for depth in 1..=MAX_CHILD_DEPTH {
        let child = child_load(&app, &handle, false, &parent).await;
        child.assert_ok();
        let body = child.json();
        assert_eq!(body["openedBy"]["depth"], depth);
        let next = &body["form"]["fields"][0]["create"];
        if depth == MAX_CHILD_DEPTH {
            assert!(next.is_null(), "{body}");
        } else {
            handle = next["parent"].as_str().unwrap().to_owned();
        }
    }
}

#[laravel::test]
async fn two_loads_of_a_create_form_never_share_a_handle() {
    let app = app();
    let first = json_get(&app, "/orders/create").await;
    let second = json_get(&app, "/orders/create")
        .with_cookies_from(&first)
        .await;
    assert_ne!(handles(&first.json()).0, handles(&second.json()).0);
}

#[laravel::test]
async fn a_privately_cached_answer_varies_on_the_cookie() {
    let app = app();
    let stat = json_get(&app, "/stat").await;
    assert_eq!(stat.header("cache-control"), Some("private, max-age=60"));
    assert_eq!(stat.header("vary"), Some("Cookie"));
}

async fn refused_for(
    app: &Application,
    uri: &str,
    headers: &[(&str, &str)],
    handle: &str,
    from: &TestResponse,
) -> TestResponse {
    let mut request = json_get(app, uri)
        .header("X-Xitekit-Parent", handle)
        .with_cookies_from(from);
    for (name, value) in headers {
        request = request.header(name, *value);
    }
    request.await
}

/// Review S4: each refusal reason on its own, with a session whose secret is intact.
#[laravel::test]
async fn each_refusal_reason_is_refused_alone() {
    let app = app();
    let parent = json_get(&app, "/orders/12/edit").await;
    let create = handles(&parent.json()).0.unwrap();
    child_load(&app, &create, false, &parent).await.assert_ok();

    let gone = refused_for(
        &app,
        "/_xk/form/customers",
        &[("X-Gone", "1")],
        &create,
        &parent,
    )
    .await;
    gone.assert_status(404);
    let other_form = refused_for(&app, "/_xk/form/suppliers", &[], &create, &parent).await;
    other_form.assert_status(404);
    let other_actor = refused_for(
        &app,
        "/_xk/form/customers",
        &[("X-Actor", "8")],
        &create,
        &parent,
    )
    .await;
    other_actor.assert_status(404);
    // None of them disturbed the session: the handle still resolves.
    child_load(&app, &create, false, &parent).await.assert_ok();
    for answer in [&gone, &other_form, &other_actor] {
        assert_eq!(answer.text(), gone.text());
    }
}

#[laravel::test]
async fn a_refused_save_is_not_stored() {
    let app = app();
    let parent = json_get(&app, "/orders/create").await;
    let answer = app
        .post("/_xk/form/customers")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .header("X-Xitekit-Parent", "x".repeat(40))
        .with_cookies_from(&parent)
        .await;
    answer.assert_status(422);
    assert_eq!(answer.header("cache-control"), Some("no-store"));
}

/// Review S6: a child handler that builds its form as a root would reset the depth.
#[laravel::test]
async fn a_child_call_cannot_issue_root_handles() {
    let app = app();
    let parent = json_get(&app, "/orders/create").await;
    let create = handles(&parent.json()).0.unwrap();
    let answer = refused_for(&app, "/_xk/form/root-only", &[], &create, &parent).await;
    answer.assert_status(500);
}

#[laravel::test]
async fn an_untrusted_file_keeps_its_sandbox_policy() {
    let app = app();
    let file = app.get("/upload").await;
    assert_eq!(
        file.header("content-security-policy"),
        Some("sandbox; default-src 'none'")
    );
    assert_eq!(file.header("x-content-type-options"), Some("nosniff"));
}

/// D131: every answer to a child call is exactly `no-store`, refusals included, also without
/// `SecurityHeaders`; a call without the header keeps its own.
#[laravel::test]
async fn child_calls_are_never_stored_without_security_headers() {
    let app = app_with_child_no_store();
    let parent = json_get(&app, "/orders/12/edit").await;
    parent.assert_ok();
    assert_ne!(parent.header("cache-control"), Some("no-store"));
    let (create, _) = handles(&parent.json());
    let child = child_load(&app, &create.unwrap(), false, &parent).await;
    child.assert_ok();
    assert_eq!(child.header("cache-control"), Some("no-store"));
    let refused = child_load(&app, "forged-parent-handle-AAAAAAAAAAAA", false, &parent).await;
    refused.assert_status(404);
    assert_eq!(refused.header("cache-control"), Some("no-store"));
}

/// D166 item 1: the child's other calls accept a live `create` or `edit` handle, with or
/// without `key`, and refuse a handle of another child form.
#[laravel::test]
async fn child_calls_take_either_handle_of_the_field() {
    let app = app();
    let parent = json_get(&app, "/orders/12/edit").await;
    let (create, edit) = handles(&parent.json());
    for (handle, which) in [(create.unwrap(), "create"), (edit.unwrap(), "edit")] {
        let answer = app
            .post("/_xk/form/customers/validate")
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Xitekit-Parent", handle.as_str())
            .with_cookies_from(&parent)
            .await;
        answer.assert_ok();
        assert_eq!(answer.json()["ref"], which);
        assert_eq!(answer.header("cache-control"), Some("no-store"));
    }
    let forged = app
        .post("/_xk/form/customers/validate")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .header("X-Xitekit-Parent", "forged-parent-handle-AAAAAAAAAAAA")
        .with_cookies_from(&parent)
        .await;
    assert_eq!(forged.status().as_u16(), 404);
}

/// D203: the edit save resolves an `edit` handle only for its own actor and login session.
#[laravel::test]
async fn the_edit_save_binds_the_edit_handle_to_its_actor_and_session() {
    let app = app();
    let parent = json_get(&app, "/orders/12/edit").await;
    let (create, edit) = handles(&parent.json());
    let (create, edit) = (create.unwrap(), edit.unwrap());
    let put = |handle: &str| {
        app.put("/_xk/form/customers/5")
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .header("X-Xitekit-Parent", handle)
    };
    let saved = put(&edit).with_cookies_from(&parent).await;
    saved.assert_ok();
    assert_eq!(saved.json()["status"], "updated");
    // A create handle, another actor in the same session, the same actor in no session.
    put(&create)
        .with_cookies_from(&parent)
        .await
        .assert_status(422);
    put(&edit)
        .header("X-Actor", "8")
        .with_cookies_from(&parent)
        .await
        .assert_status(422);
    put(&edit).await.assert_status(422);
    // A new login session of the same actor.
    let revoked = app
        .post("/revoke")
        .header("Accept", "application/json")
        .with_cookies_from(&parent)
        .await;
    let refused = put(&edit).with_cookies_from(&revoked).await;
    refused.assert_status(422);
    assert_eq!(
        refused.json()["errors"]["customers"][0],
        xitekit_laravel_rust::PARENT_REFUSED_MESSAGE
    );
}

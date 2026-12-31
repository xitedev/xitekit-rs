//! Password confirmation before a protected call (D253, XIT-597): `confirm::RequirePassword`
//! and `confirm::confirm_password` against laravel-rust 0.7's session guard.

use std::time::Duration;

use laravel::Application;
use laravel::auth::{Auth, Authenticatable, UserProvider};
use laravel::hash::{Password, PasswordHash};
use laravel::http::{Json, Request, Response};
use laravel::inertia::{self, Props, RootPage};
use laravel::routing::Router;
use laravel::testing::{MakesHttpRequests, TestRequest, TestResponse};
use laravel::view::Html;
use serde_json::{Value, json};
use xitekit_core::SharedProps;
use xitekit_laravel_rust::confirm::{self, RequirePassword};
use xitekit_laravel_rust::testing::inertia_visit;

const RIGHT: &str = "right-password";
const WINDOW: Duration = Duration::from_secs(15 * 60);

static HASH: std::sync::OnceLock<PasswordHash> = std::sync::OnceLock::new();

/// One hash for every request: the session guard compares the stored hash on each request.
async fn hash() -> laravel::Result<PasswordHash> {
    if let Some(hash) = HASH.get() {
        return Ok(hash.clone());
    }
    let made = laravel::hash::make(RIGHT).await?;
    Ok(HASH.get_or_init(|| made).clone())
}

#[derive(Clone)]
struct User {
    id: i64,
    hash: PasswordHash,
}

impl Authenticatable for User {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        self.id
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        Some(&self.hash)
    }

    fn remember_token(&self) -> Option<&str> {
        None
    }
}

#[derive(Default)]
struct Users;

impl UserProvider for Users {
    type User = User;

    async fn find(&self, id: &i64) -> laravel::Result<Option<User>> {
        if !(1..=2).contains(id) {
            return Ok(None);
        }
        Ok(Some(User {
            id: *id,
            hash: hash().await?,
        }))
    }

    async fn find_for_login(&self, _login: &str) -> laravel::Result<Option<User>> {
        Ok(None)
    }

    async fn update_password(&self, _user: &User, _password: &PasswordHash) -> laravel::Result<()> {
        Ok(())
    }

    async fn update_remember_token(&self, _user: &User, _token: &str) -> laravel::Result<()> {
        Ok(())
    }
}

struct Shares;

impl inertia::Middleware for Shares {
    async fn share(&self, _request: &Request) -> laravel::Result<Props> {
        Ok(xitekit_laravel_rust::share(&SharedProps::guest("en")))
    }

    fn root_view(&self, page: &RootPage<'_>) -> laravel::Result<Html> {
        Ok(Html::raw(page.body().into_string()))
    }
}

async fn log_in(auth: Auth<User>, request: Request) -> laravel::Result<Json<Value>> {
    let id = if request.uri().query() == Some("as=2") {
        2
    } else {
        1
    };
    auth.login(&User {
        id,
        hash: hash().await?,
    })
    .await?;
    Ok(Json(json!({"ok": true})))
}

async fn protected() -> Json<Value> {
    Json(json!({"secret": "issued"}))
}

#[laravel::input]
#[validate(authenticated)]
struct ConfirmInput {
    #[serde(default)]
    password: Option<Password>,
}

async fn confirm_endpoint(
    auth: Auth<User>,
    form: laravel::validation::ValidRequest<ConfirmInput>,
) -> laravel::Result<Response> {
    let empty: Password = serde_json::from_value(json!("")).expect("empty password");
    confirm::confirm_password(
        form.request(),
        &auth,
        form.password.as_ref().unwrap_or(&empty),
        impersonating(form.request()),
        "/home",
    )
    .await
}

fn impersonating(request: &Request) -> bool {
    request.header("x-test-impersonating").is_some()
}

fn routes(route: &mut Router) {
    route.post("/login", log_in);
    route.post("/_xk/auth/confirm-password", confirm_endpoint);
    route.post(
        "/revoke",
        async |request: Request| -> laravel::Result<Json<Value>> {
            xitekit_laravel_rust::revoke_locked_states(&request)?;
            Ok(Json(json!({"ok": true})))
        },
    );
    let guard = RequirePassword::within(WINDOW, impersonating)
        .page("/confirm-password")
        .back_to("/items")
        .home("/home");
    route.get("/keys", protected).middleware(guard.clone());
    route.get("/_xk/keys", protected).middleware(guard.clone());
    route.post("/_xk/keys", protected).middleware(guard.clone());
    route
        .post("/_xk/other", protected)
        .middleware(RequirePassword::within(WINDOW, impersonating).home("/home"));
}

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("APP_DEBUG", "false")])
        .with_services(|app| {
            app.instance(Users);
        })
        .with_auth(|auth, _| {
            auth.session::<Users>();
        })
        .with_errors(|errors, _| {
            xitekit_laravel_rust::csrf_errors(errors);
            xitekit_laravel_rust::json_call_errors(errors);
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                xitekit_laravel_rust::SessionBeforeCsrf::under("/_xk/").install(web);
                web.append(inertia::middleware(Shares));
            });
        })
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create()
}

#[derive(Default)]
struct Browser {
    history: Vec<TestResponse>,
}

impl Browser {
    async fn send(&mut self, request: TestRequest) -> &TestResponse {
        let request = self.history.iter().fold(request, |request, earlier| {
            request.with_cookies_from(earlier)
        });
        self.history.push(request.await);
        self.history.last().expect("just pushed")
    }
}

fn json_call(request: TestRequest) -> TestRequest {
    request
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
}

async fn signed_in(app: &Application) -> Browser {
    let mut browser = Browser::default();
    browser
        .send(json_call(app.post("/login")))
        .await
        .assert_ok();
    browser
}

async fn confirm_with<'a>(
    app: &Application,
    browser: &'a mut Browser,
    password: &str,
) -> &'a TestResponse {
    browser
        .send(json_call(app.post("/_xk/auth/confirm-password")).json(json!({"password": password})))
        .await
}

fn assert_locked(response: &TestResponse) {
    response
        .assert_status(423)
        .assert_exact_json(json!({"message": "Password confirmation required."}));
    assert_eq!(response.headers()["x-xitekit-confirm"], "password");
    assert!(
        response.headers()["cache-control"]
            .to_str()
            .unwrap()
            .contains("no-store")
    );
}

#[laravel::test]
async fn a_plain_call_is_locked_before_the_route_runs_and_runs_once_confirmed() {
    let app = app();
    let mut browser = signed_in(&app).await;
    // `Accept` does not decide: an export-like call asking for CSV is locked the same way.
    assert_locked(
        browser
            .send(
                app.post("/_xk/keys")
                    .header("Accept", "text/csv")
                    .header("X-Xitekit", "1"),
            )
            .await,
    );

    let wrong = confirm_with(&app, &mut browser, "wrong-password").await;
    wrong.assert_status(422);
    assert_eq!(
        wrong.json()["errors"],
        json!({"password": ["This password is incorrect."]})
    );
    assert_locked(browser.send(json_call(app.post("/_xk/keys"))).await);

    let right = confirm_with(&app, &mut browser, RIGHT).await;
    right.assert_status(204);
    assert!(
        right.headers()["cache-control"]
            .to_str()
            .unwrap()
            .contains("no-store")
    );
    browser
        .send(json_call(app.post("/_xk/keys")))
        .await
        .assert_ok()
        .assert_exact_json(json!({"secret": "issued"}));

    app.travel(WINDOW + Duration::from_secs(1));
    assert_locked(browser.send(json_call(app.post("/_xk/keys"))).await);
}

#[laravel::test]
async fn an_inertia_visit_is_sent_to_the_page_with_303_and_back_to_a_target_the_server_chose() {
    let app = app();
    let mut browser = signed_in(&app).await;
    browser
        .send(inertia_visit(app.get("/keys?tab=all"), ""))
        .await
        .assert_status(303)
        .assert_header("location", "/confirm-password");
    browser
        .send(
            inertia_visit(app.post("/_xk/auth/confirm-password"), "")
                .json(json!({"password": RIGHT})),
        )
        .await
        .assert_status(303)
        .assert_header("location", "/keys?tab=all");

    // A write goes back to its D40 `return` on the known page, never to `Referer`.
    for (body, back) in [
        (json!({"return": "/items?page=2"}), "/items?page=2"),
        (json!({"return": "/elsewhere"}), "/items"),
        (json!({"return": "//evil.example/items"}), "/items"),
        (json!({}), "/items"),
    ] {
        let mut browser = signed_in(&app).await;
        browser
            .send(
                inertia_visit(app.post("/_xk/keys"), "")
                    .header("Referer", "http://localhost/elsewhere")
                    .json(body),
            )
            .await
            .assert_status(303);
        browser
            .send(
                inertia_visit(app.post("/_xk/auth/confirm-password"), "")
                    .json(json!({"password": RIGHT})),
            )
            .await
            .assert_status(303)
            .assert_header("location", back);
    }

    // No known page, or a protocol GET: home.
    for request in [
        inertia_visit(app.post("/_xk/other"), "").json(json!({"return": "/items"})),
        inertia_visit(app.get("/_xk/keys"), ""),
    ] {
        let mut browser = signed_in(&app).await;
        browser.send(request).await.assert_status(303);
        browser
            .send(
                inertia_visit(app.post("/_xk/auth/confirm-password"), "")
                    .json(json!({"password": RIGHT})),
            )
            .await
            .assert_status(303)
            .assert_header("location", "/home");
    }
}

#[laravel::test]
async fn failed_passwords_share_one_limit_per_actor() {
    let app = app();
    let mut browser = signed_in(&app).await;
    for _ in 0..5 {
        confirm_with(&app, &mut browser, "wrong-password")
            .await
            .assert_status(422);
    }
    let throttled = confirm_with(&app, &mut browser, RIGHT).await;
    throttled.assert_status(429);
    assert!(throttled.headers().contains_key("retry-after"));
    assert_locked(browser.send(json_call(app.post("/_xk/keys"))).await);

    // An Inertia submit over the limit gets the throttle message under `password`, not a 429.
    let submit = browser
        .send(
            inertia_visit(app.post("/_xk/auth/confirm-password"), "")
                .json(json!({"password": RIGHT})),
        )
        .await;
    assert_ne!(submit.status(), 429);
    assert_ne!(submit.status(), 303);
    assert!(!submit.json()["errors"]["password"].is_null());
    assert_locked(browser.send(json_call(app.post("/_xk/keys"))).await);
}

#[laravel::test]
async fn an_empty_or_missing_password_gets_the_same_422() {
    let app = app();
    let mut browser = signed_in(&app).await;
    for body in [json!({}), json!({"password": ""})] {
        let refused = browser
            .send(json_call(app.post("/_xk/auth/confirm-password")).json(body))
            .await;
        refused.assert_status(422);
        assert_eq!(
            refused.json()["errors"]["password"],
            json!(["This password is incorrect."])
        );
    }
    assert_locked(browser.send(json_call(app.post("/_xk/keys"))).await);
}

#[laravel::test]
async fn a_remembered_target_is_used_once() {
    let app = app();
    let mut browser = signed_in(&app).await;
    browser
        .send(inertia_visit(app.get("/keys"), ""))
        .await
        .assert_status(303);
    // A JSON confirmation takes the remembered target too.
    confirm_with(&app, &mut browser, RIGHT)
        .await
        .assert_status(204);
    app.travel(WINDOW + Duration::from_secs(1));
    browser
        .send(
            inertia_visit(app.post("/_xk/auth/confirm-password"), "")
                .json(json!({"password": RIGHT})),
        )
        .await
        .assert_status(303)
        .assert_header("location", "/home");
}

#[laravel::test]
async fn a_wrong_password_on_an_inertia_submit_confirms_nothing() {
    let app = app();
    let mut browser = signed_in(&app).await;
    let submit = browser
        .send(
            inertia_visit(app.post("/_xk/auth/confirm-password"), "")
                .json(json!({"password": "wrong-password"})),
        )
        .await;
    assert_ne!(submit.status(), 303);
    assert_eq!(
        submit.json()["errors"]["password"],
        json!(["This password is incorrect."])
    );
    assert_locked(browser.send(json_call(app.post("/_xk/keys"))).await);
    json_call(app.post("/_xk/auth/confirm-password"))
        .json(json!({"password": RIGHT}))
        .await
        .assert_status(401);
}

#[laravel::test]
async fn a_confirmation_belongs_to_its_actor_and_login_session() {
    let app = app();
    let mut browser = signed_in(&app).await;
    confirm_with(&app, &mut browser, RIGHT)
        .await
        .assert_status(204);
    browser
        .send(json_call(app.post("/_xk/keys")))
        .await
        .assert_ok();

    // Another actor in the same session (an impersonation that skips the revoke) is not
    // confirmed, and the way back to the first actor does not revive it.
    browser
        .send(json_call(app.post("/login?as=2")))
        .await
        .assert_ok();
    assert_locked(browser.send(json_call(app.post("/_xk/keys"))).await);
    browser
        .send(json_call(app.post("/login")))
        .await
        .assert_ok();
    assert_locked(browser.send(json_call(app.post("/_xk/keys"))).await);

    // The revoke on an actor change ends it.
    let mut browser = signed_in(&app).await;
    confirm_with(&app, &mut browser, RIGHT)
        .await
        .assert_status(204);
    browser
        .send(json_call(app.post("/revoke")))
        .await
        .assert_ok();
    assert_locked(browser.send(json_call(app.post("/_xk/keys"))).await);
}

#[laravel::test]
async fn guests_and_impersonated_sessions_are_refused_without_a_prompt() {
    let app = app();
    json_call(app.post("/_xk/keys"))
        .await
        .assert_status(401)
        .assert_exact_json(json!({"message": "Unauthenticated."}));
    let mut browser = signed_in(&app).await;
    let refused = browser
        .send(json_call(app.post("/_xk/keys")).header("X-Test-Impersonating", "1"))
        .await;
    refused.assert_status(403);
    assert!(!refused.headers().contains_key("x-xitekit-confirm"));
    browser
        .send(inertia_visit(app.get("/keys"), "").header("X-Test-Impersonating", "1"))
        .await
        .assert_status(403);
    // The endpoint refuses an impersonated session too.
    browser
        .send(
            json_call(app.post("/_xk/auth/confirm-password"))
                .header("X-Test-Impersonating", "1")
                .json(json!({"password": RIGHT})),
        )
        .await
        .assert_status(403);
    assert_locked(browser.send(json_call(app.post("/_xk/keys"))).await);
}

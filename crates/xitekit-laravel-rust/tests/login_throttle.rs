//! Gap 25 (`docs/laravel-rust-gaps.md`): laravel-rust 0.7's `Auth::validate` throttles logins
//! itself, and its refusal is a 429 validation error, not `TooManyAttempts`. Behind
//! `PageForm`, an Inertia visit gets D26's 303 with the message under the login field; a JSON
//! client gets 429 without `Retry-After` and a body with `errors`, which is not D26.

use laravel::Application;
use laravel::auth::{Auth, Authenticatable, UserProvider};
use laravel::hash::{Password, PasswordHash};
use laravel::http::{Json, Request};
use laravel::inertia::{self, Props, RootPage};
use laravel::routing::Router;
use laravel::testing::MakesHttpRequests;
use laravel::validation::Valid;
use laravel::view::Html;
use serde_json::{Value, json};
use xitekit_core::{Page, SharedProps, ValidationError, auth};
use xitekit_laravel_rust::FormValues;

#[derive(Clone)]
struct User;

impl Authenticatable for User {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        1
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }

    fn remember_token(&self) -> Option<&str> {
        None
    }
}

/// No accounts: every login fails.
#[derive(Default)]
struct Users;

impl UserProvider for Users {
    type User = User;

    async fn find(&self, _id: &i64) -> laravel::Result<Option<User>> {
        Ok(None)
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

#[laravel::input]
#[validate(anyone)]
struct Login {
    #[validate(required, email)]
    email: String,
    #[validate(required)]
    password: Password,
}

async fn login(auth: Auth<User>, Valid(login): Valid<Login>) -> laravel::Result<Json<Value>> {
    match auth.validate(&login.email, &login.password).await? {
        Some(_) => Ok(Json(json!({"ok": true}))),
        None => Err(xitekit_laravel_rust::invalid(
            &ValidationError::new().error("email", "These credentials do not match our records."),
        )),
    }
}

fn routes(route: &mut Router) {
    route.get("/login", async || {
        xitekit_laravel_rust::render(Page::form(auth::login()))
    });
    route
        .middleware(FormValues)
        .middleware(xitekit_laravel_rust::PageForm::new("/login"))
        .group(|route| {
            route.post(auth::LOGIN, login);
        });
}

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_services(|app| {
            app.instance(Users);
        })
        .with_auth(|auth, _| {
            auth.session::<Users>();
        })
        .with_errors(|errors, _| {
            xitekit_laravel_rust::page_form_errors(errors);
        })
        .with_middleware(|middleware, _| {
            middleware.replace(xitekit_laravel_rust::trim_strings());
            middleware.web(|web| {
                web.append(inertia::middleware(Shares));
            });
        })
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create()
}

/// A synthetic password that matches no account.
const SUBMITTED: &str = "Synthetic-Pass-4417";

fn body() -> Value {
    json!({"values": {"email": "user@example.test", "password": SUBMITTED}})
}

#[laravel::test]
async fn the_frameworks_login_limit_is_303_for_inertia_and_429_without_retry_after_for_json() {
    let app = app();
    for _ in 0..5 {
        app.post(auth::LOGIN)
            .header("Accept", "application/json")
            .json(body())
            .await
            .assert_status(422);
    }

    let visit = app
        .post(auth::LOGIN)
        .header("X-Inertia", "true")
        .json(body())
        .await;
    visit.assert_status(303);
    assert_eq!(visit.header("location"), Some("/login"));
    assert!(visit.header("retry-after").is_none());
    let shown = app
        .get("/login")
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", "")
        .with_cookies_from(&visit)
        .await;
    let message = shown.json()["props"]["errors"]["email"].clone();
    assert!(
        message
            .as_str()
            .is_some_and(|text| text.starts_with("Too many login attempts.")),
        "{message}"
    );

    let json_client = app
        .post(auth::LOGIN)
        .header("Accept", "application/json")
        .json(body())
        .await;
    json_client.assert_status(429);
    assert!(json_client.header("retry-after").is_none());
    assert!(json_client.json()["errors"]["email"].is_array());
}

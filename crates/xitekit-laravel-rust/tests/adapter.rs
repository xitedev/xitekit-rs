//! The adapter against laravel-rust 0.2 itself: requests go through the framework's middleware,
//! routing and error handling with its testing helpers, without a server.

use laravel::Application;
use laravel::http::{Json, Request};
use laravel::inertia::{self, Props, RootPage};
use laravel::routing::Router;
use laravel::testing::MakesHttpRequests;
use laravel::validation::Valid;
use laravel::view::Html;
use serde_json::{Value, json};
use xitekit_core::{
    Column, Layout, Menu, MenuItem, Page, SharedProps, SharedUser, Table, TableData, TableMeta,
    ValidationError, auth,
};
use xitekit_laravel_rust::FormValues;

#[laravel::input]
#[validate(anyone)]
struct Credentials {
    email: String,
    password: String,
}

async fn echo(Valid(input): Valid<Credentials>) -> Json<Value> {
    Json(json!({"email": input.email, "password": input.password}))
}

/// A test application; `configure` adjusts its global middleware.
fn test_app(
    configure: impl FnOnce(&mut laravel::http::MiddlewareConfig) + 'static,
    routes: fn(&mut Router),
) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_middleware(move |middleware, _| configure(middleware))
        .with_routing(move |routing, _| {
            routing.api(routes);
        })
        .create()
}

fn echo_routes(route: &mut Router) {
    route.middleware(FormValues).group(|route| {
        route.post("/echo", echo);
    });
}

/// B3: a password posted as `{values: {password}}` keeps its whitespace with `trim_strings()`.
#[laravel::test]
async fn passwords_in_values_are_not_trimmed() {
    let body = json!({"values": {"email": "  user@example.test ", "password": "  pw  "}});

    let app = test_app(
        |middleware| {
            middleware.replace(xitekit_laravel_rust::trim_strings());
        },
        echo_routes,
    );
    app.post("/api/echo")
        .json(&body)
        .await
        .assert_ok()
        .assert_exact_json(json!({"email": "user@example.test", "password": "  pw  "}));

    // The framework default trims `values.password` before `FormValues` runs: the bug the
    // helper fixes.
    let default = test_app(|_| {}, echo_routes);
    default
        .post("/api/echo")
        .json(&body)
        .await
        .assert_ok()
        .assert_exact_json(json!({"email": "user@example.test", "password": "pw"}));
}

/// Shares an `app` layout with a brand and the switches an auth page keeps.
struct Shares;

impl inertia::Middleware for Shares {
    async fn share(&self, _request: &Request) -> laravel::Result<Props> {
        let shared = SharedProps::app(
            "en",
            SharedUser::new(1, "Demo Admin"),
            Menu::new().item(MenuItem::new("dashboard", "Dashboard", "/dashboard")),
        )
        .layout(
            Layout::app()
                .brand("Demo", "/dashboard")
                .show_locale_switcher(true)
                .show_theme_toggle(true),
        );
        Ok(xitekit_laravel_rust::share(&shared))
    }

    fn root_view(&self, page: &RootPage<'_>) -> laravel::Result<Html> {
        Ok(Html::raw(page.body().into_string()))
    }
}

fn inertia_app(routes: fn(&mut Router)) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(inertia::middleware(Shares));
            });
        })
        .with_routing(move |routing, _| {
            routing.web(routes);
        })
        .create()
}

/// The props of an Inertia visit to `uri`.
async fn visit(app: &Application, uri: &str) -> Value {
    let response = app.get(uri).header("X-Inertia", "true").await;
    response.assert_ok();
    let page = response.json();
    assert_eq!(page["component"], "Xitekit");
    page["props"].clone()
}

/// S4: an `auth.*` page changes only `xk.layout.kind`; brand, switches and the rest of `xk`
/// stay as shared.
#[laravel::test]
async fn auth_pages_merge_the_layout_kind_into_the_shared_xk() {
    let app = inertia_app(|route| {
        route.get("/login", async || {
            xitekit_laravel_rust::render(Page::form(auth::login()))
        });
        route.get("/profile/password", async || {
            xitekit_laravel_rust::render(Page::form(auth::profile_password()))
        });
        route.get("/items", async || {
            let table = Table::new("items").column(Column::text("name").title("Name"));
            xitekit_laravel_rust::render(Page::table(
                table,
                TableData::new(Vec::new(), TableMeta::paginate(1, 25, 0)),
            ))
        });
    });

    let login = visit(&app, "/login").await;
    assert_eq!(
        login["xk"]["layout"],
        json!({"kind": "auth", "brand": {"title": "Demo", "href": "/dashboard"},
               "showLocaleSwitcher": true, "showThemeToggle": true})
    );
    assert_eq!(login["xk"]["locale"], "en");
    assert_eq!(login["xk"]["user"]["name"], "Demo Admin");
    assert_eq!(login["schema"]["preset"], "auth.login");
    assert!(login.get("data").is_none());

    let profile = visit(&app, "/profile/password").await;
    assert_eq!(profile["xk"]["layout"]["kind"], "app");
    assert_eq!(profile["xk"]["layout"]["brand"]["title"], "Demo");

    // D16: table rows are the `data` prop; other pages keep the shared layout untouched.
    let items = visit(&app, "/items").await;
    assert_eq!(items["data"]["rows"], json!([]));
    assert_eq!(items["xk"]["layout"]["kind"], "app");
}

fn error_routes(route: &mut Router) {
    route.get("/forbidden", async || -> laravel::Result<()> {
        Err(xitekit_laravel_rust::forbidden())
    });
    route.get("/missing", async || -> laravel::Result<()> {
        Err(xitekit_laravel_rust::not_found())
    });
    route.get("/invalid", async || -> laravel::Result<()> {
        let error = ValidationError::new()
            .error("values.email", "The email field is required.")
            .error("values.email", "The email must be a valid email address.")
            .error("items.0.qty", "The quantity must be at least 1.");
        Err(xitekit_laravel_rust::invalid(&error))
    });
    route.get("/ungated", async || {
        // `.can(..)` never resolved with `authorize`: the render fails, nothing is sent.
        let table = Table::new("items")
            .column(Column::text("name").title("Name"))
            .column(Column::text("cost").title("Cost").can("items.cost"));
        xitekit_laravel_rust::render(Page::table(
            table,
            TableData::new(Vec::new(), TableMeta::paginate(1, 25, 0)),
        ))
    });
}

/// S5: the spec error bodies for JSON requests.
#[laravel::test]
async fn errors_have_the_spec_bodies() {
    let app = test_app(|_| {}, error_routes);
    app.get("/api/forbidden")
        .header("Accept", "application/json")
        .await
        .assert_status(403)
        .assert_exact_json(json!({"message": "This action is unauthorized."}));
    app.get("/api/missing")
        .header("Accept", "application/json")
        .await
        .assert_status(404)
        .assert_exact_json(json!({"message": "Not Found"}));
    app.get("/api/invalid")
        .header("Accept", "application/json")
        .await
        .assert_status(422)
        .assert_exact_json(json!({
            // laravel-rust writes the first error (keys in order) as `message`.
            "message": "The quantity must be at least 1. (and 2 more errors)",
            "errors": {
                "values.email": [
                    "The email field is required.",
                    "The email must be a valid email address."
                ],
                "items.0.qty": ["The quantity must be at least 1."]
            }
        }));
    app.get("/api/ungated")
        .header("Accept", "application/json")
        .await
        .assert_status(500);
}

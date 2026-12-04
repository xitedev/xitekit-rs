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
        .with_errors(|errors, _| {
            xitekit_laravel_rust::page_form_errors(errors);
        })
        .with_middleware(|middleware, _| {
            middleware.replace(xitekit_laravel_rust::trim_strings());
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

#[laravel::input]
#[validate(anyone)]
struct Login {
    #[validate(required, email)]
    email: String,
    #[validate(required)]
    password: String,
}

/// A synthetic password that must never come back.
const SUBMITTED: &str = "Synthetic-Pass-4417";

async fn submit_login(Valid(login): Valid<Login>) -> laravel::Result<Json<Value>> {
    // Credentials never match here: a failed attempt keyed on `email`, as `Auth::attempt` does.
    let _ = login.password;
    Err(xitekit_laravel_rust::invalid(
        &ValidationError::new().error("email", "These credentials do not match our records."),
    ))
}

fn page_form_routes(route: &mut Router) {
    route.get("/login", async || {
        xitekit_laravel_rust::render(Page::form(auth::login()))
    });
    route
        .middleware(FormValues)
        .middleware(xitekit_laravel_rust::PageForm::new("/login"))
        .group(|route| {
            route.post(auth::LOGIN, submit_login);
        });
    // The same handler without `PageForm`: the framework's own rendering.
    route.middleware(FormValues).group(|route| {
        route.post("/_xk/form/other", submit_login);
    });
}

/// D20: a failed submit of a page form by an Inertia visit answers 303 to the form page, the
/// next visit carries the errors once, and the submitted password comes back nowhere.
#[laravel::test]
async fn page_form_errors_redirect_with_303_and_never_echo_passwords() {
    let app = inertia_app(page_form_routes);
    for body in [
        json!({"values": {"email": "user@example.test", "password": SUBMITTED}}),
        json!({"values": {"email": "not-an-email", "password": SUBMITTED}}),
    ] {
        let failed = app
            .post(auth::LOGIN)
            .header("X-Inertia", "true")
            .from("/login")
            .json(&body)
            .header("Accept", "text/html, application/xhtml+xml")
            .header("X-Requested-With", "XMLHttpRequest")
            .await;
        failed.assert_status(303);
        assert_eq!(failed.header("location"), Some("/login"));
        assert!(!failed.text().contains(SUBMITTED));

        let shown = app
            .get("/login")
            .header("X-Inertia", "true")
            .with_cookies_from(&failed)
            .await;
        shown.assert_ok();
        let text = shown.text();
        assert!(!text.contains(SUBMITTED), "password echoed: {text}");
        let page: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(page["url"], "/login");
        assert!(xitekit_core::check_local_href(page["url"].as_str().unwrap()).is_ok());
        let errors = page["props"]["errors"].as_object().unwrap();
        assert!(errors.contains_key("email"), "{errors:?}");
        for key in ["old", "values"] {
            assert!(page["props"].get(key).is_none(), "prop `{key}`");
        }
        let values = &page["props"]["schema"]["values"];
        assert!(
            values
                .get("password")
                .is_none_or(|v| v == "" || v.is_null())
        );

        // Shown once.
        let again = app
            .get("/login")
            .header("X-Inertia", "true")
            .with_cookies_from(&shown)
            .await;
        assert_eq!(again.json()["props"]["errors"], json!({}));
    }

    // The Referer never decides where to go.
    let elsewhere = app
        .post(auth::LOGIN)
        .header("X-Inertia", "true")
        .from("https://evil.example/x")
        .json(json!({"values": {"email": "", "password": SUBMITTED}}))
        .await;
    elsewhere.assert_status(303);
    assert_eq!(elsewhere.header("location"), Some("/login"));

    // A JSON client gets 422 with the error body and no password.
    let json_client = app
        .post(auth::LOGIN)
        .header("Accept", "application/json")
        .json(json!({"values": {"email": "", "password": SUBMITTED}}))
        .await;
    json_client.assert_status(422);
    assert!(json_client.json()["errors"]["email"].is_array());
    assert!(!json_client.text().contains(SUBMITTED));
    // So does a request that is neither an Inertia visit nor asks for JSON.
    let plain = app
        .post(auth::LOGIN)
        .json(json!({"values": {"email": "", "password": SUBMITTED}}))
        .await;
    plain.assert_status(422);
    assert!(!plain.text().contains(SUBMITTED));

    // Without `PageForm` the framework's rendering is unchanged (a redirect back).
    let other = app
        .post("/_xk/form/other")
        .header("X-Inertia", "true")
        .from("/somewhere")
        .json(json!({"values": {"email": "", "password": SUBMITTED}}))
        .await;
    assert_ne!(other.status().as_u16(), 303);
}

#[test]
#[should_panic(expected = "not a same-origin target")]
fn page_form_rejects_an_off_site_page() {
    let _ = xitekit_laravel_rust::PageForm::new("//evil.example/login");
}

fn widget_routes(route: &mut Router) {
    route.get("/_xk/dashboard/d/widgets/w", async || {
        Json(json!({"ok": true}))
    });
}

/// Round 2 S1: as global middleware, `RequireXitekitHeader::under` answers before routing, so
/// an unknown widget URL without the header gets the same 400 as a real one, not a 404.
#[laravel::test]
async fn the_widget_header_is_checked_before_routing() {
    let app = test_app(
        |middleware| {
            middleware.append(xitekit_laravel_rust::RequireXitekitHeader::under(
                "/api/_xk/dashboard/",
            ));
        },
        widget_routes,
    );
    for url in [
        "/api/_xk/dashboard/d/widgets/w",
        "/api/_xk/dashboard/d/widgets/nope",
        "/api/_xk/dashboard/x",
    ] {
        app.get(url)
            .header("Accept", "application/json")
            .await
            .assert_status(400)
            .assert_exact_json(json!({"message": "Bad Request"}));
    }
    let with_header = |url: &'static str| {
        app.get(url)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
    };
    with_header("/api/_xk/dashboard/d/widgets/w")
        .await
        .assert_ok()
        .assert_exact_json(json!({"ok": true}));
    with_header("/api/_xk/dashboard/d/widgets/nope")
        .await
        .assert_status(404);
    // Outside the prefix nothing changes.
    app.get("/api/other")
        .header("Accept", "application/json")
        .await
        .assert_status(404);

    // As route middleware only, the unknown URL would be told apart by its 404.
    let routed = test_app(
        |_| {},
        |route| {
            route
                .middleware(xitekit_laravel_rust::RequireXitekitHeader::default())
                .group(widget_routes);
        },
    );
    routed
        .get("/api/_xk/dashboard/d/widgets/w")
        .header("Accept", "application/json")
        .await
        .assert_status(400);
    routed
        .get("/api/_xk/dashboard/d/widgets/nope")
        .header("Accept", "application/json")
        .await
        .assert_status(404);
}

#[laravel::input]
#[validate(anyone)]
struct Pin {
    pin: String,
    pin_confirmation: String,
    note: String,
}

async fn echo_pin(Valid(input): Valid<Pin>) -> Json<Value> {
    Json(json!({"pin": input.pin, "pin_confirmation": input.pin_confirmation, "note": input.note}))
}

fn pin_routes(route: &mut Router) {
    route.middleware(FormValues).group(|route| {
        route.post("/pin", echo_pin);
    });
}

/// Round 2 N3: `trim_strings_for` spares the password inputs of the given forms, whatever
/// their names; `trim_strings` alone trims a `pin`.
#[laravel::test]
async fn password_inputs_of_the_forms_are_not_trimmed() {
    use xitekit_core::{Field, Form};

    let body = json!({"values": {"pin": " 12 ", "pin_confirmation": " 12 ", "note": " n "}});
    let app = test_app(
        |middleware| {
            let form = Form::new("pin", "/_xk/form/pin")
                .field(Field::password("pin").confirmation())
                .field(Field::text("note"));
            middleware.replace(xitekit_laravel_rust::trim_strings_for(&[&form]));
        },
        pin_routes,
    );
    app.post("/api/pin")
        .json(&body)
        .await
        .assert_ok()
        .assert_exact_json(json!({"pin": " 12 ", "pin_confirmation": " 12 ", "note": "n"}));
    // Posted at the top level too.
    app.post("/api/pin")
        .json(json!({"pin": " 12 ", "pin_confirmation": " 12 ", "note": " n "}))
        .await
        .assert_ok()
        .assert_exact_json(json!({"pin": " 12 ", "pin_confirmation": " 12 ", "note": "n"}));

    let presets_only = test_app(
        |middleware| {
            middleware.replace(xitekit_laravel_rust::trim_strings());
        },
        pin_routes,
    );
    presets_only
        .post("/api/pin")
        .json(&body)
        .await
        .assert_ok()
        .assert_exact_json(json!({"pin": "12", "pin_confirmation": "12", "note": "n"}));
}

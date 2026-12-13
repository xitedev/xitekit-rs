//! The adapter against laravel-rust 0.3 itself: requests go through the framework's middleware,
//! routing and error handling with its testing helpers, without a server.

#[path = "../../xitekit-core/tests/support/mod.rs"]
mod support;

use laravel::Application;
use laravel::http::{Json, Request};
use laravel::inertia::{self, Props, RootPage};
use laravel::routing::Router;
use laravel::testing::MakesHttpRequests;
use laravel::validation::Valid;
use laravel::view::Html;
use serde_json::{Value, json};
use xitekit_core::{
    Back, Breadcrumb, Column, CommandResponse, Layout, Menu, MenuItem, Page, PageChrome,
    SaveResponse, SaveStatus, SavedModel, SharedProps, SharedUser, Table, TableData, TableMeta,
    Toast, ToastType, ValidationError, auth,
};
use xitekit_laravel_rust::FormValues;

/// The asset version of the test apps, which have no build: every Inertia `GET` sends it (D30).
const ASSET_VERSION: &str = "";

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
    inertia_app_with(true, routes)
}

/// The test application, with or without `DropHeadProp` in front of the Inertia middleware.
fn inertia_app_with(drop_head: bool, routes: fn(&mut Router)) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_errors(|errors, _| {
            xitekit_laravel_rust::page_form_errors(errors);
        })
        .with_middleware(move |middleware, _| {
            middleware.replace(xitekit_laravel_rust::trim_strings());
            middleware.web(|web| {
                if drop_head {
                    web.append(xitekit_laravel_rust::DropHeadProp::default());
                }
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
    let response = app
        .get(uri)
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", ASSET_VERSION)
        .await;
    response.assert_ok();
    let page = response.json();
    assert_eq!(page["component"], "Xitekit");
    // The page object as sent (round 3 S2: `DropHeadProp` keeps the framework's `head` off).
    support::assert_valid("page", None, &page);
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

/// Gap 10: a table page's back link (`Page::chrome`) is merged into the shared `xk` as `xk.page`,
/// keeping the rest of `xk`; an unsafe back link fails the render instead of reaching the client.
#[laravel::test]
async fn a_table_page_sends_its_back_link_as_xk_page() {
    fn items(chrome: PageChrome) -> inertia::Page {
        let table = Table::new("items").column(Column::text("name").title("Name"));
        xitekit_laravel_rust::render(
            Page::table(
                table,
                TableData::new(Vec::new(), TableMeta::paginate(1, 25, 0)),
            )
            .chrome(chrome),
        )
    }
    let app = inertia_app(|route| {
        route.get("/items", async || {
            items(
                PageChrome::new()
                    .breadcrumbs([
                        Breadcrumb::link("Admin", "/admin"),
                        Breadcrumb::new("Items"),
                    ])
                    .back(Back::new("/admin")),
            )
        });
        route.get("/plain", async || items(PageChrome::new()));
        route.get("/evil", async || {
            items(PageChrome::new().back(Back::new("javascript:alert(1)")))
        });
    });

    let props = visit(&app, "/items").await;
    assert_eq!(
        props["xk"]["page"],
        json!({"breadcrumbs": [{"title": "Admin", "href": "/admin"}, {"title": "Items"}],
               "back": {"href": "/admin"}})
    );
    assert_eq!(props["xk"]["locale"], "en");
    assert_eq!(props["xk"]["layout"]["brand"]["title"], "Demo");
    support::assert_valid("layout", Some("page"), &props["xk"]["page"]);

    let plain = visit(&app, "/plain").await;
    assert_eq!(
        plain["xk"]["page"],
        json!({"breadcrumbs": [], "back": null})
    );

    let evil = app
        .get("/evil")
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", ASSET_VERSION)
        .await;
    // A server error (the debug page of the test app names the problem), no Inertia page.
    assert_eq!(evil.status(), 500);
    assert!(serde_json::from_str::<Value>(&evil.text()).is_err());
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
            .header("X-Inertia-Version", ASSET_VERSION)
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
            .header("X-Inertia-Version", ASSET_VERSION)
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

/// One submit a minute per email (synthetic key): the second answers `TooManyAttempts`.
async fn submit_throttled(Valid(login): Valid<Login>) -> laravel::Result<laravel::http::Redirect> {
    use laravel::rate_limit::{self, Limit};
    let _ = login.password;
    rate_limit::attempt(&format!("test-login:{}", login.email), Limit::per_minute(1)).await??;
    Ok(laravel::http::Redirect::to("/dashboard"))
}

async fn save_plain() -> laravel::http::Redirect {
    laravel::http::Redirect::to("/things/1")
}

async fn save_full(request: Request) -> xitekit_laravel_rust::Answer {
    let answer = SaveResponse::new(SaveStatus::Created)
        .message("Created.")
        .model(SavedModel::new(7, "Thing 7").updated_at("2026-01-31T12:00:00Z"));
    xitekit_laravel_rust::save_answer(&request, answer).flash("toast", "Created.")
}

async fn save_secret(request: Request) -> xitekit_laravel_rust::Answer {
    let answer = SaveResponse::new(SaveStatus::Created).secret(xitekit_core::CreatedSecret::new(
        "API key",
        "synthetic-key-0001",
    ));
    xitekit_laravel_rust::save_answer(&request, answer)
}

async fn save_off_site(request: Request) -> xitekit_laravel_rust::Answer {
    let answer = SaveResponse::new(SaveStatus::Updated).redirect("//evil.example/things");
    xitekit_laravel_rust::save_answer(&request, answer)
}

async fn command(request: Request) -> xitekit_laravel_rust::Answer {
    let toast = Toast::new("t1", ToastType::Success, "Done.");
    xitekit_laravel_rust::command_answer(&request, CommandResponse::new().toast(toast), "/things")
}

async fn command_redirect_off_site(request: Request) -> xitekit_laravel_rust::Answer {
    let answer = CommandResponse::new().redirect("/\\evil.example/things");
    xitekit_laravel_rust::command_answer(&request, answer, "/things")
}

async fn command_off_site(request: Request) -> xitekit_laravel_rust::Answer {
    xitekit_laravel_rust::command_answer(&request, CommandResponse::new(), "https://evil.example")
}

async fn command_redirect() -> laravel::http::Redirect {
    laravel::http::Redirect::to("/things?archived=1")
}

async fn command_redirect_away() -> laravel::http::Redirect {
    laravel::http::Redirect::to("https://evil.example/things")
}

fn command_routes(route: &mut Router) {
    route
        .middleware(FormValues)
        .middleware(xitekit_laravel_rust::PageForm::command("/things"))
        .group(|route| {
            route.post("/_xk/table/things/buttons/archive", command_redirect);
            route.post("/_xk/table/things/buttons/away", command_redirect_away);
        });
}

/// RS-2: a command route that only redirects, behind `PageForm::command`, answers a JSON client
/// with `buttonResponse` and an Inertia visit with a `303`; an off-site target is a `500`.
#[laravel::test]
async fn page_form_command_answers_json_clients_with_a_button_response() {
    let app = inertia_app(command_routes);
    let secret = "hunter2-not-echoed";
    let json_client = |uri: &'static str| {
        app.post(uri)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .json(json!({"values": {"keys": [1], "note": secret}}))
    };
    let visit = |uri: &'static str| {
        app.post(uri)
            .header("X-Inertia", "true")
            .header("X-Requested-With", "XMLHttpRequest")
            .from("/elsewhere")
            .json(json!({"values": {"keys": [1], "note": secret}}))
    };

    let archived = json_client("/_xk/table/things/buttons/archive").await;
    archived.assert_ok();
    assert!(archived.header("location").is_none());
    assert_eq!(archived.json(), json!({"redirect": "/things?archived=1"}));
    support::assert_valid("command", Some("buttonResponse"), &archived.json());
    assert!(!archived.text().contains(secret));
    let archived = visit("/_xk/table/things/buttons/archive").await;
    archived.assert_status(303);
    assert_eq!(archived.header("location"), Some("/things?archived=1"));

    for away in [
        json_client("/_xk/table/things/buttons/away").await,
        visit("/_xk/table/things/buttons/away").await,
    ] {
        away.assert_status(500);
        assert!(away.header("location").is_none());
        assert!(!away.text().contains("evil"));
        assert!(!away.text().contains(secret));
    }
}

fn answer_routes(route: &mut Router) {
    route
        .middleware(FormValues)
        .middleware(xitekit_laravel_rust::PageForm::new("/things/new").saves(SaveStatus::Updated))
        .group(|route| {
            route.post("/_xk/form/plain", save_plain);
        });
    route
        .middleware(FormValues)
        .middleware(xitekit_laravel_rust::PageForm::new("/things/new"))
        .group(|route| {
            route.post("/_xk/form/full", save_full);
            route.post("/_xk/form/secret", save_secret);
            route.post("/_xk/form/off-site", save_off_site);
        });
    // Without `PageForm`: an Inertia visit has nowhere safe to go back to.
    route.post("/_xk/form/bare", save_full);
    route.post("/_xk/form/bare-off-site", save_off_site);
    route.post(
        "/_xk/table/things/buttons/redirect-off-site",
        command_redirect_off_site,
    );
    route.post("/_xk/table/things/buttons/go", command);
    route.post("/_xk/table/things/buttons/off-site", command_off_site);
}

/// Gap 11: a page form without a preset answers a JSON client with the whole `saveResponse`
/// (`PageForm::saves` for a plain redirect, `save_answer` for the rest), a row command with the
/// whole `buttonResponse`; an Inertia visit gets a `303`; an unsafe target is a `500`.
#[laravel::test]
async fn saves_and_commands_answer_json_clients_with_the_spec_bodies() {
    let app = inertia_app(answer_routes);
    let json_client = |uri: &'static str| {
        app.post(uri)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .json(json!({"values": {"name": "x"}}))
    };
    let visit = |uri: &'static str| {
        app.post(uri)
            .header("X-Inertia", "true")
            .header("X-Requested-With", "XMLHttpRequest")
            .from("/elsewhere")
            .json(json!({"values": {"name": "x"}}))
    };

    let plain = json_client("/_xk/form/plain").await;
    plain.assert_ok();
    assert!(plain.header("location").is_none());
    assert_eq!(
        plain.json(),
        json!({"status": "updated", "redirect": "/things/1"})
    );
    support::assert_valid("form", Some("saveResponse"), &plain.json());
    let plain = visit("/_xk/form/plain").await;
    plain.assert_status(303);
    assert_eq!(plain.header("location"), Some("/things/1"));

    for uri in ["/_xk/form/full", "/_xk/form/bare"] {
        let full = json_client(uri).await;
        full.assert_ok();
        assert_eq!(
            full.json(),
            json!({"status": "created", "message": "Created.",
                   "model": {"key": 7, "label": "Thing 7", "updatedAt": "2026-01-31T12:00:00Z"}}),
            "{uri}"
        );
        support::assert_valid("form", Some("saveResponse"), &full.json());
    }
    // Without a `redirect`, the visit goes back to the form's page, never to the `Referer`.
    let full = visit("/_xk/form/full").await;
    full.assert_status(303);
    assert_eq!(full.header("location"), Some("/things/new"));
    let bare = visit("/_xk/form/bare").await;
    bare.assert_status(500);
    assert!(bare.header("location").is_none());

    // An off-site `redirect` is refused by the answer itself, behind `PageForm` or not.
    for uri in [
        "/_xk/form/off-site",
        "/_xk/form/bare-off-site",
        "/_xk/table/things/buttons/redirect-off-site",
    ] {
        let off_site = json_client(uri).await;
        off_site.assert_status(500);
        assert!(!off_site.text().contains("evil"), "{uri}");
        let off_site = visit(uri).await;
        off_site.assert_status(500);
        assert!(off_site.header("location").is_none(), "{uri}");
    }

    // D135: the answer that carries a created secret is exactly `no-store`; a plain save keeps
    // the default.
    let secret = json_client("/_xk/form/secret").await;
    secret.assert_ok();
    assert_eq!(secret.header("cache-control"), Some("no-store"));
    assert_eq!(secret.json()["secret"]["value"], "synthetic-key-0001");
    let full = json_client("/_xk/form/full").await;
    assert_ne!(full.header("cache-control"), Some("no-store"));
    let secret = visit("/_xk/form/secret").await;
    secret.assert_status(500);
    assert!(!secret.text().contains("synthetic-key-0001"));

    let done = json_client("/_xk/table/things/buttons/go").await;
    done.assert_ok();
    assert_eq!(
        done.json(),
        json!({"notify": [{"id": "t1", "type": "success", "message": "Done."}]})
    );
    support::assert_valid("command", Some("buttonResponse"), &done.json());
    let done = visit("/_xk/table/things/buttons/go").await;
    done.assert_status(303);
    assert_eq!(done.header("location"), Some("/things"));

    let off_site = json_client("/_xk/table/things/buttons/off-site").await;
    off_site.assert_ok();
    assert_eq!(off_site.json(), json!({}));
    let off_site = visit("/_xk/table/things/buttons/off-site").await;
    off_site.assert_status(500);
    assert!(off_site.header("location").is_none());
}

fn throttle_routes(route: &mut Router) {
    route.get("/login", async || {
        xitekit_laravel_rust::render(Page::form(auth::login()))
    });
    route
        .middleware(FormValues)
        .middleware(xitekit_laravel_rust::PageForm::new("/login"))
        .group(|route| {
            route.post(auth::LOGIN, submit_throttled);
        });
    route
        .middleware(FormValues)
        .middleware(
            xitekit_laravel_rust::PageForm::new("/login")
                .on_throttle("password", |seconds| format!("Wait {seconds}s.")),
        )
        .group(|route| {
            route.post("/_xk/auth/login-custom", submit_throttled);
        });
    // Without `PageForm`: the framework's own 429.
    route.middleware(FormValues).group(|route| {
        route.post("/_xk/form/throttled", submit_throttled);
    });
}

/// R2b (d), gap 5: a throttled page-form submit is a failed submit. An Inertia visit gets 303
/// to the form page and the message in the next visit's `props.errors` (no `Retry-After` on
/// the redirect); a JSON client gets 429 with `Retry-After` and an `errorBody`. No password
/// anywhere.
#[laravel::test]
async fn throttled_page_form_submits_answer_per_client() {
    let app = inertia_app(throttle_routes);
    let body = |email: &str| json!({"values": {"email": email, "password": SUBMITTED}});
    let visit = |uri: &'static str, body: Value| {
        app.post(uri)
            .header("X-Inertia", "true")
            .header("X-Requested-With", "XMLHttpRequest")
            .from("/elsewhere")
            .json(body)
    };

    // Within the limit: the handler's redirect, as before.
    visit(auth::LOGIN, body("a@example.test"))
        .await
        .assert_status(303);
    let throttled = visit(auth::LOGIN, body("a@example.test")).await;
    throttled.assert_status(303);
    assert_eq!(throttled.header("location"), Some("/login"));
    assert!(throttled.header("retry-after").is_none());
    assert!(!throttled.text().contains(SUBMITTED));
    let shown = app
        .get("/login")
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", ASSET_VERSION)
        .with_cookies_from(&throttled)
        .await;
    shown.assert_ok();
    let page = shown.json();
    support::assert_valid("page", None, &page);
    let message = page["props"]["errors"]["email"].as_str().unwrap();
    assert!(
        message.starts_with("Too many attempts. Please try again in "),
        "{message}"
    );
    assert!(!shown.text().contains(SUBMITTED));

    // The field and text can be chosen.
    visit("/_xk/auth/login-custom", body("b@example.test"))
        .await
        .assert_status(303);
    let custom = visit("/_xk/auth/login-custom", body("b@example.test")).await;
    custom.assert_status(303);
    let page = app
        .get("/login")
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", ASSET_VERSION)
        .with_cookies_from(&custom)
        .await
        .json();
    let errors = page["props"]["errors"].as_object().unwrap();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors["password"].as_str().unwrap().starts_with("Wait "));

    // A JSON client: 429, `Retry-After` in whole seconds, the spec's error body.
    let json_client = |email: &str| {
        app.post(auth::LOGIN)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .json(body(email))
    };
    json_client("c@example.test").await.assert_ok();
    let limited = json_client("c@example.test").await;
    limited.assert_status(429);
    let retry: u64 = limited.header("retry-after").unwrap().parse().unwrap();
    assert!((1..=60).contains(&retry), "{retry}");
    assert!(limited.header("x-ratelimit-limit").is_some());
    assert!(limited.header("location").is_none());
    limited.assert_exact_json(json!({"message": "Too Many Attempts."}));
    support::assert_valid("common", Some("errorBody"), &limited.json());
    assert!(!limited.text().contains(SUBMITTED));

    // Without `PageForm` the framework answers 429 itself, also to an Inertia visit (the gap).
    visit("/_xk/form/throttled", body("d@example.test"))
        .await
        .assert_status(302);
    let framework = visit("/_xk/form/throttled", body("d@example.test")).await;
    framework.assert_status(429);
}

/// R2b review N2: `Retry-After` (and the Inertia message) count whole seconds rounded up, as the
/// framework's `X-RateLimit-Reset` does. With the clock stopped half a second into the window,
/// 59.5 seconds are left: 60, never 59.
#[laravel::test]
async fn throttled_retry_after_rounds_up() {
    let app = inertia_app(throttle_routes);
    let started = 1_900_000_000;
    app.travel_to(laravel::time::Timestamp::from_second(started).unwrap());
    let body = json!({"values": {"email": "round@example.test", "password": SUBMITTED}});
    let json_client = || {
        app.post(auth::LOGIN)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .json(body.clone())
    };
    json_client().await.assert_ok();
    app.travel(std::time::Duration::from_millis(500));
    let limited = json_client().await;
    limited.assert_status(429);
    assert_eq!(limited.header("retry-after"), Some("60"));
    let reset: i64 = limited
        .header("x-ratelimit-reset")
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(reset - started, 60, "the framework's own reset agrees");

    let visit = app
        .post(auth::LOGIN)
        .header("X-Inertia", "true")
        .header("X-Requested-With", "XMLHttpRequest")
        .json(body.clone())
        .await;
    visit.assert_status(303);
    let page = app
        .get("/login")
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", ASSET_VERSION)
        .with_cookies_from(&visit)
        .await
        .json();
    assert_eq!(
        page["props"]["errors"]["email"],
        xitekit_laravel_rust::throttle_message(60)
    );
}

#[test]
#[should_panic(expected = "is not a field path")]
fn on_throttle_rejects_a_non_field_key() {
    let _ = xitekit_laravel_rust::PageForm::new("/login").on_throttle("../x", |_| String::new());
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

/// Where a successful submit goes, by the `to` input; `/_xk/auth/login` is the endpoint itself.
async fn submit_and_redirect(Valid(input): Valid<Target>) -> laravel::http::Redirect {
    let redirect = laravel::http::Redirect::to(input.to.as_str());
    match input.status {
        0 => redirect,
        status => redirect.status(status),
    }
}

#[laravel::input]
#[validate(anyone)]
struct Target {
    to: String,
    status: u16,
}

/// Inertia's own `409` for a redirect it cannot follow in place, to the `to` input: in
/// `X-Inertia-Location` (`inertia::location`) for status 1, in `X-Inertia-Redirect` (a
/// redirect with a fragment) otherwise.
async fn submit_and_conflict(Valid(input): Valid<Target>) -> laravel::http::Response {
    use laravel::http::IntoResponse;
    let (status, header) = match input.status {
        1 => (laravel::http::StatusCode::CONFLICT, "x-inertia-location"),
        2 => (laravel::http::StatusCode::CONFLICT, "x-inertia-redirect"),
        _ => (laravel::http::StatusCode::CREATED, "location"),
    };
    (status, [(header, input.to)]).into_response()
}

/// Two messages for one key, as a validator may report them.
async fn submit_two_messages(Valid(_input): Valid<Target>) -> laravel::Result<Json<Value>> {
    Err(xitekit_laravel_rust::invalid(
        &ValidationError::new()
            .error("password", "The password is too short.")
            .error("password", "The password needs a digit."),
    ))
}

fn preset_routes(route: &mut Router) {
    route.get("/login", async || {
        xitekit_laravel_rust::render(Page::form(auth::login()))
    });
    route
        .middleware(FormValues)
        .middleware(xitekit_laravel_rust::PageForm::new("/login"))
        .group(|route| {
            route.post(auth::LOGIN, submit_and_redirect);
            route.post("/_xk/auth/two", submit_two_messages);
            route.post("/_xk/auth/conflict", submit_and_conflict);
            route.post("/_xk/auth/empty", async || laravel::http::StatusCode::OK);
            route.post("/_xk/auth/empty-headers", async || {
                (
                    laravel::http::StatusCode::OK,
                    [("retry-after", "30"), ("set-cookie", "kept=1; Path=/")],
                )
            });
            route.post("/_xk/auth/render", async || {
                xitekit_laravel_rust::render(Page::form(auth::login()))
            });
            // A form page that posts to its own path.
            route.post("/login", submit_and_redirect);
        });
}

/// D22: the target of Inertia's `409` redirects (`X-Inertia-Location`, `X-Inertia-Redirect`)
/// is checked like a `Location`: off-site and self targets become a `500`.
#[laravel::test]
async fn inertia_conflict_redirects_are_checked_like_a_location() {
    let app = inertia_app(preset_routes);
    for header in [1, 2] {
        let name = if header == 1 {
            "x-inertia-location"
        } else {
            "x-inertia-redirect"
        };
        for to in ["/dashboard#tab", "http://localhost/dashboard"] {
            let served = app
                .post("/_xk/auth/conflict")
                .header("X-Inertia", "true")
                .json(json!({"values": {"to": to, "status": header}}))
                .await;
            served.assert_status(409);
            assert_eq!(served.header(name), Some(to));
        }
        for to in [
            "https://evil.example/x",
            "//evil.example/x#a",
            "/\\evil.example",
            "http://localhost.evil.example/x",
            "/_xk/auth/conflict#x",
        ] {
            let refused = app
                .post("/_xk/auth/conflict")
                .header("X-Inertia", "true")
                .json(json!({"values": {"to": to, "status": header}}))
                .await;
            refused.assert_status(500);
            assert!(refused.header(name).is_none(), "{to}");
            assert!(!refused.text().contains("evil"), "{to}");
        }
    }
    // A `201` with `Location` is a redirect to Inertia (one with a fragment becomes a `409`
    // outside this middleware): its target is checked as well.
    let created = |to: &'static str| {
        app.post("/_xk/auth/conflict")
            .header("X-Inertia", "true")
            .json(json!({"values": {"to": to, "status": 3}}))
    };
    let served = created("/things/1#top").await;
    assert_ne!(served.status(), 500);
    for to in ["https://evil.example/x#a", "//evil.example/#a"] {
        let refused = created(to).await;
        refused.assert_status(500);
        assert!(refused.header("x-inertia-redirect").is_none(), "{to}");
        assert!(refused.header("location").is_none(), "{to}");
    }
    // Real redirects with a fragment go through Inertia's own `409` after the check.
    let submit = |to: &'static str| {
        app.post(auth::LOGIN)
            .header("X-Inertia", "true")
            .json(json!({"values": {"to": to, "status": 0}}))
    };
    let fragment = submit("/dashboard#tab").await;
    assert!(
        matches!(fragment.status().as_u16(), 303 | 409),
        "{}",
        fragment.status()
    );
    let off_site = submit("https://evil.example/#x").await;
    off_site.assert_status(500);
    assert!(off_site.header("x-inertia-redirect").is_none());
}

/// An empty `200` to an Inertia submit goes back to the form's page, never to the `Referer`
/// (the Inertia layer's `302` back); a JSON client gets the `200` as it is.
#[laravel::test]
async fn an_empty_answer_goes_back_to_the_page_not_the_referer() {
    let app = inertia_app(preset_routes);
    let visit = app
        .post("/_xk/auth/empty")
        .header("X-Inertia", "true")
        .header("Referer", "https://evil.example/x")
        .json(json!({"values": {}}))
        .await;
    visit.assert_status(303);
    assert_eq!(visit.header("location"), Some("/login"));
    let json_client = app
        .post("/_xk/auth/empty")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .header("Referer", "https://evil.example/x")
        .json(json!({"values": {}}))
        .await;
    json_client.assert_status(200);
    assert!(json_client.header("location").is_none());

    // The cookies stay; `Retry-After` would delay following the redirect.
    let headers = app
        .post("/_xk/auth/empty-headers")
        .header("X-Inertia", "true")
        .json(json!({"values": {}}))
        .await;
    headers.assert_status(303);
    assert_eq!(headers.header("location"), Some("/login"));
    assert!(headers.header("retry-after").is_none());
    assert!(headers.text().is_empty());
    assert!(
        headers.header("set-cookie").is_some(),
        "the session cookie is kept"
    );

    // An `X-Inertia` value that is not visible ASCII still marks an Inertia visit, as the
    // Inertia layer reads it.
    let odd = app
        .post("/_xk/auth/empty")
        .header("X-Inertia", "tr\tue")
        .header("Referer", "https://evil.example/x")
        .json(json!({"values": {}}))
        .await;
    odd.assert_status(303);
    assert_eq!(odd.header("location"), Some("/login"));

    // A page render behind `PageForm` is an empty `200` until the Inertia layer renders it:
    // it is left alone.
    let page = app
        .post("/_xk/auth/render")
        .header("X-Inertia", "true")
        .json(json!({"values": {}}))
        .await;
    page.assert_status(200);
    assert_eq!(page.json()["component"], json!("Xitekit"));
}

/// D22: an Inertia submit of a preset endpoint is answered 303 (never 302), a JSON client gets
/// `{redirect}` (never a redirect) with the session cookie, and no target is off-site or the
/// endpoint itself.
#[laravel::test]
async fn preset_endpoints_answer_inertia_with_303_and_json_clients_with_a_body() {
    let app = inertia_app(preset_routes);
    let submit = |to: &str, status: u16, inertia: bool| {
        let request = app
            .post(auth::LOGIN)
            .json(json!({"values": {"to": to, "status": status}}));
        if inertia {
            request.header("X-Inertia", "true")
        } else {
            request
                .header("Accept", "application/json")
                .header("X-Xitekit", "1")
        }
    };
    for status in [0, 301, 302, 303, 307, 308] {
        let visit = submit("/dashboard?tab=1", status, true).await;
        visit.assert_status(303);
        assert_eq!(visit.header("location"), Some("/dashboard?tab=1"));

        let json_client = submit("/dashboard?tab=1", status, false).await;
        json_client.assert_ok();
        let body = json_client.json();
        assert_eq!(body, json!({"redirect": "/dashboard?tab=1"}));
        support::assert_valid("auth", Some("response"), &body);
        assert!(json_client.header("location").is_none());
        assert!(
            json_client.header("set-cookie").is_some(),
            "the session cookie is kept"
        );
    }
    // An absolute URL of this origin becomes its local part.
    let absolute = submit("http://localhost/dashboard", 0, false).await;
    absolute.assert_ok();
    assert_eq!(absolute.json(), json!({"redirect": "/dashboard"}));
    // Off-site targets and the endpoint itself are refused, for both clients.
    for to in [
        "https://evil.example/x",
        "//evil.example/x",
        "/\\evil.example",
        "http://localhost.evil.example/x",
        auth::LOGIN,
        "/_xk/auth/login?x=1",
    ] {
        for inertia in [true, false] {
            let refused = submit(to, 0, inertia).await;
            refused.assert_status(500);
            assert!(refused.header("location").is_none(), "{to}");
            assert!(!refused.text().contains("evil"), "{to}");
        }
    }
    // A failed submit is unchanged: 303 back to the page for Inertia, 422 for JSON clients.
    let failed = app
        .post(auth::LOGIN)
        .header("X-Inertia", "true")
        .json(json!({"values": {}}))
        .await;
    failed.assert_status(303);
    assert_eq!(failed.header("location"), Some("/login"));
    let failed = app
        .post(auth::LOGIN)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .json(json!({"values": {}}))
        .await;
    failed.assert_status(422);
    support::assert_valid("validation-error", None, &failed.json());

    // A form page that posts to its own path goes back to it, but nowhere else on it.
    let own = app
        .post("/login")
        .header("X-Inertia", "true")
        .json(json!({"values": {}}))
        .await;
    own.assert_status(303);
    assert_eq!(own.header("location"), Some("/login"));
    let own = app
        .post("/login")
        .header("X-Inertia", "true")
        .json(json!({"values": {"to": "/login?x=1", "status": 0}}))
        .await;
    own.assert_status(500);
}

/// D23: `props.errors` has one string per key, several messages joined with a space; the 422
/// body keeps the list.
#[laravel::test]
async fn page_errors_join_the_messages_of_a_key() {
    let app = inertia_app(preset_routes);
    let body = json!({"values": {"to": "/x", "status": 0}});
    let failed = app
        .post("/_xk/auth/two")
        .header("X-Inertia", "true")
        .json(&body)
        .await;
    failed.assert_status(303);
    let shown = app
        .get("/login")
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", ASSET_VERSION)
        .with_cookies_from(&failed)
        .await;
    let page = shown.json();
    assert_eq!(
        page["props"]["errors"],
        json!({"password": "The password is too short. The password needs a digit."})
    );
    support::assert_valid("page", None, &page);

    let json_client = app
        .post("/_xk/auth/two")
        .header("Accept", "application/json")
        .json(&body)
        .await;
    json_client.assert_status(422);
    assert_eq!(
        json_client.json()["errors"]["password"],
        json!(["The password is too short.", "The password needs a digit."])
    );
}

/// D24: Inertia visits under `/_xk/` pass the header guard; other requests need `X-Xitekit: 1`.
#[laravel::test]
async fn inertia_visits_pass_the_header_guard() {
    let app = test_app(
        |middleware| {
            middleware.append(xitekit_laravel_rust::RequireXitekitHeader::under(
                "/api/_xk/",
            ));
        },
        widget_routes_under_api_xk,
    );
    app.post("/api/_xk/auth/login")
        .header("X-Inertia", "true")
        .await
        .assert_ok();
    for headers in [&[][..], &[("X-Xitekit", "0")], &[("X-Xitekit", "true")]] {
        let mut request = app
            .post("/api/_xk/auth/login")
            .header("Accept", "application/json");
        for (name, value) in headers {
            request = request.header(name, *value);
        }
        request.await.assert_status(400);
    }
    app.post("/api/_xk/auth/login")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .await
        .assert_ok();
}

fn widget_routes_under_api_xk(route: &mut Router) {
    route.post("/_xk/auth/login", async || Json(json!({"ok": true})));
    route.get("/_xk/refused", async || -> laravel::Result<Json<Value>> {
        Err(laravel::abort_with(403, "Forbidden"))
    });
}

/// D50, D105: a call with `X-Xitekit: 1` is a plain-JSON client whatever its `Accept`, so a
/// refusal raised in the handler is `{message}`, never an HTML error page.
#[laravel::test]
async fn a_refused_call_answers_json_whatever_its_accept() {
    let app = test_app(
        |middleware| {
            middleware.append(xitekit_laravel_rust::RequireXitekitHeader::under(
                "/api/_xk/",
            ));
        },
        widget_routes_under_api_xk,
    );
    for accept in [
        None,
        Some("text/html"),
        Some("*/*"),
        Some("text/html, application/json;q=0.9"),
        Some("application/json"),
    ] {
        let mut request = app.get("/api/_xk/refused").header("X-Xitekit", "1");
        if let Some(accept) = accept {
            request = request.header("Accept", accept);
        }
        let response = request.await;
        response.assert_status(403);
        assert_eq!(
            serde_json::from_str::<Value>(&response.text()).ok(),
            Some(json!({"message": "Forbidden"})),
            "{accept:?}"
        );
    }
}

/// A partial reload (`only: ["data"]`) answers `data` and `errors` only, and the rows still
/// leave out hidden columns.
#[laravel::test]
async fn partial_reloads_carry_only_data_and_errors() {
    let app = inertia_app(|route| {
        route.get("/items", async || {
            let none: &[&str] = &[];
            let table = Table::new("items")
                .column(Column::text("name").title("Name"))
                .column(Column::text("cost").can("items.cost"))
                .authorize(none);
            let data = TableData::new(
                vec![
                    xitekit_core::Row::new(1)
                        .cell("name", xitekit_core::Cell::new("Alpha"))
                        .cell("cost", xitekit_core::Cell::new("SECRET")),
                ],
                TableMeta::paginate(1, 25, 1),
            );
            xitekit_laravel_rust::render(Page::table(table, data))
        });
    });
    let full = app
        .get("/items")
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", ASSET_VERSION)
        .await;
    let full = full.json();
    support::assert_valid("page", None, &full);
    let version = full["version"].as_str().unwrap_or_default().to_owned();

    let partial = app
        .get("/items")
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", version.as_str())
        .header("X-Inertia-Partial-Component", "Xitekit")
        .header("X-Inertia-Partial-Data", "data")
        .await;
    partial.assert_ok();
    let page = partial.json();
    let keys: std::collections::BTreeSet<&str> = page["props"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["data", "errors"].into());
    // D33: `errors` is sent, `{}` without errors.
    assert_eq!(page["props"]["errors"], json!({}));
    assert!(!page.to_string().contains("SECRET"));
    support::assert_valid("page", None, &page);
    let props: xitekit_core::PartialProps = serde_json::from_value(page["props"].clone()).unwrap();
    assert_eq!(props.data().unwrap().rows.len(), 1);
}

/// A cell text that would end a `<script>` element if the page data were not escaped.
const SCRIPT_BREAKER: &str = "</script><b>&\u{2028}";

fn head_routes(route: &mut Router) {
    route.get("/login", async || {
        xitekit_laravel_rust::render(Page::form(auth::login()))
    });
    route.get("/items", async || {
        let table = Table::new("items").column(Column::text("name").title("Name"));
        let data = TableData::new(
            vec![xitekit_core::Row::new(1).cell("name", xitekit_core::Cell::new(SCRIPT_BREAKER))],
            TableMeta::paginate(1, 25, 1),
        );
        xitekit_laravel_rust::render(Page::table(table, data))
    });
    route.get("/other", async || {
        inertia::render("Other", json!({"title": "Not a xitekit page"}))
    });
}

/// The page object in the `<script data-page>` element of a first visit's HTML document.
fn page_data(html: &str) -> Value {
    let (_, rest) = html
        .split_once("<script data-page=\"app\" type=\"application/json\">")
        .expect("page data");
    let (json, _) = rest.split_once("</script>").expect("end of the page data");
    serde_json::from_str(json).expect("page data JSON")
}

/// Round 3 S2: with `DropHeadProp` in front of the Inertia middleware, xitekit pages follow
/// `page.schema.json` as sent, with no prop removed by the test: Inertia visits, the page
/// data of first visits (HTML) and partial reloads that ask for `head`. Pages of other
/// components keep laravel-rust's `head`.
#[laravel::test]
async fn xitekit_pages_leave_out_the_framework_head() {
    let app = inertia_app(head_routes);
    for uri in ["/login", "/items"] {
        let visit = app
            .get(uri)
            .header("X-Inertia", "true")
            .header("X-Inertia-Version", ASSET_VERSION)
            .await;
        visit.assert_ok();
        let page = visit.json();
        assert!(page["props"].get("head").is_none(), "{uri}: {page}");
        if let Some(shared) = page.get("sharedProps") {
            assert!(
                !shared.as_array().unwrap().contains(&json!("head")),
                "{uri}"
            );
        }
        support::assert_valid("page", None, &page);

        let first = app.get(uri).header("Accept", "text/html").await;
        first.assert_ok();
        let html = first.text();
        if let Some(length) = first.header("content-length") {
            assert_eq!(length, html.len().to_string(), "{uri}");
        }
        let data = page_data(&html);
        assert!(data["props"].get("head").is_none(), "{uri}");
        support::assert_valid("page", None, &data);
        assert_eq!(data["props"], page["props"], "{uri}");

        let partial = app
            .get(uri)
            .header("X-Inertia", "true")
            .header(
                "X-Inertia-Version",
                page["version"].as_str().unwrap_or_default(),
            )
            .header("X-Inertia-Partial-Component", "Xitekit")
            .header("X-Inertia-Partial-Data", "head,errors")
            .await;
        partial.assert_ok();
        let partial = partial.json();
        assert!(partial["props"].get("head").is_none(), "{uri}: {partial}");
        support::assert_valid("page", None, &partial);
    }

    // The page data is escaped as Inertia escapes it: a cell cannot end the `<script>`.
    let html = app.get("/items").header("Accept", "text/html").await.text();
    assert_eq!(html.matches("</script>").count(), 1, "{html}");
    assert!(!html.contains('\u{2028}'));
    assert_eq!(
        page_data(&html)["props"]["data"]["rows"][0]["cells"]["name"]["v"],
        SCRIPT_BREAKER
    );

    // Other components keep the framework's head, in JSON and in the document.
    let other = app
        .get("/other")
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", ASSET_VERSION)
        .await
        .json();
    assert!(other["props"]["head"].is_array(), "{other}");
    let html = app.get("/other").header("Accept", "text/html").await.text();
    assert!(page_data(&html)["props"]["head"].is_array());
}

/// The negative of `xitekit_pages_leave_out_the_framework_head`: without `DropHeadProp`,
/// laravel-rust's `head` reaches xitekit pages and `page.schema.json` rejects them.
#[laravel::test]
async fn without_drop_head_prop_the_framework_head_breaks_the_page_schema() {
    let app = inertia_app_with(false, head_routes);
    let page = app
        .get("/login")
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", ASSET_VERSION)
        .await
        .json();
    assert!(page["props"]["head"].is_array(), "{page}");
    assert!(!support::errors("page", None, &page).is_empty());
    assert!(
        page["sharedProps"]
            .as_array()
            .unwrap()
            .contains(&json!("head"))
    );
    let partial = app
        .get("/login")
        .header("X-Inertia", "true")
        .header(
            "X-Inertia-Version",
            page["version"].as_str().unwrap_or_default(),
        )
        .header("X-Inertia-Partial-Component", "Xitekit")
        .header("X-Inertia-Partial-Data", "head,errors")
        .await
        .json();
    assert!(partial["props"]["head"].is_array(), "{partial}");
    let html = app.get("/login").header("Accept", "text/html").await.text();
    let data = page_data(&html);
    assert!(data["props"]["head"].is_array());
    assert!(!support::errors("page", None, &data).is_empty());
}

/// The table of the options tests: one async filter the actor is sent (`brands`), one gated on
/// its own (`secret_brands`), one of a hidden column (`owners`) and one of a masked column
/// (`phones`, a table that also fails to serialize), as the actor without abilities sees it.
fn options_table() -> Table {
    Table::new("items")
        .column(Column::text("name"))
        .column(Column::text("owner").can("items.owner"))
        .column(Column::text("phone").masked(xitekit_core::Mask::phone(4)))
        .filter(xitekit_core::Filter::async_select("brand", "brands"))
        .filter(xitekit_core::Filter::async_select("secret", "secret_brands").can("brands.secret"))
        .filter(xitekit_core::Filter::async_select("owner", "owners"))
        .filter(xitekit_core::Filter::async_select("phone", "phones"))
        .authorize(&["nothing"][..])
}

fn options_routes(route: &mut Router) {
    route.get(
        "/items/options/{name}",
        async |laravel::routing::Params(name): laravel::routing::Params<String>,
               request: Request|
               -> laravel::Result<Json<Value>> {
            let table = options_table();
            let (filter, query) = xitekit_laravel_rust::filter_options(&request, &table, &name)?;
            Ok(Json(json!({
                "filter": filter.name,
                "search": query.search,
                "limit": query.limit(),
                "cursor": query.cursor,
            })))
        },
    );
    route.get(
        "/unresolved/options/{name}",
        async |laravel::routing::Params(name): laravel::routing::Params<String>,
               request: Request|
               -> laravel::Result<Json<Value>> {
            // `.can(..)` never resolved: the filter counts as hidden.
            let table = Table::new("items")
                .column(Column::text("name"))
                .filter(xitekit_core::Filter::async_select("brand", "brands").can("brands"));
            let (filter, _) = xitekit_laravel_rust::filter_options(&request, &table, &name)?;
            Ok(Json(json!({"filter": filter.name})))
        },
    );
}

/// Review S2: `filter_options` checks the header (D24) and the name (hidden = absent) itself,
/// so a route outside `RequireXitekitHeader` is just as safe.
#[laravel::test]
async fn filter_options_checks_the_header_and_the_name_itself() {
    let app = test_app(|_| {}, options_routes);
    let get = |url: String| app.get(&url).header("Accept", "application/json");
    // D24: without `X-Xitekit: 1`, 400, before the name is looked at.
    for name in ["brands", "nope", "owners"] {
        get(format!("/api/items/options/{name}"))
            .await
            .assert_status(400)
            .assert_exact_json(json!({"message": "Bad Request"}));
        for header in ["0", "true", "", "11"] {
            get(format!("/api/items/options/{name}"))
                .header("X-Xitekit", header)
                .await
                .assert_status(400);
        }
    }
    // Unknown, gated, of a hidden column, of a masked column, a filter name instead of its
    // options name, or unresolved: 404, all alike.
    for url in [
        "/api/items/options/nope",
        "/api/items/options/secret_brands",
        "/api/items/options/owners",
        "/api/items/options/phones",
        "/api/items/options/brand",
        "/api/items/options/BRANDS",
        "/api/unresolved/options/brands",
    ] {
        get(url.to_owned())
            .header("X-Xitekit", "1")
            .await
            .assert_status(404)
            .assert_exact_json(json!({"message": "Not Found"}));
    }
    // The sent filter: 200 with the bounded request.
    get("/api/items/options/brands?search=%20ac%20&limit=1000&cursor=abc&q=x".to_owned())
        .header("X-Xitekit", "1")
        .await
        .assert_ok()
        .assert_exact_json(
            json!({"filter": "brand", "search": "ac", "limit": 100, "cursor": "abc"}),
        );
    get("/api/items/options/brands?limit=5".to_owned())
        .header("X-Xitekit", "1")
        .await
        .assert_ok()
        .assert_exact_json(json!({"filter": "brand", "search": null, "limit": 5, "cursor": null}));
}

async fn tag_crumbs(request: Request) -> laravel::Result<Json<Value>> {
    let mut breadcrumbs = xitekit_core::Breadcrumbs::new();
    breadcrumbs
        .define("tags", |trail, _: &()| {
            trail.push("Tags", "/tags");
        })
        // Named after the route's URI pattern (group prefix included), for
        // `current_breadcrumbs`.
        .define(
            "/api/tags/{tag}",
            |trail, params: &xitekit_core::RouteParams| {
                trail.parent("tags", &());
                let title = format!("#{}", params.get("tag").unwrap_or_default());
                match params.segment("tag") {
                    Some(segment) => trail.push(title, format!("/tags/{segment}")),
                    None => trail.push_title(title),
                };
            },
        );
    let current = xitekit_laravel_rust::current_breadcrumbs(&breadcrumbs, &request)?;
    let generated = breadcrumbs.generate(
        "/api/tags/{tag}",
        &xitekit_laravel_rust::route_params(&request),
    )?;
    Ok(Json(json!({"current": current, "generated": generated})))
}

/// XIT-155: route-bound breadcrumbs read the matched route's parameters by name; values go
/// into links percent-encoded, so a decoded `/` or a non-ASCII tag keeps one segment.
#[laravel::test]
async fn breadcrumbs_read_route_parameters() {
    let app = test_app(
        |_| {},
        |route| {
            route.get("/tags/{tag}", tag_crumbs);
            route.get("/other", tag_crumbs);
        },
    );
    app.get("/api/tags/rust")
        .await
        .assert_ok()
        .assert_exact_json(json!({
            "current": [{"title": "Tags", "href": "/tags"}, {"title": "#rust"}],
            "generated": [{"title": "Tags", "href": "/tags"}, {"title": "#rust", "href": "/tags/rust"}]
        }));
    let page = app
        .get("/api/tags/%D0%B7%D0%B0%D0%BF%D1%87%D0%B0%D1%81%D1%82%D0%B8")
        .await;
    page.assert_ok();
    assert_eq!(
        page.json()["generated"][1],
        json!({"title": "#запчасти", "href": "/tags/%D0%B7%D0%B0%D0%BF%D1%87%D0%B0%D1%81%D1%82%D0%B8"})
    );
    // A decoded `/` never becomes a link segment: the crumb has no link.
    let slash = app.get("/api/tags/a%2Fb").await;
    slash.assert_ok();
    assert_eq!(slash.json()["generated"][1], json!({"title": "#a/b"}));
    // No definition for this route: empty, as in PHP.
    let other = app.get("/api/other").await;
    other.assert_ok();
    assert_eq!(other.json()["current"], json!([]));
}

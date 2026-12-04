//! The adapter against laravel-rust 0.2 itself: requests go through the framework's middleware,
//! routing and error handling with its testing helpers, without a server.

use laravel::Application;
use laravel::http::Json;
use laravel::routing::Router;
use laravel::testing::MakesHttpRequests;
use laravel::validation::Valid;
use serde_json::{Value, json};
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

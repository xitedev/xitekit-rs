//! The demo against laravel-rust's testing helpers: server-side access checks on every
//! protected endpoint (not only hidden UI), page-form errors (D20) and the lazy widget header.

use laravel::Application;
use laravel::auth::UserProvider;
use laravel::testing::MakesHttpRequests;
use serde_json::{Value, json};

use crate::users::{DemoUsers, User};

/// The row command of the items table.
const ARCHIVE: &str = "/_xk/table/admin.items/buttons/archive";

/// A synthetic password that must never come back.
const SUBMITTED: &str = "Synthetic-Pass-9035";

fn demo() -> Application {
    crate::app()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .create()
}

/// A demo user (hashing its password needs the application's context).
async fn user(app: &Application, id: i64) -> User {
    app.scope(async || DemoUsers::default().find(&id).await.unwrap().unwrap())
        .await
}

fn inertia_headers(request: laravel::testing::TestRequest) -> laravel::testing::TestRequest {
    request
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", env!("CARGO_PKG_VERSION"))
        .header("X-Requested-With", "XMLHttpRequest")
        .header("Accept", "text/html, application/xhtml+xml")
}

/// Checklist 4: the viewer lacks `admin.items.manage`, and every protected endpoint says 403
/// to them, whatever the UI shows; the admin gets through.
#[laravel::test]
async fn protected_endpoints_check_the_policy_on_every_call() {
    let app = demo();
    let admin = user(&app, 1).await;
    let viewer = user(&app, 2).await;

    app.get("/admin/items")
        .acting_as(&viewer)
        .header("Accept", "application/json")
        .await
        .assert_status(403)
        .assert_exact_json(json!({"message": "This action is unauthorized."}));
    app.get(crate::pages::TOP_ITEMS_URL)
        .acting_as(&viewer)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .await
        .assert_status(403);
    app.post(ARCHIVE)
        .acting_as(&viewer)
        .header("Accept", "application/json")
        .json(json!({"rowKey": 1}))
        .await
        .assert_status(403);

    app.get("/admin/items")
        .acting_as(&admin)
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", env!("CARGO_PKG_VERSION"))
        .await
        .assert_ok();
    let widget = app
        .get(crate::pages::TOP_ITEMS_URL)
        .acting_as(&admin)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .await;
    widget.assert_ok();
    assert_eq!(widget.json()["table"]["id"], "dashboard.top-items");

    // Guests are sent to the login page or get 401, never the data.
    let guest = app
        .get("/admin/items")
        .header("Accept", "application/json")
        .await;
    assert_eq!(guest.status().as_u16(), 401);
}

/// The dashboard leaves out what the viewer may not see: the admin widgets and the Items link.
#[laravel::test]
async fn the_dashboard_is_filtered_per_user() {
    let app = demo();
    let page = |user: User| {
        let app = &app;
        async move {
            let response = app
                .get("/dashboard")
                .acting_as(&user)
                .header("X-Inertia", "true")
                .header("X-Inertia-Version", env!("CARGO_PKG_VERSION"))
                .await;
            response.assert_ok();
            response.json()
        }
    };
    let viewer = page(user(&app, 2).await).await;
    let admin = page(user(&app, 1).await).await;
    let ids = |page: &Value| -> Vec<String> {
        page["props"]["schema"]["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|widget| widget["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert!(ids(&admin).len() > ids(&viewer).len());
    let items = |page: &Value| page["props"]["schema"]["widgets"][0].clone();
    assert_eq!(items(&admin)["href"], "/admin/items");
    assert!(items(&viewer).get("href").is_none());
    let viewer_text = viewer.to_string();
    assert!(!viewer_text.contains(crate::pages::TOP_ITEMS_URL));
    assert!(!viewer_text.contains("\"admin\""), "admin menu group");
}

/// Lazy widget URLs answer 400 without `X-Xitekit: 1`, for guests and users alike, before
/// routing and any access check: a widget URL that does not exist gets the same answer as one
/// that does (round 2 S1), so the answer reveals nothing.
#[laravel::test]
async fn lazy_widgets_need_the_xitekit_header() {
    let app = demo();
    let admin = user(&app, 1).await;
    let viewer = user(&app, 2).await;
    for url in [
        crate::pages::TOP_ITEMS_URL,
        "/_xk/dashboard/dashboard/widgets/nope",
        "/_xk/dashboard/other/widgets/top-items",
        "/_xk/dashboard/",
    ] {
        for request in [
            app.get(url),
            app.get(url).acting_as(&viewer),
            app.get(url).acting_as(&admin),
            app.get(url).acting_as(&admin).header("X-Xitekit", "0"),
            app.post(url).acting_as(&admin),
        ] {
            request
                .header("Accept", "application/json")
                .await
                .assert_status(400)
                .assert_exact_json(json!({"message": "Bad Request"}));
        }
    }
    // With the header, routing and the access checks run as usual.
    app.get("/_xk/dashboard/dashboard/widgets/nope")
        .acting_as(&admin)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .await
        .assert_status(404);
    // Other URLs are not guarded.
    app.get("/dashboard")
        .acting_as(&admin)
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", env!("CARGO_PKG_VERSION"))
        .await
        .assert_ok();
}

/// D20 on every demo page form: 303 to the page that shows it, errors in the next visit, no
/// password anywhere; a JSON client gets 422.
#[laravel::test]
async fn page_forms_answer_303_and_never_echo_passwords() {
    let app = demo();
    let viewer = user(&app, 2).await;

    let cases: [(&str, Value, &str, Option<&User>); 4] = [
        (
            xitekit_core::auth::LOGIN,
            json!({"values": {"email": "viewer@example.test", "password": SUBMITTED}}),
            "/login",
            None,
        ),
        (
            xitekit_core::auth::RESET,
            json!({"values": {"token": "tok-123", "email": "viewer@example.test",
                              "password": SUBMITTED, "password_confirmation": SUBMITTED}}),
            "/reset-password/tok-123",
            None,
        ),
        (
            xitekit_core::auth::PROFILE_PASSWORD,
            json!({"values": {"current_password": SUBMITTED, "password": SUBMITTED,
                              "password_confirmation": "x"}}),
            "/profile/password",
            Some(&viewer),
        ),
        (
            xitekit_core::auth::FORGOT,
            json!({"values": {"email": "not-an-email"}}),
            "/forgot-password",
            None,
        ),
    ];
    for (endpoint, body, page, acting) in cases {
        let mut request = inertia_headers(app.post(endpoint).json(&body).from("/elsewhere"));
        if let Some(user) = acting {
            request = request.acting_as(user);
        }
        let failed = request.await;
        failed.assert_status(303);
        assert_eq!(failed.header("location"), Some(page), "{endpoint}");

        let mut next = inertia_headers(app.get(page)).with_cookies_from(&failed);
        if let Some(user) = acting {
            next = next.acting_as(user);
        }
        let shown = next.await;
        shown.assert_ok();
        let text = shown.text();
        assert!(
            !text.contains(SUBMITTED),
            "{endpoint} echoed a password: {text}"
        );
        let page_json: Value = serde_json::from_str(&text).unwrap();
        assert!(
            !page_json["props"]["errors"].as_object().unwrap().is_empty(),
            "{endpoint}: no errors on {page}"
        );
        assert!(xitekit_core::check_local_href(page_json["url"].as_str().unwrap()).is_ok());

        // A JSON client: 422 with the error body, no password.
        let mut json_request = app
            .post(endpoint)
            .header("Accept", "application/json")
            .json(&body);
        if let Some(user) = acting {
            json_request = json_request.acting_as(user);
        }
        let json_answer = json_request.await;
        json_answer.assert_status(422);
        assert!(!json_answer.text().contains(SUBMITTED));
    }

    // An unusable reset token falls back to the forgot-password page instead of building an
    // unsafe target.
    for token in ["..", "", "a/../../logout", "//evil.example"] {
        let failed = inertia_headers(app.post(xitekit_core::auth::RESET).json(json!({
            "values": {"token": token, "email": "a@example.test", "password": SUBMITTED,
                       "password_confirmation": SUBMITTED}
        })))
        .await;
        failed.assert_status(303);
        let location = failed.header("location").unwrap();
        assert!(
            xitekit_core::check_local_href(location).is_ok(),
            "{location}"
        );
        assert!(
            location == "/forgot-password" || location.starts_with("/reset-password/"),
            "{location}"
        );
    }
}

/// Checklist 1: after logging in, the user goes back to the page they asked for, as a
/// same-origin path; a page remembered under another origin (a forged `Host`) is not followed.
#[laravel::test]
async fn login_returns_to_the_intended_page_on_this_origin_only() {
    let app = demo();
    let login = |remembered: &laravel::testing::TestResponse| {
        inertia_headers(app.post(xitekit_core::auth::LOGIN).json(json!({
            "values": {"email": "viewer@example.test", "password": crate::users::DEMO_PASSWORD}
        })))
        .with_cookies_from(remembered)
    };

    let guest = app.get("/profile").header("Accept", "text/html").await;
    // laravel-rust's own guest redirect (absolute, to the login page).
    assert!(guest.header("location").unwrap().ends_with("/login"));
    let signed_in = login(&guest).await;
    assert!(
        signed_in.status().is_redirection(),
        "{}",
        signed_in.status()
    );
    assert_eq!(signed_in.header("location"), Some("/profile"));

    let forged = app
        .get("/profile")
        .header("Accept", "text/html")
        .header("Host", "evil.example")
        .await;
    assert!(forged.status().is_redirection(), "{}", forged.status());
    // The framework took the forged origin, so it remembered `http://evil.example/profile`.
    assert_eq!(forged.header("location"), Some("http://evil.example/login"));
    let signed_in = login(&forged).await;
    let location = signed_in.header("location").unwrap();
    assert_eq!(location, "/dashboard");
}

/// Round 2 N1: the row action reads `{rowKey}` (`buttonRequest`): 404 for a key that is not a
/// row, a `CommandResponse` for JSON clients, a redirect with a toast for Inertia visits.
#[laravel::test]
async fn the_row_action_follows_the_command_protocol() {
    let app = demo();
    let admin = user(&app, 1).await;
    let post = |body: Value| {
        app.post(ARCHIVE)
            .acting_as(&admin)
            .header("Accept", "application/json")
            .json(body)
    };

    let answer = post(json!({"rowKey": 1})).await;
    answer.assert_ok();
    let response: xitekit_core::CommandResponse =
        serde_json::from_value(answer.json()).expect("a buttonResponse");
    assert_eq!(
        response.redirect.as_ref().map(|r| r.as_str()),
        Some(crate::pages::ITEMS_PAGE)
    );
    assert_eq!(response.notify.as_ref().map(Vec::len), Some(1));

    post(json!({"rowKey": 999_999})).await.assert_status(404);
    for bad in [json!({"keys": [1]}), json!({}), json!({"rowKey": "x"})] {
        post(bad).await.assert_status(422);
    }

    let visit = inertia_headers(
        app.post(ARCHIVE)
            .acting_as(&admin)
            .json(json!({"rowKey": 1})),
    )
    .await;
    assert!(visit.status().is_redirection(), "{}", visit.status());
    assert_eq!(visit.header("location"), Some(crate::pages::ITEMS_PAGE));
}

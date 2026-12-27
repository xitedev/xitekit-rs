//! The demo against laravel-rust's testing helpers: server-side access checks on every
//! protected endpoint (not only hidden UI), page-form answers (D20, D22) and the `X-Xitekit`
//! header under `/_xk/` (D24).

#[path = "../../../crates/xitekit-core/tests/support/mod.rs"]
pub(crate) mod support;

use laravel::Application;
use laravel::auth::UserProvider;
use laravel::testing::MakesHttpRequests;
use serde_json::{Value, json};
use xitekit_laravel_rust::testing::{AssertXitekit, inertia_visit};

use crate::users::{DemoUsers, User};

/// The row command of the items table.
const ARCHIVE: &str = "/_xk/table/admin.items/buttons/archive";

/// A synthetic password that must never come back.
const SUBMITTED: &str = "Synthetic-Pass-9035";

fn demo() -> Application {
    demo_with(crate::DemoOptions::default())
}

fn demo_with(options: crate::DemoOptions) -> Application {
    crate::app_with(Some(options))
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .create()
}

/// A demo user (hashing its password needs the application's context).
async fn user(app: &Application, id: i64) -> User {
    app.scope(async || DemoUsers::default().find(&id).await.unwrap().unwrap())
        .await
}

/// The demo's asset version: the framework's default, the hash of `public/build/manifest.json`,
/// which is `""` here (the demo has no frontend build).
const ASSET_VERSION: &str = "";

/// `request` as an Inertia visit with the demo's asset version.
fn inertia_headers(request: laravel::testing::TestRequest) -> laravel::testing::TestRequest {
    inertia_visit(request, ASSET_VERSION)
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
    // The policy comes before the body (422) and the row (404).
    for body in [json!({"rowKey": 1}), json!({}), json!({"rowKey": 999_999})] {
        app.post(ARCHIVE)
            .acting_as(&viewer)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .json(body)
            .await
            .assert_status(403);
    }

    app.get("/admin/items")
        .acting_as(&admin)
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", ASSET_VERSION)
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
                .header("X-Inertia-Version", ASSET_VERSION)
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

/// D24: plain requests under `/_xk/` answer 400 without `X-Xitekit: 1`, for guests and users
/// alike, before routing and any access check: a URL that does not exist gets the same answer
/// as one that does (round 2 S1), so the answer reveals nothing. Inertia visits pass.
#[laravel::test]
async fn plain_calls_under_xk_need_the_xitekit_header() {
    let app = demo();
    let admin = user(&app, 1).await;
    let viewer = user(&app, 2).await;
    for url in [
        crate::pages::TOP_ITEMS_URL,
        "/_xk/dashboard/dashboard/widgets/nope",
        "/_xk/dashboard/other/widgets/top-items",
        "/_xk/dashboard/",
        "/_xk",
        "/_xk/",
        "/_xk/nope",
        ARCHIVE,
        xitekit_core::auth::LOGIN,
        xitekit_core::auth::LOGOUT,
        xitekit_core::auth::FORGOT,
        xitekit_core::auth::RESET,
        xitekit_core::auth::PROFILE,
        xitekit_core::auth::PROFILE_PASSWORD,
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
    // Inertia visits pass: a preset submit and the row action as a visit.
    inertia_headers(
        app.post(xitekit_core::auth::FORGOT)
            .json(json!({"values": {}})),
    )
    .await
    .assert_status(303);
    inertia_headers(
        app.post(ARCHIVE)
            .acting_as(&admin)
            .json(json!({"rowKey": 1})),
    )
    .await
    .assert_status(303);
    // Other URLs are not guarded.
    app.get("/dashboard")
        .acting_as(&admin)
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", ASSET_VERSION)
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
            "/reset-password",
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
        // D23: one message string per key; the whole page follows `page.schema.json` as sent
        // (`DropHeadProp` keeps laravel-rust's own `head` prop off).
        assert!(
            page_json["props"]["errors"]
                .as_object()
                .unwrap()
                .values()
                .all(Value::is_string)
        );
        support::assert_valid("page", None, &page_json);

        // A JSON client (D22, D24): 422 with the error body, lists per key, no password.
        let mut json_request = app
            .post(endpoint)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .json(&body);
        if let Some(user) = acting {
            json_request = json_request.acting_as(user);
        }
        let json_answer = json_request.await;
        json_answer.assert_status(422);
        assert!(!json_answer.text().contains(SUBMITTED));
        support::assert_valid("validation-error", None, &json_answer.json());
    }

    // A wrong token goes back to the one reset page (D106); an unusable one that fails
    // validation falls back to the forgot-password page instead of building an unsafe target.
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
            location == "/forgot-password" || location == "/reset-password",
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
    // D74: sign-in ends in a full page load (Inertia `409` + `X-Inertia-Location`).
    signed_in.assert_status(409);
    assert_eq!(signed_in.header("x-inertia-location"), Some("/profile"));

    let forged = app
        .get("/profile")
        .header("Accept", "text/html")
        .header("Host", "evil.example")
        .await;
    assert!(forged.status().is_redirection(), "{}", forged.status());
    // The framework took the forged origin, so it remembered `http://evil.example/profile`.
    assert_eq!(forged.header("location"), Some("http://evil.example/login"));
    let signed_in = login(&forged).await;
    let location = signed_in.header("x-inertia-location").unwrap();
    assert_eq!(location, "/dashboard");
}

/// D39 and D40: the row and global actions of the items table, per client. A JSON client gets
/// `buttonResponse`, 404 for a row or a key that is not there, 422 under `rowKey` or under the
/// command key; an Inertia visit gets `303` to its `return` (or the bare page), with a refusal
/// in the next visit's `props.errors` under the command key, and 403 / 404 as plain JSON.
#[laravel::test]
async fn the_table_actions_follow_the_command_protocol() {
    let app = demo();
    let admin = user(&app, 1).await;
    let viewer = user(&app, 2).await;
    let recount = "/_xk/table/admin.items/buttons/recount";
    let post = |url: &'static str, body: Value| {
        app.post(url)
            .acting_as(&admin)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .json(body)
    };

    let answer = post(ARCHIVE, json!({"rowKey": 1})).await;
    answer.assert_ok();
    let body = answer.json();
    support::assert_valid("command", Some("buttonResponse"), &body);
    assert_eq!(body["notify"].as_array().map(Vec::len), Some(1));
    // A global action: no `rowKey`; a `rowKey` sent to it is ignored (D39).
    for body in [
        json!({}),
        json!({"rowKey": 1}),
        json!({"return": "/admin/items"}),
    ] {
        let answer = post(recount, body).await;
        answer.assert_ok();
        support::assert_valid("command", Some("buttonResponse"), &answer.json());
    }
    // The row action without a row: 422 under `rowKey`.
    let missing = post(ARCHIVE, json!({})).await;
    missing.assert_status(422);
    assert!(missing.json()["errors"]["rowKey"].is_array());
    support::assert_valid("validation-error", None, &missing.json());
    // A row or key that is not there: 404 `{message}`; a bulk key is not a button.
    for (url, body) in [
        (ARCHIVE, json!({"rowKey": 999_999})),
        (ARCHIVE, json!({"rowKey": "x"})),
        (ARCHIVE, json!({"rowKey": 9_007_199_254_740_992_u64})),
        (ARCHIVE, json!({"rowKey": -1.5})),
        (
            "/_xk/table/admin.items/buttons/publish",
            json!({"rowKey": 1}),
        ),
        ("/_xk/table/admin.items/buttons/nope", json!({})),
    ] {
        let answer = post(url, body.clone()).await;
        answer.assert_status(404);
        support::assert_valid("common", Some("errorBody"), &answer.json());
    }
    // A body that is not an object: 400.
    post(ARCHIVE, json!([1])).await.assert_status(400);
    // A domain refusal: 422 under the command key (D40).
    let refused = post(ARCHIVE, json!({"rowKey": 3})).await;
    refused.assert_status(422);
    let body = refused.json();
    support::assert_valid("validation-error", None, &body);
    assert!(body["errors"]["archive"].is_array(), "{body}");

    // Inertia visits: 303 to `return` when it is the table page, else the bare page path.
    let visit = |body: Value| inertia_headers(app.post(ARCHIVE).acting_as(&admin).json(body));
    for (return_to, location) in [
        (
            json!("/admin/items?page=2&filter[status]=active"),
            "/admin/items?page=2&filter[status]=active",
        ),
        (json!("/dashboard"), crate::pages::ITEMS_PAGE),
        (
            json!("https://evil.example/admin/items"),
            crate::pages::ITEMS_PAGE,
        ),
        (
            json!("//evil.example/admin/items"),
            crate::pages::ITEMS_PAGE,
        ),
        (json!(null), crate::pages::ITEMS_PAGE),
    ] {
        let answer = visit(json!({"rowKey": 1, "return": return_to})).await;
        answer.assert_status(303);
        assert_eq!(answer.header("location"), Some(location), "{return_to}");
    }
    // A refused visit: 303 back, the message in the next visit under the command key.
    let refused = visit(json!({"rowKey": 3, "return": "/admin/items?sort=name"})).await;
    refused.assert_status(303);
    assert_eq!(refused.header("location"), Some("/admin/items?sort=name"));
    let next = inertia_headers(app.get("/admin/items?sort=name"))
        .acting_as(&admin)
        .with_cookies_from(&refused)
        .await;
    let page = next.json();
    support::assert_valid("page", None, &page);
    assert!(page["props"]["errors"]["archive"].is_string(), "{page}");
    // D51: a client's `X-Inertia-Error-Bag` never nests the bag; D53: an unversioned build
    // takes a visit without `X-Inertia-Version` as a match.
    let refused = visit(json!({"rowKey": 3})).await;
    let next = app
        .get(crate::pages::ITEMS_PAGE)
        .acting_as(&admin)
        .header("X-Inertia", "true")
        .header("X-Inertia-Error-Bag", "items")
        .with_cookies_from(&refused)
        .await;
    next.assert_ok();
    let page = next.json();
    support::assert_valid("page", None, &page);
    assert!(page["props"]["errors"]["archive"].is_string(), "{page}");
    assert!(page["props"]["errors"].get("items").is_none(), "{page}");
    // The row action without a row as a visit: 303 back, the message under the command key.
    let missing = visit(json!({})).await;
    missing.assert_status(303);
    let next = inertia_headers(app.get(crate::pages::ITEMS_PAGE))
        .acting_as(&admin)
        .with_cookies_from(&missing)
        .await;
    let errors = next.json()["props"]["errors"].clone();
    assert!(errors["archive"].is_string(), "{errors}");
    assert!(errors.get("rowKey").is_none(), "{errors}");
    // 403 and 404 stay plain JSON for a visit too, never a page or a redirect.
    let forbidden = inertia_headers(
        app.post(ARCHIVE)
            .acting_as(&viewer)
            .json(json!({"rowKey": 1})),
    )
    .await;
    forbidden.assert_status(403);
    assert!(forbidden.header("location").is_none());
    support::assert_valid("common", Some("errorBody"), &forbidden.json());
    let gone = visit(json!({"rowKey": 999_999})).await;
    gone.assert_status(404);
    support::assert_valid("common", Some("errorBody"), &gone.json());
}

/// D22: a JSON client of a preset endpoint gets `{redirect}` on success, never a redirect, and
/// stays signed in with the cookies it got; an Inertia submit gets 303.
#[laravel::test]
async fn preset_endpoints_answer_json_clients_with_a_body() {
    let app = demo();
    let viewer = user(&app, 2).await;
    let json_client = |request: laravel::testing::TestRequest| {
        request
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
    };
    let credentials = json!({"values": {"email": "viewer@example.test",
                                        "password": crate::users::DEMO_PASSWORD}});

    let signed_in = json_client(app.post(xitekit_core::auth::LOGIN).json(&credentials)).await;
    signed_in.assert_ok();
    assert!(signed_in.header("location").is_none());
    let body = signed_in.json();
    support::assert_valid("auth", Some("response"), &body);
    assert_eq!(body, json!({"redirect": "/dashboard"}));
    assert!(!signed_in.text().contains(crate::users::DEMO_PASSWORD));
    // The session cookie came with it.
    inertia_headers(app.get("/profile"))
        .with_cookies_from(&signed_in)
        .await
        .assert_ok();

    // D74: sign-in and sign-out end in a full page load (Inertia `409` + `X-Inertia-Location`).
    let visit = inertia_headers(app.post(xitekit_core::auth::LOGIN).json(&credentials)).await;
    visit.assert_status(409);
    assert_eq!(visit.header("x-inertia-location"), Some("/dashboard"));
    let dashboard = inertia_headers(app.get("/dashboard"))
        .with_cookies_from(&visit)
        .await;
    dashboard.assert_ok();
    assert_eq!(dashboard.json()["clearHistory"], json!(true));
    let logout = inertia_headers(app.post(xitekit_core::auth::LOGOUT))
        .with_cookies_from(&visit)
        .await;
    // D162: a `303` to the sign-in page.
    logout.assert_status(303);
    assert_eq!(logout.header("location"), Some("/login"));
    assert_eq!(logout.header("clear-site-data"), Some("\"cache\""));
    // XIT-154: the sign-in page after it clears the encrypted history of the old session.
    let after = inertia_headers(app.get("/login"))
        .with_cookies_from(&logout)
        .await;
    after.assert_ok();
    assert_eq!(after.json()["clearHistory"], json!(true));
    assert_eq!(after.json()["encryptHistory"], json!(true));

    let sent = "If an account exists for this email, we have sent a password reset link.";
    for (endpoint, body, target, message, acting) in [
        (
            xitekit_core::auth::PROFILE,
            json!({"values": {"name": "Demo Viewer", "email": "viewer@example.test"}}),
            "/profile",
            None,
            Some(&viewer),
        ),
        (
            xitekit_core::auth::FORGOT,
            json!({"values": {"email": "viewer@example.test"}}),
            "/forgot-password",
            Some(sent),
            None,
        ),
    ] {
        let mut request = json_client(app.post(endpoint).json(&body));
        if let Some(user) = acting {
            request = request.acting_as(user);
        }
        let answer = request.await;
        answer.assert_ok();
        let mut want = json!({ "redirect": target });
        if let Some(message) = message {
            want["message"] = json!(message);
        }
        assert_eq!(answer.json(), want, "{endpoint}");
        support::assert_valid("auth", Some("response"), &answer.json());

        let mut visit = inertia_headers(app.post(endpoint).json(&body));
        if let Some(user) = acting {
            visit = visit.acting_as(user);
        }
        let visit = visit.await;
        visit.assert_status(303);
        assert_eq!(visit.header("location"), Some(target), "{endpoint}");
    }
}

/// Round 3 S1: `PageForm` wraps `RedirectIfAuthenticated` and `Authenticate`, so a redirect of
/// a page-form submit by either guard is answered like the handler's (D22): `303` to a
/// `localHref` for an Inertia visit, `{redirect}` for a JSON client; never a `302`, never an
/// absolute `Location`.
#[laravel::test]
async fn guards_in_front_of_page_forms_answer_like_the_forms() {
    let app = demo();
    let admin = user(&app, 1).await;
    let json_client = |request: laravel::testing::TestRequest| {
        request
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
    };

    // A signed-in user submits a stale guest form (signed in in another tab).
    for (endpoint, body) in [
        (
            xitekit_core::auth::LOGIN,
            json!({"values": {"email": "admin@example.test", "password": SUBMITTED}}),
        ),
        (
            "/login",
            json!({"values": {"email": "admin@example.test", "password": SUBMITTED}}),
        ),
        (
            xitekit_core::auth::FORGOT,
            json!({"values": {"email": "admin@example.test"}}),
        ),
        (
            xitekit_core::auth::RESET,
            json!({"values": {"token": "tok-123", "email": "admin@example.test",
                              "password": SUBMITTED, "password_confirmation": SUBMITTED}}),
        ),
    ] {
        let visit = inertia_headers(app.post(endpoint).acting_as(&admin).json(&body)).await;
        visit.assert_status(303);
        assert_eq!(visit.header("location"), Some("/dashboard"), "{endpoint}");

        let answer = json_client(app.post(endpoint).acting_as(&admin).json(&body)).await;
        answer.assert_ok();
        assert!(answer.header("location").is_none(), "{endpoint}");
        assert_eq!(
            answer.json(),
            json!({"redirect": "/dashboard"}),
            "{endpoint}"
        );
        support::assert_valid("auth", Some("response"), &answer.json());
        assert!(!answer.text().contains(SUBMITTED));
    }

    // A guest (the session ended) submits a signed-in form or logs out.
    for (endpoint, body) in [
        (
            xitekit_core::auth::PROFILE,
            json!({"values": {"name": "Demo Admin", "email": "admin@example.test"}}),
        ),
        (
            xitekit_core::auth::PROFILE_PASSWORD,
            json!({"values": {"current_password": SUBMITTED, "password": SUBMITTED,
                              "password_confirmation": SUBMITTED}}),
        ),
        (xitekit_core::auth::LOGOUT, json!({})),
        ("/logout", json!({})),
    ] {
        let visit = inertia_headers(app.post(endpoint).json(&body)).await;
        visit.assert_status(303);
        assert_eq!(visit.header("location"), Some("/login"), "{endpoint}");

        // A JSON client gets the framework's 401, not a redirect.
        let answer = json_client(app.post(endpoint).json(&body)).await;
        answer.assert_status(401);
        assert!(answer.header("location").is_none(), "{endpoint}");
        assert!(!answer.text().contains(SUBMITTED));
    }
}

/// Round 3 N1: logout lives under `/_xk/auth/`, so a JSON client gets `{redirect}` (D22), and
/// an Inertia visit gets `303 /login` (D162).
#[laravel::test]
async fn logout_answers_json_clients_with_a_body() {
    let app = demo();
    for endpoint in [xitekit_core::auth::LOGOUT, "/logout"] {
        let admin = user(&app, 1).await;
        let answer = app
            .post(endpoint)
            .acting_as(&admin)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .await;
        answer.assert_ok();
        assert!(answer.header("location").is_none(), "{endpoint}");
        assert_eq!(answer.json(), json!({"redirect": "/login"}), "{endpoint}");
        support::assert_valid("auth", Some("response"), &answer.json());

        assert_eq!(
            answer.header("clear-site-data"),
            Some("\"cache\""),
            "{endpoint}"
        );
        let visit = inertia_headers(app.post(endpoint).acting_as(&admin)).await;
        visit.assert_status(303);
        assert_eq!(visit.header("location"), Some("/login"), "{endpoint}");
    }
}

/// Round 3 S2: every demo page follows `page.schema.json` as sent, with nothing removed by the
/// test, both as an Inertia visit and as the page data of a first visit's HTML document; the
/// document keeps its `<title>`.
#[laravel::test]
async fn every_page_follows_the_page_schema_as_sent() {
    let app = demo();
    let admin = user(&app, 1).await;
    let pages: [(&str, &str, Option<&str>, Option<&User>); 8] = [
        ("/login", "form", Some("auth.login"), None),
        (crate::pages::NEW_ITEM_PAGE, "form", None, Some(&admin)),
        ("/forgot-password", "form", Some("auth.forgot"), None),
        ("/reset-password/tok-123", "form", Some("auth.reset"), None),
        ("/dashboard", "dashboard", None, Some(&admin)),
        (crate::pages::ITEMS_PAGE, "table", None, Some(&admin)),
        ("/profile", "form", Some("profile.edit"), Some(&admin)),
        (
            "/profile/password",
            "form",
            Some("profile.password"),
            Some(&admin),
        ),
    ];
    for (uri, kind, preset, acting) in pages {
        let mut visit = inertia_headers(app.get(uri));
        let mut first = app.get(uri).header("Accept", "text/html");
        if let Some(user) = acting {
            visit = visit.acting_as(user);
            first = first.acting_as(user);
        }
        let visit = visit.await;
        visit.assert_ok();
        // R2b (e): the component and schema, without a `Xitekit` page file.
        let xitekit = visit.assert_xitekit();
        xitekit.kind(kind);
        match preset {
            Some(preset) => xitekit.preset(preset).id(preset),
            None => xitekit.no_preset(),
        };
        let page = visit.json();
        assert!(page["props"].get("head").is_none(), "{uri}");
        support::assert_valid("page", None, &page);

        let first = first.await;
        first.assert_ok();
        first.assert_xitekit().kind(kind);
        let html = first.text();
        // The framework's title stays, marked with the default title (D125).
        assert!(
            html.contains("<title data-xk-default=\"xitekit demo\">"),
            "{uri}: {html}"
        );
        let (_, rest) = html
            .split_once("<script data-page=\"app\" type=\"application/json\">")
            .expect("page data");
        let (json, _) = rest.split_once("</script>").expect("end of the page data");
        let data: Value = serde_json::from_str(json).unwrap();
        assert!(data["props"].get("head").is_none(), "{uri}");
        support::assert_valid("page", None, &data);
    }
}

/// Round 3 N2: the items table applies the query it accepts (page, the allowed sort keys, the
/// global search and the allowlisted `search[name]`) and lists every table parameter it drops
/// in `meta.ignored`, in query-string order (02-schema-contract §8.1, Q13).
#[laravel::test]
async fn the_items_table_applies_its_query_and_reports_the_rest() {
    let app = demo();
    let admin = user(&app, 1).await;
    let data = |query: &str| {
        let app = &app;
        let admin = &admin;
        let uri = format!("{}?{query}", crate::pages::ITEMS_PAGE);
        async move {
            let visit = inertia_headers(app.get(&uri)).acting_as(admin).await;
            visit.assert_ok();
            let page = visit.json();
            support::assert_valid("page", None, &page);
            page["props"]["data"].clone()
        }
    };
    let names = |data: &Value| -> Vec<String> {
        data["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["cells"]["name"]["v"].as_str().unwrap().to_owned())
            .collect()
    };

    // The default: newest first, nothing ignored.
    let plain = data("").await;
    assert_eq!(plain["meta"]["sort"], "-id");
    assert_eq!(plain["meta"]["ignored"], json!([]));
    assert_eq!(
        names(&plain),
        [
            "Delta Widget",
            "Gamma Widget",
            "Beta Widget",
            "Alpha Widget"
        ]
    );

    let by_name = data("sort=name").await;
    assert_eq!(by_name["meta"]["sort"], "name");
    assert_eq!(
        names(&by_name),
        [
            "Alpha Widget",
            "Beta Widget",
            "Delta Widget",
            "Gamma Widget"
        ]
    );
    assert_eq!(by_name["meta"]["ignored"], json!([]));

    // Keys outside `sort.allowed` are dropped one by one; the rest still applies.
    let mixed = data("sort=-price,-name,nope,name").await;
    assert_eq!(mixed["meta"]["sort"], "-name");
    assert_eq!(
        mixed["meta"]["ignored"],
        json!([
            {"param": "sort", "value": "-price", "reason": "not_allowed"},
            {"param": "sort", "value": "nope", "reason": "unknown"},
        ])
    );
    assert_eq!(names(&mixed)[0], "Gamma Widget");

    // An unusable sort keeps the default; the last `sort` wins.
    let unusable = data("sort=status").await;
    assert_eq!(unusable["meta"]["sort"], "-id");
    assert_eq!(data("sort=name&sort=nope").await["meta"]["sort"], "-id");
    assert_eq!(data("sort=nope&sort=name").await["meta"]["sort"], "name");

    let searched = data("search=BETA").await;
    assert_eq!(names(&searched), ["Beta Widget"]);
    assert_eq!(searched["meta"]["search"]["term"], "BETA");
    assert_eq!(searched["meta"]["total"], 1);
    let field = data("search%5Bname%5D=gamma%20widget").await;
    assert_eq!(names(&field), ["Gamma Widget"]);
    assert_eq!(
        field["meta"]["search"]["fields"],
        json!({"name": "gamma widget"})
    );
    assert_eq!(data("search=zzz").await["rows"], json!([]));

    // Everything else the table would read is reported, in query-string order; `filter[status]`
    // (a single value of a multiple filter) and the offered page sizes apply, the last one wins.
    let dropped = data(concat!(
        "search%5Bstatus%5D=x&search%5Bnope%5D=y&strict=1&filter%5Bstatus%5D=active",
        "&filter%5Bname%5D=x&filter%5Bnope%5D=1&filter=a:1;b:2&perPage=50&perPage=25&utm=x&page=2"
    ))
    .await;
    assert_eq!(
        dropped["meta"]["ignored"],
        json!([
            {"param": "search[status]", "reason": "not_allowed"},
            {"param": "search[nope]", "reason": "unknown"},
            {"param": "strict", "value": "1", "reason": "disabled"},
            {"param": "filter[name]", "reason": "not_allowed"},
            {"param": "filter[nope]", "reason": "unknown"},
            {"param": "filter", "value": "a:1;b:2", "reason": "unknown"},
        ])
    );
    assert_eq!(dropped["meta"]["filters"], json!({"status": ["active"]}));
    assert_eq!(dropped["meta"]["total"], 3);
    assert_eq!(dropped["meta"]["page"], 2);
    assert_eq!(dropped["meta"]["perPage"], 25);
    assert_eq!(dropped["rows"], json!([]));
    assert_eq!(data("page=abc").await["meta"]["page"], 1);
    assert_eq!(data("page=0").await["meta"]["page"], 1);

    // Round 4 S1: a page number above 2^53 - 1 is unusable like `abc` (page 1), not a 500; the
    // largest safe page is a page past the last one, empty. Every numeric parameter is covered.
    let first = names(&plain);
    for unusable in [
        "9007199254740992",
        "18446744073709551615",
        "18446744073709551616",
        "99999999999999999999999999999999",
        "-1",
        "%2B2",
        "1e3",
    ] {
        let page = data(&format!("page={unusable}")).await;
        assert_eq!(page["meta"]["page"], 1, "{unusable}");
        assert_eq!(page["meta"]["lastPage"], 1, "{unusable}");
        assert_eq!(names(&page), first, "{unusable}");
        assert_eq!(page["meta"]["ignored"], json!([]), "{unusable}");
    }
    let last_safe = data("page=9007199254740991").await;
    assert_eq!(last_safe["meta"]["page"], json!(9_007_199_254_740_991_u64));
    assert_eq!(last_safe["rows"], json!([]));
    let sizes = data(concat!(
        "perPage=9007199254740992&perPage=18446744073709551615&perPage=18446744073709551616",
        "&perPage=%2B25&perPage=0"
    ))
    .await;
    // The table offers page sizes, so a size it does not offer is the table's size, and each
    // one is reported as `not_allowed` with its value (D42).
    assert_eq!(sizes["meta"]["perPage"], 25);
    assert_eq!(
        sizes["meta"]["ignored"],
        json!([
            {"param": "perPage", "value": "9007199254740992", "reason": "not_allowed"},
            {"param": "perPage", "value": "18446744073709551615", "reason": "not_allowed"},
            {"param": "perPage", "value": "18446744073709551616", "reason": "not_allowed"},
            {"param": "perPage", "value": "+25", "reason": "not_allowed"},
            {"param": "perPage", "value": "0", "reason": "not_allowed"},
        ])
    );
    let ten = data("perPage=10").await;
    assert_eq!(
        (
            ten["meta"]["perPage"].clone(),
            ten["meta"]["ignored"].clone()
        ),
        (json!(10), json!([]))
    );
    // Numbers in the other parameters are plain strings: dropped or searched, never a 500.
    let others = data(concat!(
        "sort=18446744073709551616&search=18446744073709551616",
        "&search%5Bname%5D=9007199254740992&filter%5B18446744073709551616%5D=1",
        "&filter=18446744073709551616&strict=18446744073709551616"
    ))
    .await;
    assert_eq!(others["rows"], json!([]));
    assert_eq!(
        others["meta"]["ignored"],
        json!([
            {"param": "sort", "value": "18446744073709551616", "reason": "unknown"},
            {"param": "filter[18446744073709551616]", "reason": "unknown"},
            {"param": "filter", "value": "18446744073709551616", "reason": "unknown"},
            {"param": "strict", "value": "18446744073709551616", "reason": "disabled"},
        ])
    );
    // The first visit's HTML document renders too.
    for page in ["9007199254740992", "18446744073709551615"] {
        let html = app
            .get(format!("{}?page={page}", crate::pages::ITEMS_PAGE))
            .header("Accept", "text/html")
            .acting_as(&admin)
            .await;
        html.assert_ok();
        let html = html.text();
        let (_, rest) = html
            .split_once("<script data-page=\"app\" type=\"application/json\">")
            .expect("page data");
        let (json, _) = rest.split_once("</script>").expect("end of the page data");
        let page: Value = serde_json::from_str(json).unwrap();
        support::assert_valid("page", None, &page);
        assert_eq!(page["props"]["data"]["meta"]["page"], 1);
    }

    // A partial reload of `data` carries the same answer.
    let partial = inertia_headers(app.get(format!(
        "{}?sort=-id&sort=name,nope",
        crate::pages::ITEMS_PAGE
    )))
    .acting_as(&admin)
    .header("X-Inertia-Partial-Component", "Xitekit")
    .header("X-Inertia-Partial-Data", "data")
    .await;
    partial.assert_ok();
    let page = partial.json();
    support::assert_valid("page", None, &page);
    // D33: the error bag comes with it, `{}` here, as `page/valid/partial-data-with-errors.json`.
    support::assert_valid("page", Some("partialProps"), &page["props"]);
    assert_eq!(page["props"]["errors"], json!({}));
    assert_eq!(
        page["props"].as_object().unwrap().len(),
        2,
        "`data` and `errors`"
    );
    assert_eq!(page["props"]["data"]["meta"]["sort"], "name");
    assert_eq!(
        page["props"]["data"]["meta"]["ignored"],
        json!([{"param": "sort", "value": "nope", "reason": "unknown"}])
    );
}

/// Round 3 N2 sibling: the lazy widget enables no `features`, so each table parameter on its
/// URL is ignored with reason `disabled`, in query-string order (D17), and the rows stay the
/// same. Round 4 N1: the legacy `filter` string is not a table parameter, so it is `unknown`
/// (decisions S9), as on the table page.
#[laravel::test]
async fn the_lazy_widget_reports_its_query_as_disabled() {
    let app = demo();
    let admin = user(&app, 1).await;
    let get = |query: &str| {
        app.get(format!("{}{query}", crate::pages::TOP_ITEMS_URL))
            .acting_as(&admin)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
    };
    let plain = get("").await;
    plain.assert_ok();
    let plain = plain.json();
    support::assert_valid("dashboard", Some("tableWidgetResponse"), &plain);
    assert_eq!(plain["data"]["meta"]["ignored"], json!([]));

    let queried = get(concat!(
        "?page=2&sort=name&search=x&search%5Bname%5D=y&strict=1",
        "&filter%5Bstatus%5D=a&filter=a:1&perPage=9&utm=1"
    ))
    .await;
    queried.assert_ok();
    let queried = queried.json();
    support::assert_valid("dashboard", Some("tableWidgetResponse"), &queried);
    assert_eq!(
        queried["data"]["meta"]["ignored"],
        json!([
            {"param": "page", "value": "2", "reason": "disabled"},
            {"param": "sort", "value": "name", "reason": "disabled"},
            {"param": "search", "value": "x", "reason": "disabled"},
            {"param": "search[name]", "reason": "disabled"},
            {"param": "strict", "value": "1", "reason": "disabled"},
            {"param": "filter[status]", "reason": "disabled"},
            {"param": "filter", "value": "a:1", "reason": "unknown"},
            {"param": "perPage", "value": "9", "reason": "disabled"},
        ])
    );
    assert_eq!(queried["data"]["rows"], plain["data"]["rows"]);
    assert_eq!(queried["data"]["meta"]["page"], 1);

    // Round 4 S1 sibling: pages and sizes above 2^53 - 1 are echoed, not read.
    let huge =
        get("?page=9007199254740992&perPage=18446744073709551615&page=18446744073709551616").await;
    huge.assert_ok();
    let huge = huge.json();
    support::assert_valid("dashboard", Some("tableWidgetResponse"), &huge);
    assert_eq!(huge["data"]["meta"]["page"], 1);
    assert_eq!(
        huge["data"]["meta"]["ignored"],
        json!([
            {"param": "page", "value": "9007199254740992", "reason": "disabled"},
            {"param": "perPage", "value": "18446744073709551615", "reason": "disabled"},
            {"param": "page", "value": "18446744073709551616", "reason": "disabled"},
        ])
    );
}

/// Round 5 S1: the page `url` of every xitekit page is a `localHref`. A request whose path or
/// query holds what the rule refuses but encoding can fix (a raw `\` in a query, which browsers
/// send as it is; `[ ] "` or non-ASCII in a path) gets its page with the `url` encoded, valid
/// against `page.schema.json` as an Inertia visit and as a first visit. A path no encoding
/// makes local (`..`, `%2e%2e`, `%2f`, `%5c`, a backslash) answers 404 instead of an invalid
/// page.
#[laravel::test]
async fn page_urls_are_local_hrefs_or_the_page_is_refused() {
    let app = demo();
    let admin = user(&app, 1).await;
    let first_visit_data = |html: &str| -> Value {
        let (_, rest) = html
            .split_once("<script data-page=\"app\" type=\"application/json\">")
            .expect("page data");
        let (json, _) = rest.split_once("</script>").expect("end of the page data");
        serde_json::from_str(json).unwrap()
    };

    let encoded: [(&str, &str, Option<&User>); 9] = [
        ("/login?x=a\\b", "/login?x=a%5Cb", None),
        ("/login?x=%5C", "/login?x=%5C", None),
        (
            "/admin/items?search=a\\b",
            "/admin/items?search=a%5Cb",
            Some(&admin),
        ),
        ("/dashboard?{x}", "/dashboard?{x}", Some(&admin)),
        ("/reset-password/a[b]", "/reset-password/a%5Bb%5D", None),
        ("/reset-password/a\"b", "/reset-password/a%22b", None),
        (
            "/reset-password/a{b}|c^d",
            "/reset-password/a%7Bb%7D%7Cc%5Ed",
            None,
        ),
        (
            "/login?x=a\u{a0}b\u{3000}c\u{feff}",
            "/login?x=a%C2%A0b%E3%80%80c%EF%BB%BF",
            None,
        ),
        (
            "/reset-password/caf\u{e9}",
            "/reset-password/caf%C3%A9",
            None,
        ),
    ];
    for (uri, url, acting) in encoded {
        let mut visit = inertia_headers(app.get(uri));
        let mut first = app.get(uri).header("Accept", "text/html");
        if let Some(user) = acting {
            visit = visit.acting_as(user);
            first = first.acting_as(user);
        }
        let visit = visit.await;
        visit.assert_ok();
        let page = visit.json();
        assert_eq!(page["url"], url, "{uri}");
        support::assert_valid("page", None, &page);

        let first = first.await;
        first.assert_ok();
        let data = first_visit_data(&first.text());
        assert_eq!(data["url"], url, "{uri}");
        support::assert_valid("page", None, &data);
    }

    for uri in [
        "/reset-password/a%2Fb",
        "/reset-password/%2e%2e",
        "/reset-password/%2E",
        "/reset-password/..",
        "/reset-password/.",
        "/reset-password/a\\b",
        "/reset-password/a%5Cb",
        "/reset-password/a%5cb",
    ] {
        let visit = inertia_headers(app.get(uri)).await;
        visit.assert_status(404);
        assert!(!visit.text().contains("\"component\""), "{uri}");
        let first = app.get(uri).header("Accept", "text/html").await;
        first.assert_status(404);
        assert!(!first.text().contains("data-page"), "{uri}");
        app.get(uri)
            .header("Accept", "application/json")
            .await
            .assert_status(404)
            .assert_exact_json(json!({"message": "Not Found"}));
    }
}

/// R2b (b): with `DEMO_REMEMBER_ME=false` the login page has no remember-me checkbox and a
/// posted `remember` sets no remember cookie; by default both work.
#[laravel::test]
async fn remember_me_can_be_switched_off() {
    let login = |app: &Application| {
        inertia_headers(app.post(xitekit_core::auth::LOGIN).json(json!({
            "values": {"email": "viewer@example.test", "password": crate::users::DEMO_PASSWORD,
                       "remember": true}
        })))
    };
    let form = |app: &Application| inertia_headers(app.get("/login"));

    let on = demo();
    let page = form(&on).await.json();
    support::assert_valid("page", None, &page);
    assert_eq!(page["props"]["schema"]["values"]["remember"], false);
    let signed_in = login(&on).await;
    signed_in.assert_status(409);
    assert!(signed_in.cookie("remember_web").is_some());

    let off = demo_with(crate::DemoOptions {
        remember: false,
        ..Default::default()
    });
    let page = form(&off).await.json();
    support::assert_valid("page", None, &page);
    let schema = &page["props"]["schema"];
    assert!(schema["values"].get("remember").is_none());
    assert!(
        schema["fields"]
            .as_array()
            .unwrap()
            .iter()
            .all(|field| field["name"] != "remember")
    );
    // A client that posts `remember` anyway is not remembered.
    let signed_in = login(&off).await;
    signed_in.assert_status(409);
    assert_eq!(signed_in.header("x-inertia-location"), Some("/dashboard"));
    assert!(signed_in.cookie("remember_web").is_none());
}

/// R2b (d), gap 5: after five failed logins the sixth is throttled. An Inertia visit gets 303
/// to `/login` and the message under `email` in the next visit; a JSON client gets 429 with
/// `Retry-After` and `{"message"}`. The submitted password never comes back.
#[laravel::test]
async fn throttled_logins_answer_303_or_429() {
    let app = demo();
    let wrong = json!({"values": {"email": "viewer@example.test", "password": SUBMITTED}});
    for _ in 0..5 {
        let failed = inertia_headers(app.post(xitekit_core::auth::LOGIN).json(&wrong)).await;
        failed.assert_status(303);
    }
    let throttled = inertia_headers(app.post(xitekit_core::auth::LOGIN).json(&wrong)).await;
    throttled.assert_status(303);
    assert_eq!(throttled.header("location"), Some("/login"));
    assert!(throttled.header("retry-after").is_none());
    let shown = inertia_headers(app.get("/login"))
        .with_cookies_from(&throttled)
        .await;
    shown.assert_ok();
    assert!(!shown.text().contains(SUBMITTED));
    let page = shown.json();
    support::assert_valid("page", None, &page);
    let message = page["props"]["errors"]["email"].as_str().unwrap();
    assert!(
        message.starts_with("Too many login attempts. Please try again in "),
        "{message}"
    );
    // Even the right password waits.
    let right = json!({"values": {"email": "viewer@example.test",
                                  "password": crate::users::DEMO_PASSWORD}});
    let still = inertia_headers(app.post(xitekit_core::auth::LOGIN).json(&right)).await;
    assert_eq!(still.header("location"), Some("/login"));

    let json_client = app
        .post(xitekit_core::auth::LOGIN)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .json(&wrong)
        .await;
    json_client.assert_status(429);
    let retry: u64 = json_client.header("retry-after").unwrap().parse().unwrap();
    assert!((1..=60).contains(&retry), "{retry}");
    json_client.assert_exact_json(json!({"message": "Too Many Attempts."}));
    support::assert_valid("common", Some("errorBody"), &json_client.json());
    assert!(!json_client.text().contains(SUBMITTED));

    // Another email is not throttled.
    let other = json!({"values": {"email": "admin@example.test", "password": SUBMITTED}});
    let failed = inertia_headers(app.post(xitekit_core::auth::LOGIN).json(&other)).await;
    failed.assert_status(303);
    let shown = inertia_headers(app.get("/login"))
        .with_cookies_from(&failed)
        .await
        .json();
    assert!(
        !shown["props"]["errors"]["email"]
            .as_str()
            .unwrap()
            .starts_with("Too many")
    );
}

/// A copy of the demo's base path (its root view) with a Vite build or dev server, removed
/// when dropped.
struct BuiltDemo(std::path::PathBuf);

impl BuiltDemo {
    fn new(name: &str, public: &[(&str, &str)]) -> Self {
        let base = std::env::temp_dir().join(format!(
            "xitekit-demo-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let views = base.join("resources/views");
        std::fs::create_dir_all(&views).unwrap();
        std::fs::copy(
            concat!(env!("CARGO_MANIFEST_DIR"), "/resources/views/app.html"),
            views.join("app.html"),
        )
        .unwrap();
        for (file, contents) in public {
            let path = base.join("public").join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }
        Self(base)
    }

    fn app(&self) -> Application {
        crate::app_with(Some(crate::DemoOptions::default()))
            .for_testing(&self.0)
            .create()
    }
}

impl Drop for BuiltDemo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A Vite manifest as `npm run build` writes it, with the app entry, its CSS and a page chunk
/// the app imports lazily.
const MANIFEST: &str = r#"{
  "resources/js/app.ts": {"file": "assets/app-5e1c.js", "src": "resources/js/app.ts", "isEntry": true,
                          "css": ["assets/app-77b0.css"], "dynamicImports": ["resources/js/pages/Reports.vue"]},
  "resources/js/pages/Reports.vue": {"file": "assets/Reports-91aa.js", "src": "resources/js/pages/Reports.vue", "isDynamicEntry": true}
}"#;

/// R2b (f): the root view loads `resources/js/app.ts` only, never a per-component page: with a
/// build it links the entry and its CSS, with the Vite dev server it loads the entry from it,
/// and neither mentions `pages/Xitekit`.
#[laravel::test]
async fn the_root_view_loads_only_the_app_entry() {
    let built = BuiltDemo::new("build", &[("build/manifest.json", MANIFEST)]);
    let html = built
        .app()
        .get("/login")
        .header("Accept", "text/html")
        .await;
    html.assert_ok();
    html.assert_xitekit().kind("form").preset("auth.login");
    // The tags carry the nonce of the request's CSP (XIT-154).
    let csp = html.header("content-security-policy").unwrap().to_owned();
    let nonce = csp
        .split("'nonce-")
        .nth(1)
        .and_then(|rest| rest.split('\'').next())
        .unwrap()
        .to_owned();
    assert_eq!(nonce.len(), 32, "{csp}");
    let html = html.text();
    assert!(
        html.contains(&format!(
            r#"<script type="module" src="/build/assets/app-5e1c.js" nonce="{nonce}"></script>"#
        )),
        "{html}"
    );
    assert!(
        html.contains(&format!(
            r#"<link rel="stylesheet" href="/build/assets/app-77b0.css" nonce="{nonce}">"#
        )),
        "{html}"
    );
    assert!(html.contains("<html lang=\"en\">"), "{html}");
    assert!(html.contains("<title data-xk-default="), "{html}");
    assert!(!html.contains("data-inertia"), "{html}");
    assert!(!html.contains("Reports-91aa"), "{html}");
    assert!(!html.contains("pages/"), "{html}");

    let hot = BuiltDemo::new("hot", &[("hot", "http://127.0.0.1:5173")]);
    let html = hot.app().get("/login").header("Accept", "text/html").await;
    html.assert_ok();
    let html = html.text();
    assert!(
        html.contains(r#"src="http://127.0.0.1:5173/@vite/client""#),
        "{html}"
    );
    assert!(
        html.contains(r#"src="http://127.0.0.1:5173/resources/js/app.ts""#),
        "{html}"
    );
    assert!(!html.contains("pages/"), "{html}");
}

/// R2b (g), gap 15: once the demo has a build, its asset version is the manifest's hash. An
/// Inertia `GET` without it (or with an old one) is a stale client and gets 409 with
/// `X-Inertia-Location` (a full reload); with the version from the page it gets the page.
/// Submits are not version-checked.
#[laravel::test]
async fn inertia_visits_need_the_asset_version_once_built() {
    let built = BuiltDemo::new("version", &[("build/manifest.json", MANIFEST)]);
    let app = built.app();
    let first = app.get("/login").header("Accept", "text/html").await;
    let version = first.assert_xitekit().page().version.clone();
    assert_eq!(version.len(), 16, "{version}");

    for stale in [
        app.get("/login").header("X-Inertia", "true"),
        inertia_visit(app.get("/login"), ""),
        inertia_visit(app.get("/login"), "0000000000000000"),
    ] {
        let stale = stale.await;
        stale.assert_status(409);
        assert!(
            stale
                .header("x-inertia-location")
                .unwrap()
                .ends_with("/login"),
            "{:?}",
            stale.header("x-inertia-location")
        );
        assert_eq!(stale.header("x-inertia-version"), Some(version.as_str()));
    }
    inertia_visit(app.get("/login"), &version)
        .await
        .assert_xitekit()
        .kind("form");
    // A failed submit with the stale version still answers D20's 303, not 409.
    let failed = inertia_visit(app.post(xitekit_core::auth::LOGIN), "")
        .json(json!({"values": {"email": "viewer@example.test", "password": SUBMITTED}}))
        .await;
    failed.assert_status(303);
    assert_eq!(failed.header("location"), Some("/login"));
}

#[test]
fn demo_switches_and_throttle_texts() {
    use crate::DemoOptions;
    assert!(DemoOptions::switch(None));
    assert!(DemoOptions::switch(Some("true")));
    assert!(DemoOptions::switch(Some("")));
    for off in ["false", "FALSE", " 0 ", "no", "Off"] {
        assert!(!DemoOptions::switch(Some(off)), "{off}");
    }
    assert_eq!(
        crate::pages::login_throttle(1),
        "Too many login attempts. Please try again in 1 second."
    );
    assert_eq!(
        crate::pages::login_throttle(42),
        "Too many login attempts. Please try again in 42 seconds."
    );
    assert_eq!(
        xitekit_laravel_rust::throttle_message(1),
        "Too many attempts. Please try again in 1 second."
    );
}

/// Gaps 1, 7, 8: the items table's filters apply typed values (200); an invalid filter value is
/// 422 with the Q7 key for a plain-JSON client (S9) and the page with the message in
/// `props.errors` for an Inertia visit (D48); the viewer still gets 403 first.
#[laravel::test]
async fn the_items_table_filters_and_answers_invalid_values() {
    let app = demo();
    let admin = user(&app, 1).await;
    let viewer = user(&app, 2).await;
    let uri = |query: &str| format!("{}?{query}", crate::pages::ITEMS_PAGE);

    let visit = inertia_headers(app.get(uri(concat!(
        "filter%5Bstatus%5D%5B%5D=active&filter%5Bstatus%5D%5B%5D=draft",
        "&filter%5Bprice%5D%5Bfrom%5D=20&filter%5Bprice%5D%5Bto%5D=42.00&sort=name"
    ))))
    .acting_as(&admin)
    .await;
    visit.assert_ok();
    let page = visit.json();
    support::assert_valid("page", None, &page);
    let data = &page["props"]["data"];
    assert_eq!(
        data["meta"]["filters"],
        json!({"status": ["active", "draft"], "price": {"from": 20, "to": 42}})
    );
    let names: Vec<&str> = data["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["cells"]["name"]["v"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Beta Widget", "Delta Widget"]);
    let schema = &page["props"]["schema"];
    assert_eq!(schema["filters"][0]["name"], "status");
    assert_eq!(schema["pagination"]["perPageOptions"], json!([10, 25, 50]));

    for (query, key, message) in [
        (
            "filter%5Bprice%5D%5Bfrom%5D=abc",
            "filter.price.from",
            "Price: invalid value.",
        ),
        (
            "filter%5Bprice%5D%5Bfrom%5D=50&filter%5Bprice%5D%5Bto%5D=1",
            "filter.price",
            "Price: invalid value.",
        ),
        (
            "filter%5Bstatus%5D%5B%5D=bogus",
            "filter.status",
            "Status: invalid value.",
        ),
        // A control character in an async value is a 422 too, not a database error (review v2
        // S1).
        (
            "filter%5Bitem%5D=1%002",
            "filter.item",
            "Item: invalid value.",
        ),
        (
            "filter%5Bitem%5D=%00",
            "filter.item",
            "Item: invalid value.",
        ),
    ] {
        let body = json!({"errors": {key: [message]}});
        // D48: a partial reload of the table (Inertia) gets the page, the invalid filter
        // dropped and its message in `props.errors`, never a 422.
        let inertia = inertia_headers(app.get(uri(query)))
            .acting_as(&admin)
            .header("X-Inertia-Partial-Component", "Xitekit")
            .header("X-Inertia-Partial-Data", "data")
            .await;
        inertia.assert_ok();
        let page = inertia.json();
        support::assert_valid("page", None, &page);
        assert_eq!(page["props"]["errors"], json!({key: message}), "{query}");
        assert_eq!(
            page["props"]["data"]["meta"]["filters"],
            json!({}),
            "{query}"
        );
        // A full visit too.
        let full = inertia_headers(app.get(uri(query))).acting_as(&admin).await;
        full.assert_ok();
        let page = full.json();
        support::assert_valid("page", None, &page);
        assert_eq!(page["props"]["errors"], json!({key: message}), "{query}");
        // The next visit without the bad value has no errors (stateless).
        let clean = inertia_headers(app.get(crate::pages::ITEMS_PAGE))
            .acting_as(&admin)
            .await;
        assert_eq!(clean.json()["props"]["errors"], json!({}));
        // A plain-JSON client (`X-Xitekit: 1`) keeps the 422 of S9.
        let json_client = app
            .get(uri(query))
            .acting_as(&admin)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .await;
        json_client.assert_status(422).assert_exact_json(body);
        support::assert_valid("validation-error", None, &json_client.json());
    }
    // A search term loses its control characters: `%00beta` searches `beta`.
    let cleaned = inertia_headers(app.get(uri("search=%00beta%00")))
        .acting_as(&admin)
        .await;
    cleaned.assert_ok();
    let page = cleaned.json();
    support::assert_valid("page", None, &page);
    assert_eq!(page["props"]["data"]["meta"]["search"]["term"], "beta");
    assert_eq!(page["props"]["data"]["meta"]["total"], 1);
    // The policy comes first: the viewer gets 403, whatever the filters.
    app.get(uri("filter%5Bprice%5D%5Bfrom%5D=abc"))
        .acting_as(&viewer)
        .header("Accept", "application/json")
        .await
        .assert_status(403);
}

/// Gap 4: async filter options (`GET {endpoint}/options/{name}`): 400 without `X-Xitekit`
/// (D24), 404 for a name that is no filter's options, 403 for the viewer, then pages of
/// `options.schema.json` with `search`, a bounded `limit` and `cursor`.
#[laravel::test]
async fn async_filter_options_follow_the_options_protocol() {
    let app = demo();
    let admin = user(&app, 1).await;
    let viewer = user(&app, 2).await;
    let url = |name: &str, query: &str| format!("/_xk/table/admin.items/options/{name}?{query}");
    let get = |uri: String, who: &User| {
        app.get(uri)
            .acting_as(who)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
    };

    app.get(url("items", ""))
        .acting_as(&admin)
        .header("Accept", "application/json")
        .await
        .assert_status(400);
    for name in ["nope", "status", "price", "item"] {
        get(url(name, ""), &admin).await.assert_status(404);
    }
    get(url("items", ""), &viewer).await.assert_status(403);
    // An unknown name is 404 for the viewer too: the scope comes before the ability.
    get(url("nope", ""), &viewer).await.assert_status(404);

    let first = get(url("items", "limit=3"), &admin).await;
    first.assert_ok();
    let body = first.json();
    support::assert_valid("options", None, &body);
    assert_eq!(body["hasMore"], true);
    assert_eq!(body["items"].as_array().unwrap().len(), 3);
    let cursor = body["cursor"].as_str().unwrap().to_owned();
    let last = get(url("items", &format!("limit=3&cursor={cursor}")), &admin).await;
    let body = last.json();
    support::assert_valid("options", None, &body);
    assert_eq!(
        body,
        json!({"items": [{"value": 1, "label": "Alpha Widget"}], "hasMore": false, "cursor": null})
    );

    let searched = get(url("items", "search=GAMMA&limit=1000&q=x&page=2"), &admin)
        .await
        .json();
    support::assert_valid("options", None, &searched);
    assert_eq!(
        searched["items"],
        json!([{"value": 3, "label": "Gamma Widget"}])
    );

    // The chosen option filters the table (an async value arrives as sent).
    let visit =
        inertia_headers(app.get(format!("{}?filter%5Bitem%5D=2", crate::pages::ITEMS_PAGE)))
            .acting_as(&admin)
            .await;
    visit.assert_ok();
    let data = &visit.json()["props"]["data"];
    assert_eq!(data["meta"]["filters"], json!({"item": "2"}));
    assert_eq!(data["meta"]["total"], 1);
}

/// Gap 11: the new-item form has no preset, so a JSON client gets the whole `saveResponse`
/// (never `{redirect}` alone) and an Inertia visit a `303` to the table; the policy answers
/// 403 before the input is read (422); the page sends its back link (gap 10).
#[laravel::test]
async fn the_new_item_form_answers_with_a_save_response() {
    use crate::pages::{ITEMS_PAGE, NEW_ITEM_ENDPOINT, NEW_ITEM_PAGE};

    let app = demo();
    let admin = user(&app, 1).await;
    let viewer = user(&app, 2).await;
    let json_client = |acting: &User, body: Value| {
        app.post(NEW_ITEM_ENDPOINT)
            .acting_as(acting)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .json(body)
    };

    let page = inertia_headers(app.get(NEW_ITEM_PAGE).acting_as(&admin)).await;
    page.assert_ok();
    let schema = page.json()["props"]["schema"].clone();
    assert_eq!(schema["page"]["back"], json!({"href": ITEMS_PAGE}));
    support::assert_valid("form", None, &schema);
    inertia_headers(app.get(NEW_ITEM_PAGE).acting_as(&viewer))
        .await
        .assert_status(403);

    let saved = json_client(&admin, json!({"values": {"name": "Widget"}})).await;
    saved.assert_ok();
    assert!(saved.header("location").is_none());
    let body = saved.json();
    support::assert_valid("form", Some("saveResponse"), &body);
    assert_eq!(body["status"], "created");
    assert_eq!(body["redirect"], ITEMS_PAGE);
    assert_eq!(body["model"]["label"], "Widget");
    assert!(body["message"].as_str().unwrap().contains("Widget"));

    let visit = inertia_headers(
        app.post(NEW_ITEM_ENDPOINT)
            .acting_as(&admin)
            .json(json!({"values": {"name": "Widget"}})),
    )
    .await;
    visit.assert_status(303);
    assert_eq!(visit.header("location"), Some(ITEMS_PAGE));

    // Invalid input: 422 for a JSON client, 303 back to the form's page for a visit.
    let invalid = json_client(&admin, json!({"values": {"name": ""}})).await;
    invalid.assert_status(422);
    support::assert_valid("validation-error", None, &invalid.json());
    let invalid = inertia_headers(
        app.post(NEW_ITEM_ENDPOINT)
            .acting_as(&admin)
            .json(json!({"values": {"name": ""}})),
    )
    .await;
    invalid.assert_status(303);
    assert_eq!(invalid.header("location"), Some(NEW_ITEM_PAGE));

    // The policy comes first: the viewer gets 403 even for invalid input.
    for body in [json!({"values": {"name": "Widget"}}), json!({"values": {}})] {
        json_client(&viewer, body).await.assert_status(403);
    }
    // A guest JSON client gets the framework's 401, not a save answer.
    app.post(NEW_ITEM_ENDPOINT)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .json(json!({"values": {"name": "Widget"}}))
        .await
        .assert_status(401);
}

/// Gap 10: the items table page sends its breadcrumbs and back link as `xk.page`.
#[laravel::test]
async fn the_items_table_sends_its_back_link() {
    let app = demo();
    let admin = user(&app, 1).await;
    let page = inertia_headers(app.get(crate::pages::ITEMS_PAGE).acting_as(&admin)).await;
    page.assert_ok();
    let chrome = &page.json()["props"]["xk"]["page"];
    assert_eq!(chrome["back"], json!({"href": "/dashboard"}));
    assert_eq!(chrome["breadcrumbs"][1], json!({"title": "Items"}));
    support::assert_valid("layout", Some("page"), chrome);
}

/// XIT-155: the item detail page takes its breadcrumbs from the registry, its own crumb
/// unlinked.
#[laravel::test]
async fn the_item_page_takes_its_breadcrumbs_from_the_registry() {
    let app = demo();
    let admin = user(&app, 1).await;
    let page = inertia_headers(app.get(crate::pages::item_page(1)).acting_as(&admin)).await;
    page.assert_ok();
    let schema = &page.json()["props"]["schema"];
    assert_eq!(
        schema["breadcrumbs"],
        json!([
            {"title": "Dashboard", "href": "/dashboard"},
            {"title": "Items", "href": crate::pages::ITEMS_PAGE},
            {"title": schema["title"]}
        ])
    );
}

/// RS-7: the items table's selection, bulk run and reveal. The viewer gets 403 everywhere
/// (table-level ability first); the admin's selection lives in their session; a run takes the
/// stored selection only; a reveal is audited, and a refused one returns no value.
#[laravel::test]
async fn selection_bulk_run_and_reveal_follow_the_protocol() {
    const BASE: &str = "/_xk/table/admin.items";
    let app = demo();
    let admin = user(&app, 1).await;
    let viewer = user(&app, 2).await;
    let post = |url: String, actor: &User, body: Value| {
        app.post(&url)
            .acting_as(actor)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .json(body)
    };

    // The table declares the targets.
    let page = app
        .get(crate::pages::ITEMS_PAGE)
        .acting_as(&admin)
        .header("Accept", "application/json")
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", ASSET_VERSION)
        .await
        .json();
    support::assert_valid("page", None, &page);
    let schema = &page["props"]["schema"];
    assert_eq!(schema["selectable"], json!(true));
    assert_eq!(schema["actions"][0]["key"], "publish");
    let row = &page["props"]["data"]["rows"][0]["cells"]["supplier"];
    assert_eq!(row["masked"], json!(true));
    assert!(!page.to_string().contains("+1202555010"));

    // 403 for the viewer, before the target and the body.
    for (url, body) in [
        (format!("{BASE}/selection"), json!({"op": "all"})),
        (format!("{BASE}/actions/publish"), json!({"fields": {}})),
        (format!("{BASE}/actions/nope"), json!([])),
        (
            format!("{BASE}/reveal"),
            json!({"key": 1, "column": "supplier"}),
        ),
    ] {
        let response = post(url, &viewer, body).await;
        response.assert_status(403);
        assert!(!response.text().contains("+1202555010"));
    }
    // 400 without the header (`RequireXitekitHeader`, before routing).
    app.post(format!("{BASE}/reveal"))
        .acting_as(&admin)
        .header("Accept", "application/json")
        .json(json!({"key": 1, "column": "supplier"}))
        .await
        .assert_status(400);

    // Selection: unknown keys are dropped, the state is kept in the admin's session.
    let added = post(
        format!("{BASE}/selection"),
        &admin,
        json!({"op": "add", "keys": [1, 3, 999]}),
    )
    .await;
    added
        .assert_ok()
        .assert_exact_json(json!({"count": 2, "showSelected": false}));
    support::assert_valid("selection", None, &added.json());
    let removed = post(
        format!("{BASE}/selection"),
        &admin,
        json!({"op": "remove", "keys": [3]}),
    )
    .with_cookies_from(&added)
    .await;
    removed.assert_exact_json(json!({"count": 1, "showSelected": false}));
    post(format!("{BASE}/selection"), &admin, json!({"op": "add"}))
        .await
        .assert_status(400);

    // The run takes the stored selection (item 1), never keys from the body.
    let run = post(
        format!("{BASE}/actions/publish"),
        &admin,
        json!({"fields": {"note": "x"}, "keys": [2, 3, 4], "background": false}),
    )
    .with_cookies_from(&removed)
    .await;
    run.assert_ok();
    support::assert_valid("command", Some("runStarted"), &run.json());
    let run_id = run.json()["runId"].as_str().unwrap().to_owned();
    assert!(
        run_id.len() >= 22,
        "a run id has 128 bits or more: {run_id}"
    );
    assert_eq!(
        run.json()["progress"],
        json!({"done": 1, "total": 1, "failed": 0, "finished": true})
    );
    let polled = app
        .get(format!("{BASE}/actions/runs/{run_id}"))
        .acting_as(&admin)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .with_cookies_from(&run)
        .await;
    polled
        .assert_ok()
        .assert_exact_json(json!({"done": 1, "total": 1, "failed": 0, "finished": true}));
    assert_eq!(polled.header("cache-control"), Some("no-store"));
    // D132: another login session of the same actor did not bind the run: the same bare 404
    // as an unknown run.
    app.get(format!("{BASE}/actions/runs/{run_id}"))
        .acting_as(&admin)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .await
        .assert_status(404);
    for url in ["/actions/runs/other", "/actions/runs/a.b"] {
        app.get(format!("{BASE}{url}"))
            .acting_as(&admin)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .with_cookies_from(&run)
            .await
            .assert_status(404);
    }
    post(
        format!("{BASE}/actions/unknown"),
        &admin,
        json!({"fields": {}}),
    )
    .await
    .assert_status(404);
    let long = "n".repeat(201);
    let invalid = post(
        format!("{BASE}/actions/publish"),
        &admin,
        json!({"fields": {"note": long}}),
    )
    .await;
    invalid.assert_status(422);
    assert_eq!(
        invalid.json()["errors"]["note"].as_array().map(Vec::len),
        Some(1)
    );
    post(
        format!("{BASE}/actions/publish"),
        &admin,
        json!({"fields": []}),
    )
    .await
    .assert_status(400);

    // Reveal: audited, schema-valid; unknown row and plain column 404, bad body 400.
    let before = crate::protocol::AUDIT_LOG.lock().unwrap().len();
    let revealed = post(
        format!("{BASE}/reveal"),
        &admin,
        json!({"key": 2, "column": "supplier"}),
    )
    .await;
    revealed
        .assert_ok()
        .assert_exact_json(json!({"value": {"number": "+12025550102", "country": "US"}}));
    support::assert_valid("reveal", None, &revealed.json());
    let log = crate::protocol::AUDIT_LOG.lock().unwrap().clone();
    assert_eq!(log.len(), before + 1);
    let entry = serde_json::to_value(log.last().unwrap()).unwrap();
    support::assert_valid("common", Some("auditEntry"), &entry);
    assert_eq!(entry["actor"], json!(1));
    assert_eq!(entry["key"], json!(2));
    assert_eq!(entry["column"], "supplier");
    for (body, status) in [
        (json!({"key": 999, "column": "supplier"}), 404),
        (json!({"key": 2, "column": "name"}), 404),
        (json!({"key": 2, "column": "price"}), 404),
        (json!({"key": 2}), 400),
        (json!({"key": "../2", "column": "supplier"}), 400),
    ] {
        let response = post(format!("{BASE}/reveal"), &admin, body.clone()).await;
        response.assert_status(status);
        assert!(!response.text().contains("+1202555010"), "{body}");
    }
    assert_eq!(crate::protocol::AUDIT_LOG.lock().unwrap().len(), before + 1);
}

/// D54–D56, D77: an item's detail page (blocks), its `archive` action and its lazy stat. The page validates
/// as sent; the action answers per client as a table action does, with the detail page as the
/// page; the lazy stat answers `statWidgetResponse`; the policy is checked on every call.
#[laravel::test]
async fn the_item_detail_page_follows_d54() {
    let app = demo();
    let admin = user(&app, 1).await;
    let viewer = user(&app, 2).await;

    let shown = inertia_headers(app.get("/admin/items/1"))
        .acting_as(&admin)
        .await;
    shown.assert_ok();
    let page = shown.json();
    support::assert_valid("page", None, &page);
    let schema = &page["props"]["schema"];
    assert_eq!(schema["kind"], "detail");
    assert_eq!(schema["endpoint"], "/_xk/items/1");
    assert_eq!(schema["status"]["text"], "Active");
    assert_eq!(schema["meta"][1]["name"], "price");
    assert_eq!(schema["blocks"][0]["items"][2]["value"]["masked"], true);
    assert_eq!(schema["blocks"][2]["url"], "/_xk/items/1/widgets/views");
    assert_eq!(schema["blocks"][3]["type"], "chart");
    // D77: the cost history entry is behind a permission nobody holds, so it is absent.
    let history = schema["blocks"][4]["items"].as_array().unwrap();
    assert_eq!(history.len(), 1);
    assert!(!schema.to_string().contains("Changed the cost"));
    assert!(page["props"].get("data").is_none());
    inertia_headers(app.get("/admin/items/1"))
        .acting_as(&viewer)
        .await
        .assert_status(403);
    inertia_headers(app.get("/admin/items/999"))
        .acting_as(&admin)
        .await
        .assert_status(404);

    let json_call = |url: &'static str| {
        app.post(url)
            .acting_as(&admin)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
    };
    let done = json_call("/_xk/items/1/buttons/archive")
        .json(json!({}))
        .await;
    done.assert_ok();
    support::assert_valid("command", Some("buttonResponse"), &done.json());
    json_call("/_xk/items/1/buttons/delete")
        .json(json!({}))
        .await
        .assert_status(404);
    let refused = json_call("/_xk/items/3/buttons/archive")
        .json(json!({}))
        .await;
    refused.assert_status(422);
    assert!(refused.json()["errors"]["archive"].is_array());
    // A document request is 400; an Inertia visit lands on the detail page, whatever `return`
    // names elsewhere, with the refusal under the command key.
    app.post("/_xk/items/1/buttons/archive")
        .acting_as(&admin)
        .json(json!({}))
        .await
        .assert_status(400);
    let visit = inertia_headers(app.post("/_xk/items/3/buttons/archive"))
        .acting_as(&admin)
        .json(json!({"return": "/admin/items?sort=name"}))
        .await;
    visit.assert_status(303);
    assert_eq!(visit.header("location"), Some("/admin/items/3"));
    let next = inertia_headers(app.get("/admin/items/3"))
        .acting_as(&admin)
        .with_cookies_from(&visit)
        .await;
    let page = next.json();
    support::assert_valid("page", None, &page);
    assert!(page["props"]["errors"]["archive"].is_string(), "{page}");

    let views = app
        .get("/_xk/items/1/widgets/views")
        .acting_as(&admin)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .await;
    views.assert_ok();
    let body = views.json();
    support::assert_valid("dashboard", Some("statWidgetResponse"), &body);
    assert_eq!(body["value"], 125);
    app.get("/_xk/items/1/widgets/views")
        .acting_as(&viewer)
        .header("X-Xitekit", "1")
        .await
        .assert_status(403);
}

/// RS-8: the new-item form sends its `async_select`, `money`, `datetime` and `phone` fields as
/// the field schema says, and the `brand_id` options answer per the options protocol: 400
/// without `X-Xitekit: 1`, 404 for a name that is not a field's options, 403 for the viewer.
#[laravel::test]
async fn the_new_item_form_serves_its_field_options() {
    let app = demo();
    let admin = user(&app, 1).await;
    let viewer = user(&app, 2).await;
    let page = inertia_headers(app.get(crate::pages::NEW_ITEM_PAGE))
        .acting_as(&admin)
        .await
        .json();
    support::assert_valid("page", None, &page);
    let fields = page["props"]["schema"]["fields"].as_array().unwrap();
    let types: Vec<&str> = fields.iter().map(|f| f["type"].as_str().unwrap()).collect();
    assert_eq!(
        types,
        ["text", "async_select", "money", "datetime", "phone", "file"]
    );
    assert_eq!(fields[2]["min"], "0.00");

    let options = |url: &'static str| {
        app.get(url)
            .acting_as(&admin)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
    };
    let found = options("/_xk/form/admin.item/options/brand?search=glo&values[name]=x").await;
    found.assert_ok();
    let body = found.json();
    support::assert_valid("options", None, &body);
    assert_eq!(body["items"][0]["label"], "Globex");
    options("/_xk/form/admin.item/options/brand_id")
        .await
        .assert_status(404);
    app.get("/_xk/form/admin.item/options/brand")
        .acting_as(&admin)
        .await
        .assert_status(400);
    app.get("/_xk/form/admin.item/options/brand")
        .acting_as(&viewer)
        .header("X-Xitekit", "1")
        .await
        .assert_status(403);
}

/// D59: the new-item form loads as a bare form for a modal (`GET /_xk/form/admin.item`), with
/// allowed fill values; 400 without `X-Xitekit: 1`, 404 for a key (the form only creates) or a
/// broken key, 403 for the viewer. A JSON save is `200 saveResponse`, never a `303`.
#[laravel::test]
async fn the_new_item_form_loads_and_saves_as_a_modal_d59() {
    let app = demo();
    let admin = user(&app, 1).await;
    let viewer = user(&app, 2).await;
    let load = |url: &'static str| {
        app.get(url)
            .acting_as(&admin)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
    };
    let loaded =
        load("/_xk/form/admin.item?fill[name]=Preset&fill[nope]=x&fill[a.b]=y&fill[price]=3").await;
    loaded.assert_ok();
    let form = loaded.json();
    support::assert_valid("form", None, &form);
    assert_eq!(form["id"], "admin.item");
    assert_eq!(form["values"]["name"], "Preset");
    assert!(form["values"].get("nope").is_none());
    assert_ne!(
        form["values"]["price"], "3",
        "a money value is an object, never a fill string"
    );
    assert!(form.get("component").is_none(), "a bare form, not a page");
    // A filled brand gets its label through the brands scope; an id it does not list, none.
    let brand = |form: &serde_json::Value| {
        form["fields"]
            .as_array()
            .and_then(|fields| fields.iter().find(|field| field["name"] == "brand_id"))
            .cloned()
            .unwrap_or_default()
    };
    let filled = load("/_xk/form/admin.item?fill[brand_id]=2").await.json();
    assert_eq!(
        brand(&filled)["selected"],
        serde_json::json!([{"value": 2, "label": "Globex"}])
    );
    let unknown = load("/_xk/form/admin.item?fill[brand_id]=99").await.json();
    assert_eq!(brand(&unknown)["selected"], serde_json::json!([]));
    load("/_xk/form/admin.item?key=12").await.assert_status(404);
    load("/_xk/form/admin.item?key=..").await.assert_status(404);
    app.get("/_xk/form/admin.item")
        .acting_as(&admin)
        .await
        .assert_status(400);
    app.get("/_xk/form/admin.item")
        .acting_as(&viewer)
        .header("X-Xitekit", "1")
        .await
        .assert_status(403);

    let saved = app
        .post("/_xk/form/admin.item")
        .acting_as(&admin)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .json(serde_json::json!({"values": {"name": "Modal"}}))
        .await;
    saved.assert_ok();
    support::assert_valid("form", Some("saveResponse"), &saved.json());
}

/// D69: the new-item form's `manual` field uploads one file per call and the save consumes
/// the token once. The field answers first (404), then the policy (403) and the file (422),
/// and the token is `no-store` (D128).
#[laravel::test(app = demo)]
async fn the_new_item_form_uploads_a_manual_d69(app: Application) {
    use laravel::http::client::Attachment;

    let disk = laravel::storage::fake("local").expect("a fake disk");
    let admin = user(&app, 1).await;
    let viewer = user(&app, 2).await;
    let upload = |acting: &User, name: &str, file: Attachment| {
        app.post(format!("/_xk/form/admin.item/upload/{name}"))
            .acting_as(acting)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .attach("file", file)
    };
    let csv = || Attachment::from_data(b"sku,qty\nA-1,2\n".to_vec(), "stock.csv");

    upload(&viewer, "name", csv()).await.assert_status(404);
    upload(&viewer, "manual", csv()).await.assert_status(403);
    upload(&admin, "name", csv()).await.assert_status(404);
    upload(&admin, "manual", Attachment::fake_image("photo.png", 4, 4))
        .await
        .assert_status(422)
        .assert_exact_json(json!({
            "message": xitekit_laravel_rust::UPLOAD_TYPE_MESSAGE,
            "errors": {"manual": [xitekit_laravel_rust::UPLOAD_TYPE_MESSAGE]},
        }));

    let uploaded = upload(&admin, "manual", csv()).await;
    uploaded.assert_status(201);
    assert_eq!(uploaded.header("cache-control"), Some("no-store"));
    let body = uploaded.json();
    support::assert_valid("upload", None, &body);
    assert_eq!(body["name"], "stock.csv");
    let token = body["token"].as_str().expect("a token").to_owned();

    let save = |value: Value| {
        app.post(crate::pages::NEW_ITEM_ENDPOINT)
            .acting_as(&admin)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .with_cookies_from(&uploaded)
            .json(json!({"values": {"name": "Widget", "manual": value}}))
    };
    let saved = save(json!({"token": token})).await;
    saved.assert_ok();
    assert!(saved.json()["message"].as_str().unwrap().contains("manual"));
    let left: Vec<String> = {
        use laravel::stream::TryStreamExt;
        disk.files(xitekit_laravel_rust::UPLOAD_DIRECTORY)
            .try_collect()
            .await
            .expect("listed")
    };
    assert!(left.is_empty(), "the demo deletes a consumed upload");
    save(json!({"token": token}))
        .await
        .assert_status(422)
        .assert_exact_json(json!({
            "message": xitekit_laravel_rust::UPLOAD_REFUSED_MESSAGE,
            "errors": {"manual": [xitekit_laravel_rust::UPLOAD_REFUSED_MESSAGE]},
        }));
    save(Value::Null).await.assert_ok();
}

/// XIT-154: every response carries the security headers, with a fresh CSP nonce per request;
/// pages are never cached.
#[laravel::test]
async fn every_response_carries_the_security_headers() {
    let app = demo();
    let mut nonces = Vec::new();
    for request in [
        app.get("/login").header("Accept", "text/html"),
        inertia_headers(app.get("/login")),
        app.get("/no-such-page").header("Accept", "text/html"),
        // Refused before routing (D24): no route group runs.
        app.get("/_xk/table/items")
            .header("Accept", "application/json"),
    ] {
        let response = request.await;
        let csp = response
            .header("content-security-policy")
            .unwrap()
            .to_owned();
        assert!(csp.contains("'strict-dynamic'"), "{csp}");
        assert!(csp.contains("frame-ancestors 'none'"), "{csp}");
        assert!(csp.contains("object-src 'none'"), "{csp}");
        nonces.push(csp);
        // The D24 refusal sets `no-store` itself (a refusal of a `/_xk/` call, D245, D246).
        let cache = if response.status() == 400 {
            "no-store"
        } else {
            "no-store, private"
        };
        assert_eq!(response.header("cache-control"), Some(cache));
        assert_eq!(response.header("x-frame-options"), Some("DENY"));
        assert_eq!(response.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(response.header("referrer-policy"), Some("same-origin"));
        assert_eq!(
            response.header("strict-transport-security"),
            Some(xitekit_laravel_rust::DEFAULT_HSTS)
        );
    }
    nonces.dedup();
    assert_eq!(nonces.len(), 4, "a new nonce per request");
}

/// The demo with the catalog tables migrated into a fresh database of the test matrix.
async fn catalog_demo(directory: &std::path::Path) -> Application {
    use laravel::testing::MakesConsoleRequests;
    let database = xitekit_laravel_rust::testing::TestDatabase::create(directory).await;
    let app = database
        .configure(
            crate::app_with(Some(crate::DemoOptions::default()))
                .for_testing(env!("CARGO_MANIFEST_DIR")),
        )
        .create();
    app.command("migrate --no-interaction")
        .await
        .assert_successful();
    app
}

/// XIT-162: the catalog form's sources are `ModelOptions`: the field and the source agree,
/// models depend on the brand, and the viewer is refused before any query.
#[laravel::test]
async fn the_catalog_form_serves_model_options() {
    let directory = tempfile::TempDir::new().unwrap();
    let app = catalog_demo(directory.path()).await;
    let admin = user(&app, 1).await;
    let viewer = user(&app, 2).await;
    let form = crate::catalog::catalog_form();
    for (name, source) in [
        ("brand_id", crate::catalog::brands()),
        ("model_ids", crate::catalog::models()),
    ] {
        let field = form.fields.iter().find(|field| field.name == name).unwrap();
        xitekit_laravel_rust::testing::assert_field_source(field, &source);
    }
    let page = inertia_headers(app.get(crate::catalog::CATALOG_PAGE))
        .acting_as(&admin)
        .await
        .json();
    support::assert_valid("page", None, &page);

    let options = |url: &str| {
        app.get(format!("/_xk/form/admin.catalog/options/{url}"))
            .acting_as(&admin)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
    };
    let brands = options("brands?search=ukr").await.json();
    support::assert_valid("options", None, &brands);
    let labels = |body: &Value| -> Vec<String> {
        body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["label"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(labels(&brands), ["Acme", "Initech"]);
    let models = options("models?search=ac-&values[brand_id][]=1&values[brand_id][]=2")
        .await
        .json();
    assert_eq!(labels(&models), ["Roadster", "Tourer"]);
    // No brand, an unknown brand, or a term below `min_search`: empty items.
    for url in [
        "models",
        "models?values[brand_id]=99",
        "models?search=a&values[brand_id]=1",
    ] {
        assert_eq!(options(url).await.json()["items"], json!([]), "{url}");
    }
    app.get("/_xk/form/admin.catalog/options/brands")
        .acting_as(&viewer)
        .header("X-Xitekit", "1")
        .await
        .assert_status(403);
    options("model_ids").await.assert_status(404);
    app.get("/_xk/form/admin.catalog/options/model_ids")
        .acting_as(&viewer)
        .header("X-Xitekit", "1")
        .await
        .assert_status(404);
}

/// XIT-162: the category edit form picks its parent from a tree without the category's own
/// subtree; paths label the options and the stored parent; archived categories are out of
/// scope (`404` for their edit form).
#[laravel::test]
async fn the_category_form_picks_a_parent_from_the_tree() {
    let directory = tempfile::TempDir::new().unwrap();
    let app = catalog_demo(directory.path()).await;
    let admin = user(&app, 1).await;
    let field = crate::catalog::category_form(2).fields.remove(0);
    xitekit_laravel_rust::testing::assert_field_source(
        &field,
        &crate::catalog::categories().exclude_subtree([2]),
    );
    app.scope(async || {
        xitekit_laravel_rust::testing::assert_tree_source(&crate::catalog::categories()).await;
    })
    .await;
    let page = inertia_headers(app.get("/admin/categories/3/edit"))
        .acting_as(&admin)
        .await
        .json();
    support::assert_valid("page", None, &page);
    let selected = &page["props"]["schema"]["fields"][0]["selected"];
    assert_eq!(selected[0]["label"], "Cars");
    assert_eq!(selected[0]["description"], "Vehicles");

    let options = |url: &str| {
        app.get(format!("/_xk/form/admin.category/{url}"))
            .acting_as(&admin)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
    };
    let body = options("2/options/parents").await.json();
    support::assert_valid("options", None, &body);
    // Cars (2) cannot pick itself, Sedans or Coupes; Archive is out of scope.
    let items: Vec<(i64, i64)> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["value"].as_i64().unwrap(),
                item["depth"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(items, [(1, 0), (5, 1)]);
    let search = options("4/options/parents?search=sedan").await.json();
    assert_eq!(search["items"][2]["description"], "Vehicles / Cars");
    options("6/options/parents").await.assert_status(404);
    // The order (D94, D102): the record (path id and any sent `key`, which must be the same
    // record) is 404, then the ability (403 for the viewer, whatever the name), then the
    // options name.
    let viewer = user(&app, 2).await;
    options("2/options/parent_id").await.assert_status(404);
    options("2/options/parents?key=2").await.assert_status(200);
    for key in ["4", "6", "999", "..", "2&key=2"] {
        options(&format!("2/options/parents?key={key}"))
            .await
            .assert_status(404);
    }
    for (path, status) in [
        ("2/options/parents", 403),
        ("2/options/parent_id", 403),
        ("6/options/parents", 404),
        ("2/options/parents?key=6", 404),
    ] {
        app.get(format!("/_xk/form/admin.category/{path}"))
            .acting_as(&viewer)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .await
            .assert_status(status);
    }
    app.get("/admin/categories/2/edit")
        .acting_as(&viewer)
        .header("Accept", "application/json")
        .await
        .assert_status(403);
    app.get("/admin/categories/6/edit")
        .acting_as(&admin)
        .header("Accept", "application/json")
        .await
        .assert_status(404);
}

/// D78: the dashboard's charts follow access. The viewer gets the public bar chart only (the
/// live price chart and its URL are absent), and the chart endpoint re-checks the policy on
/// every request, refreshes included: 403 for the viewer, 401 for a guest, figures for the
/// admin with a private cache of the refresh interval.
#[laravel::test]
async fn charts_follow_access_on_the_page_and_on_every_refresh() {
    let app = demo();
    let admin = user(&app, 1).await;
    let viewer = user(&app, 2).await;
    let page = |user: &User| {
        let request = app.get("/dashboard").acting_as(user);
        async move {
            let response = inertia_headers(request).await;
            response.assert_ok();
            response.json()
        }
    };
    let charts = |page: &Value| -> Vec<Value> {
        page["props"]["schema"]["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|widget| widget["type"] == "chart")
            .cloned()
            .collect()
    };
    let admin_page = page(&admin).await;
    support::assert_valid("page", None, &admin_page);
    let ids: Vec<Value> = charts(&admin_page)
        .iter()
        .map(|c| c["id"].clone())
        .collect();
    assert_eq!(ids, [json!("items-by-status"), json!("price-trend")]);
    let live = &charts(&admin_page)[1];
    assert_eq!(live["refreshMs"], 60_000);
    assert_eq!(live["url"], crate::pages::PRICE_TREND_URL);
    assert!(live.get("data").is_none());

    let viewer_page = page(&viewer).await;
    support::assert_valid("page", None, &viewer_page);
    let ids: Vec<Value> = charts(&viewer_page)
        .iter()
        .map(|c| c["id"].clone())
        .collect();
    assert_eq!(ids, [json!("items-by-status")]);
    assert!(
        !viewer_page
            .to_string()
            .contains(crate::pages::PRICE_TREND_URL)
    );

    let call = |request: laravel::testing::TestRequest| {
        request
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
    };
    let denied = call(app.get(crate::pages::PRICE_TREND_URL).acting_as(&viewer)).await;
    denied.assert_status(403);
    assert!(!denied.json().to_string().contains("series"));
    let guest = call(app.get(crate::pages::PRICE_TREND_URL)).await;
    assert_eq!(guest.status().as_u16(), 401);

    for _refresh in 0..2 {
        let answer = call(app.get(crate::pages::PRICE_TREND_URL).acting_as(&admin)).await;
        answer.assert_ok();
        let body = answer.json();
        support::assert_valid("dashboard", Some("chartWidgetResponse"), &body);
        assert_eq!(body["labels"].as_array().unwrap().len(), 7);
        assert_eq!(body["series"][0]["values"][0], 42);
        assert_eq!(answer.header("cache-control"), Some("no-store"));
    }
}

/// D106: a reset-link request answers a JSON client without flashing anything, so the next
/// visit of the forgot page shows no toast; an Inertia visit gets one `success` toast.
#[laravel::test]
async fn a_json_reset_link_request_flashes_nothing() {
    let app = demo();
    let body = json!({"values": {"email": "nobody@example.net"}});
    let answer = app
        .post(xitekit_core::auth::FORGOT)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .json(&body)
        .await;
    answer.assert_ok();
    assert_eq!(answer.json()["message"], json!(crate::pages::FORGOT_SENT));
    let next = inertia_headers(app.get(crate::pages::FORGOT_PAGE))
        .with_cookies_from(&answer)
        .await;
    next.assert_ok();
    let notify = &next.json()["props"]["xk"]["notify"];
    assert!(notify.is_null() || notify == &json!([]), "{notify}");

    let visit = inertia_headers(app.post(xitekit_core::auth::FORGOT).json(&body)).await;
    visit.assert_status(303);
    let next = inertia_headers(app.get(crate::pages::FORGOT_PAGE))
        .with_cookies_from(&visit)
        .await;
    let notify = &next.json()["props"]["xk"]["notify"];
    assert_eq!(notify.as_array().map(Vec::len), Some(1), "{notify}");
    assert_eq!(notify[0]["type"], json!("success"));
    assert_eq!(notify[0]["message"], json!(crate::pages::FORGOT_SENT));
}

/// A reset whose input is invalid keeps its link (`/reset-password/{token}?email=`), so the user fixes
/// the password without reopening the mail; a wrong token goes to the token-less page (D106).
#[laravel::test]
async fn an_invalid_reset_input_keeps_the_link() {
    let app = demo();
    let mismatched = inertia_headers(app.post(xitekit_core::auth::RESET).json(json!({
        "values": {"token": "tok-123", "email": "viewer@example.test",
                   "password": "Fresh-Pass-6390", "password_confirmation": "Other-Pass-6390"}
    })))
    .await;
    mismatched.assert_status(303);
    assert_eq!(
        mismatched.header("location"),
        Some("/reset-password/tok-123?email=viewer%40example.test")
    );
    let wrong = inertia_headers(app.post(xitekit_core::auth::RESET).json(json!({
        "values": {"token": "tok-123", "email": "viewer@example.test",
                   "password": "Fresh-Pass-6390", "password_confirmation": "Fresh-Pass-6390"}
    })))
    .await;
    wrong.assert_status(303);
    assert_eq!(wrong.header("location"), Some(crate::pages::RESET_PAGE));
    let next = inertia_headers(app.get(crate::pages::RESET_PAGE))
        .with_cookies_from(&wrong)
        .await;
    next.assert_ok();
    assert_eq!(
        next.json()["props"]["errors"],
        json!({"email": crate::pages::RESET_INVALID})
    );
}

/// D107: a sign-up never signs in, never touches an existing account (a fixed demo user
/// included), replaces a pending sign-up of the same email in any letter case, and a signed-in
/// actor cannot sign up.
#[laravel::test]
async fn a_sign_up_never_signs_in_or_changes_an_account() {
    let app = demo();
    let sign_up = |email: &str, name: &str| {
        app.post(xitekit_core::auth::REGISTER)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .json(json!({"values": {"email": email, "name": name,
                                    "password": "Join-Pass-7154", "password_confirmation": "Join-Pass-7154"}}))
    };
    let users = app
        .scope(async || laravel::container::resolve::<crate::users::DemoUsers>().await)
        .await
        .unwrap();

    let existing = sign_up("admin@example.test", "Someone Else").await;
    existing.assert_ok();
    assert_eq!(
        existing.json()["message"],
        json!(crate::pages::REGISTER_SENT)
    );
    let admin = user(&app, 1).await;
    assert_eq!(admin.name, "Demo Admin");
    assert!(users.pending().is_empty());

    let first = sign_up("new@example.net", "First").await;
    first.assert_ok();
    sign_up("NEW@example.net", "Second").await.assert_ok();
    assert_eq!(
        users.pending(),
        vec![("NEW@example.net".to_owned(), "Second".to_owned())]
    );
    let home = inertia_headers(app.get("/dashboard"))
        .with_cookies_from(&first)
        .await;
    assert_eq!(home.status().as_u16(), 302, "the sign-up signed in");
    let pending = app
        .post(xitekit_core::auth::LOGIN)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .json(json!({"values": {"email": "new@example.net", "password": "Join-Pass-7154"}}))
        .await;
    pending.assert_status(422);

    let signed_in = sign_up("other@example.net", "Other")
        .acting_as(&admin)
        .await;
    // `RedirectIfAuthenticated` sends the actor home (D22: `{redirect}` to a JSON client).
    assert!(
        signed_in.json().get("message").is_none(),
        "{}",
        signed_in.text()
    );
    assert!(
        users
            .pending()
            .iter()
            .all(|(email, _)| email != "other@example.net")
    );
}

/// D125: the head of the first visit's HTML and `X-Robots-Tag`.
#[laravel::test]
async fn pages_render_their_head_and_are_not_indexed() {
    let app = demo();
    let admin = user(&app, 1).await;
    let first = app
        .get("/dashboard")
        .acting_as(&admin)
        .header("Accept", "text/html")
        .await;
    first.assert_ok();
    assert_eq!(first.header("x-robots-tag"), Some("noindex, nofollow"));
    let html = first.text();
    for tag in [
        "<title data-xk-default=\"xitekit demo\">Dashboard · xitekit demo</title>",
        "<meta name=\"description\" content=\"Key figures of the demo catalog.\" data-xk-head>",
        "<meta name=\"theme-color\" content=\"#ffffff\" media=\"(prefers-color-scheme: light)\" data-xk-head>",
        "<meta name=\"theme-color\" content=\"#0b0b10\" media=\"(prefers-color-scheme: dark)\" data-xk-head>",
        "<meta name=\"robots\" content=\"noindex, nofollow\" data-xk-head>",
    ] {
        assert!(html.contains(tag), "{tag}: {html}");
    }
    assert!(!html.contains("og:"), "{html}");

    // The Inertia visit carries the head in `xk`, and the header.
    let visit = inertia_headers(app.get("/dashboard").acting_as(&admin)).await;
    assert_eq!(visit.header("x-robots-tag"), Some("noindex, nofollow"));
    let page = visit.json();
    assert_eq!(
        page["props"]["xk"]["head"],
        json!({"title": "Dashboard", "appName": "xitekit demo", "description": "Key figures of the demo catalog.",
               "themeColor": {"light": "#ffffff", "dark": "#0b0b10"}})
    );
    support::assert_valid("page", None, &page);

    // A partial reload carries no `xk`, and is never indexed either.
    let partial = inertia_headers(app.get(crate::pages::ITEMS_PAGE).acting_as(&admin))
        .header("X-Inertia-Partial-Component", "Xitekit")
        .header("X-Inertia-Partial-Data", "data")
        .await;
    partial.assert_ok();
    assert!(partial.json()["props"].get("xk").is_none());
    assert_eq!(partial.header("x-robots-tag"), Some("noindex, nofollow"));

    // An auth page: noindex whatever the layout, title from the form.
    let login = app.get("/login").header("Accept", "text/html").await;
    login.assert_ok();
    assert_eq!(login.header("x-robots-tag"), Some("noindex, nofollow"));
    assert!(
        login
            .text()
            .contains("<meta name=\"robots\" content=\"noindex, nofollow\" data-xk-head>")
    );

    // Every `/_xk/` answer, the D24 400 for a call without `X-Xitekit` included.
    let refused = app
        .get("/_xk/nothing-here")
        .header("Accept", "application/json")
        .await;
    assert_eq!(refused.header("x-robots-tag"), Some("noindex, nofollow"));
}

/// D120 item 1: the models table loads every brand of the page in one query, so a page of 1
/// row and a page of 4 run the same number of queries, with and without `include=brand`.
/// Item 2: only the plain-JSON call reads `include`; the brand record comes per row key and
/// what is not offered lands in `meta.ignored`.
#[laravel::test]
async fn the_models_table_loads_relations_per_page_and_answers_include() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let directory = tempfile::TempDir::new().unwrap();
    let app = catalog_demo(directory.path()).await;
    let admin = user(&app, 1).await;
    let viewer = user(&app, 2).await;
    let queries = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&queries);
    app.scope(async move || {
        laravel::db::listen(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        });
    })
    .await;
    let call = |url: String| {
        app.get(format!("{}{url}", crate::catalog::MODELS_ENDPOINT))
            .acting_as(&admin)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
    };
    let mut counts = Vec::new();
    for query in [
        "perPage=1",
        "perPage=4",
        "perPage=1&include=brand",
        "perPage=4&include=brand",
    ] {
        let before = queries.load(Ordering::SeqCst);
        let body = call(format!("?{query}")).await.assert_status(200).json();
        counts.push(queries.load(Ordering::SeqCst) - before);
        support::assert_valid("table-data", None, &body);
        let rows = body["rows"].as_array().unwrap().len();
        assert_eq!(
            rows,
            if query.contains("perPage=1") { 1 } else { 4 },
            "{query}"
        );
    }
    assert!(counts[0] > 0, "the listener counts queries");
    assert_eq!(counts[0], counts[1], "queries: {counts:?}");
    assert_eq!(counts[2], counts[3], "queries: {counts:?}");

    let body = call("?perPage=4&include=seller,%20brand,brand,bad%20name".into())
        .await
        .json();
    support::assert_valid("table-data", None, &body);
    assert_eq!(
        body["included"]["brand"]["3"],
        json!({"key": 2, "cells": {"name": {"v": "Globex"}, "country": {"v": "Poland"}}})
    );
    assert_eq!(
        body["rows"][2]["cells"]["brand"],
        json!({"v": "Globex", "id": 2})
    );
    assert_eq!(body["included"]["brand"].as_object().unwrap().len(), 4);
    assert_eq!(
        body["meta"]["ignored"],
        json!([
            {"param": "include", "value": "seller", "reason": "unknown"},
            {"param": "include", "reason": "unknown"},
        ])
    );
    // No `include` read: an Inertia visit or a bare `include[]`.
    let body = call("?include[]=brand".into())
        .await
        .assert_status(200)
        .json();
    assert!(body.get("included").is_none());
    assert_eq!(body["meta"]["ignored"], json!([]));
    let body = app
        .get(format!("{}?include=brand", crate::catalog::MODELS_ENDPOINT))
        .acting_as(&admin)
        .header("X-Inertia", "true")
        .header("X-Xitekit", "1")
        .await
        .assert_status(200)
        .json();
    assert!(body.get("included").is_none());
    assert_eq!(body["meta"]["ignored"], json!([]));
    // D188: any `X-Inertia` header is a visit for the framework, so `include` stays unread.
    let body = app
        .get(format!("{}?include=brand", crate::catalog::MODELS_ENDPOINT))
        .acting_as(&admin)
        .header("X-Inertia", "TRUE")
        .header("X-Xitekit", "1")
        .await
        .assert_status(200)
        .json();
    assert!(body.get("included").is_none());
    assert_eq!(body["meta"]["ignored"], json!([]));
    app.get(crate::catalog::MODELS_ENDPOINT)
        .acting_as(&viewer)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .await
        .assert_status(403);
}

/// D127: an HTTP error of a page GET is the `XitekitError` page with generic, closed props and
/// the request's support id; JSON clients keep the error body.
#[laravel::test]
async fn page_errors_are_the_error_page() {
    let app = demo();
    let admin = user(&app, 1).await;
    let visit = inertia_headers(app.get("/admin/items/999999").acting_as(&admin))
        .header("X-Request-Id", "req-42")
        .await;
    visit.assert_status(404);
    let page = visit.json();
    support::assert_valid("page", Some("errorPage"), &page);
    assert_eq!(page["component"], "XitekitError");
    assert_eq!(page["props"]["status"], 404);
    assert_eq!(page["props"]["message"], "Not Found");
    assert_eq!(page["props"]["reference"], "req-42");
    assert!(page["props"]["xk"].is_object(), "{page}");

    let first = app
        .get("/admin/items/999999")
        .acting_as(&admin)
        .header("Accept", "text/html")
        .header("X-Request-Id", "at Kernel.php:42")
        .await;
    first.assert_status(404);
    let html = first.text();
    assert!(html.contains("XitekitError"), "{html}");
    assert!(!html.contains("Kernel.php"), "{html}");

    // An unknown URL reaches the web fallback, inside the Inertia middleware.
    let unknown = inertia_headers(app.get("/no-such-page").acting_as(&admin)).await;
    unknown.assert_status(404);
    assert_eq!(unknown.json()["component"], "XitekitError");

    app.get("/admin/items/999999")
        .acting_as(&admin)
        .header("Accept", "application/json")
        .await
        .assert_status(404)
        .assert_exact_json(json!({"message": "Not Found"}));
}

/// D132: the run channel only for the actor and login session that started the run; every
/// answer of the channel auth endpoint is exactly `no-store` (`ChannelAuthNoStore`).
#[laravel::test]
async fn run_channels_are_bound_to_the_login_session() {
    let app = crate::app_with(Some(crate::DemoOptions::default()))
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("BROADCAST_CONNECTION", "reverb"),
            ("REVERB_APP_ID", "demo"),
            ("REVERB_APP_KEY", "demo-key"),
            ("REVERB_APP_SECRET", "demo-secret"),
        ])
        .create();
    let admin = user(&app, 1).await;
    const BASE: &str = "/_xk/table/admin.items";
    let selected = app
        .post(format!("{BASE}/selection"))
        .acting_as(&admin)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .json(json!({"op": "add", "keys": [1]}))
        .await;
    let run = app
        .post(format!("{BASE}/actions/publish"))
        .acting_as(&admin)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .with_cookies_from(&selected)
        .json(json!({"fields": {}}))
        .await;
    run.assert_ok();
    let channel = format!("private-xk.run.{}", run.json()["runId"].as_str().unwrap());
    let body = json!({"socket_id": "13.27", "channel_name": channel});

    let granted = app
        .post("/broadcasting/auth")
        .acting_as(&admin)
        .header("Accept", "application/json")
        .with_cookies_from(&run)
        .json(body.clone())
        .await;
    granted.assert_ok();
    assert_eq!(granted.header("cache-control"), Some("no-store"));
    for refused in [
        // Another login session of the same actor.
        app.post("/broadcasting/auth")
            .acting_as(&admin)
            .header("Accept", "application/json")
            .json(body.clone())
            .await,
        // A run nobody started.
        app.post("/broadcasting/auth")
            .acting_as(&admin)
            .header("Accept", "application/json")
            .with_cookies_from(&run)
            .json(json!({"socket_id": "13.27", "channel_name": "private-xk.run.AAAAAAAAAAAAAAAAAAAAAAAA"}))
            .await,
        // A guest.
        app.post("/broadcasting/auth")
            .header("Accept", "application/json")
            .json(body.clone())
            .await,
    ] {
        refused.assert_status(403);
        assert_eq!(refused.header("cache-control"), Some("no-store"));
    }
}

/// D134: the detail page carries a signed URL of the item's manual and goes out exactly
/// `no-store`; the media route verifies the signature (actor, login session, lifetime) before
/// the policy and the scope, and answers every refusal with the same bare 404.
#[laravel::test]
async fn item_manuals_are_served_through_signed_urls() {
    let app = demo();
    let admin = user(&app, 1).await;
    let viewer = user(&app, 2).await;

    let shown = inertia_headers(app.get("/admin/items/1"))
        .acting_as(&admin)
        .await;
    shown.assert_ok();
    assert_eq!(shown.header("cache-control"), Some("no-store"));
    let page = shown.json();
    support::assert_valid("page", None, &page);
    let manual = &page["props"]["schema"]["blocks"][0]["items"][3];
    assert_eq!(manual["name"], "manual");
    let url = manual["value"]["href"].as_str().unwrap().to_owned();
    assert!(url.starts_with("/media/item-manuals/1?expires="), "{url}");
    assert!(url.contains("&signature="), "{url}");

    let served = app
        .get(&url)
        .acting_as(&admin)
        .with_cookies_from(&shown)
        .await;
    served.assert_ok();
    assert_eq!(served.header("content-type"), Some("text/plain"));
    assert_eq!(served.header("cache-control"), Some("no-store"));
    assert_eq!(served.header("referrer-policy"), Some("no-referrer"));
    assert_eq!(served.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(
        served.header("content-disposition"),
        Some("attachment; filename=\"item-1-manual.txt\"")
    );
    assert!(served.text().contains("synthetic demo file"));
    let csp = served.header("content-security-policy").unwrap();
    assert!(csp.contains("sandbox; default-src 'none'"), "{csp}");
    assert_eq!(
        served.header("cross-origin-resource-policy"),
        Some("same-origin")
    );
    let head = app
        .request(laravel::http::Method::HEAD, &url)
        .acting_as(&admin)
        .with_cookies_from(&shown)
        .await;
    head.assert_ok();
    assert!(head.text().is_empty());

    let tampered = url.replace("/item-manuals/1?", "/item-manuals/2?");
    let refusals = [
        // Another item under the same signature.
        app.get(&tampered)
            .acting_as(&admin)
            .with_cookies_from(&shown)
            .await,
        // No signature.
        app.get("/media/item-manuals/1")
            .acting_as(&admin)
            .with_cookies_from(&shown)
            .await,
        // An extra query parameter.
        app.get(format!("{url}&x=1"))
            .acting_as(&admin)
            .with_cookies_from(&shown)
            .await,
        // Another login session of the same actor.
        app.get(&url).acting_as(&admin).await,
        // Another actor in the same session.
        app.get(&url)
            .acting_as(&viewer)
            .with_cookies_from(&shown)
            .await,
        // Another actor.
        app.get(&url).acting_as(&viewer).await,
        // A guest: the same 404, never a redirect to the login page.
        app.get(&url).await,
    ];
    for refused in refusals {
        refused.assert_status(404);
        assert_eq!(refused.header("cache-control"), Some("no-store"));
        assert!(refused.text().is_empty(), "a bare 404");
    }
}

/// A stale CSRF token is `419` with the framework's header through the demo's whole error
/// stack (`csrf_errors` next to `ErrorPages`), for a JSON call, an Inertia submit and a row
/// command; it is never the `XitekitError` page, and a refused ability stays `403`.
#[laravel::test]
async fn a_cross_site_submit_without_a_csrf_token_is_419() {
    let app = demo();
    let admin = user(&app, 1).await;

    let login = inertia_headers(app.post(xitekit_core::auth::LOGIN))
        .header("sec-fetch-site", "cross-site")
        .json(json!({"values": {"email": "admin@example.test", "password": SUBMITTED}}))
        .await;
    login.assert_status(419);
    assert_eq!(login.header("x-csrf-error"), Some("token-mismatch"));
    assert!(!login.text().contains("XitekitError"), "{}", login.text());
    assert_eq!(login.json(), json!({"message": "CSRF token mismatch."}));

    // D230: a forged sign-out, on both endpoints, with no token and a wrong one.
    for endpoint in ["/logout", xitekit_core::auth::LOGOUT] {
        for token in [None, Some("not-the-session-token")] {
            let mut forged = inertia_headers(app.post(endpoint))
                .acting_as(&admin)
                .header("sec-fetch-site", "cross-site");
            if let Some(token) = token {
                forged = forged.header("X-CSRF-TOKEN", token);
            }
            let forged = forged.await;
            forged.assert_status(419);
            assert_eq!(forged.json(), json!({"message": "CSRF token mismatch."}));
            assert_eq!(forged.header("clear-site-data"), None, "{endpoint}");
        }
    }

    let command = app
        .post(ARCHIVE)
        .acting_as(&admin)
        .header("sec-fetch-site", "cross-site")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .json(json!({"rowKey": 1}))
        .await;
    command.assert_status(419);
    assert_eq!(command.header("x-csrf-error"), Some("token-mismatch"));
    assert_eq!(command.json()["message"], "CSRF token mismatch.");

    let viewer = user(&app, 2).await;
    let refused = app
        .post(ARCHIVE)
        .acting_as(&viewer)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .json(json!({"rowKey": 1}))
        .await;
    refused.assert_status(403);
    assert_eq!(refused.header("x-csrf-error"), None);
}

/// D169: a plain-JSON call that needs a signed-in user checks the session first, so a call
/// without any cookie or token is `401` (never `419`, never the handler), with the security
/// headers; a signed-in call still needs its token, guest endpoints and Inertia submits keep
/// CSRF first, and the `null` origin gets no CORS grant.
#[laravel::test]
async fn the_session_is_checked_before_csrf_on_signed_in_calls_d169() {
    let app = demo();
    let cookieless = app
        .post(ARCHIVE)
        .header("sec-fetch-site", "cross-site")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .json(json!({"rowKey": 1}))
        .await;
    cookieless.assert_status(401);
    assert_eq!(cookieless.json()["message"], "Unauthenticated.");
    assert_eq!(cookieless.header("x-csrf-error"), None);
    assert!(
        cookieless
            .header("cache-control")
            .is_some_and(|value| value.contains("no-store"))
    );
    assert_eq!(cookieless.header("x-robots-tag"), Some("noindex, nofollow"));

    let admin = user(&app, 1).await;
    let tokenless = app
        .post(ARCHIVE)
        .acting_as(&admin)
        .header("sec-fetch-site", "cross-site")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .json(json!({"rowKey": 1}))
        .await;
    tokenless.assert_status(419);

    let null_origin = app
        .post(ARCHIVE)
        .acting_as(&admin)
        .header("Origin", "null")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .json(json!({"rowKey": 1}))
        .await;
    assert!(
        [200, 403].contains(&null_origin.status().as_u16()),
        "{}",
        null_origin.status()
    );
    assert_eq!(null_origin.header("access-control-allow-origin"), None);
    assert_eq!(null_origin.header("access-control-allow-credentials"), None);

    // The channel authorization endpoint keeps CSRF, with and without a session.
    let channel = json!({"socket_id": "13.27", "channel_name": "private-xk.notifications.1"});
    for request in [
        app.post("/broadcasting/auth"),
        app.post("/broadcasting/auth").acting_as(&admin),
    ] {
        request
            .header("sec-fetch-site", "cross-site")
            .header("Accept", "application/json")
            .json(channel.clone())
            .await
            .assert_status(419);
    }

    // A guest endpoint keeps login CSRF.
    let login = app
        .post(xitekit_core::auth::LOGIN)
        .header("sec-fetch-site", "cross-site")
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .json(json!({"values": {"email": "admin@example.test", "password": SUBMITTED}}))
        .await;
    login.assert_status(419);
    // An Inertia submit keeps CSRF first, also on a signed-in endpoint.
    let inertia = inertia_headers(app.post(xitekit_core::auth::PROFILE))
        .header("sec-fetch-site", "cross-site")
        .json(json!({"values": {"name": "x"}}))
        .await;
    inertia.assert_status(419);
}

/// D168: with the cookies of a session ended by sign-out, an Inertia visit and a full page
/// load are a bare `302` to the sign-in page with the security headers (server-side
/// sessions: the replayed cookie names a session that no longer exists).
#[laravel::test]
async fn pages_of_an_ended_session_redirect_to_the_sign_in_page_d168() {
    let app = demo();
    let signed_in = inertia_headers(app.post("/login"))
        .json(json!({"values": {"email": "viewer@example.test",
                                "password": crate::users::DEMO_PASSWORD}}))
        .await;
    // D74: sign-in ends in a full page load (Inertia `409` + `X-Inertia-Location`).
    signed_in.assert_status(409);
    let live = inertia_headers(app.get("/profile"))
        .with_cookies_from(&signed_in)
        .await;
    live.assert_ok();
    let signed_out = inertia_headers(app.post(xitekit_core::auth::LOGOUT))
        .with_cookies_from(&signed_in)
        .await;
    signed_out.assert_status(303);
    for request in [
        inertia_headers(app.get("/profile")).header("Origin", "https://evil.example"),
        app.get("/profile").header("Accept", "text/html"),
    ] {
        let response = request.with_cookies_from(&signed_in).await;
        response.assert_status(302);
        // laravel-rust's guest redirect is absolute on the app's own origin, which the case
        // runner reads as the same path.
        assert_eq!(response.header("location"), Some("http://localhost/login"));
        assert!(response.text().is_empty(), "{}", response.text());
        assert!(
            response
                .header("cache-control")
                .is_some_and(|value| value.contains("no-store"))
        );
        assert_eq!(response.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(response.header("access-control-allow-origin"), None);
    }
}

/// The demo's own password check (`credentials`, gap 25) keeps what `Auth::validate` does: a
/// hash at other rounds than the configured ones signs in and is replaced, a wrong password
/// leaves it, and a hash that is not bcrypt matches no password.
#[laravel::test]
async fn the_login_rehashes_other_rounds_and_refuses_non_bcrypt_hashes() {
    use laravel::auth::UserProvider as _;
    use laravel::hash::{PasswordHash, needs_rehash};

    let app = demo();
    let users = app
        .scope(async || laravel::container::resolve::<crate::users::DemoUsers>().await)
        .await
        .unwrap();
    let viewer = user(&app, 2).await;
    let login = |password: &str| {
        app.post(xitekit_core::auth::LOGIN)
            .header("Accept", "application/json")
            .header("X-Xitekit", "1")
            .json(json!({"values": {"email": viewer.email, "password": password}}))
    };
    let stored = || async {
        app.scope(async || users.find(&2).await)
            .await
            .unwrap()
            .unwrap()
            .password
    };

    let weak = app
        .scope(async || {
            let weak = PasswordHash::from(bcrypt::hash(crate::users::DEMO_PASSWORD, 4).unwrap());
            let weak = if needs_rehash(&weak) {
                weak
            } else {
                PasswordHash::from(bcrypt::hash(crate::users::DEMO_PASSWORD, 5).unwrap())
            };
            assert!(needs_rehash(&weak));
            users.update_password(&viewer, &weak).await.map(|()| weak)
        })
        .await
        .unwrap();

    login(SUBMITTED).await.assert_status(422);
    assert_eq!(stored().await, weak);

    login(crate::users::DEMO_PASSWORD).await.assert_status(200);
    let fresh = stored().await;
    assert_ne!(fresh, weak);
    assert!(!app.scope(async || needs_rehash(&fresh)).await);

    app.scope(async || {
        users
            .update_password(&viewer, &PasswordHash::from(crate::users::DEMO_PASSWORD))
            .await
    })
    .await
    .unwrap();
    login(crate::users::DEMO_PASSWORD).await.assert_status(422);
}

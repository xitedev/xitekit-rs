//! The idle-session window (D78 item 7, RS-23): `IdleTimeout` and `Passive` against
//! laravel-rust 0.3's session guard, with remember-me and the three client classes.

use std::time::Duration;

use laravel::Application;
use laravel::auth::{Auth, Authenticatable, Authenticated, UserProvider};
use laravel::hash::PasswordHash;
use laravel::http::{Json, Request, Response};
use laravel::inertia::{self, Props, RootPage};
use laravel::routing::Router;
use laravel::testing::{MakesHttpRequests, TestRequest, TestResponse};
use laravel::view::Html;
use serde_json::{Value, json};
use xitekit_core::{ChartData, ChartKind, ChartWidgetResponse, SharedProps};
use xitekit_laravel_rust::testing::inertia_visit;
use xitekit_laravel_rust::{IDLE_SESSION_KEY, IdleTimeout, Passive};

const IDLE: Duration = Duration::from_secs(10 * 60);

#[derive(Clone)]
struct User {
    id: i64,
    token: Option<String>,
}

impl Authenticatable for User {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        self.id
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }

    fn remember_token(&self) -> Option<&str> {
        self.token.as_deref()
    }
}

/// User 1, whose remember token is stored, so a remember-me cookie signs the user in again.
#[derive(Default)]
struct Users(std::sync::Mutex<Option<String>>);

impl UserProvider for Users {
    type User = User;

    async fn find(&self, id: &i64) -> laravel::Result<Option<User>> {
        let token = self.0.lock().unwrap().clone();
        Ok((*id == 1).then_some(User { id: 1, token }))
    }

    async fn find_for_login(&self, _login: &str) -> laravel::Result<Option<User>> {
        Ok(None)
    }

    async fn update_password(&self, _user: &User, _password: &PasswordHash) -> laravel::Result<()> {
        Ok(())
    }

    async fn update_remember_token(&self, _user: &User, token: &str) -> laravel::Result<()> {
        *self.0.lock().unwrap() = Some(token.to_owned());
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
    let remember = request.uri().query() == Some("remember=1");
    auth.login(&User { id: 1, token: None })
        .remember(remember)
        .await?;
    Ok(Json(json!({"ok": true})))
}

async fn me(Authenticated(user): Authenticated<User>) -> Json<Value> {
    Json(json!({"id": user.id}))
}

async fn chart(Authenticated(_user): Authenticated<User>) -> laravel::Result<Response> {
    let answer = ChartWidgetResponse::new(
        ChartKind::Bar,
        ChartData::categories(["a"]).values("hits", "Hits", [7]),
    );
    xitekit_laravel_rust::chart_answer(&answer, Duration::from_secs(60))
}

async fn stat(Authenticated(_user): Authenticated<User>) -> laravel::Result<Response> {
    let answer: xitekit_core::StatWidgetResponse = xitekit_core::StatContent::number(7);
    xitekit_laravel_rust::stat_answer(&answer, Duration::from_secs(30))
}

async fn failing() -> laravel::Result<Json<Value>> {
    Err(laravel::Error::new(503, std::io::Error::other("down")))
}

/// A middleware that refuses every request, as a throttle would.
#[derive(Clone, Copy)]
struct Refuse;

impl laravel::http::Middleware for Refuse {
    async fn handle(
        &self,
        _request: Request,
        _next: laravel::http::Next,
    ) -> laravel::Result<Response> {
        Ok(laravel::http::IntoResponse::into_response((
            laravel::http::StatusCode::TOO_MANY_REQUESTS,
            Json(json!({"message": "Too Many Attempts."})),
        )))
    }
}

fn routes(route: &mut Router) {
    route.get(
        "/guest-mark",
        async |request: Request| -> laravel::Result<Json<Value>> {
            let session = request.session()?;
            let visits = session.get::<i64>("visits").unwrap_or(0) + 1;
            session.put("visits", visits);
            Ok(Json(json!({
                "visits": visits,
                "mark": session.get::<i64>(IDLE_SESSION_KEY),
            })))
        },
    );
    route.post("/login", log_in);
    // A sign-in on a passive route: the session has a user and no mark yet.
    route.post("/login-passive", log_in).middleware(Passive);
    route
        .middleware(laravel::auth::Authenticate)
        .group(|route| {
            route.get("/me", me);
            route.post("/me", me);
            route.get("/chart", chart);
            route.get("/stat", stat);
            route.get("/poll", me).middleware(Passive);
            // Refreshed URLs that fail: one listed in `passive_paths`, one behind `Passive`
            // with a refusing middleware outside it.
            route.get("/_xk/charts/failing", failing);
            route.get(
                "/_xk/charts/drop-mark",
                async |request: Request| -> laravel::Result<Json<Value>> {
                    request.session()?.forget(IDLE_SESSION_KEY);
                    Ok(Json(json!({"secret": "figures"})))
                },
            );
            route
                .get("/refused-poll", me)
                .middleware(Refuse)
                .middleware(Passive);
            route.post("/save", me);
            // D244: the notifications poll and its read call, and the session endpoint.
            route.get("/_xk/notifications", me);
            route.post("/_xk/notifications/read-all", me);
            route.get("/_xk/session", xitekit_laravel_rust::session_status);
            route.get("/app/session", xitekit_laravel_rust::session_status);
            route.post("/broadcasting/auth", me);
            route.post("/_xk/session", xitekit_laravel_rust::session_keep_alive);
            // XIT-551: a mark `ahead` seconds in the future, as another replica would write.
            for (path, ahead) in [("/mark-ahead/30", 30_i64), ("/mark-ahead/600", 600)] {
                route
                    .get(
                        path,
                        async move |request: Request| -> laravel::Result<Json<Value>> {
                            let now = laravel::now().timestamp().as_second();
                            request.session()?.put(IDLE_SESSION_KEY, now + ahead);
                            Ok(Json(json!({"ok": true})))
                        },
                    )
                    .middleware(Passive);
            }
            route.get(
                "/mark",
                async |request: Request| -> laravel::Result<Json<Value>> {
                    let mark = request.session()?.get::<i64>(IDLE_SESSION_KEY);
                    Ok(Json(json!({"mark": mark})))
                },
            );
        });
}

fn idle() -> IdleTimeout {
    IdleTimeout::new(IDLE).passive_paths(["/_xk/charts/"])
}

fn app(idle: IdleTimeout) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("APP_DEBUG", "false")])
        .with_services(|app| {
            app.instance(Users::default());
        })
        .with_auth(|auth, _| {
            auth.session::<Users>();
        })
        .with_errors(|errors, _| {
            xitekit_laravel_rust::csrf_errors(errors);
            xitekit_laravel_rust::json_call_errors(errors);
        })
        .with_middleware(move |middleware, _| {
            middleware.web(|web| {
                xitekit_laravel_rust::SessionBeforeCsrf::under("/_xk/").install(web);
                web.append(inertia::middleware(Shares));
                web.append(idle);
            });
        })
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create()
}

/// A browser: every request carries the cookies every earlier response set, in order.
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

fn minutes(count: u64) -> Duration {
    Duration::from_secs(count * 60)
}

async fn signed_in(app: &Application, remember: bool) -> Browser {
    let mut browser = Browser::default();
    let uri = if remember {
        "/login?remember=1"
    } else {
        "/login"
    };
    browser.send(json_call(app.post(uri))).await.assert_ok();
    browser
}

fn assert_signed_out_json(response: &TestResponse) {
    response
        .assert_status(401)
        .assert_exact_json(json!({"message": "Unauthenticated."}));
    assert_eq!(response.headers()["cache-control"], "no-store, private");
}

#[laravel::test]
async fn active_requests_keep_the_session_alive() {
    let app = app(idle());
    let mut browser = signed_in(&app, false).await;
    for _ in 0..4 {
        app.travel(minutes(9));
        browser
            .send(json_call(app.get("/me")))
            .await
            .assert_ok()
            .assert_exact_json(json!({"id": 1}));
    }
    // An Inertia visit and a POST are activity too.
    app.travel(minutes(9));
    browser.send(inertia_visit(app.get("/me"), "")).await;
    app.travel(minutes(9));
    browser.send(json_call(app.post("/save"))).await.assert_ok();
    app.travel(minutes(9));
    browser.send(json_call(app.get("/me"))).await.assert_ok();
}

#[laravel::test]
async fn failing_refreshes_on_passive_paths_do_not_extend_the_window() {
    let app = app(idle());
    let mut browser = signed_in(&app, false).await;
    for _ in 0..4 {
        app.travel(minutes(2));
        browser
            .send(json_call(app.get("/_xk/charts/failing")))
            .await
            .assert_status(503);
    }
    app.travel(minutes(2));
    assert_signed_out_json(
        browser
            .send(json_call(app.get("/_xk/charts/failing")))
            .await,
    );
}

#[laravel::test]
async fn refusals_from_outside_passive_count_as_activity_unless_the_path_is_listed() {
    // Documented limit of the `Passive` backstop: a middleware outside it answers unmarked.
    let app = app(idle());
    let mut browser = signed_in(&app, false).await;
    for _ in 0..3 {
        app.travel(minutes(6));
        browser
            .send(json_call(app.get("/refused-poll")))
            .await
            .assert_status(429);
    }
    browser.send(json_call(app.get("/me"))).await.assert_ok();
    // Listed, the same route never extends the window.
    let app = self::app(idle().passive_paths(["/refused-poll"]));
    let mut browser = signed_in(&app, false).await;
    for _ in 0..3 {
        app.travel(minutes(3));
        browser
            .send(json_call(app.get("/refused-poll")))
            .await
            .assert_status(429);
    }
    app.travel(minutes(1));
    assert_signed_out_json(browser.send(json_call(app.get("/refused-poll"))).await);
}

#[laravel::test]
async fn chart_refreshes_do_not_extend_the_idle_window() {
    let app = app(idle());
    let mut browser = signed_in(&app, false).await;
    let mark = browser.send(json_call(app.get("/mark"))).await.json()["mark"].clone();
    for _ in 0..3 {
        app.travel(minutes(3));
        browser.send(json_call(app.get("/chart"))).await.assert_ok();
    }
    // The refreshes left the mark where the last active request put it (`/mark` reads it
    // before its own activity moves it).
    let after = browser.send(json_call(app.get("/mark"))).await.json()["mark"].clone();
    assert!(after.is_i64());
    assert_eq!(after, mark);
    for _ in 0..3 {
        app.travel(minutes(3));
        browser.send(json_call(app.get("/chart"))).await.assert_ok();
    }
    app.travel(minutes(1));
    // Ten minutes after the last active request: the refresh signs the session out, no data.
    let refused = browser.send(json_call(app.get("/chart"))).await;
    assert_signed_out_json(refused);
    assert!(refused.text().find("hits").is_none());
    // The session is gone for active requests too.
    browser
        .send(json_call(app.get("/me")))
        .await
        .assert_status(401);
}

#[laravel::test]
async fn live_stat_refreshes_do_not_extend_the_idle_window() {
    let app = app(idle());
    let mut browser = signed_in(&app, false).await;
    let mark = browser.send(json_call(app.get("/mark"))).await.json()["mark"].clone();
    for _ in 0..3 {
        app.travel(minutes(3));
        let answer = browser.send(json_call(app.get("/stat"))).await;
        answer.assert_ok();
        assert_eq!(answer.header("cache-control"), Some("no-store"));
    }
    let after = browser.send(json_call(app.get("/mark"))).await.json()["mark"].clone();
    assert_eq!(after, mark);
}

#[laravel::test]
async fn passive_routes_do_not_extend_the_idle_window() {
    let app = app(idle());
    let mut browser = signed_in(&app, false).await;
    for _ in 0..4 {
        app.travel(minutes(2));
        browser.send(json_call(app.get("/poll"))).await.assert_ok();
    }
    app.travel(minutes(2));
    assert_signed_out_json(browser.send(json_call(app.get("/poll"))).await);
}

#[laravel::test]
async fn an_active_request_just_inside_the_window_passes() {
    let app = app(idle());
    // On a whole second: the mark is in seconds, so a running clock could cross one.
    app.freeze_second();
    let mut browser = signed_in(&app, false).await;
    app.travel(IDLE - Duration::from_secs(1));
    browser.send(json_call(app.get("/me"))).await.assert_ok();
    app.travel(IDLE);
    assert_signed_out_json(browser.send(json_call(app.get("/me"))).await);
}

#[laravel::test]
async fn inertia_visits_and_documents_go_to_the_login_page() {
    let app = app(idle().login_page("/sign-in"));
    let mut browser = signed_in(&app, false).await;
    app.travel(IDLE);
    // D161: a page visit is redirected, `302` on a read, which Inertia follows.
    let visit = browser.send(inertia_visit(app.get("/me"), "")).await;
    visit.assert_status(302);
    assert_eq!(visit.headers()["location"], "/sign-in");
    assert_eq!(visit.headers()["clear-site-data"], "\"cache\"");

    let mut browser = signed_in(&app, false).await;
    app.travel(IDLE);
    let write = browser.send(inertia_visit(app.post("/me"), "")).await;
    write.assert_status(303);
    assert_eq!(write.headers()["location"], "/sign-in");

    let mut browser = signed_in(&app, false).await;
    app.travel(IDLE);
    let document = browser.send(app.get("/me")).await;
    document.assert_redirect_to("/sign-in");
}

#[laravel::test]
async fn an_idle_sign_out_drops_the_remember_me_cookie() {
    let app = app(idle());
    let mut browser = signed_in(&app, true).await;
    assert!(browser.history[0].cookie("remember_web").is_some());
    app.travel(IDLE);
    let refused = browser.send(json_call(app.get("/chart"))).await;
    assert_signed_out_json(refused);
    assert!(
        removes(refused, "remember_web"),
        "the remember-me cookie is removed"
    );
    // The cookie no longer signs the browser in.
    browser
        .send(json_call(app.get("/me")))
        .await
        .assert_status(401);
}

#[laravel::test]
async fn a_remember_me_sign_in_on_a_passive_request_gets_no_data() {
    let app = app(idle().keep_remember_me());
    let login = signed_in(&app, true).await;
    let cookie = login.history[0]
        .cookie("remember_web")
        .expect("a remember cookie");
    // A new browser session, as after the session cookie is gone: only the remember cookie.
    let refresh = json_call(app.get("/chart"))
        .cookie("remember_web", &cookie)
        .await;
    assert_signed_out_json(&refresh);
    let poll = json_call(app.get("/poll"))
        .cookie("remember_web", &cookie)
        .await;
    assert_signed_out_json(&poll);
    // An active request may start the window.
    json_call(app.get("/me"))
        .cookie("remember_web", &cookie)
        .await
        .assert_ok()
        .assert_exact_json(json!({"id": 1}));
}

#[laravel::test]
async fn a_sign_in_on_a_passive_route_starts_no_window() {
    let app = app(idle());
    let mut browser = Browser::default();
    assert_signed_out_json(browser.send(json_call(app.post("/login-passive"))).await);
    browser
        .send(json_call(app.get("/me")))
        .await
        .assert_status(401);
}

#[laravel::test]
async fn guest_sessions_are_left_alone() {
    let app = app(idle());
    let mut browser = Browser::default();
    let first = browser.send(json_call(app.get("/guest-mark"))).await.json();
    assert_eq!(first, json!({"visits": 1, "mark": null}));
    app.travel(IDLE * 3);
    // The guest's session survives and never gets a mark.
    let later = browser.send(json_call(app.get("/guest-mark"))).await.json();
    assert_eq!(later, json!({"visits": 2, "mark": null}));
}

#[laravel::test]
async fn the_idle_sign_out_removes_the_two_factor_companion_too() {
    let app = app(idle());
    let mut browser = signed_in(&app, true).await;
    app.travel(IDLE);
    let refused = browser.send(json_call(app.get("/me"))).await;
    assert_signed_out_json(refused);
    assert!(removes(refused, "remember_web"));
    assert!(removes(refused, "xk_2fa_remember"));
}

#[laravel::test]
async fn kept_remember_me_signs_in_again_on_an_active_request_only() {
    let app = app(idle().keep_remember_me());
    let mut browser = signed_in(&app, true).await;
    app.travel(IDLE);
    let refused = browser
        .send(json_call(app.get("/_xk/charts/failing")))
        .await;
    assert_signed_out_json(refused);
    assert!(!removes(refused, "remember_web"));
    // The remember cookie is still in the browser: a refresh gets nothing, a click signs in.
    assert_signed_out_json(browser.send(json_call(app.get("/chart"))).await);
    browser
        .send(json_call(app.get("/me")))
        .await
        .assert_ok()
        .assert_exact_json(json!({"id": 1}));
}

#[laravel::test]
async fn a_remember_only_refresh_gets_no_data_and_loses_the_cookie() {
    let app = app(idle());
    let login = signed_in(&app, true).await;
    let cookie = login.history[0]
        .cookie("remember_web")
        .expect("a remember cookie");
    // The session expired on its own (laptop closed past the session lifetime): only the
    // remember cookie is left.
    app.travel(minutes(24 * 60));
    let refresh = json_call(app.get("/chart"))
        .cookie("remember_web", &cookie)
        .await;
    assert_signed_out_json(&refresh);
    assert!(removes(&refresh, "remember_web"));
    // Documented limit: an active request with the cookie signs the user in again.
    json_call(app.get("/me"))
        .cookie("remember_web", &cookie)
        .await
        .assert_ok();
}

#[laravel::test]
async fn a_passive_sign_in_answers_inertia_and_documents_like_an_idle_one() {
    let app = app(idle().keep_remember_me());
    let login = signed_in(&app, true).await;
    let cookie = login.history[0]
        .cookie("remember_web")
        .expect("a remember cookie");
    let visit = inertia_visit(app.get("/poll"), "")
        .cookie("remember_web", &cookie)
        .await;
    visit.assert_status(302);
    assert_eq!(visit.headers()["location"], "/login");
    app.get("/poll")
        .cookie("remember_web", &cookie)
        .await
        .assert_redirect_to("/login");
}

#[laravel::test]
async fn a_signed_in_session_without_a_mark_gets_nothing_from_a_refresh() {
    let app = app(idle());
    let mut browser = signed_in(&app, false).await;
    // A passive route that loses the mark stands in for a session signed in before the
    // middleware was added: a user, no mark.
    assert_signed_out_json(
        browser
            .send(json_call(app.get("/_xk/charts/drop-mark")))
            .await,
    );
    browser
        .send(json_call(app.get("/me")))
        .await
        .assert_status(401);
}

fn removes(response: &TestResponse, cookie: &str) -> bool {
    response
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .any(|value| value.starts_with(&format!("{cookie}=")) && value.contains("Max-Age=0"))
}

#[test]
#[should_panic(expected = "at least one second")]
fn a_zero_window_is_refused() {
    let _ = IdleTimeout::new(Duration::ZERO);
}

#[laravel::test]
async fn the_notifications_poll_does_not_extend_the_window_but_reading_does() {
    let app = app(idle());
    let mut browser = signed_in(&app, false).await;
    for _ in 0..4 {
        app.travel(minutes(2));
        browser
            .send(json_call(app.get("/_xk/notifications")))
            .await
            .assert_ok();
    }
    browser
        .send(json_call(app.post("/_xk/notifications/read-all")))
        .await
        .assert_ok();
    app.travel(minutes(9));
    browser.send(json_call(app.get("/me"))).await.assert_ok();
    app.travel(IDLE);
    let response = browser.send(json_call(app.get("/_xk/notifications"))).await;
    assert_signed_out_json(response);
}

#[laravel::test]
async fn the_session_status_counts_down_without_extending_the_window() {
    let app = app(idle());
    let mut browser = signed_in(&app, false).await;
    app.travel(minutes(4));
    let response = browser.send(json_call(app.get("/_xk/session"))).await;
    response
        .assert_ok()
        .assert_exact_json(json!({"remaining": 6 * 60}));
    assert_eq!(response.headers()["cache-control"], "no-store");
    app.travel(minutes(5));
    browser
        .send(json_call(app.get("/_xk/session")))
        .await
        .assert_ok()
        .assert_exact_json(json!({"remaining": 60}));
    app.travel(minutes(1));
    let response = browser.send(json_call(app.get("/_xk/session"))).await;
    assert_signed_out_json(response);
}

#[laravel::test]
async fn the_keep_alive_extends_the_window() {
    let app = app(idle());
    let mut browser = signed_in(&app, false).await;
    app.travel(minutes(9));
    let response = browser.send(json_call(app.post("/_xk/session"))).await;
    response
        .assert_ok()
        .assert_exact_json(json!({"remaining": 10 * 60}));
    assert_eq!(response.headers()["cache-control"], "no-store");
    app.travel(minutes(9));
    browser
        .send(json_call(app.get("/_xk/session")))
        .await
        .assert_ok()
        .assert_exact_json(json!({"remaining": 60}));
    app.travel(minutes(1));
    let response = browser.send(json_call(app.post("/_xk/session"))).await;
    assert_signed_out_json(response);
}

#[laravel::test]
async fn the_session_endpoint_refuses_guests() {
    let app = app(idle());
    let mut browser = Browser::default();
    let response = browser.send(json_call(app.get("/_xk/session"))).await;
    response.assert_status(401);
}

#[laravel::test]
async fn a_mark_slightly_ahead_is_tolerated_and_one_far_ahead_ends_the_session() {
    let app = app(idle());
    let mut browser = signed_in(&app, false).await;
    browser
        .send(json_call(app.get("/mark-ahead/30")))
        .await
        .assert_ok();
    browser.send(json_call(app.get("/me"))).await.assert_ok();
    // A mark ten minutes ahead ends the session as soon as it is seen.
    let response = browser.send(json_call(app.get("/mark-ahead/600"))).await;
    assert_signed_out_json(response);
    let response = browser.send(json_call(app.get("/me"))).await;
    response.assert_status(401);
}

#[test]
fn session_settings_follow_the_window_and_the_contract_range() {
    let settings = IdleTimeout::new(minutes(30))
        .warn_before(Duration::from_secs(90))
        .session_settings()
        .expect("30 minutes is in range");
    assert_eq!(
        serde_json::to_value(settings).unwrap(),
        json!({"idleSeconds": 1800, "warnSeconds": 90})
    );
    assert!(IdleTimeout::new(minutes(10)).session_settings().is_none());
    assert!(
        IdleTimeout::new(minutes(30))
            .warn_before(minutes(20))
            .session_settings()
            .is_none()
    );
}

#[laravel::test]
async fn a_trailing_slash_or_another_prefix_does_not_make_the_status_call_activity() {
    let app = app(idle());
    let mut browser = signed_in(&app, false).await;
    for path in ["/_xk/session/", "/app/session"] {
        app.travel(minutes(4));
        browser.send(json_call(app.get(path))).await.assert_ok();
    }
    app.travel(minutes(2));
    let response = browser.send(json_call(app.get("/me"))).await;
    assert_signed_out_json(response);
}

#[laravel::test]
async fn the_keep_alive_extends_even_under_a_passive_prefix() {
    let app = app(IdleTimeout::new(IDLE).passive_paths(["/_xk/"]));
    let mut browser = signed_in(&app, false).await;
    app.travel(minutes(9));
    browser
        .send(json_call(app.post("/_xk/session")))
        .await
        .assert_ok()
        .assert_exact_json(json!({"remaining": 10 * 60}));
    app.travel(minutes(9));
    browser.send(json_call(app.get("/me"))).await.assert_ok();
}

#[laravel::test]
async fn channel_authorization_does_not_extend_the_window() {
    let app = app(idle());
    let mut browser = signed_in(&app, false).await;
    for _ in 0..2 {
        app.travel(minutes(4));
        browser
            .send(json_call(app.post("/broadcasting/auth")))
            .await
            .assert_ok();
    }
    app.travel(minutes(2));
    let response = browser.send(json_call(app.get("/me"))).await;
    assert_signed_out_json(response);
}

#[laravel::test]
async fn the_session_endpoint_needs_the_xitekit_header() {
    let app = app(idle());
    let mut browser = signed_in(&app, false).await;
    browser
        .send(app.get("/_xk/session").header("Accept", "application/json"))
        .await
        .assert_status(400);
}

#[laravel::test]
async fn a_guest_keep_alive_is_401_and_a_cross_site_one_is_419() {
    let app = app(idle());
    let mut guest = Browser::default();
    let response = guest
        .send(json_call(app.post("/_xk/session")).header("sec-fetch-site", "cross-site"))
        .await;
    response.assert_status(401);
    let mut browser = signed_in(&app, false).await;
    browser
        .send(json_call(app.post("/_xk/session")).header("sec-fetch-site", "cross-site"))
        .await
        .assert_status(419);
}

#[test]
#[should_panic(expected = "clock tolerance")]
fn a_clock_tolerance_above_five_minutes_is_refused() {
    let _ = IdleTimeout::new(minutes(30)).clock_tolerance(minutes(6));
}

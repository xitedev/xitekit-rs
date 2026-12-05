//! R2b (c): `WithoutRememberTokens` against laravel-rust 0.2's session guard. A provider that
//! cannot store remember tokens makes `Auth::logout` fail; wrapped, logout works for users
//! without a token, and still fails for a user who has one.

use laravel::Application;
use laravel::auth::{Auth, Authenticatable, Authenticated, UserProvider};
use laravel::hash::PasswordHash;
use laravel::http::Json;
use laravel::routing::Router;
use laravel::testing::MakesHttpRequests;
use serde_json::{Value, json};
use xitekit_laravel_rust::WithoutRememberTokens;

/// A synthetic user; `token` is the remember token the user table holds, if it has one.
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

/// A user table without a `remember_token` column: storing a token fails, as an `UPDATE` of a
/// missing column would.
#[derive(Default)]
struct NoTokenColumn;

impl UserProvider for NoTokenColumn {
    type User = User;

    async fn find(&self, id: &i64) -> laravel::Result<Option<User>> {
        Ok((*id == 1).then_some(User { id: 1, token: None }))
    }

    async fn find_for_login(&self, _login: &str) -> laravel::Result<Option<User>> {
        Ok(None)
    }

    async fn update_password(&self, _user: &User, _password: &PasswordHash) -> laravel::Result<()> {
        Ok(())
    }

    async fn update_remember_token(&self, _user: &User, _token: &str) -> laravel::Result<()> {
        Err(laravel::Error::msg("users has no remember_token column"))
    }
}

/// A provider whose users do carry a token, but which fails to store a new one: wrapping it is
/// a mistake, and logging out must still fail instead of keeping the old token valid.
#[derive(Default)]
struct StaleTokens;

impl UserProvider for StaleTokens {
    type User = User;

    async fn find(&self, id: &i64) -> laravel::Result<Option<User>> {
        Ok((*id == 1).then(|| User {
            id: 1,
            token: Some("synthetic-remember-token".to_owned()),
        }))
    }

    async fn find_for_login(&self, _login: &str) -> laravel::Result<Option<User>> {
        Ok(None)
    }

    async fn update_password(&self, _user: &User, _password: &PasswordHash) -> laravel::Result<()> {
        Ok(())
    }

    async fn update_remember_token(&self, _user: &User, _token: &str) -> laravel::Result<()> {
        Err(laravel::Error::msg("cannot store remember tokens"))
    }
}

/// Control: a provider that stores the token, so a remember cookie works.
#[derive(Default)]
struct StoredTokens(std::sync::Mutex<Option<String>>);

impl UserProvider for StoredTokens {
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

async fn logout(auth: Auth<User>) -> laravel::Result<Json<Value>> {
    auth.logout().await?;
    Ok(Json(json!({"ok": true})))
}

async fn me(Authenticated(user): Authenticated<User>) -> Json<Value> {
    Json(json!({"id": user.id}))
}

/// Logs user 1 in with a remember cookie.
async fn remember(auth: Auth<User>) -> laravel::Result<Json<Value>> {
    let user = User { id: 1, token: None };
    auth.login(&user).remember(true).await?;
    Ok(Json(json!({"ok": true})))
}

fn routes(route: &mut Router) {
    route.post("/logout", logout);
    route.post("/remember", remember);
    route
        .middleware(laravel::auth::Authenticate)
        .group(|route| {
            route.get("/me", me);
        });
}

fn app<P: UserProvider<User = User>>() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_services(|app| {
            app.instance(NoTokenColumn);
            app.instance(StaleTokens);
            app.instance(StoredTokens::default());
        })
        .with_auth(|auth, _| {
            auth.session::<P>();
        })
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create()
}

const USER: User = User { id: 1, token: None };

#[laravel::test]
async fn logout_fails_without_the_adaptor() {
    let app = app::<NoTokenColumn>();
    app.post("/logout")
        .acting_as(&USER)
        .header("Accept", "application/json")
        .await
        .assert_status(500);
}

#[laravel::test]
async fn the_adaptor_lets_users_without_a_token_log_out() {
    let app = app::<WithoutRememberTokens<NoTokenColumn>>();
    app.get("/me")
        .acting_as(&USER)
        .header("Accept", "application/json")
        .await
        .assert_ok()
        .assert_exact_json(json!({"id": 1}));

    let out = app
        .post("/logout")
        .acting_as(&USER)
        .header("Accept", "application/json")
        .await;
    out.assert_ok().assert_exact_json(json!({"ok": true}));
    // The session is gone: the next request with its cookies is a guest's.
    app.get("/me")
        .with_cookies_from(&out)
        .header("Accept", "application/json")
        .await
        .assert_status(401);
    // A guest's logout does not reach the provider either.
    app.post("/logout")
        .header("Accept", "application/json")
        .await
        .assert_ok();
}

/// R2b review N2: an empty remember token (`NOT NULL DEFAULT ''` column) counts as no token, so
/// logging out through the adaptor never reaches `update_remember_token`, which fails for this
/// provider.
#[laravel::test]
async fn an_empty_remember_token_counts_as_none() {
    let empty = User {
        id: 1,
        token: Some(String::new()),
    };
    // Without the adaptor the framework stores a new token, and the provider fails.
    app::<NoTokenColumn>()
        .post("/logout")
        .acting_as(&empty)
        .header("Accept", "application/json")
        .await
        .assert_status(500);
    app::<WithoutRememberTokens<NoTokenColumn>>()
        .post("/logout")
        .acting_as(&empty)
        .header("Accept", "application/json")
        .await
        .assert_ok()
        .assert_exact_json(json!({"ok": true}));
}

/// The token of a "remember me" login is stored nowhere, so the cookie never logs anyone in
/// (fail closed), and the login itself does not fail.
#[laravel::test]
async fn remember_cookies_log_nobody_in_through_the_adaptor() {
    let app = app::<WithoutRememberTokens<NoTokenColumn>>();
    let login = app
        .post("/remember")
        .header("Accept", "application/json")
        .await;
    login.assert_ok();
    let cookie = login.cookie("remember_web").expect("a remember cookie");
    app.get("/me")
        .cookie("remember_web", &cookie)
        .header("Accept", "application/json")
        .await
        .assert_status(401);
}

/// The control for the test above: with a provider that stores the token, the same cookie
/// logs the user in.
#[laravel::test]
async fn remember_cookies_work_with_a_provider_that_stores_them() {
    let app = app::<StoredTokens>();
    let login = app
        .post("/remember")
        .header("Accept", "application/json")
        .await;
    login.assert_ok();
    let cookie = login.cookie("remember_web").expect("a remember cookie");
    app.get("/me")
        .cookie("remember_web", &cookie)
        .header("Accept", "application/json")
        .await
        .assert_ok()
        .assert_exact_json(json!({"id": 1}));
}

/// Negative: a user who has a token still needs it replaced on logout, so a provider that
/// cannot store it still fails, with a message naming the adaptor.
#[laravel::test]
async fn the_adaptor_does_not_hide_a_token_that_must_be_replaced() {
    let app = app::<WithoutRememberTokens<StaleTokens>>();
    let user = User {
        id: 1,
        token: Some("synthetic-remember-token".to_owned()),
    };
    let out = app
        .post("/logout")
        .acting_as(&user)
        .header("Accept", "application/json")
        .await;
    out.assert_status(500);
    assert!(!out.text().contains("synthetic-remember-token"));
}

/// The adaptor forwards the rest: finding the user, and its id column.
#[test]
fn the_adaptor_forwards_the_provider() {
    assert_eq!(
        <WithoutRememberTokens<NoTokenColumn> as UserProvider>::__id_column(),
        <NoTokenColumn as UserProvider>::__id_column()
    );
    let wrapped = WithoutRememberTokens::new(NoTokenColumn);
    assert!(format!("{wrapped:?}").contains("NoTokenColumn"));
    let _: &NoTokenColumn = wrapped.inner();
}

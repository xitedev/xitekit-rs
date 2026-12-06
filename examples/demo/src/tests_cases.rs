//! The spec's sign-in access cases (D91) against the demo, through the case runner of
//! `xitekit_laravel_rust::testing::cases`: the demo is the backend test adapter.

use laravel::Application;
use laravel::testing::{MakesHttpRequests, TestResponse};
use serde_json::{Value, json};
use xitekit_laravel_rust::testing::cases::{AuthCase, CaseActor, CaseBackend, run_auth_case};
use xitekit_laravel_rust::two_factor::{NewEnrollment, Totp, TotpSecret, TwoFactorStore};

use crate::tests::support;
use crate::two_factor::{CHALLENGE_PAGE, Flows, SETTINGS_PAGE};
use crate::users::DemoUsers;

struct Demo;

fn id(actor: &CaseActor) -> i64 {
    actor.id.as_i64().expect("an integer actor id")
}

fn json_post(app: &Application, url: &str, values: Value) -> laravel::testing::TestRequest {
    app.post(url)
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
        .json(json!({ "values": values }))
}

impl CaseBackend for Demo {
    fn application(&self, case: &AuthCase) -> Application {
        let flow = &case.flow;
        // The demo's pages are the ones the spec's cases name.
        assert_eq!(flow.login.url, "/login");
        assert_eq!(flow.login.endpoint, xitekit_core::auth::LOGIN);
        let challenge = flow.challenge.as_ref().expect("a challenge");
        assert_eq!(challenge.url, CHALLENGE_PAGE);
        assert_eq!(challenge.endpoint, xitekit_core::auth::TWO_FACTOR);
        let settings = flow.settings.as_ref().expect("settings");
        assert_eq!(settings.url, SETTINGS_PAGE);
        assert_eq!(settings.endpoint, xitekit_core::auth::PROFILE_TWO_FACTOR);
        let reset = flow.reset.as_ref().expect("a reset");
        assert_eq!(reset.endpoint, xitekit_core::auth::RESET);
        assert_eq!(reset.ends_at, "login");
        assert_eq!(flow.home, "/dashboard");
        crate::app_with(Some(crate::DemoOptions {
            remember_device: false,
            two_factor_limits: Some(flow.limits()),
            ..crate::DemoOptions::default()
        }))
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("APP_DEBUG", "false"), ("SESSION_EXPIRE_ON_CLOSE", "true")])
        .create()
    }

    async fn provision(&self, actor: &CaseActor) -> laravel::Result<()> {
        let users = laravel::container::resolve::<DemoUsers>().await?;
        let password = actor.password.as_deref().expect("a password");
        users
            .provision(
                id(actor),
                &actor.name,
                &actor.email,
                password,
                actor.reset_token.as_deref(),
            )
            .await?;
        let user = laravel::auth::UserProvider::find(&*users, &id(actor))
            .await?
            .expect("the provisioned user");
        let flows = laravel::container::resolve::<Flows>().await?;
        if let Some(two_factor) = &actor.two_factor {
            let enrollment = NewEnrollment::existing(
                &user,
                &two_factor.secret,
                &two_factor.recovery_codes,
                two_factor.last_step.unwrap_or(0),
            )?;
            flows.store().enable(&user, enrollment).await?;
        }
        if actor.two_factor_required {
            flows.store().require(id(actor));
        }
        Ok(())
    }

    async fn sign_in(&self, app: &Application, actor: &CaseActor) -> Vec<TestResponse> {
        let login = json_post(
            app,
            xitekit_core::auth::LOGIN,
            json!({"email": actor.email, "password": actor.password, "remember": false}),
        )
        .await;
        login.assert_ok();
        let Some(two_factor) = &actor.two_factor else {
            return vec![login];
        };
        let secret = TotpSecret::from_base32(&two_factor.secret).expect("a base32 secret");
        let now = app
            .scope(async || laravel::now().timestamp().as_second())
            .await;
        let code = Totp::default().code(&secret, Totp::step_at(now));
        let passed = json_post(
            app,
            xitekit_core::auth::TWO_FACTOR,
            json!({"code": code, "recovery_code": ""}),
        )
        .with_cookies_from(&login)
        .await;
        passed.assert_ok();
        vec![login, passed]
    }

    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        let (file, def) = schema.split_once("#/$defs/").unwrap_or((schema, ""));
        let short = file.strip_suffix(".schema.json").unwrap_or(file);
        let errors = support::errors(short, (!def.is_empty()).then_some(def), body);
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }
}

fn case(name: &str) -> std::path::PathBuf {
    support::spec_dir().join("fixtures/access").join(name)
}

#[laravel::test]
async fn two_factor_challenge_d91() {
    run_auth_case(&Demo, case("two-factor-challenge")).await;
}

#[laravel::test]
async fn two_factor_expiry_d91() {
    run_auth_case(&Demo, case("two-factor-expiry")).await;
}

#[laravel::test]
async fn two_factor_attempt_cap_d91() {
    run_auth_case(&Demo, case("two-factor-attempt-cap")).await;
}

#[laravel::test]
async fn two_factor_throttle_d91() {
    run_auth_case(&Demo, case("two-factor-throttle")).await;
}

#[laravel::test]
async fn two_factor_no_bypass_d91() {
    run_auth_case(&Demo, case("two-factor-no-bypass")).await;
}

#[laravel::test]
async fn two_factor_settings_actions_d91() {
    run_auth_case(&Demo, case("two-factor-settings-actions")).await;
}

#[laravel::test]
async fn two_factor_enrollment_guard_d91() {
    run_auth_case(&Demo, case("two-factor-enrollment-guard")).await;
}

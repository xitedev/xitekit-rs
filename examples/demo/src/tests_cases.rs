//! The spec's sign-in access cases (D91) against the demo, through the case runner of
//! `xitekit_laravel_rust::testing::cases`: the demo is the backend test adapter.

use laravel::Application;
use laravel::testing::{MakesHttpRequests, TestResponse};
use serde_json::{Value, json};
use xitekit_laravel_rust::phone::Purpose;
use xitekit_laravel_rust::testing::cases::{
    AccountChange, AuthCase, CaseActor, CaseBackend, MailPurpose, SentMail, run_auth_case,
};
use xitekit_laravel_rust::two_factor::{
    DeviceRevocation, NewEnrollment, Totp, TotpSecret, TwoFactorStore,
};

use crate::mail::{AccountLink, LinkPurpose, MailFault};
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

/// The demo on `case.flow`, with the link handling of `fault` (D158 controls).
fn demo_app(case: &AuthCase, fault: Option<crate::mail::MailFault>) -> Application {
    demo_app_titled(case, fault, None)
}

/// [`demo_app`] whose challenge page carries `challenge_title` (the control of D177).
fn demo_app_titled(
    case: &AuthCase,
    fault: Option<crate::mail::MailFault>,
    challenge_title: Option<&'static str>,
) -> Application {
    demo_app_with(case, fault, challenge_title, false)
}

/// [`demo_app`] with the controls of D177 and D178.
fn demo_app_with(
    case: &AuthCase,
    fault: Option<crate::mail::MailFault>,
    challenge_title: Option<&'static str>,
    password_before_limit: bool,
) -> Application {
    demo_app_keeping(case, fault, challenge_title, password_before_limit, false)
}

/// [`demo_app_with`] with the control of D191.
fn demo_app_keeping(
    case: &AuthCase,
    fault: Option<crate::mail::MailFault>,
    challenge_title: Option<&'static str>,
    password_before_limit: bool,
    keeps_two_factor_failures: bool,
) -> Application {
    demo_app_tuned(case, fault, |options| {
        options.challenge_title = challenge_title;
        options.password_before_limit = password_before_limit;
        options.keeps_two_factor_failures = keeps_two_factor_failures;
    })
}

/// [`demo_app`] with the case's options changed by `tune`, for the controls.
fn demo_app_tuned(
    case: &AuthCase,
    fault: Option<crate::mail::MailFault>,
    tune: impl FnOnce(&mut crate::DemoOptions),
) -> Application {
    let flow = &case.flow;
    let link_minutes = flow
        .register
        .as_ref()
        .and_then(|register| register.link_minutes)
        .map(|minutes| u16::try_from(minutes).expect("minutes"));
    // The demo's pages are the ones the spec's cases name.
    assert_eq!(flow.login.url, "/login");
    assert_eq!(flow.login.endpoint, xitekit_core::auth::LOGIN);
    if let Some(challenge) = &flow.challenge {
        assert_eq!(challenge.url, CHALLENGE_PAGE);
        assert_eq!(challenge.endpoint, xitekit_core::auth::TWO_FACTOR);
    }
    if let Some(settings) = &flow.settings {
        assert_eq!(settings.url, SETTINGS_PAGE);
        assert_eq!(settings.endpoint, xitekit_core::auth::PROFILE_TWO_FACTOR);
    }
    assert!(
        flow.register.is_some() || case.id != "access/account-enumeration",
        "the enumeration case declares the sign-up (D107)"
    );
    if let Some(register) = &flow.register {
        assert_eq!(register.url, crate::pages::REGISTER_PAGE);
        assert_eq!(register.endpoint, xitekit_core::auth::REGISTER);
        assert!(register.done.as_deref().is_none_or(|done| done == "/login"));
    }
    if let Some(forgot) = &flow.forgot {
        assert_eq!(forgot.url, crate::pages::FORGOT_PAGE);
        assert_eq!(forgot.endpoint, xitekit_core::auth::FORGOT);
    }
    if let Some(reset) = &flow.reset {
        assert_eq!(reset.url, "/reset-password");
        assert_eq!(reset.endpoint, xitekit_core::auth::RESET);
        assert_eq!(reset.ends_at, "login");
    }
    // The guard lets the demo's sign-out through; a case may not ask for more.
    for path in &flow.exempt {
        assert!(
            ["/logout", xitekit_core::auth::LOGOUT].contains(&path.as_str()),
            "exempt path {path} is not configured in the demo"
        );
    }
    assert_eq!(flow.home, "/dashboard");
    // D111: a phone case runs the demo with phone accounts only, on its code pages.
    if flow.is_phone() {
        let code_login = flow.code_login.as_ref().expect("a code login");
        assert_eq!(code_login.url, crate::phone::SIGN_IN_PAGE);
        assert_eq!(code_login.endpoint, xitekit_core::auth::LOGIN_CODE);
        let code = flow.code.as_ref().expect("a code page");
        assert_eq!(code.url, crate::phone::CODE_PAGE);
        assert_eq!(code.endpoint, xitekit_core::auth::OTP);
    }
    let mut options = crate::DemoOptions {
        // D138: only a case that declares remember-device gets the box, with its cookie
        // and lifetime; otherwise the challenge page offers no checkbox, as D91's model
        // assumes.
        remember_device: flow.remember_device.is_some(),
        remember_device_days: flow
            .remember_device
            .as_ref()
            .map_or(30, |device| u16::try_from(device.max_days).expect("days")),
        device_cookie: flow
            .remember_device
            .as_ref()
            .map(|device| &*device.cookie.clone().leak()),
        two_factor_limits: Some(flow.limits()),
        // D106, D161 item 3: enumeration pairs and recorded mail lift the submit limits.
        submit_limits: !case.lifts_submit_limits(),
        link_minutes: link_minutes.unwrap_or(60),
        // D178: the login limit the case declares.
        login_limit: flow
            .login_throttle
            .map_or((5, 60), |limit| (limit.max_attempts, limit.decay_seconds)),
        mail_fault: fault,
        phone_only: flow.is_phone(),
        otp_limits: flow.otp_limits(),
        ..crate::DemoOptions::default()
    };
    tune(&mut options);
    crate::app_with(Some(options))
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_DEBUG", "false"),
            ("SESSION_EXPIRE_ON_CLOSE", "true"),
            // D135: the cases see the answers a deployment behind HTTPS sends.
            ("APP_URL", "https://localhost"),
        ])
        .create()
}

impl CaseBackend for Demo {
    fn application(&self, case: &AuthCase) -> Application {
        demo_app(case, None)
    }

    async fn provision(&self, actor: &CaseActor) -> laravel::Result<()> {
        let users = laravel::container::resolve::<DemoUsers>().await?;
        let password = actor.password.as_deref().expect("a password");
        users
            .provision(
                id(actor),
                &actor.name,
                &actor.email,
                actor.phone.as_ref().map(|phone| phone.number.as_str()),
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

    /// Passes the challenge with the code of the clock's step, which becomes the actor's last
    /// accepted step (no case that starts signed in submits a TOTP code later).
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

    /// D172: a password change stores the hash and runs `pages::password_changed`, as the
    /// profile password form does. The demo has no "log out other sessions" page, so that
    /// change is the revocation such a page must make.
    async fn change_account(
        &self,
        actor: &CaseActor,
        change: &AccountChange,
    ) -> laravel::Result<()> {
        let users = laravel::container::resolve::<DemoUsers>().await?;
        let user = laravel::auth::UserProvider::find(&*users, &id(actor))
            .await?
            .expect("the provisioned user");
        match change {
            AccountChange::Password(password) => {
                let hash = laravel::hash::make(password).await?;
                laravel::auth::UserProvider::update_password(&*users, &user, &hash).await?;
                crate::pages::password_changed(&user).await
            }
            AccountChange::OtherSessions => {
                let flows = laravel::container::resolve::<Flows>().await?;
                flows
                    .revoke_devices(&user, DeviceRevocation::OtherSessionsEnded)
                    .await
            }
            other => panic!("the demo makes no {other:?}"),
        }
    }

    /// The provisioned users as rows of `users` (D107 effects).
    async fn table_rows(&self, app: &Application, table: &str, columns: &[String]) -> Vec<Value> {
        assert_eq!(table, "users", "the demo keeps only users");
        let users = app
            .scope(async || laravel::container::resolve::<DemoUsers>().await)
            .await
            .expect("the demo users");
        users
            .provisioned_users()
            .into_iter()
            .map(|user| {
                let row = json!({
                    "id": user.id,
                    "name": user.name,
                    "email": user.email,
                    "phone": user.phone,
                });
                Value::Object(
                    columns
                        .iter()
                        .map(|column| {
                            let value = row
                                .get(column)
                                .unwrap_or_else(|| panic!("no column {column}"));
                            (column.clone(), value.clone())
                        })
                        .collect(),
                )
            })
            .collect()
    }

    /// The codes of the library's sender fake (D111): the demo's phone flows send through it in
    /// the tests, and record no notice in the phone case.
    async fn sent_codes(&self, app: &Application) -> Vec<(String, Purpose)> {
        app.scope(async || laravel::container::resolve::<crate::phone::Flows>().await)
            .await
            .expect("the phone flows")
            .sender()
            .fake
            .codes()
    }

    /// laravel-rust's `Authenticate` redirects a guest to an absolute same-origin URL.
    fn origin(&self) -> Option<&str> {
        Some("https://localhost")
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

/// D236: a password change keeps the actor signed in and clears the browser history.
#[laravel::test]
async fn password_change_d236() {
    run_auth_case(&Demo, case("password-change")).await;
}

/// D236: a password change that keeps the browser history fails the case.
#[laravel::test]
#[should_panic(expected = "after-change: /clearHistory is None, expected true")]
async fn a_password_change_keeping_history_fails_d236() {
    run_auth_case(&PasswordKeepsHistory, case("password-change")).await;
}

#[laravel::test]
async fn login_throttle_d178() {
    run_auth_case(&Demo, case("login-throttle")).await;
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

/// D191: a successful sign-in or confirm clears the actor's second-factor failure count.
#[laravel::test]
async fn two_factor_shared_lock_d191() {
    run_auth_case(&Demo, case("two-factor-shared-lock")).await;
}

/// D191: a backend whose failure count survives a successful check fails the case.
#[laravel::test]
#[should_panic(expected = "confirm-a: status 429, expected 200")]
async fn two_factor_failures_kept_after_success_fail_d191() {
    run_auth_case(&KeepsFailures, case("two-factor-shared-lock")).await;
}

/// [`Demo`] whose second-factor failure count no success clears (D191 control).
struct KeepsFailures;

impl CaseBackend for KeepsFailures {
    fn application(&self, case: &AuthCase) -> Application {
        demo_app_keeping(case, None, None, false, true)
    }

    async fn provision(&self, actor: &CaseActor) -> laravel::Result<()> {
        Demo.provision(actor).await
    }

    async fn sign_in(&self, app: &Application, actor: &CaseActor) -> Vec<TestResponse> {
        Demo.sign_in(app, actor).await
    }

    async fn change_account(
        &self,
        actor: &CaseActor,
        change: &AccountChange,
    ) -> laravel::Result<()> {
        Demo.change_account(actor, change).await
    }

    fn origin(&self) -> Option<&str> {
        Demo.origin()
    }

    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        Demo.validate(schema, body)
    }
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

#[laravel::test]
async fn two_factor_remember_device_d138() {
    run_auth_case(&Demo, case("two-factor-remember-device")).await;
}

#[laravel::test]
async fn two_factor_setup_d155() {
    run_auth_case(&Demo, case("two-factor-setup")).await;
}

/// `two-factor-setup` with `edit` applied to its request and expected steps.
fn d155_case(edit: impl Fn(&mut Value, &mut Value)) -> tempfile::TempDir {
    let copy = tempfile::TempDir::new().expect("a case directory");
    let source = case("two-factor-setup");
    for entry in std::fs::read_dir(&source).unwrap() {
        let path = entry.unwrap().path();
        std::fs::copy(&path, copy.path().join(path.file_name().unwrap())).unwrap();
    }
    let mut request = support::read_json(&source.join("request.json"));
    let mut expected = support::read_json(&source.join("expected.member.protocol.json"));
    edit(&mut request, &mut expected);
    std::fs::write(copy.path().join("request.json"), request.to_string()).unwrap();
    std::fs::write(
        copy.path().join("expected.member.protocol.json"),
        expected.to_string(),
    )
    .unwrap();
    copy
}

fn step_mut<'v>(steps: &'v mut Value, id: &str) -> &'v mut Value {
    steps["steps"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|step| step["id"] == id)
        .unwrap()
}

/// D155: a URI that was never captured fails its step; its `vars` fallback is never used.
#[laravel::test]
#[should_panic(expected = "confirm-d: factor.uri uriD was never captured from /setup/otpauthUri")]
async fn a_setup_code_without_its_capture_fails_d155() {
    let copy = d155_case(|_, expected| {
        step_mut(expected, "enable-d")
            .as_object_mut()
            .unwrap()
            .remove("capture");
    });
    run_auth_case(&Demo, copy.path()).await;
}

/// D155 control: the code of the replaced setup C2 is refused where the case expects the
/// code of D to confirm, so the runner computes each code from its own URI.
#[laravel::test]
#[should_panic(expected = "confirm-d: status 422")]
async fn a_code_of_a_replaced_setup_is_refused_d155() {
    let copy = d155_case(|request, _| {
        step_mut(request, "confirm-d")["factor"]["uri"] = Value::from("uriC2");
    });
    run_auth_case(&Demo, copy.path()).await;
}

#[laravel::test]
async fn account_enumeration_d106_d107() {
    run_auth_case(&Demo, case("account-enumeration")).await;
}

#[laravel::test]
async fn phone_enumeration_d111() {
    run_auth_case(&Demo, case("phone-enumeration")).await;
}

/// [`Demo`] that remembers devices for 30 days where the case allows one: the cookie outlives
/// the declared lifetime and the server still honours it after a day.
struct LongDeviceLifetime;

impl CaseBackend for LongDeviceLifetime {
    fn application(&self, case: &AuthCase) -> Application {
        let mut case = case.clone();
        if let Some(device) = case.flow.remember_device.as_mut() {
            device.max_days = 30;
        }
        Demo.application(&case)
    }

    async fn provision(&self, actor: &CaseActor) -> laravel::Result<()> {
        Demo.provision(actor).await
    }

    async fn sign_in(&self, app: &Application, actor: &CaseActor) -> Vec<TestResponse> {
        Demo.sign_in(app, actor).await
    }

    async fn change_account(
        &self,
        actor: &CaseActor,
        change: &AccountChange,
    ) -> laravel::Result<()> {
        Demo.change_account(actor, change).await
    }

    fn origin(&self) -> Option<&str> {
        Demo.origin()
    }

    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        Demo.validate(schema, body)
    }
}

/// [`Demo`] whose account changes forget to revoke remembered devices (D172 control): the
/// password still changes, so only the kept token can skip the challenge.
struct KeepsDevices(AccountChange);

impl CaseBackend for KeepsDevices {
    fn application(&self, case: &AuthCase) -> Application {
        Demo.application(case)
    }

    async fn provision(&self, actor: &CaseActor) -> laravel::Result<()> {
        Demo.provision(actor).await
    }

    async fn sign_in(&self, app: &Application, actor: &CaseActor) -> Vec<TestResponse> {
        Demo.sign_in(app, actor).await
    }

    async fn change_account(
        &self,
        actor: &CaseActor,
        change: &AccountChange,
    ) -> laravel::Result<()> {
        if std::mem::discriminant(change) != std::mem::discriminant(&self.0) {
            return Demo.change_account(actor, change).await;
        }
        if let AccountChange::Password(password) = change {
            let users = laravel::container::resolve::<DemoUsers>().await?;
            let user = laravel::auth::UserProvider::find(&*users, &id(actor))
                .await?
                .expect("the provisioned user");
            let hash = laravel::hash::make(password).await?;
            laravel::auth::UserProvider::update_password(&*users, &user, &hash).await?;
        }
        Ok(())
    }

    fn origin(&self) -> Option<&str> {
        Demo.origin()
    }

    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        Demo.validate(schema, body)
    }
}

#[laravel::test]
#[should_panic(expected = "login-after-password-change: redirect \"/dashboard\"")]
async fn a_password_change_that_keeps_the_device_fails_d172() {
    run_auth_case(
        &KeepsDevices(AccountChange::Password(String::new())),
        case("two-factor-remember-device"),
    )
    .await;
}

#[laravel::test]
#[should_panic(expected = "login-after-other-sessions: redirect \"/dashboard\"")]
async fn ending_other_sessions_that_keeps_the_device_fails_d172() {
    run_auth_case(
        &KeepsDevices(AccountChange::OtherSessions),
        case("two-factor-remember-device"),
    )
    .await;
}

/// `two-factor-remember-device` with `edit` applied to its request steps.
fn d172_case(edit: impl Fn(&mut Value)) -> tempfile::TempDir {
    case_with("two-factor-remember-device", edit)
}

/// The case `name` with `edit` applied to its request steps.
fn case_with(name: &str, edit: impl Fn(&mut Value)) -> tempfile::TempDir {
    let copy = tempfile::TempDir::new().expect("a case directory");
    let source = case(name);
    for entry in std::fs::read_dir(&source).unwrap() {
        let path = entry.unwrap().path();
        std::fs::copy(&path, copy.path().join(path.file_name().unwrap())).unwrap();
    }
    let file = "request.json";
    let mut doc = support::read_json(&source.join(file));
    edit(&mut doc);
    std::fs::write(copy.path().join(file), doc.to_string()).unwrap();
    copy
}

/// D172: `deviceOf` must name another account; the member's own name is refused at load.
#[laravel::test]
#[should_panic(expected = "`deviceOf` names the running actor")]
async fn device_of_the_running_actor_is_refused_d172() {
    let copy = d172_case(|request| {
        step_mut(request, "login-other-device")["deviceOf"] = Value::from("member");
    });
    run_auth_case(&Demo, copy.path()).await;
}

/// D172: a device pair whose twin was sent with a token (here after a restart, with `at`) is
/// refused at load, so the pair always compares an answer without a token.
#[laravel::test]
#[should_panic(expected = "login-device-wrong-password: a pair step with `at`")]
async fn a_device_pair_after_a_restart_is_refused_d172() {
    let copy = d172_case(|request| {
        step_mut(request, "login-device-wrong-password-twin")["sameAs"] =
            Value::from("login-device-wrong-password");
    });
    run_auth_case(&Demo, copy.path()).await;
}

/// [`Demo`] whose login checks the password before the limit (D178 control): a locked email
/// still signs in with the correct password.
struct PasswordBeforeLimit;

impl CaseBackend for PasswordBeforeLimit {
    fn application(&self, case: &AuthCase) -> Application {
        demo_app_with(case, None, None, true)
    }

    async fn provision(&self, actor: &CaseActor) -> laravel::Result<()> {
        Demo.provision(actor).await
    }

    async fn sign_in(&self, app: &Application, actor: &CaseActor) -> Vec<TestResponse> {
        Demo.sign_in(app, actor).await
    }

    fn origin(&self) -> Option<&str> {
        Demo.origin()
    }

    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        Demo.validate(schema, body)
    }
}

/// D178: a login that lets the correct password through while the email is locked fails.
#[laravel::test]
#[should_panic(expected = "correct-refused: status 200, expected 429")]
async fn a_lock_that_lets_the_correct_password_through_fails_d178() {
    run_auth_case(&PasswordBeforeLimit, case("login-throttle")).await;
}

/// D178: the demo takes its limit from `auth.loginThrottle`: with 3 attempts the fourth wrong
/// password of the case is already refused.
#[laravel::test]
#[should_panic(expected = "wrong-4: status 429, expected 422")]
async fn the_declared_login_limit_is_the_one_applied_d178() {
    let copy = case_with("login-throttle", |_| {});
    let input = copy.path().join("input.json");
    let mut doc = support::read_json(&input);
    doc["auth"]["loginThrottle"]["maxAttempts"] = Value::from(3);
    std::fs::write(&input, doc.to_string()).unwrap();
    run_auth_case(&Demo, copy.path()).await;
}

/// [`Demo`] whose challenge page is titled after the account (D177 control).
struct TitledChallenge;

impl CaseBackend for TitledChallenge {
    fn application(&self, case: &AuthCase) -> Application {
        demo_app_titled(case, None, Some("Code for account 3"))
    }

    async fn provision(&self, actor: &CaseActor) -> laravel::Result<()> {
        Demo.provision(actor).await
    }

    async fn sign_in(&self, app: &Application, actor: &CaseActor) -> Vec<TestResponse> {
        Demo.sign_in(app, actor).await
    }

    fn origin(&self) -> Option<&str> {
        Demo.origin()
    }

    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        Demo.validate(schema, body)
    }
}

/// [`Demo`] whose challenge page describes itself after the account (D196 control).
struct DescribedChallenge;

impl CaseBackend for DescribedChallenge {
    fn application(&self, case: &AuthCase) -> Application {
        demo_app_tuned(case, None, |options| {
            options.challenge_description = Some("Second step for account 3");
        })
    }

    async fn provision(&self, actor: &CaseActor) -> laravel::Result<()> {
        Demo.provision(actor).await
    }

    async fn sign_in(&self, app: &Application, actor: &CaseActor) -> Vec<TestResponse> {
        Demo.sign_in(app, actor).await
    }

    fn origin(&self) -> Option<&str> {
        Demo.origin()
    }

    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        Demo.validate(schema, body)
    }
}

/// D196: a challenge page whose head describes it after the account fails the case, though
/// its title is the expected one and no seeded name or email is in it.
#[laravel::test]
#[should_panic(expected = "challenge-page: head unlike login-page's without its title (D196)")]
async fn a_challenge_page_described_after_the_account_fails_d196() {
    run_auth_case(&DescribedChallenge, case("two-factor-challenge")).await;
}

/// D225: a login submit that skips the CSRF check fails the case.
#[laravel::test]
#[should_panic(expected = "login-no-csrf: status 200, expected 419")]
async fn a_login_without_csrf_fails_d225() {
    run_auth_case(&WithoutCsrf("_xk/auth/*"), case("two-factor-challenge")).await;
}

/// D226: a challenge submit that skips the CSRF check fails the case.
#[laravel::test]
#[should_panic(expected = "code-no-csrf: status 200, expected 419")]
async fn a_challenge_without_csrf_fails_d226() {
    run_auth_case(
        &WithoutCsrf("_xk/auth/two-factor"),
        case("two-factor-challenge"),
    )
    .await;
}

/// D226: a sign-up that skips the CSRF check fails the case.
#[laravel::test]
#[should_panic(expected = "register-no-csrf: status 200, expected 419")]
async fn a_sign_up_without_csrf_fails_d226() {
    run_auth_case(
        &Mailing::without_csrf("_xk/auth/register"),
        case("sign-up-link"),
    )
    .await;
}

/// D226: a reset submit that skips the CSRF check fails the case.
#[laravel::test]
#[should_panic(expected = "reset-no-csrf: status 200, expected 419")]
async fn a_reset_without_csrf_fails_d226() {
    run_auth_case(
        &Mailing::without_csrf("_xk/auth/reset-password"),
        case("sign-up-link"),
    )
    .await;
}

/// D227: a forgot submit that skips the CSRF check fails the case.
#[laravel::test]
#[should_panic(expected = "forgot-no-csrf: status 200, expected 419")]
async fn a_forgot_submit_without_csrf_fails_d227() {
    run_auth_case(
        &WithoutCsrf("_xk/auth/forgot-password"),
        case("account-enumeration"),
    )
    .await;
}

/// D227: a code request that skips the CSRF check fails the case.
#[laravel::test]
#[should_panic(expected = "code-login-no-csrf: status 200, expected 419")]
async fn a_code_request_without_csrf_fails_d227() {
    run_auth_case(
        &WithoutCsrf("_xk/auth/login-code"),
        case("phone-enumeration"),
    )
    .await;
}

/// D231: a code submit that skips the CSRF check fails the case.
#[laravel::test]
#[should_panic(expected = "code-no-csrf: status 422, expected 419")]
async fn a_code_submit_without_csrf_fails_d231() {
    run_auth_case(&WithoutCsrf("_xk/auth/code"), case("phone-enumeration")).await;
}

/// D232: a code reset that skips the CSRF check fails the case.
#[laravel::test]
#[should_panic(expected = "reset-code-no-csrf: status 422, expected 419")]
async fn a_code_reset_without_csrf_fails_d232() {
    run_auth_case(
        &WithoutCsrf("_xk/auth/reset-password"),
        case("phone-enumeration"),
    )
    .await;
}

/// D233: a code page served before any request for a code fails the case.
#[laravel::test]
#[should_panic(expected = "code-page-unrequested: status 200, expected 303")]
async fn a_code_page_without_a_request_fails_d233() {
    run_auth_case(&CodePageUnrequested, case("phone-enumeration")).await;
}

/// D235: a repeated sign-up for a pending new number that says a code was sent fails the case.
#[laravel::test]
#[should_panic(expected = "register-unknown-again: status 422, expected 200")]
async fn a_repeated_sign_up_that_tells_fails_d235() {
    run_auth_case(&RepeatSignUpTells, case("phone-enumeration")).await;
}

/// D234: a code submit after a sign-up for a taken number that says so fails the case.
#[laravel::test]
#[should_panic(expected = "code-after-register-known: body {\"errors\":{\"phone\"")]
async fn a_sign_up_code_that_tells_fails_d234() {
    run_auth_case(&SignUpCodeTells, case("phone-enumeration")).await;
}

/// D227: a code request that sends before CSRF refuses it fails, though the refusal is a 419.
#[laravel::test]
#[should_panic(
    expected = "code-login-no-csrf: the sender recorded a code for a refused csrf step (D227)"
)]
async fn a_code_sent_before_csrf_fails_d227() {
    run_auth_case(&CODE_BEFORE_CSRF, case("phone-enumeration")).await;
}

/// [`Demo`] whose submits under this path skip the CSRF check (D225 to D227 controls), or,
/// without a path, whose cross-site code requests record a code before the CSRF check (D227).
struct WithoutCsrf(&'static str);

/// [`WithoutCsrf`] with no path: the CSRF check stays and a code is recorded before it.
const CODE_BEFORE_CSRF: WithoutCsrf = WithoutCsrf("");

impl CaseBackend for WithoutCsrf {
    fn application(&self, case: &AuthCase) -> Application {
        demo_app_tuned(case, None, |options| {
            if self.0.is_empty() {
                options.sends_before_csrf = true;
            } else {
                options.csrf_except = Some(self.0);
            }
        })
    }

    async fn provision(&self, actor: &CaseActor) -> laravel::Result<()> {
        Demo.provision(actor).await
    }

    async fn sign_in(&self, app: &Application, actor: &CaseActor) -> Vec<TestResponse> {
        Demo.sign_in(app, actor).await
    }

    async fn change_account(
        &self,
        actor: &CaseActor,
        change: &AccountChange,
    ) -> laravel::Result<()> {
        Demo.change_account(actor, change).await
    }

    async fn table_rows(&self, app: &Application, table: &str, columns: &[String]) -> Vec<Value> {
        Demo.table_rows(app, table, columns).await
    }

    async fn sent_codes(&self, app: &Application) -> Vec<(String, Purpose)> {
        Demo.sent_codes(app).await
    }

    fn origin(&self) -> Option<&str> {
        Demo.origin()
    }

    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        Demo.validate(schema, body)
    }
}

/// [`Demo`] that serves the code page without a pending request (D233 control).
struct CodePageUnrequested;

impl CaseBackend for CodePageUnrequested {
    fn application(&self, case: &AuthCase) -> Application {
        demo_app_tuned(case, None, |options| options.code_page_unrequested = true)
    }

    async fn provision(&self, actor: &CaseActor) -> laravel::Result<()> {
        Demo.provision(actor).await
    }

    async fn sign_in(&self, app: &Application, actor: &CaseActor) -> Vec<TestResponse> {
        Demo.sign_in(app, actor).await
    }

    async fn change_account(
        &self,
        actor: &CaseActor,
        change: &AccountChange,
    ) -> laravel::Result<()> {
        Demo.change_account(actor, change).await
    }

    async fn table_rows(&self, app: &Application, table: &str, columns: &[String]) -> Vec<Value> {
        Demo.table_rows(app, table, columns).await
    }

    async fn sent_codes(&self, app: &Application) -> Vec<(String, Purpose)> {
        Demo.sent_codes(app).await
    }

    fn origin(&self) -> Option<&str> {
        Demo.origin()
    }

    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        Demo.validate(schema, body)
    }
}

/// [`Demo`] whose code submit after a sign-up for a taken number says so (D234 control).
struct SignUpCodeTells;

impl CaseBackend for SignUpCodeTells {
    fn application(&self, case: &AuthCase) -> Application {
        demo_app_tuned(case, None, |options| options.sign_up_code_tells = true)
    }

    async fn provision(&self, actor: &CaseActor) -> laravel::Result<()> {
        Demo.provision(actor).await
    }

    async fn sign_in(&self, app: &Application, actor: &CaseActor) -> Vec<TestResponse> {
        Demo.sign_in(app, actor).await
    }

    async fn change_account(
        &self,
        actor: &CaseActor,
        change: &AccountChange,
    ) -> laravel::Result<()> {
        Demo.change_account(actor, change).await
    }

    async fn table_rows(&self, app: &Application, table: &str, columns: &[String]) -> Vec<Value> {
        Demo.table_rows(app, table, columns).await
    }

    async fn sent_codes(&self, app: &Application) -> Vec<(String, Purpose)> {
        Demo.sent_codes(app).await
    }

    fn origin(&self) -> Option<&str> {
        Demo.origin()
    }

    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        Demo.validate(schema, body)
    }
}

/// [`Demo`] whose repeated sign-up for a pending number says a code was sent (D235 control).
struct RepeatSignUpTells;

impl CaseBackend for RepeatSignUpTells {
    fn application(&self, case: &AuthCase) -> Application {
        demo_app_tuned(case, None, |options| options.repeat_sign_up_tells = true)
    }

    async fn provision(&self, actor: &CaseActor) -> laravel::Result<()> {
        Demo.provision(actor).await
    }

    async fn sign_in(&self, app: &Application, actor: &CaseActor) -> Vec<TestResponse> {
        Demo.sign_in(app, actor).await
    }

    async fn change_account(
        &self,
        actor: &CaseActor,
        change: &AccountChange,
    ) -> laravel::Result<()> {
        Demo.change_account(actor, change).await
    }

    async fn table_rows(&self, app: &Application, table: &str, columns: &[String]) -> Vec<Value> {
        Demo.table_rows(app, table, columns).await
    }

    async fn sent_codes(&self, app: &Application) -> Vec<(String, Purpose)> {
        Demo.sent_codes(app).await
    }

    fn origin(&self) -> Option<&str> {
        Demo.origin()
    }

    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        Demo.validate(schema, body)
    }
}

/// [`Demo`] whose password change keeps the browser history (D236 control).
struct PasswordKeepsHistory;

impl CaseBackend for PasswordKeepsHistory {
    fn application(&self, case: &AuthCase) -> Application {
        demo_app_tuned(case, None, |options| options.password_keeps_history = true)
    }

    async fn provision(&self, actor: &CaseActor) -> laravel::Result<()> {
        Demo.provision(actor).await
    }

    async fn sign_in(&self, app: &Application, actor: &CaseActor) -> Vec<TestResponse> {
        Demo.sign_in(app, actor).await
    }

    async fn change_account(
        &self,
        actor: &CaseActor,
        change: &AccountChange,
    ) -> laravel::Result<()> {
        Demo.change_account(actor, change).await
    }

    async fn table_rows(&self, app: &Application, table: &str, columns: &[String]) -> Vec<Value> {
        Demo.table_rows(app, table, columns).await
    }

    async fn sent_codes(&self, app: &Application) -> Vec<(String, Purpose)> {
        Demo.sent_codes(app).await
    }

    fn origin(&self) -> Option<&str> {
        Demo.origin()
    }

    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        Demo.validate(schema, body)
    }
}

/// [`Demo`] whose login page refuses a signed-in visit (D199 control).
struct SignedInLoginRefused;

impl CaseBackend for SignedInLoginRefused {
    fn application(&self, case: &AuthCase) -> Application {
        demo_app_tuned(case, None, |options| {
            options.refuse_signed_in_guest_pages = true
        })
    }

    async fn provision(&self, actor: &CaseActor) -> laravel::Result<()> {
        Demo.provision(actor).await
    }

    async fn sign_in(&self, app: &Application, actor: &CaseActor) -> Vec<TestResponse> {
        Demo.sign_in(app, actor).await
    }

    fn origin(&self) -> Option<&str> {
        Demo.origin()
    }

    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        Demo.validate(schema, body)
    }
}

/// D199: a login page that refuses a signed-in visit, instead of showing it or sending the
/// actor home, fails the case.
#[laravel::test]
#[should_panic(expected = "login-signed-in: status 403, expected one of")]
async fn a_login_page_refusing_a_signed_in_visit_fails_d199() {
    run_auth_case(&SignedInLoginRefused, case("two-factor-challenge")).await;
}

/// D177: a challenge page titled after the account fails the case, though no seeded name or
/// email is in it (so `leaks` alone would pass it).
#[laravel::test]
#[should_panic(
    expected = "challenge-page: the page title \"Code for account 3\" from props.schema.title is not \"Two-factor authentication\""
)]
async fn a_challenge_page_titled_after_the_account_fails_d177() {
    run_auth_case(&TitledChallenge, case("two-factor-challenge")).await;
}

#[laravel::test]
#[should_panic(expected = "code-remember: remember-device cookie: Max-Age above 86400")]
async fn a_device_cookie_past_its_lifetime_fails_the_case() {
    run_auth_case(&LongDeviceLifetime, case("two-factor-remember-device")).await;
}

/// [`Demo`] with its mail recorded (D158): the fake goes in when the actor is provisioned,
/// inside the application, and stays until the case ends.
struct Mailing {
    fault: Option<MailFault>,
    /// Submits under this path skip the CSRF check (D226 controls).
    csrf_except: Option<&'static str>,
    fake: std::sync::Mutex<Option<laravel::mail::MailFake>>,
}

impl Mailing {
    fn new(fault: Option<MailFault>) -> Self {
        Self {
            fault,
            csrf_except: None,
            fake: std::sync::Mutex::new(None),
        }
    }

    fn without_csrf(path: &'static str) -> Self {
        Self {
            csrf_except: Some(path),
            ..Self::new(None)
        }
    }
}

impl CaseBackend for Mailing {
    fn application(&self, case: &AuthCase) -> Application {
        demo_app_tuned(case, self.fault, |options| {
            options.csrf_except = self.csrf_except;
        })
    }

    async fn provision(&self, actor: &CaseActor) -> laravel::Result<()> {
        *self.fake.lock().expect("the mail fake") = Some(laravel::mail::fake());
        Demo.provision(actor).await
    }

    async fn sign_in(&self, app: &Application, actor: &CaseActor) -> Vec<TestResponse> {
        Demo.sign_in(app, actor).await
    }

    fn origin(&self) -> Option<&str> {
        Demo.origin()
    }

    fn validate(&self, schema: &str, body: &Value) -> Result<(), String> {
        Demo.validate(schema, body)
    }

    async fn sent_mail(&self, _app: &Application) -> Vec<SentMail> {
        let fake = self.fake.lock().expect("the mail fake");
        let fake = fake.as_ref().expect("a provisioned actor");
        // The demo's one mailable, sent at once: any other mail would be missing here.
        assert!(
            fake.sent::<laravel::mail::Message>().is_empty()
                && fake.queued::<laravel::mail::Message>().is_empty()
                && fake.queued::<AccountLink>().is_empty(),
            "the demo sent a mail that is not an AccountLink"
        );
        fake.sent::<AccountLink>()
            .iter()
            .map(|sent| {
                let to: Vec<&str> = sent.to().iter().map(|address| address.email()).collect();
                assert_eq!(to.len(), 1, "one address per mail");
                let purpose = match sent.mailable().purpose {
                    LinkPurpose::SignUp => MailPurpose::SignUp,
                    LinkPurpose::Reset => MailPurpose::Reset,
                };
                SentMail::new(to[0], purpose, sent.mailable().url.clone())
            })
            .collect()
    }
}

#[laravel::test]
async fn sign_up_link_d158() {
    run_auth_case(&Mailing::new(None), case("sign-up-link")).await;
}

#[laravel::test]
#[should_panic(expected = "register-a2: effects.mail: the link https://evil.example/")]
async fn a_link_from_the_request_host_fails_d158() {
    run_auth_case(
        &Mailing::new(Some(MailFault::RequestHost)),
        case("sign-up-link"),
    )
    .await;
}

#[laravel::test]
#[should_panic(expected = "finish-replaced: status 200, expected 422")]
async fn a_replaced_link_that_still_works_fails_d158() {
    run_auth_case(
        &Mailing::new(Some(MailFault::EveryLinkLive)),
        case("sign-up-link"),
    )
    .await;
}

#[laravel::test]
#[should_panic(expected = "finish-expired: status 200, expected 422")]
async fn a_link_without_expiry_fails_d158() {
    run_auth_case(
        &Mailing::new(Some(MailFault::NoExpiry)),
        case("sign-up-link"),
    )
    .await;
}

#[laravel::test]
#[should_panic(expected = "forgot-pending: effects.mail: the fake recorded")]
async fn a_reset_mail_for_a_pending_email_fails_d158() {
    run_auth_case(
        &Mailing::new(Some(MailFault::ResetForPending)),
        case("sign-up-link"),
    )
    .await;
}

#[laravel::test]
#[should_panic(expected = "register-e: effects.mail")]
async fn an_inertia_sign_up_without_a_link_fails_d222() {
    run_auth_case(
        &Mailing::new(Some(MailFault::InertiaNoMail)),
        case("sign-up-link"),
    )
    .await;
}

#[laravel::test]
#[should_panic(expected = "register-e: location")]
async fn an_inertia_sign_up_sent_home_fails_d222() {
    run_auth_case(
        &Mailing::new(Some(MailFault::InertiaSentHome)),
        case("sign-up-link"),
    )
    .await;
}

#[laravel::test]
#[should_panic(expected = "finish-reset-unknown: answers")]
async fn a_refused_reset_naming_a_pending_email_fails_d187() {
    run_auth_case(
        &Mailing::new(Some(MailFault::PendingResetTold)),
        case("sign-up-link"),
    )
    .await;
}

#[laravel::test]
#[should_panic(expected = "register-a1: the answer carries the mailed link linkA1")]
async fn an_answer_carrying_the_link_fails_d158() {
    run_auth_case(
        &Mailing::new(Some(MailFault::EchoLink)),
        case("sign-up-link"),
    )
    .await;
}

/// D173: `jarFrom` on a submit other than a challenge submit is refused, so a replay always
/// asks the server's own attempt count.
#[laravel::test]
#[should_panic(expected = "a `jarFrom` submit in an `auth` case is a plain-JSON challenge submit")]
async fn a_replayed_login_is_refused_d173() {
    let copy = case_with("two-factor-attempt-cap", |request| {
        step_mut(request, "login-again")["jarFrom"] = Value::from("wrong-1");
    });
    run_auth_case(&Demo, copy.path()).await;
}

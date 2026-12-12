//! Telegram sign-in (D215) end to end in the demo, with laravel-rust's HTTP fake standing in for
//! `oauth.telegram.org`: the authorization URL, the code exchange with HTTP Basic, the ID token
//! checked against the keys, two-factor required for sign-in and linking.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::Application;
use laravel::http::client::{self, HttpFake, Request as Sent};
use laravel::testing::{MakesHttpRequests as _, TestResponse};
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair as _};
use serde_json::{Value, json};
use xitekit_laravel_rust::social::{
    PROVIDER_FAILED, RefusalReason, SocialEvent, TELEGRAM_JWKS_URL, TELEGRAM_TOKEN_URL,
};
use xitekit_laravel_rust::testing::inertia_visit;
use xitekit_laravel_rust::two_factor::{Totp, TotpSecret};

use crate::social::SETTINGS_PAGE;
use crate::tests::support;
use crate::tests_social::{
    ACTIONS, Browser, assert_callback, events, json_client, location, log_in, login_error, now,
    signed_in, social_flows,
};
use crate::users::DEMO_PASSWORD;

const BOT: &str = "123456789";
const SECRET: &str = "synthetic-telegram-secret";
const START: &str = "/auth/telegram/redirect";
const CALLBACK: &str = "/auth/telegram/callback";
const SUBJECT: &str = "1234123412341234123";

fn demo() -> Application {
    crate::app_with(Some(crate::DemoOptions::default()))
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_DEBUG", "false"),
            ("TELEGRAM_CLIENT_ID", BOT),
            ("TELEGRAM_CLIENT_SECRET", SECRET),
            (
                "TELEGRAM_REDIRECT_URI",
                "http://localhost/auth/telegram/callback",
            ),
        ])
        .create()
}

fn key() -> EcdsaKeyPair {
    let random = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &random).unwrap();
    EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &random).unwrap()
}

fn keys(key: &EcdsaKeyPair) -> Value {
    let point = key.public_key().as_ref();
    json!({"keys": [{
        "kty": "EC", "crv": "P-256", "kid": "k1", "use": "sig", "alg": "ES256",
        "x": URL_SAFE_NO_PAD.encode(&point[1..33]),
        "y": URL_SAFE_NO_PAD.encode(&point[33..65]),
    }]})
}

fn id_token(key: &EcdsaKeyPair, claims: &Value) -> String {
    let signed = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(json!({"alg": "ES256", "kid": "k1"}).to_string()),
        URL_SAFE_NO_PAD.encode(claims.to_string())
    );
    let signature = key.sign(&SystemRandom::new(), signed.as_bytes()).unwrap();
    format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature.as_ref()))
}

fn claims() -> Value {
    json!({
        "iss": "https://oauth.telegram.org", "aud": BOT, "sub": SUBJECT,
        "iat": now() - 5, "exp": now() + 3600, "id": 987_654_321,
        "name": "Dana Example", "preferred_username": "dana_example",
    })
}

/// Telegram's endpoints: `signer` signs the token, `published` is the key set served.
async fn telegram(app: &Application, signer: &EcdsaKeyPair, published: &EcdsaKeyPair) -> HttpFake {
    telegram_with(app, id_token(signer, &claims()), keys(published)).await
}

async fn telegram_with(app: &Application, token: String, keys: Value) -> HttpFake {
    app.scope(async move || {
        client::fake()
            .with(
                TELEGRAM_TOKEN_URL,
                json!({"access_token": "synthetic", "token_type": "Bearer", "expires_in": 3600, "id_token": token}),
            )
            .with(TELEGRAM_JWKS_URL, keys)
            .prevent_stray_requests()
    })
    .await
}

async fn seed(app: &Application, user: i64) {
    social_flows(app)
        .await
        .accounts()
        .seed(user, "telegram", SUBJECT);
}

fn query(url: &str) -> Vec<(String, String)> {
    let (_, query) = url.split_once('?').expect("a query");
    query
        .split('&')
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (key.to_owned(), value.to_owned())
        })
        .collect()
}

fn param(pairs: &[(String, String)], name: &str) -> String {
    pairs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.clone())
        .unwrap_or_default()
}

/// A start and a callback with the start's own `state`; the callback's answer.
async fn round_trip<'a>(app: &Application, browser: &'a mut Browser) -> &'a TestResponse {
    let start = browser.send(app.get(START)).await;
    start
        .assert_status(302)
        .assert_header("cache-control", "no-store")
        .assert_header("referrer-policy", "no-referrer");
    let to = start.header("location").expect("a redirect").to_owned();
    assert!(to.starts_with("https://oauth.telegram.org/auth?"), "{to}");
    let pairs = query(&to);
    assert_eq!(param(&pairs, "client_id"), BOT);
    assert_eq!(param(&pairs, "scope"), "openid+profile");
    assert_eq!(param(&pairs, "code_challenge_method"), "S256");
    let state = param(&pairs, "state");
    browser
        .send(app.get(format!("{CALLBACK}?code=synthetic-code&state={state}")))
        .await
}

fn refused() -> Value {
    json!(PROVIDER_FAILED.replace("{provider}", "Telegram"))
}

async fn enroll(app: &Application, browser: &mut Browser) {
    let setup = browser
        .send(
            json_client(app.post("/_xk/profile/two-factor/enable"))
                .json(json!({"values": {"current_password": DEMO_PASSWORD}})),
        )
        .await
        .json();
    let secret = TotpSecret::from_base32(setup["setup"]["secret"].as_str().unwrap()).unwrap();
    let code = Totp::new().code(&secret, Totp::step_at(now()));
    browser
        .send(
            json_client(app.post("/_xk/profile/two-factor/confirm"))
                .json(json!({"values": {"code": code}})),
        )
        .await
        .assert_ok();
}

fn basic_exchange(sent: &Sent) -> bool {
    let basic = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{BOT}:{SECRET}"))
    );
    let body = String::from_utf8_lossy(sent.body()).into_owned();
    sent.url() == TELEGRAM_TOKEN_URL
        && sent.has_header("authorization", &basic)
        && body.contains("grant_type=authorization_code")
        && body.contains("code_verifier=")
        && body.contains(&format!("client_id={BOT}"))
        && !body.contains("client_secret")
        && !body.contains(SECRET)
}

#[laravel::test]
async fn the_login_page_offers_telegram_with_its_mark() {
    let app = demo();
    let page = app.get("/login").header("X-Inertia", "true").await;
    let form = &page.json()["props"]["schema"];
    support::assert_valid("form", None, form);
    assert_eq!(
        form["providers"],
        json!([{"id": "telegram", "label": "Continue with Telegram", "href": START}])
    );
    let visit = app.get(START).header("X-Inertia", "true").await;
    visit
        .assert_status(409)
        .assert_header("cache-control", "no-store")
        .assert_header("referrer-policy", "no-referrer");
    assert!(
        visit
            .header("x-inertia-location")
            .is_some_and(|to| to.starts_with("https://oauth.telegram.org/auth?"))
    );
}

#[laravel::test]
async fn telegram_signs_in_only_an_actor_with_two_factor() {
    let app = demo();
    seed(&app, 2).await;
    let signer = key();
    let http = telegram(&app, &signer, &signer).await;

    // Without two-factor: the one refusal, after a real exchange.
    let mut browser = Browser::default();
    let callback = round_trip(&app, &mut browser).await;
    assert_callback(callback, "/login");
    assert_eq!(login_error(&app, &mut browser).await, refused());
    assert!(!signed_in(&app, &mut browser).await);
    http.assert_sent(basic_exchange);
    assert!(events(&app).await.contains(&(
        Some(2),
        SocialEvent::SignInRefused {
            provider: "telegram".into(),
            reason: RefusalReason::TwoFactorRequired,
        }
    )));

    // With two-factor: the challenge, never past it.
    let mut owner = Browser::default();
    log_in(&app, &mut owner).await;
    enroll(&app, &mut owner).await;
    let mut fresh = Browser::default();
    let callback = round_trip(&app, &mut fresh).await;
    assert_callback(callback, crate::two_factor::CHALLENGE_PAGE);
    assert!(!signed_in(&app, &mut fresh).await);
}

#[laravel::test]
async fn a_forged_state_or_key_is_refused() {
    let app = demo();
    seed(&app, 2).await;
    let mut owner = Browser::default();
    log_in(&app, &mut owner).await;
    enroll(&app, &mut owner).await;

    // A callback whose state is not the start's: refused before any exchange.
    let signer = key();
    let http = telegram(&app, &signer, &signer).await;
    let mut browser = Browser::default();
    browser.send(app.get(START)).await.assert_status(302);
    let callback = browser
        .send(app.get(format!("{CALLBACK}?code=synthetic-code&state=forged")))
        .await;
    assert_callback(callback, "/login");
    http.assert_nothing_sent();
    assert_eq!(login_error(&app, &mut browser).await, refused());
    drop(http);

    // A token signed by a key Telegram does not publish.
    let published = key();
    let http = telegram(&app, &key(), &published).await;
    let mut browser = Browser::default();
    let callback = round_trip(&app, &mut browser).await;
    assert_callback(callback, "/login");
    assert!(!signed_in(&app, &mut browser).await);
    http.assert_sent(|sent| sent.url() == TELEGRAM_JWKS_URL);
    assert!(events(&app).await.contains(&(
        None,
        SocialEvent::SignInRefused {
            provider: "telegram".into(),
            reason: RefusalReason::Claims,
        }
    )));
}

#[laravel::test]
async fn a_cancel_at_telegram_returns_quietly() {
    let app = demo();
    let signer = key();
    let http = telegram(&app, &signer, &signer).await;
    let mut browser = Browser::default();
    let start = browser.send(app.get(START)).await;
    let state = param(&query(start.header("location").unwrap()), "state");
    let callback = browser
        .send(app.get(format!("{CALLBACK}?error=access_denied&state={state}")))
        .await;
    assert_callback(callback, "/login");
    http.assert_nothing_sent();
    assert!(login_error(&app, &mut browser).await.is_null());

    // A "cancel" without this browser's state is no answer to its start.
    let mut browser = Browser::default();
    browser.send(app.get(START)).await.assert_status(302);
    let callback = browser
        .send(app.get(format!("{CALLBACK}?error=access_denied")))
        .await;
    assert_callback(callback, "/login");
    assert_eq!(login_error(&app, &mut browser).await, refused());
}

#[laravel::test]
async fn linking_telegram_needs_two_factor() {
    let app = demo();
    let signer = key();
    let _http = telegram(&app, &signer, &signer).await;
    let mut browser = Browser::default();
    log_in(&app, &mut browser).await;

    let page = browser
        .send(inertia_visit(app.get(SETTINGS_PAGE), ""))
        .await;
    let form = page.json()["props"]["schema"].clone();
    support::assert_valid("form", None, &form);
    assert_eq!(
        form["social"]["providers"],
        json!([{"id": "telegram", "label": "Telegram", "status": "unlinked", "actions": []}]),
        "no link action without two-factor"
    );
    browser
        .send(
            json_client(app.post(format!("{ACTIONS}/link"))).json(json!({
                "provider": "telegram", "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await
        .assert_status(403);

    enroll(&app, &mut browser).await;
    let asked = browser
        .send(
            json_client(app.post(format!("{ACTIONS}/link"))).json(json!({
                "provider": "telegram", "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await;
    assert_eq!(asked.json(), json!({"redirect": START}));
    let callback = round_trip(&app, &mut browser).await;
    assert_callback(callback, SETTINGS_PAGE);
    assert!(social_flows(&app).await.accounts().linked(2, "telegram"));
    assert_eq!(location(callback), SETTINGS_PAGE);
}

fn refusals(events: Vec<(Option<i64>, SocialEvent)>) -> Vec<RefusalReason> {
    events
        .into_iter()
        .filter_map(|(_, event)| match event {
            SocialEvent::SignInRefused { reason, .. } => Some(reason),
            _ => None,
        })
        .collect()
}

#[laravel::test]
async fn exchange_failures_bad_claims_and_replays_answer_alike() {
    let app = demo();
    seed(&app, 2).await;
    let signer = key();

    // The token endpoint fails.
    let http = app
        .scope(async || {
            client::fake()
                .with(TELEGRAM_TOKEN_URL, client::response().status(500))
                .prevent_stray_requests()
        })
        .await;
    let mut browser = Browser::default();
    assert_callback(round_trip(&app, &mut browser).await, "/login");
    assert_eq!(login_error(&app, &mut browser).await, refused());
    drop(http);

    // A token for another bot.
    let mut other_bot = claims();
    other_bot["aud"] = json!("987654321");
    let http = telegram_with(&app, id_token(&signer, &other_bot), keys(&signer)).await;
    let mut browser = Browser::default();
    assert_callback(round_trip(&app, &mut browser).await, "/login");
    drop(http);

    // The same callback twice: the second finds no flow and sends nothing.
    let http = telegram(&app, &signer, &signer).await;
    let mut browser = Browser::default();
    let start = browser.send(app.get(START)).await;
    let state = param(&query(start.header("location").unwrap()), "state");
    let callback = format!("{CALLBACK}?code=synthetic-code&state={state}");
    browser.send(app.get(&callback)).await;
    let before = http.sent().len();
    assert_callback(browser.send(app.get(&callback)).await, "/login");
    assert_eq!(http.sent().len(), before);

    // A repeated parameter.
    let mut browser = Browser::default();
    let start = browser.send(app.get(START)).await;
    let state = param(&query(start.header("location").unwrap()), "state");
    let before = http.sent().len();
    let callback = browser
        .send(app.get(format!("{CALLBACK}?code=a&code=b&state={state}")))
        .await;
    assert_callback(callback, "/login");
    assert_eq!(http.sent().len(), before);

    let reasons = refusals(events(&app).await);
    assert!(reasons.contains(&RefusalReason::Provider));
    assert!(reasons.contains(&RefusalReason::Claims));
    assert!(reasons.contains(&RefusalReason::NoFlow));
}

#[laravel::test]
async fn a_new_key_is_fetched_once() {
    let app = demo();
    seed(&app, 2).await;
    let mut owner = Browser::default();
    log_in(&app, &mut owner).await;
    enroll(&app, &mut owner).await;
    let old = key();
    let new = key();
    let mut rotated = keys(&new);
    rotated["keys"][0]["kid"] = json!("k1");
    let token = id_token(&new, &claims());
    let http = app
        .scope(async move || {
            client::fake()
                .with(
                    TELEGRAM_TOKEN_URL,
                    json!({"access_token": "synthetic", "id_token": token}),
                )
                .with(
                    TELEGRAM_JWKS_URL,
                    client::sequence().push(keys(&old)).push(rotated),
                )
                .prevent_stray_requests()
        })
        .await;
    // Cold: the old set is fetched; the token's key (same kid, other key) fails the signature.
    let mut browser = Browser::default();
    assert_callback(round_trip(&app, &mut browser).await, "/login");
    let fetched = |http: &HttpFake| {
        http.sent()
            .iter()
            .filter(|sent| sent.url() == TELEGRAM_JWKS_URL)
            .count()
    };
    assert_eq!(fetched(&http), 1);
    drop(http);

    // A kid the kept set lacks refetches once a minute at most.
    let newer = key();
    let mut set = keys(&newer);
    set["keys"][0]["kid"] = json!("k2");
    let mut header_claims = claims();
    header_claims["sub"] = json!(SUBJECT);
    let signed = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(json!({"alg": "ES256", "kid": "k2"}).to_string()),
        URL_SAFE_NO_PAD.encode(header_claims.to_string())
    );
    let signature = newer.sign(&SystemRandom::new(), signed.as_bytes()).unwrap();
    let token = format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature.as_ref()));
    let http = telegram_with(&app, token, set).await;
    let mut browser = Browser::default();
    assert_callback(
        round_trip(&app, &mut browser).await,
        crate::two_factor::CHALLENGE_PAGE,
    );
    assert_eq!(fetched(&http), 1);
    let mut browser = Browser::default();
    round_trip(&app, &mut browser).await;
    assert_eq!(fetched(&http), 1, "the kept set now has k2");
}

#[laravel::test]
async fn a_failed_link_returns_to_settings_without_a_link() {
    let app = demo();
    let mut browser = Browser::default();
    log_in(&app, &mut browser).await;
    enroll(&app, &mut browser).await;
    let http = telegram(&app, &key(), &key()).await;
    browser
        .send(
            json_client(app.post(format!("{ACTIONS}/link"))).json(json!({
                "provider": "telegram", "values": {"current_password": DEMO_PASSWORD}
            })),
        )
        .await
        .assert_ok();
    assert_callback(round_trip(&app, &mut browser).await, SETTINGS_PAGE);
    assert!(!social_flows(&app).await.accounts().linked(2, "telegram"));
    let page = browser
        .send(inertia_visit(app.get(SETTINGS_PAGE), ""))
        .await
        .json();
    assert_eq!(page["props"]["xk"]["notify"][0]["type"], json!("error"));
    drop(http);
}

#[laravel::test]
async fn a_relative_or_missing_callback_url_leaves_telegram_off() {
    for redirect in [None, Some("/auth/telegram/callback")] {
        let mut envs = vec![
            ("APP_DEBUG", "false"),
            ("TELEGRAM_CLIENT_ID", BOT),
            ("TELEGRAM_CLIENT_SECRET", SECRET),
        ];
        if let Some(redirect) = redirect {
            envs.push(("TELEGRAM_REDIRECT_URI", redirect));
        }
        let app = crate::app_with(Some(crate::DemoOptions::default()))
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs(envs)
            .create();
        app.get(START).await.assert_status(404);
        let page = app.get("/login").header("X-Inertia", "true").await;
        assert!(page.json()["props"]["schema"].get("providers").is_none());
    }
}

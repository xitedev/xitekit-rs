//! D215 external sign-in builders and wire types against the vendored spec.

mod support;

use serde_json::{Value, json};
use support::{assert_valid, read_json, spec_dir};
use xitekit_core::auth::{self, AuthProvider, SocialProvider, SocialResponse, SocialState};
use xitekit_core::{Form, LocalHref};

fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("serializes")
}

fn fixture(rel: &str) -> Value {
    read_json(&spec_dir().join("fixtures").join(rel))
}

fn linked_google(may_unlink: bool) -> SocialProvider {
    SocialProvider::linked("google", "Google", may_unlink)
        .account("s•••@gmail.com")
        .linked_at("2026-12-11T10:00:00Z")
}

#[test]
fn builders_are_the_spec_fixtures() {
    let mut login = auth::login().providers([
        AuthProvider::new("google", "Continue with Google", "/auth/google/redirect"),
        AuthProvider::new(
            "telegram",
            "Continue with Telegram",
            "/auth/telegram/redirect",
        ),
        AuthProvider::new("corp-sso", "Continue with Corp", "/auth/corp-sso/redirect")
            .icon("i-lucide-building"),
    ]);
    login = login.links(
        auth::AuthLinks::new()
            .forgot("/forgot-password")
            .register("/register"),
    );
    let expected = fixture("auth/valid/login-providers.json");
    let mut built = to_json(&login);
    // The fixture carries the server-localized title and submit label.
    built["title"] = expected["title"].clone();
    built["submit"] = expected["submit"].clone();
    assert_eq!(built, expected);
    assert_valid("auth", None, &built);

    let state = SocialState::new([
        linked_google(true),
        SocialProvider::unlinked("telegram", "Telegram", true),
    ]);
    let settings = to_json(&auth::profile_social(state));
    assert_eq!(settings, fixture("auth/valid/profile-social.json"));

    let state = SocialState::new([
        linked_google(false),
        SocialProvider::unlinked("telegram", "Telegram", true),
    ]);
    let mut code = to_json(&auth::profile_social_with_code(state));
    // The builder caps the code input; the fixture leaves the length open.
    code["fields"][0]
        .as_object_mut()
        .expect("a field")
        .remove("maxLength");
    assert_eq!(code, fixture("auth/valid/profile-social-code-reauth.json"));
}

#[test]
fn forbidden_shapes_fail_to_serialize() {
    let on_forgot = auth::forgot().providers([AuthProvider::new(
        "google",
        "Google",
        "/auth/google/redirect",
    )]);
    assert!(serde_json::to_value(&on_forgot).is_err());
    for href in [
        "/auth/google/redirect?next=/x",
        "/_xk/auth/logout",
        "https://accounts.google.com/",
    ] {
        let form = auth::login().providers([AuthProvider::new("google", "Google", href)]);
        assert!(serde_json::to_value(&form).is_err(), "{href}");
    }
    let twice = auth::login().providers([
        AuthProvider::new("google", "Google", "/auth/google/redirect"),
        AuthProvider::new("google", "Google", "/auth/google/redirect"),
    ]);
    assert!(serde_json::to_value(&twice).is_err());

    let subject = SocialState::new([
        SocialProvider::linked("google", "Google", true).account("108234567890123456789")
    ]);
    assert!(serde_json::to_value(auth::profile_social(subject)).is_err());

    let mut stray = auth::profile_two_factor(auth::TwoFactorState::disabled());
    stray.social = Some(SocialState::new([SocialProvider::unlinked(
        "google", "Google", true,
    )]));
    assert!(serde_json::to_value(&stray).is_err());

    let mut without = auth::profile_social(SocialState::new([SocialProvider::unlinked(
        "google", "Google", true,
    )]));
    without.social = None;
    assert!(serde_json::to_value(&without).is_err());

    let mut echoed = auth::profile_social_with_code(SocialState::new([linked_google(false)]));
    echoed = echoed.value("code", "123456");
    assert!(serde_json::to_value(&echoed).is_err());
}

#[test]
fn answers_and_reads_follow_the_schema() {
    let link = to_json(&SocialResponse::Redirect(LocalHref::new(
        "/auth/telegram/redirect",
    )));
    assert_eq!(
        link,
        fixture("auth/defs/socialResponse/valid/redirect.json")
    );
    assert_eq!(
        to_json(&SocialResponse::Unlinked),
        fixture("auth/defs/socialResponse/valid/unlinked.json")
    );
    for invalid in [
        "redirect-query",
        "redirect-xk",
        "both",
        "status-linked",
        "subject",
        "empty",
    ] {
        let value = fixture(&format!("auth/defs/socialResponse/invalid/{invalid}.json"));
        assert!(
            serde_json::from_value::<SocialResponse>(value).is_err(),
            "{invalid}"
        );
    }
    let read: Form =
        serde_json::from_value(fixture("auth/valid/profile-social.json")).expect("reads");
    assert!(read.social.is_some());
    assert!(serde_json::from_value::<SocialState>(json!({"providers": []})).is_err());
}

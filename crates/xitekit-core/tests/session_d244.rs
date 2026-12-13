//! D244: `xk.session` and the session status answer.

use std::time::Duration;

use serde_json::json;
use xitekit_core::{Menu, SessionSettings, SessionStatus, SharedProps, SharedUser};

fn settings() -> SessionSettings {
    SessionSettings::new(Duration::from_secs(1800)).warn(Duration::from_secs(120))
}

#[test]
fn a_signed_in_app_page_carries_the_session_settings() {
    let shared =
        SharedProps::app("en", SharedUser::new(1, "Ada"), Menu::default()).session(settings());
    let json = serde_json::to_value(&shared).unwrap();
    assert_eq!(
        json["session"],
        json!({"idleSeconds": 1800, "warnSeconds": 120})
    );
}

#[test]
fn a_guest_page_never_carries_them() {
    let shared = SharedProps::guest("en").session(settings());
    let json = serde_json::to_value(&shared).unwrap();
    assert!(json.get("session").is_none());
}

#[test]
fn out_of_range_settings_fail_closed() {
    for settings in [
        SessionSettings::new(Duration::from_secs(600)),
        SessionSettings::new(Duration::from_secs(86_401)),
        SessionSettings::new(Duration::from_secs(1800)).warn(Duration::from_secs(10)),
        SessionSettings::new(Duration::from_secs(1800)).warn(Duration::from_secs(601)),
    ] {
        assert!(serde_json::to_value(settings).is_err(), "{settings:?}");
    }
    for json in [
        json!({"idleSeconds": 600}),
        json!({"idleSeconds": 1800, "warnSeconds": 900}),
        json!({"warnSeconds": 120}),
        json!({"idleSeconds": 1800, "expiresAt": "2026-12-13T20:00:00Z"}),
    ] {
        assert!(
            serde_json::from_value::<SessionSettings>(json.clone()).is_err(),
            "{json}"
        );
    }
}

#[test]
fn the_status_is_capped_and_closed() {
    assert_eq!(
        serde_json::to_value(SessionStatus::new(90)).unwrap(),
        json!({"remaining": 90})
    );
    assert_eq!(SessionStatus::new(100_000).remaining, 86_400);
    assert!(
        serde_json::from_value::<SessionStatus>(json!({"remaining": 60, "sessionId": "x"}))
            .is_err()
    );
}

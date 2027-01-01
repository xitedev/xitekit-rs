//! D254: the `profile.sessions` preset, its state and the answer of its calls.

use serde_json::{Value, json};
use xitekit_core::auth::{
    self, McpReauth, SessionsResponse, SessionsState, SignIn, SignInClient, SignInDevice,
};
use xitekit_core::{Field, Form, FormPreset, InputType};

const ROOT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../vendor/xitekit-spec/fixtures/auth/"
);
const AT: &str = "2026-12-31T08:15:00Z";

fn fixture(rel: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(format!("{ROOT}{rel}")).unwrap()).unwrap()
}

fn sign_in(n: usize) -> SignIn {
    let client = SignInClient::new(SignInDevice::Desktop)
        .browser("Firefox")
        .system("Windows");
    SignIn::new(format!("{n:022}"), client, AT)
}

fn state(others: usize) -> SessionsState {
    SessionsState::new(
        McpReauth::Password,
        sign_in(0),
        (1..=others).map(sign_in).collect(),
    )
}

#[test]
fn every_valid_page_survives_the_builder_types() {
    for name in ["", "-code-reauth", "-signin-reauth", "-more", "-remembered"] {
        let wire = fixture(&format!("valid/profile-sessions{name}.json"));
        let read: Form = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(serde_json::to_value(&read).unwrap(), wire, "{name}");
        // The builder makes the same form of the same state.
        let built = auth::profile_sessions(read.sessions.clone().expect("a state"));
        let built = serde_json::to_value(&built).unwrap();
        assert_eq!(built["sessions"], wire["sessions"]);
        assert_eq!(built["values"], wire["values"]);
        assert_eq!(built["fields"][0]["name"], wire["fields"][0]["name"]);
    }
}

#[test]
fn every_invalid_page_is_refused() {
    let mut seen = 0;
    for entry in std::fs::read_dir(format!("{ROOT}invalid")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name.starts_with("profile-sessions-") {
            seen += 1;
            assert!(
                serde_json::from_value::<Form>(fixture(&format!("invalid/{name}"))).is_err(),
                "{name}"
            );
        }
    }
    assert!(seen >= 25, "{seen}");
}

#[test]
fn a_page_that_would_break_the_contract_is_not_sent() {
    let broken = |change: fn(&mut SessionsState)| {
        let mut state = state(2);
        change(&mut state);
        auth::profile_sessions(state)
    };
    let forms = [
        broken(|s| s.items[1].current = true),
        broken(|s| s.items[0].current = false),
        broken(|s| s.items[1].id = s.items[2].id.clone()),
        // As long as a session id of laravel-rust.
        broken(|s| s.items[1].id = "a".repeat(40)),
        broken(|s| s.items[1].actions.clear()),
        broken(|s| s.items[1].client.browser = Some("Mozilla/5.0 (X11; Linux)".into())),
        broken(|s| s.items[1].client.system = Some("Windows 11".into())),
        broken(|s| s.items[1].place = Some("Kyiv\u{202e}".into())),
        broken(|s| s.items[1].last_active_at = "yesterday".into()),
        broken(|s| s.more = Some(1)),
        broken(|s| s.actions.clear()),
        broken(|s| s.items.clear()),
        auth::profile_sessions(state(1)).field(Field::input(InputType::Text, "note")),
        {
            let mut form = auth::profile_sessions(state(1));
            form.endpoint = "/_xk/auth/sessions".to_owned();
            form
        },
        {
            let mut form = auth::profile_sessions(state(1));
            form.sessions = None;
            form
        },
        {
            let mut form = auth::profile_password();
            form.sessions = Some(state(1));
            form
        },
    ];
    for form in forms {
        assert!(serde_json::to_value(&form).is_err(), "{form:?}");
    }
}

#[test]
fn more_than_fifty_are_cut_and_counted() {
    assert_eq!(state(49).more, None);
    let long = state(60);
    assert_eq!((long.items.len(), long.more), (50, Some(11)));
    assert!(long.items[0].current);
    let form = auth::profile_sessions(long);
    assert_eq!(form.preset, Some(FormPreset::ProfileSessions));
    assert!(serde_json::to_value(&form).is_ok());
}

#[test]
fn the_answer_says_only_that_it_ended() {
    assert_eq!(
        serde_json::to_value(SessionsResponse::Ended {}).unwrap(),
        json!({"status": "ended"})
    );
    assert!(
        serde_json::from_value::<SessionsResponse>(json!({"status": "ended", "count": 3})).is_err()
    );
}

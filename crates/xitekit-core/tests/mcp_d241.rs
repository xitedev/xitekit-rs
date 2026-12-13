//! D241 and D242 MCP consent and profile builders and wire types against the vendored spec.

mod support;

use serde_json::{Value, json};
use support::{assert_valid, read_json, spec_dir};
use xitekit_core::Form;
use xitekit_core::auth::{
    self, ConsentResponse, ConsentState, LevelDays, McpClient, McpConnection, McpItemAction,
    McpLevel, McpLimits, McpMaxLevel, McpReauth, McpResponse, McpState, McpToken,
};

fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("serializes")
}

fn fixture(rel: &str) -> Value {
    read_json(&spec_dir().join("fixtures").join(rel))
}

fn acme() -> McpClient {
    McpClient::new("Acme Assistant", "agent.example.com").verified(true)
}

fn consent_state() -> ConsentState {
    ConsentState::new(
        "Qm9vS2V5RXhhbXBsZVJlcXVlc3QxMjM",
        acme(),
        "agent.example.com",
        "Dana Example",
        McpLevel::Write,
        McpLevel::Full,
    )
}

fn token() -> McpToken {
    McpToken::new(
        7,
        "Reports script",
        McpLevel::Read,
        "xkmcp_pat_Ab12",
        "2026-12-01T09:00:00Z",
        "2027-12-01T09:00:00Z",
    )
    .last_used_at("2026-12-12T18:30:00Z")
}

fn connection() -> McpConnection {
    McpConnection::new(
        3,
        acme(),
        McpLevel::Write,
        "2026-12-10T08:00:00Z",
        "2027-03-10T08:00:00Z",
    )
}

fn mcp_state(max: McpMaxLevel, reauth: McpReauth) -> McpState {
    McpState::new(
        "https://admin.example.com/mcp",
        max,
        reauth,
        vec![token()],
        vec![connection()],
        McpLimits::default(),
    )
}

#[test]
fn builders_are_the_spec_fixtures() {
    let consent = to_json(&auth::consent(consent_state(), McpReauth::Password));
    assert_eq!(consent, fixture("auth/valid/consent.json"));
    assert_valid("auth", None, &consent);

    let profile = to_json(&auth::profile_mcp(mcp_state(
        McpMaxLevel::Write,
        McpReauth::Password,
    )));
    assert_eq!(profile, fixture("auth/valid/profile-mcp.json"));
    assert_valid("auth", None, &profile);

    let none = to_json(&auth::profile_mcp(McpState::new(
        "https://admin.example.com/mcp",
        McpMaxLevel::None,
        McpReauth::Signin,
        vec![token()],
        vec![connection()],
        McpLimits::default(),
    )));
    assert_eq!(none, fixture("auth/valid/profile-mcp-cap-none.json"));
}

#[test]
fn a_read_only_loopback_consent_carries_no_field() {
    let state = ConsentState::new(
        "Qm9vS2V5RXhhbXBsZVJlcXVlc3QxMjM",
        McpClient::new("Local agent", "tools.example.net"),
        "127.0.0.1:53682",
        "Dana Example",
        McpLevel::Read,
        McpLevel::Read,
    )
    .loopback_only(true);
    let form = to_json(&auth::consent(state, McpReauth::Password));
    assert_eq!(form, fixture("auth/valid/consent-read-loopback.json"));
}

#[test]
fn the_requested_level_is_capped() {
    let state = consent_state();
    assert_eq!(state.requested, McpLevel::Write);
    assert!(!state.allows(McpLevel::Full));
    assert_eq!(state.reauth, vec![McpLevel::Write]);
}

#[test]
fn consent_states_fail_closed() {
    let mut verified_loopback = consent_state();
    verified_loopback.redirect_host = "127.0.0.1:53682".into();
    let mut unicode_host = consent_state();
    unicode_host.client.client_host = "\u{430}gent.example.com".into();
    let mut bidi_name = consent_state();
    bidi_name.client.name = "Acme \u{202e}Assistant".into();
    let mut public_port = consent_state();
    public_port.redirect_host = "agent.example.com:8443".into();
    let mut not_allowed = consent_state();
    not_allowed.requested = McpLevel::Full;
    let mut short_request = consent_state();
    short_request.request = "abc".into();
    let mut loopback_only_public = consent_state().loopback_only(true);
    loopback_only_public.client.verified = false;
    for state in [
        verified_loopback,
        unicode_host,
        bidi_name,
        public_port,
        not_allowed,
        short_request,
        loopback_only_public,
    ] {
        assert!(serde_json::to_value(&state).is_err(), "{state:?}");
    }
    let mut extra = to_json(&consent_state());
    extra["state"] = json!("af0ifjsldkj");
    assert!(serde_json::from_value::<ConsentState>(extra).is_err());
    // JavaScript's `\s` counts U+FEFF; the schema refuses what Rust's `trim` keeps.
    let feff = ConsentState::new(
        "Qm9vS2V5RXhhbXBsZVJlcXVlc3QxMjM",
        McpClient::new("\u{feff}", "agent.example.com"),
        "agent.example.com",
        "Dana Example",
        McpLevel::Write,
        McpLevel::Read,
    );
    assert!(serde_json::to_value(&feff).is_err());
    for redirect in [
        "https://agent.example.com/cb?x=\u{feff}",
        "https://10.0.0.1/cb",
        "https://169.254.169.254/latest",
        "https://localhost/cb",
        "https://foo.localhost/cb",
        "https://printer.internal/cb",
        "https://nas.home.arpa/cb",
        "http://localhost:0/cb",
        "http://localhost:99999/cb",
    ] {
        assert!(
            !xitekit_core::auth::is_consent_redirect(redirect),
            "{redirect}"
        );
    }
}

#[test]
fn a_consent_needing_reauthentication_has_its_field() {
    // Sign-in only: nothing to ask, so no level is guarded and no field is added.
    let signin = to_json(&auth::consent(consent_state(), McpReauth::Signin));
    assert_eq!(signin["consent"]["reauth"], json!([]), "{signin}");
    assert_eq!(signin["fields"], json!([]));
    assert_valid("auth", None, &signin);
    let form: Form = auth::consent(consent_state(), McpReauth::Code);
    let json = to_json(&form);
    assert_eq!(json["fields"][0]["name"], "code");
    assert_valid("auth", None, &json);
}

#[test]
fn a_null_last_use_is_refused() {
    let mut json = to_json(&token());
    json["lastUsedAt"] = Value::Null;
    assert!(serde_json::from_value::<McpToken>(json.clone()).is_err());
    json.as_object_mut().unwrap().remove("lastUsedAt");
    assert!(serde_json::from_value::<McpToken>(json).is_ok());
}

#[test]
fn mcp_states_offer_only_what_the_cap_allows() {
    let none = mcp_state(McpMaxLevel::None, McpReauth::Signin);
    assert!(!none.offers_create());
    assert!(
        none.tokens
            .iter()
            .all(|t| t.actions == vec![McpItemAction::Revoke])
    );
    let full = McpState::new(
        "https://admin.example.com/mcp",
        McpMaxLevel::Read,
        McpReauth::Password,
        vec![token()],
        Vec::new(),
        McpLimits::new(1, LevelDays::new(365, 90, 30)),
    );
    assert!(!full.offers_create(), "at the token limit");

    let mut above = mcp_state(McpMaxLevel::Read, McpReauth::Password);
    above.connections[0].actions = vec![McpItemAction::Revoke];
    assert!(serde_json::to_value(&above).is_err());

    let mut twice = mcp_state(McpMaxLevel::Write, McpReauth::Password);
    twice.tokens.push(token());
    assert!(serde_json::to_value(&twice).is_err());

    let mut long_prefix = mcp_state(McpMaxLevel::Write, McpReauth::Password);
    long_prefix.tokens[0].prefix = "xkmcp_pat_Ab12Cd".into();
    assert!(serde_json::to_value(&long_prefix).is_err());

    let mut query = mcp_state(McpMaxLevel::Write, McpReauth::Password);
    query.mcp_url = "https://admin.example.com/mcp?token=x".into();
    assert!(serde_json::to_value(&query).is_err());
}

#[test]
fn a_profile_form_has_the_field_its_reauth_names() {
    let mut form = auth::profile_mcp(mcp_state(McpMaxLevel::Write, McpReauth::Code));
    assert_eq!(to_json(&form)["fields"][0]["name"], "code");
    form.fields.clear();
    assert!(serde_json::to_value(&form).is_err());
}

#[test]
fn answers_match_the_spec() {
    let secret = "xkmcp_pat_Ab12x9Fq3LmN0pQrS7tUvWyZ2aBcDeFgHiJkLmNoPqRsTuV";
    let created = McpResponse::Secret {
        token: McpToken::new(
            7,
            "Reports script",
            McpLevel::Read,
            "xkmcp_pat_Ab12",
            "2026-12-01T09:00:00Z",
            "2027-12-01T09:00:00Z",
        ),
        secret: secret.into(),
    };
    assert_eq!(
        to_json(&created),
        fixture("auth/defs/mcpResponse/valid/created.json")
    );
    assert!(
        !format!("{created:?}").contains(secret),
        "Debug redacts the secret"
    );
    assert_eq!(
        to_json(&McpResponse::Revoked),
        fixture("auth/defs/mcpResponse/valid/revoked.json")
    );
    let other = McpResponse::Secret {
        token: token(),
        secret: "xkmcp_pat_Zz99x9Fq3LmN0pQrS7tUvWyZ2aBcDeFgHiJkLmNoPqRsTuV".into(),
    };
    assert!(serde_json::to_value(&other).is_err());

    for valid in ["approved", "loopback", "loopback-no-path"] {
        let value = fixture(&format!("auth/defs/consentResponse/valid/{valid}.json"));
        let answer: ConsentResponse = serde_json::from_value(value.clone()).expect(valid);
        assert_eq!(to_json(&answer), value);
    }
    for invalid in [
        "https://agent.example.com/cb#code=abc",
        "http://agent.example.com/cb?code=abc",
        "https://user@agent.example.com/cb",
        "https://agent.example.com:8443/cb",
        "javascript:alert(1)",
        "https://agent.example.com/cb?code=a\u{0}b",
    ] {
        assert!(ConsentResponse::new(invalid).is_none(), "{invalid}");
    }
}

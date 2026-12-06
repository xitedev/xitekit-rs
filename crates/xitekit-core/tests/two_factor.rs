//! D76 two-factor builders and wire types against the vendored spec.

mod support;

use serde_json::{Value, json};
use support::{assert_valid, read_json, spec_dir};
use xitekit_core::auth::{
    self, TwoFactorAction, TwoFactorResponse, TwoFactorSetup, TwoFactorState, TwoFactorStatus,
};
use xitekit_core::{Field, Form};

fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("serializes")
}

fn fixture(rel: &str) -> Value {
    read_json(&spec_dir().join("fixtures").join(rel))
}

fn state(status: TwoFactorStatus, actions: &[TwoFactorAction], left: Option<u8>) -> TwoFactorState {
    let mut state = match status {
        TwoFactorStatus::Disabled => TwoFactorState::disabled(),
        _ => TwoFactorState::enabled(0, true),
    };
    state.actions = actions.to_vec();
    state.recovery_codes_left = left;
    state
}

#[test]
fn challenge_and_settings_builders_are_the_spec_fixtures() {
    let challenge = to_json(&auth::two_factor().remember_device());
    assert_eq!(
        challenge,
        fixture("auth/valid/twofactor-recovery-remember.json")
    );
    assert_valid("auth", None, &challenge);

    let disabled = to_json(&auth::profile_two_factor(TwoFactorState::disabled()));
    assert_eq!(
        disabled,
        fixture("auth/valid/profile-twofactor-disabled.json")
    );
    assert_valid("auth", None, &disabled);

    let enabled = to_json(&auth::profile_two_factor(TwoFactorState::enabled(7, true)));
    assert_eq!(
        enabled,
        fixture("auth/valid/profile-twofactor-enabled.json")
    );

    // The policy requires two-factor: no `disable`.
    let required = to_json(&auth::profile_two_factor(TwoFactorState::enabled(2, false)));
    assert_eq!(
        required,
        fixture("auth/valid/profile-twofactor-required.json")
    );

    let code = to_json(&auth::profile_two_factor_with_code(state(
        TwoFactorStatus::Enabled,
        &[TwoFactorAction::Disable],
        Some(10),
    )));
    assert_eq!(
        code,
        fixture("auth/valid/profile-twofactor-code-reauth.json")
    );
    assert_valid("auth", None, &code);
}

#[test]
fn settings_form_rules_fail_closed() {
    // A disabled form re-authenticates with the password: no code exists before enrollment.
    assert!(
        serde_json::to_value(auth::profile_two_factor_with_code(
            TwoFactorState::disabled()
        ))
        .is_err()
    );
    // `twoFactor` only on `profile.twofactor`, and always there.
    let mut other = auth::profile_password();
    other.two_factor = Some(TwoFactorState::disabled());
    assert!(serde_json::to_value(&other).is_err());
    let mut without = auth::profile_two_factor(TwoFactorState::disabled());
    without.two_factor = None;
    assert!(serde_json::to_value(&without).is_err());
    // The endpoint stays under `/_xk/profile/`.
    let mut moved = auth::profile_two_factor(TwoFactorState::disabled());
    moved.endpoint = "/_xk/auth/two-factor".into();
    assert!(serde_json::to_value(&moved).is_err());
    // No re-authentication field.
    let bare = auth::profile_two_factor(TwoFactorState::enabled(5, true))
        .without_field("current_password");
    assert!(serde_json::to_value(&bare).is_err());
    // States the schema forbids.
    for broken in [
        state(TwoFactorStatus::Disabled, &[TwoFactorAction::Disable], None),
        state(
            TwoFactorStatus::Disabled,
            &[TwoFactorAction::Enable],
            Some(3),
        ),
        state(
            TwoFactorStatus::Enabled,
            &[TwoFactorAction::Enable],
            Some(3),
        ),
        state(
            TwoFactorStatus::Enabled,
            &[TwoFactorAction::Disable, TwoFactorAction::Disable],
            Some(3),
        ),
        state(TwoFactorStatus::Enabled, &[], Some(17)),
    ] {
        assert!(broken.problem().is_some(), "{broken:?}");
        assert!(serde_json::to_value(auth::profile_two_factor(broken)).is_err());
    }
}

#[test]
fn one_time_inputs_are_never_echoed() {
    for (name, value) in [("code", "123456"), ("recovery_code", "k7m2q-x9p4t")] {
        let echoed = auth::two_factor().value(name, value);
        let error = serde_json::to_value(&echoed).unwrap_err().to_string();
        assert!(error.contains("never echoed"), "{error}");
        assert!(!error.contains(value), "the value is not quoted: {error}");
    }
    // Any `one-time-code` input of a two-factor preset, under any name.
    let otp = auth::two_factor()
        .field(
            Field::text("otp_extra")
                .label("Code")
                .autocomplete("one-time-code"),
        )
        .value("otp_extra", "654321");
    assert!(serde_json::to_value(&otp).is_err());
    let settings = auth::profile_two_factor_with_code(TwoFactorState::enabled(4, true))
        .value("code", "123456");
    assert!(serde_json::to_value(&settings).is_err());
    // Other forms keep their own rules: a `code` value on a plain form is not a 2FA code.
    let plain = Form::new("coupon", "/_xk/form/coupon")
        .field(Field::text("code").label("Coupon"))
        .value("code", "SPRING");
    assert!(serde_json::to_value(&plain).is_ok());
}

#[test]
fn answers_follow_the_check_schema_rules() {
    let setup = TwoFactorResponse::Setup(TwoFactorSetup::new(
        "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP",
        "otpauth://totp/Example%20App:user%40example.test?secret=JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP&issuer=Example%20App&algorithm=SHA1&digits=6&period=30",
    ));
    let json = to_json(&setup);
    assert_eq!(
        json,
        fixture("auth/defs/twoFactorResponse/valid/setup.json")
    );
    assert_valid("auth", Some("twoFactorResponse"), &json);
    assert!(!format!("{setup:?}").contains("JBSW"), "Debug is redacted");

    let codes: Vec<String> = (0..10).map(|n| format!("a{n}b2c-d3e4f")).collect();
    let answer = TwoFactorResponse::RecoveryCodes(codes);
    assert_valid("auth", Some("twoFactorResponse"), &to_json(&answer));
    assert!(!format!("{answer:?}").contains("d3e4f"));
    assert_eq!(
        to_json(&TwoFactorResponse::Disabled),
        json!({"status": "disabled"})
    );

    // Setups and code sets the spec refuses do not serialize.
    for (secret, uri) in [
        // Mismatch.
        (
            "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP",
            "otpauth://totp/A:b?secret=KRSXG5CTMVRXEZLUKRSXG5CTMVRXEZLU",
        ),
        // A second secret behind percent-encoding.
        (
            "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP",
            "otpauth://totp/A:b?secret=JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP&%73ecret=KRSXG5CTMVRXEZLUKRSXG5CTMVRXEZLU",
        ),
        // Weak parameters, an image, hotp.
        (
            "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP",
            "otpauth://totp/A:b?secret=JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP&digits=4",
        ),
        (
            "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP",
            "otpauth://totp/A:b?secret=JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP&image=x",
        ),
        (
            "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP",
            "otpauth://hotp/A:b?secret=JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP",
        ),
        // A short or partial secret.
        (
            "JBSWY3DPEHPK3PXP",
            "otpauth://totp/A:b?secret=JBSWY3DPEHPK3PXP",
        ),
        (
            "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXPA",
            "otpauth://totp/A:b?secret=JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXPA",
        ),
    ] {
        let answer = TwoFactorResponse::Setup(TwoFactorSetup::new(secret, uri));
        assert!(serde_json::to_value(&answer).is_err(), "{uri}");
    }
    let same: Vec<String> = (0..10).map(|_| "a1b2c-d3e4f".to_owned()).collect();
    assert!(serde_json::to_value(TwoFactorResponse::RecoveryCodes(same)).is_err());
    let digits: Vec<String> = (0..10).map(|n| format!("1234{n}-56789")).collect();
    assert!(serde_json::to_value(TwoFactorResponse::RecoveryCodes(digits)).is_err());
    let few: Vec<String> = (0..7).map(|n| format!("a{n}b2c-d3e4f")).collect();
    assert!(serde_json::to_value(TwoFactorResponse::RecoveryCodes(few)).is_err());
    assert!(serde_json::from_value::<TwoFactorResponse>(json!({"status": "enabled"})).is_err());
}

#[test]
fn dictionary_labels_cover_the_challenge_fields() {
    for name in ["code", "recovery_code", "remember_device"] {
        assert!(auth::dictionary_labels(&Field::text(name)), "{name}");
    }
}

#[test]
fn review_denials_secrets_stay_out_of_errors_debug_and_lone_types() {
    let secret = "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP";
    // A broken URI may carry the secret anywhere: errors never quote names or values.
    for uri in [
        format!("otpauth://totp/A:b?{secret}"),
        format!("otpauth://totp/A:b?secret={secret}&digits={secret}"),
        format!("otpauth://totp/A:b?secret={secret}&{secret}=1"),
    ] {
        let error = serde_json::to_value(TwoFactorSetup::new(secret, &uri))
            .unwrap_err()
            .to_string();
        assert!(
            !error.to_lowercase().contains(&secret.to_lowercase()),
            "{error}"
        );
    }
    // Lone types check their rules too.
    assert!(serde_json::to_value(TwoFactorSetup::new("x", "https://evil.test")).is_err());
    assert!(
        serde_json::from_value::<TwoFactorSetup>(json!({"secret": "x", "otpauthUri": "y"}))
            .is_err()
    );
    let broken = state(TwoFactorStatus::Disabled, &[TwoFactorAction::Disable], None);
    assert!(serde_json::to_value(&broken).is_err());
    assert!(
        serde_json::from_value::<TwoFactorState>(json!({
            "status": "disabled", "actions": ["disable", "enable"], "recoveryCodesLeft": 200
        }))
        .is_err()
    );
    // An explicit `null` beside the real key is not absent.
    assert!(
        serde_json::from_value::<TwoFactorResponse>(json!({"setup": null, "status": "disabled"}))
            .is_err()
    );
    assert!(
        serde_json::from_value::<TwoFactorState>(json!({
            "status": "enabled", "actions": [], "recoveryCodesLeft": null
        }))
        .is_err()
    );
    // Percent-encoding as `decodeURIComponent`: no signs, no truncation; U+FEFF is blank.
    for uri in [
        format!("otpauth://totp/A:b?secret={secret}&issuer=%+1"),
        format!("otpauth://totp/A:b?secret={secret}&issuer=%7"),
        format!("otpauth://totp/A\u{feff}:b?secret={secret}"),
    ] {
        assert!(
            TwoFactorSetup::new(secret, &uri).problem().is_some(),
            "{uri}"
        );
    }
    assert!(!format!("{:?}", TwoFactorSetup::new(secret, "x")).contains("JBSW"));

    // Debug of a two-factor form redacts one-time values; clearing drops them.
    let typed = auth::two_factor()
        .field(
            Field::text("otp_extra")
                .label("Code")
                .autocomplete("one-time-code"),
        )
        .value("recovery_code", "k7m2q-x9p4t")
        .value("code", "123456")
        .value("otp_extra", "654321");
    let debug = format!("{typed:?}");
    for value in ["k7m2q", "123456", "654321"] {
        assert!(!debug.contains(value), "{debug}");
    }
    let cleared = typed.without_password_values();
    assert!(serde_json::to_value(&cleared).is_ok());
    // A number is a value too.
    assert!(serde_json::to_value(auth::two_factor().value("code", 123_456)).is_err());

    // `twoFactor` belongs only on `profile.twofactor`.
    let mut challenge = auth::two_factor();
    challenge.two_factor = Some(TwoFactorState::disabled());
    assert!(serde_json::to_value(&challenge).is_err());
    let plain = Form::new("x", "/_xk/form/x")
        .field(Field::text("name").label("Name"))
        .two_factor(TwoFactorState::disabled());
    assert!(serde_json::to_value(&plain).is_err());
}

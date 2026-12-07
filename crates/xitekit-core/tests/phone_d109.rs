//! D109 phone accounts: the phone and code-page builders against the vendored spec, and the
//! identifier and never-echoed-code rules a form refuses on serialize and on read.

mod support;

use serde_json::{Value, json};
use support::{assert_valid, read_json, spec_dir};
use xitekit_core::auth;
use xitekit_core::{Field, Form};

fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("serializes")
}

fn fixture(rel: &str) -> Value {
    read_json(&spec_dir().join("fixtures").join(rel))
}

fn ua() -> Field {
    auth::phone_input(["UA"])
}

#[test]
fn phone_builders_are_the_spec_fixtures() {
    let cases = [
        (auth::login_code(ua()), "auth/valid/login-phone-code.json"),
        (
            auth::register_phone_with(
                [(
                    Field::text("name").autocomplete("name").required(),
                    Value::from(""),
                )],
                ua(),
            ),
            "auth/valid/register-phone.json",
        ),
        (auth::forgot_phone(ua()), "auth/valid/forgot-phone.json"),
        (auth::reset_code(), "auth/valid/reset-phone-code.json"),
        (auth::otp(), "auth/valid/otp.json"),
        (auth::otp_sign_up(), "auth/valid/otp-sign-up-password.json"),
    ];
    for (form, rel) in cases {
        let json = to_json(&form);
        assert_eq!(json, fixture(rel), "{rel}");
        assert_valid("auth", None, &json);
    }
    let login = fixture("auth/valid/login-phone.json");
    let built = to_json(&auth::login_phone(ua()).without_remember());
    assert_eq!(built, login);
    assert_valid("auth", None, &to_json(&auth::login_phone(ua())));
}

fn refused(form: &Form) -> String {
    serde_json::to_value(form)
        .expect_err("must not serialize")
        .to_string()
}

#[test]
fn identifier_rules_fail_closed() {
    let both = auth::login_phone(ua()).field(Field::email("email").autocomplete("username"));
    assert!(refused(&both).contains("both email and phone"));
    assert!(refused(&auth::forgot().field(ua())).contains("both email and phone"));

    let text_phone = auth::forgot()
        .without_field("email")
        .field(Field::text("phone").autocomplete("tel").required());
    assert!(refused(&text_phone).contains("not a phone field"));

    let with_password = auth::register_phone_with([], ua())
        .field(Field::password("password").autocomplete("new-password"));
    assert!(refused(&with_password).contains("asks for no password"));
    // An email sign-up may keep a contact phone.
    to_json(&auth::register().field(Field::phone("phone").label("Contact phone")));

    let code_on_number = auth::login_code(ua()).field(
        Field::text("pin")
            .label("Pin")
            .autocomplete("one-time-code"),
    );
    assert!(refused(&code_on_number).contains("code page"));

    let otp_with_phone = auth::otp().field(ua());
    assert!(refused(&otp_with_phone).contains("identifier"));
    let otp_without_autocomplete = auth::otp()
        .without_field("code")
        .field(Field::text("code").max_length(8));
    assert!(refused(&otp_without_autocomplete).contains("one-time-code"));
    assert!(refused(&auth::otp().value("code", "123456")).contains("never echoed (D109)"));
    assert!(refused(&auth::reset_code().value("code", "12345678")).contains("never echoed"));
    let profile = auth::profile_edit("Ada", "ada@example.com").field(
        Field::text("phone_code")
            .label("Code")
            .autocomplete("one-time-code"),
    );
    to_json(&profile);
    assert!(refused(&profile.clone().value("phone_code", "111111")).contains("never echoed"));
    let cleared = profile
        .value("phone_code", "111111")
        .without_password_values();
    to_json(&cleared);
    assert!(!format!("{:?}", auth::otp().value("code", "424242")).contains("424242"));

    // Only sent fields count (D109 checks the wire form).
    let hidden_code = auth::otp().without_field("code").field(
        Field::text("code")
            .autocomplete("one-time-code")
            .visible_if(false),
    );
    assert!(refused(&hidden_code).contains("one-time-code"));
    let register_both = auth::register_phone_with([], ua())
        .field(Field::email("email").autocomplete("username"))
        .field(
            Field::password("password")
                .autocomplete("new-password")
                .visible_if(false),
        );
    assert!(refused(&register_both).contains("both email and phone"));
    let phone_with_password = auth::register_phone_with([], ua())
        .field(
            Field::email("email")
                .autocomplete("username")
                .visible_if(false),
        )
        .field(Field::password("password").autocomplete("new-password"));
    assert!(refused(&phone_with_password).contains("asks for no password"));
    let toggled = auth::login_phone(ua()).field(
        Field::email("email")
            .autocomplete("username")
            .visible_if(false),
    );
    to_json(&toggled);
    let mut textarea = fixture("auth/valid/register-email-with-contact-phone.json");
    for field in textarea["fields"].as_array_mut().unwrap() {
        if field["name"] == "password" {
            field["type"] = json!("textarea");
        }
    }
    assert!(serde_json::from_value::<Form>(textarea).is_err());

    let read = |extra: Value| {
        let mut form = fixture("auth/valid/otp.json");
        form["values"]["code"] = extra;
        serde_json::from_value::<Form>(form)
    };
    assert!(read(json!("")).is_ok());
    assert!(read(json!("123456")).is_err());
}

//! D253: the `auth.confirm` preset and `xk.passwordConfirmation`.

use serde_json::{Value, json};
use xitekit_core::{Field, Form, Menu, SharedProps, SharedUser, auth};

fn fixture(rel: &str) -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../vendor/xitekit-spec/fixtures/"
    );
    serde_json::from_str(&std::fs::read_to_string(format!("{path}{rel}")).unwrap()).unwrap()
}

#[test]
fn the_builder_matches_the_fixture() {
    let form = serde_json::to_value(auth::confirm_password()).unwrap();
    assert_eq!(form, fixture("auth/valid/confirm.json"));
}

#[test]
fn a_page_that_asks_for_more_than_the_current_password_fails_closed() {
    let broken: [Form; 4] = [
        auth::confirm_password().field(Field::email("email").autocomplete("email")),
        auth::confirm_password().without_field("password").field(
            Field::input(xitekit_core::InputType::Password, "password")
                .autocomplete("current-password"),
        ),
        auth::confirm_password().field(
            Field::input(xitekit_core::InputType::Password, "again")
                .autocomplete("current-password")
                .label("Again")
                .required(),
        ),
        {
            let mut form = auth::confirm_password();
            form.endpoint = auth::LOGIN.to_owned();
            form
        },
    ];
    for form in broken {
        assert!(serde_json::to_value(&form).is_err(), "{form:?}");
    }
    for rel in [
        "auth/invalid/confirm-with-email.json",
        "auth/invalid/confirm-with-email-other-name.json",
        "auth/invalid/confirm-not-required.json",
        "auth/invalid/confirm-other-endpoint.json",
        "auth/invalid/confirm-hidden.json",
        "auth/invalid/confirm-with-code.json",
    ] {
        assert!(
            serde_json::from_value::<Form>(fixture(rel)).is_err(),
            "{rel}"
        );
    }
}

#[test]
fn the_shared_key_goes_only_to_a_signed_in_app_page() {
    let app =
        SharedProps::app("en", SharedUser::new(1, "Ada"), Menu::default()).password_confirmation();
    assert_eq!(
        serde_json::to_value(&app).unwrap()["passwordConfirmation"],
        json!(true)
    );
    let guest = SharedProps::guest("en").password_confirmation();
    assert!(
        serde_json::to_value(&guest)
            .unwrap()
            .get("passwordConfirmation")
            .is_none()
    );
    let mut read = fixture("shared-props/valid/app-password-confirmation.json");
    assert!(serde_json::from_value::<SharedProps>(read.clone()).is_ok());
    read["passwordConfirmation"] = json!(false);
    assert!(serde_json::from_value::<SharedProps>(read).is_err());
}

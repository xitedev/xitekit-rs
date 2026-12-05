//! Spec 0.3.0-alpha.1 (decisions D26–D34): the fixtures added since 0.3.0-alpha.0, built with
//! the typed builders and compared with the vendored fixture as JSON values (canonical JSON:
//! key order and whitespace do not count), plus the rules the decisions add.

mod support;

use serde_json::{Value, json};
use support::{assert_valid, read_json, spec_dir};
use xitekit_core::{
    ErrorBody, Field, Filter, Form, Layout, Page, PageErrors, SharedProps, Table, TableQuery, auth,
};

fn fixture(rel: &str) -> Value {
    read_json(&spec_dir().join("fixtures").join(rel))
}

fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("serializes")
}

/// The version the page fixtures carry.
const FIXTURE_VERSION: &str = "c32b8e4965f418ad16eaebba1d4e960f";

fn envelope(page: &Page, props: serde_json::Map<String, Value>, url: &str) -> Value {
    json!({"component": page.component(), "props": props, "url": url, "version": FIXTURE_VERSION})
}

fn login_links() -> auth::AuthLinks {
    auth::AuthLinks::new()
        .forgot("/forgot-password")
        .register("/register")
}

#[test]
fn spec_version_is_the_pinned_one() {
    let vendored = std::fs::read_to_string(spec_dir().join("SPEC_VERSION")).unwrap();
    assert_eq!(xitekit_core::SPEC_VERSION, vendored.trim());
    let lock = read_json(&spec_dir().join("../../spec.lock"));
    assert_eq!(lock["version"], xitekit_core::SPEC_VERSION);
}

/// D26, D27: the visit after a throttled Inertia login is `page/valid/auth-login-throttled.json`:
/// the message under `email`, one string, the email kept, the password empty, the `auth` layout.
#[test]
fn throttled_login_page_is_the_spec_fixture() {
    let message = "Too many login attempts. Please try again in 42 seconds.";
    let errors: PageErrors = [("email".to_owned(), message.to_owned())].into();
    let mut shared = SharedProps::guest("en");
    shared.layout = Some(Layout::auth().show_locale_switcher(true));
    let page = Page::form(
        auth::login()
            .links(login_links())
            .value("email", "user@example.test"),
    )
    .shared(shared)
    .errors(errors);
    let built = envelope(&page, page.to_props().unwrap(), "/login");
    assert_eq!(built, fixture("page/valid/auth-login-throttled.json"));
    assert_valid("page", None, &built);
    // One key, one string; never a password, never `Retry-After` in a page.
    let errors = built["props"]["errors"].as_object().unwrap();
    assert_eq!(errors.len(), 1);
    assert!(errors["email"].is_string());
    assert_eq!(built["props"]["schema"]["values"]["password"], "");

    // A password value never goes out with the throttled page either (D20, D26).
    let echoed = Page::form(auth::login().value("password", "Synthetic-Pass-4417"))
        .shared(SharedProps::guest("en"))
        .errors([("email".to_owned(), message.to_owned())].into());
    let error = echoed.to_props().unwrap_err().to_string();
    assert!(error.contains("D20"), "{error}");
    assert!(!error.contains("Synthetic-Pass-4417"), "{error}");
}

/// D26: the body of a 429 is exactly `{message}` (`errorBody`), here the spec fixture.
#[test]
fn too_many_attempts_body_is_the_spec_fixture() {
    let body = ErrorBody::new("Too many attempts. Please try again in 42 seconds.");
    let json = to_json(&body);
    assert_eq!(
        json,
        fixture("common/defs/errorBody/valid/too-many-attempts.json")
    );
    assert_valid("common", Some("errorBody"), &json);
    assert_eq!(json.as_object().unwrap().len(), 1);
    // Anything else in the body is refused.
    let extra = json!({"message": "Too Many Attempts.", "retryAfter": 42});
    assert!(serde_json::from_value::<ErrorBody>(extra).is_err());
}

/// D28 with the spec's own example (`docs/decisions.md`): `password` with `confirmation: true`
/// owns `password_confirmation`, so a field of that name is refused, written and read; so are
/// two `email` fields (an application field on `profile.edit`) and the register preset with an
/// application field `password_confirmation`.
#[test]
fn input_names_are_unique_d28() {
    let example = json!({
        "$v": 1, "kind": "form", "id": "signup", "mode": "page", "endpoint": "/_xk/form/signup",
        "values": {},
        "fields": [
            { "type": "text", "name": "email", "inputType": "email", "autocomplete": "username" },
            { "type": "text", "name": "password", "inputType": "password",
              "autocomplete": "new-password", "confirmation": true },
            { "type": "text", "name": "password_confirmation", "inputType": "password",
              "autocomplete": "new-password" }
        ]
    });
    // JSON Schema cannot see it (open question 15); the type does.
    assert_valid("form", None, &example);
    let error = serde_json::from_value::<Form>(example)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("`password_confirmation`") && error.contains("D28"),
        "{error}"
    );
    let built = Form::new("signup", "/_xk/form/signup")
        .field(Field::email("email").autocomplete("username"))
        .field(
            Field::password("password")
                .autocomplete("new-password")
                .confirmation(),
        )
        .field(Field::password("password_confirmation").autocomplete("new-password"));
    assert!(serde_json::to_value(&built).is_err());

    // The register preset already owns `password_confirmation`.
    let register = auth::register_with([(
        Field::password("password_confirmation")
            .label("Again")
            .autocomplete("new-password"),
        json!(""),
    )]);
    let error = serde_json::to_value(&register).unwrap_err().to_string();
    assert!(error.contains("`password_confirmation`"), "{error}");
    // Two `email` inputs on `profile.edit`.
    let twice = auth::profile_edit_with(
        [(
            Field::email("email").label("Email").autocomplete("email"),
            json!("b@example.test"),
        )],
        "a@example.test",
    );
    assert!(serde_json::to_value(&twice).is_err());

    // Not a clash: the confirmation of a field without `confirmation`, or of a non-text field.
    let fine = Form::new("f", "/_xk/form/f")
        .field(Field::password("password").autocomplete("new-password"))
        .field(Field::password("password_confirmation").autocomplete("new-password"));
    assert!(serde_json::to_value(&fine).is_ok());
}

/// D29: on a preset form, a rendered field no dictionary row labels carries `label`, written
/// and read; the dictionary rows (`auth.field.<name>`, `ui.password.*`) need none.
#[test]
fn application_fields_of_preset_forms_carry_a_label_d29() {
    // The spec fixture, built.
    let built = to_json(&auth::profile_edit_with(
        [
            (
                Field::text("first_name")
                    .label("First name")
                    .autocomplete("given-name")
                    .required(),
                json!("Example"),
            ),
            (
                Field::text("name").autocomplete("name").required(),
                json!("Example User"),
            ),
        ],
        "user@example.test",
    ));
    assert_eq!(
        built,
        fixture("auth/valid/profile-edit-application-field.json")
    );
    assert_valid("auth", None, &built);

    // Without the label: refused both ways (the schema still accepts it).
    let mut unlabelled = built.clone();
    unlabelled["fields"][0]
        .as_object_mut()
        .unwrap()
        .remove("label");
    assert_valid("auth", None, &unlabelled);
    let error = serde_json::from_value::<Form>(unlabelled)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("`first_name`") && error.contains("D29"),
        "{error}"
    );
    for label in ["", "   "] {
        let mut blank = built.clone();
        blank["fields"][0]["label"] = json!(label);
        assert!(serde_json::from_value::<Form>(blank).is_err(), "{label:?}");
    }
    let without = auth::profile_edit_with(
        [(
            Field::text("first_name").autocomplete("given-name"),
            json!("Example"),
        )],
        "user@example.test",
    );
    let error = serde_json::to_value(&without).unwrap_err().to_string();
    assert!(error.contains("D29"), "{error}");
    let register = auth::register_with([(Field::text("company"), json!(""))]);
    assert!(serde_json::to_value(&register).is_err());
    assert!(
        serde_json::to_value(auth::register_with([(
            Field::text("company").label("Company"),
            json!("")
        )]))
        .is_ok()
    );
    assert!(serde_json::to_value(auth::login().field(Field::checkbox("terms"))).is_err());

    // Labelled by the dictionaries: `auth.field.<name>`, `ui.password.new`, `ui.password.current`.
    for field in [
        Field::text("code").autocomplete("one-time-code"),
        Field::text("name"),
        Field::checkbox("remember"),
        Field::password("pin").autocomplete("new-password"),
        Field::password("currentPassword").autocomplete("current-password"),
        Field::password("current_password").autocomplete("current-password"),
    ] {
        assert!(auth::dictionary_labels(&field), "{}", field.name);
        let form = auth::forgot().field(field);
        assert!(serde_json::to_value(&form).is_ok());
    }
    // Not labelled: a current password under another name, or a password without the token.
    for field in [
        Field::password("old_pin").autocomplete("current-password"),
        Field::password("pin").autocomplete("one-time-code"),
        Field::text("token"),
    ] {
        assert!(!auth::dictionary_labels(&field), "{}", field.name);
        assert!(serde_json::to_value(auth::forgot().field(field)).is_err());
    }
    // Not rendered, so no label needed: a hidden input, a field with `visible: false`, a field
    // that is not sent (gated off).
    let mut invisible = Field::text("nickname");
    invisible.visible = Some(false);
    for field in [
        Field::hidden("token"),
        invisible,
        Field::text("nickname").visible_if(false),
    ] {
        assert!(serde_json::to_value(auth::forgot().field(field)).is_ok());
    }
    // Forms without a preset are not affected.
    let plain = Form::new("contact", "/_xk/form/contact").field(Field::text("first_name"));
    assert!(serde_json::to_value(&plain).is_ok());
    // Every preset fixture of the spec still reads.
    for rel in [
        "auth/valid/login.json",
        "auth/valid/reset.json",
        "auth/valid/twofactor.json",
        "auth/valid/verify.json",
        "auth/valid/register.json",
        "auth/valid/profile-password.json",
    ] {
        serde_json::from_value::<Form>(fixture(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    }
}

/// D31: `auth.login` without remember-me is the spec fixture; the other login variants are
/// unchanged.
#[test]
fn login_without_remember_is_the_spec_fixture_d31() {
    let built = to_json(&auth::login().without_remember().links(login_links()));
    assert_eq!(built, fixture("auth/valid/login-without-remember.json"));
    assert_valid("auth", None, &built);
    assert_eq!(
        to_json(&auth::login().links(login_links())),
        fixture("auth/valid/login.json")
    );
    assert_eq!(
        to_json(&auth::login()),
        fixture("auth/valid/login-without-links.json")
    );
    // When present, `remember` is a boolean field with a boolean value.
    let login = to_json(&auth::login());
    assert_eq!(login["fields"][2]["type"], "boolean");
    assert_eq!(login["values"]["remember"], false);
}

fn active() -> Filter {
    serde_json::from_value(fixture("filter/valid/boolean.json")).unwrap()
}

fn archived() -> Filter {
    serde_json::from_value(fixture("filter/valid/boolean-options.json")).unwrap()
}

/// D32: the two boolean filter fixtures, built and read; `1` / `0` without options, the option
/// values with options, anything else a 422 on `filter.x`.
#[test]
fn boolean_filters_follow_d32() {
    use xitekit_core::{FilterState, FilterStrategy};

    assert_eq!(
        to_json(
            &Filter::boolean("active")
                .title("Active")
                .state(FilterState::Scalar)
                .strategy(FilterStrategy::Exact)
        ),
        fixture("filter/valid/boolean.json")
    );
    assert_eq!(
        to_json(
            &Filter::boolean("archived")
                .title("Archived")
                .state(FilterState::Scalar)
                .strategy(FilterStrategy::Custom)
                .option("only", "Archived only")
                .option("with", "With archived")
        ),
        fixture("filter/valid/boolean-options.json")
    );

    let table = Table::new("t")
        .column(xitekit_core::Column::text("name"))
        .filter(active())
        .filter(archived());
    let applied = |query: &str| {
        to_json(&TableQuery::parse(&table, query).unwrap().meta(0))["filters"].clone()
    };
    assert_eq!(applied("filter[active]=1"), json!({"active": true}));
    assert_eq!(applied("filter[active]=0"), json!({"active": false}));
    assert_eq!(
        applied("filter[archived]=only"),
        json!({"archived": "only"})
    );
    assert_eq!(
        applied("filter[archived]=with"),
        json!({"archived": "with"})
    );
    for (query, key) in [
        ("filter[active]=true", "filter.active"),
        ("filter[active]=false", "filter.active"),
        ("filter[active]=yes", "filter.active"),
        ("filter[active]=2", "filter.active"),
        ("filter[active]=-1", "filter.active"),
        ("filter[active]=1.0", "filter.active"),
        ("filter[active][]=1", "filter.active"),
        (
            "filter[active][from]=0&filter[active][to]=1",
            "filter.active",
        ),
        ("filter[archived]=1", "filter.archived"),
        ("filter[archived]=0", "filter.archived"),
        ("filter[archived]=ONLY", "filter.archived"),
        ("filter[archived]=true", "filter.archived"),
        ("filter[archived][]=only", "filter.archived"),
    ] {
        let error = TableQuery::parse(&table, query).unwrap_err();
        let keys: Vec<&str> = error.errors.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys, [key], "{query}");
        let body = to_json(&error.validation_error());
        assert_valid("validation-error", None, &body);
        assert!(body["errors"][key].is_array(), "{query}: {body}");
    }
}

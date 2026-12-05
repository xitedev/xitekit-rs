//! Spec 0.3.0-alpha.1 (decisions D26–D34): the fixtures added since 0.3.0-alpha.0, built with
//! the typed builders and compared with the vendored fixture as JSON values (canonical JSON:
//! key order and whitespace do not count), plus the rules the decisions add.

mod support;

use serde_json::{Value, json};
use support::{assert_valid, read_json, spec_dir};
use xitekit_core::{
    ErrorBody, Filter, Layout, Page, PageErrors, SharedProps, Table, TableQuery, auth,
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

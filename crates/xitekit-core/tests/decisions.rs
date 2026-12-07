//! Spec 0.3.0-alpha.1 (decisions D26–D34): the fixtures added since 0.3.0-alpha.0, built with
//! the typed builders and compared with the vendored fixture as JSON values (canonical JSON:
//! key order and whitespace do not count), plus the rules the decisions add.

mod support;

use rust_decimal::Decimal;
use serde_json::{Value, json};
use support::{assert_valid, read_json, spec_dir};
use xitekit_core::{
    Cell, Currency, ErrorBody, Field, Filter, Form, Key, Layout, MAX_REORDER_KEYS, Money, Page,
    PageErrors, PartialProps, ReorderRequest, Row, SharedProps, Table, TableData, TableQuery, auth,
};

fn fixture(rel: &str) -> Value {
    read_json(&spec_dir().join("fixtures").join(rel))
}

fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("serializes")
}

/// A synthetic password that must never come back.
const SUBMITTED: &str = "Synthetic-Pass-4417";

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
    let echoed = Page::form(auth::login().value("password", SUBMITTED))
        .shared(SharedProps::guest("en"))
        .errors([("email".to_owned(), message.to_owned())].into());
    let error = echoed.to_props().unwrap_err().to_string();
    assert!(error.contains("D20"), "{error}");
    assert!(!error.contains(SUBMITTED), "{error}");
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
    // JSON Schema cannot see it (the spec's `check:schema` does since D68); the type does too.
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
        Field::password("current_password").autocomplete("current-password"),
    ] {
        assert!(auth::dictionary_labels(&field), "{}", field.name);
        // D109: a one-time-code input never goes on a number form such as `auth.forgot`.
        let form = if field.name == "code" {
            auth::profile_password().field(field)
        } else {
            auth::forgot().field(field)
        };
        assert!(serde_json::to_value(&form).is_ok());
    }
    // Not labelled: a current password under another name (`currentPassword` too, D51), or a
    // password without the token.
    for field in [
        Field::password("currentPassword").autocomplete("current-password"),
        Field::password("old_pin").autocomplete("current-password"),
        Field::password("pin").autocomplete("one-time-code"),
        Field::text("token"),
    ] {
        assert!(!auth::dictionary_labels(&field), "{}", field.name);
        assert!(serde_json::to_value(auth::forgot().field(field)).is_err());
    }
    // D51: `current_password` sends `current-password` or no `autocomplete`; another token is a
    // server error, even with a label.
    assert!(auth::dictionary_labels(&Field::password(
        "current_password"
    )));
    let wrong = Field::password("current_password")
        .autocomplete("new-password")
        .label("Current");
    let error = serde_json::to_value(auth::forgot().field(wrong))
        .unwrap_err()
        .to_string();
    assert!(error.contains("D51"), "{error}");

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

/// D33: a partial reload with `only: ["data"]` carries `errors` too, `{}` without errors: the
/// table page of the spec reloaded is `page/valid/partial-data-with-errors.json`.
#[test]
fn partial_reload_of_data_carries_errors_d33() {
    let expected = fixture("page/valid/partial-data-with-errors.json");
    let table: Table =
        serde_json::from_value(fixture("page/valid/table.json")["props"]["schema"].clone())
            .unwrap();
    let usd = Currency::new("USD").unwrap();
    let money = |amount: &str, currency: Currency| {
        Money::new(amount.parse::<Decimal>().unwrap(), currency).unwrap()
    };
    let status = |value: &str, text: &str, color: &str| Cell::new(value).text(text).color(color);
    let row = |key: i64, name: &str, status: Cell, cost: Money, formatted: &str| {
        Row::new(key)
            .cell("cost", Cell::money(cost, formatted))
            .cell("id", Cell::new(key))
            .cell("name", Cell::new(name))
            .cell("status", status)
    };
    let rows = vec![
        row(
            1,
            "Alpha Widget",
            status("draft", "Draft", "gray"),
            money("12.50", usd),
            "$12.50",
        ),
        row(
            2,
            "Beta Gadget",
            status("published", "Published", "success"),
            money("99.00", usd),
            "$99.00",
        ),
        row(
            3,
            "Gamma Tool",
            status("draft", "Draft", "gray"),
            money("5.25", usd),
            "$5.25",
        ),
        row(
            4,
            "Delta Part",
            status("archived", "Archived", "warning"),
            money("0.99", usd),
            "$0.99",
        ),
        row(
            5,
            "Epsilon Kit",
            status("archived", "Archived", "warning"),
            money("1200", Currency::new("JPY").unwrap()),
            "¥1,200",
        ),
        row(
            6,
            "Zeta Set",
            status("draft", "Draft", "gray"),
            money("40.00", Currency::new("EUR").unwrap()),
            "€40.00",
        ),
    ];
    let query = TableQuery::parse(&table, "filter[team_id]=3").unwrap();
    let page = Page::table(table, TableData::new(rows, query.meta(6)));
    let partial = page.partial(&["data"]).unwrap();
    let props = match to_json(&partial) {
        Value::Object(props) => props,
        other => panic!("{other}"),
    };
    let built = envelope(&page, props, "/items");
    assert_eq!(built, expected);
    assert_valid("page", None, &built);
    assert_valid("page", Some("partialProps"), &built["props"]);

    // A real bag is sent as it is; asking for `errors` alone gives the bag alone.
    let page = page.errors([("filter.status".to_owned(), "Bad.".to_owned())].into());
    let partial = to_json(&page.partial(&["data"]).unwrap());
    assert_eq!(partial["errors"], json!({"filter.status": "Bad."}));
    let errors = to_json(&page.partial(&["errors"]).unwrap());
    assert_eq!(errors, json!({"errors": {"filter.status": "Bad."}}));
    // D68: `errors` is required, so a partial reload without it is refused.
    let without = fixture("page/invalid/partial-data-without-errors.json");
    assert!(serde_json::from_value::<PartialProps>(without["props"].clone()).is_err());
    // Nothing to reload, or only `data` of a page without rows: refused.
    assert!(page.partial(&[]).is_err());
    assert!(Page::form(auth::login()).partial(&["data"]).is_err());
    // Next to `errors`, `data` of a page without rows is left out, as before D33.
    let login = Page::form(auth::login()).errors([("email".to_owned(), "Bad.".to_owned())].into());
    for only in [&["data", "errors"][..], &["errors", "data"]] {
        let partial = to_json(&login.partial(only).unwrap());
        assert_eq!(partial, json!({"errors": {"email": "Bad."}}), "{only:?}");
        assert_valid("page", Some("partialProps"), &partial);
    }
}

/// D34: the reorder request, read and written; every `reorderRequest` fixture as the spec says.
#[test]
fn reorder_requests_follow_d34() {
    for rel in ["valid/up.json", "valid/order.json"] {
        let value = fixture(&format!("table/defs/reorderRequest/{rel}"));
        let read: ReorderRequest = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(to_json(&read), value, "{rel}");
    }
    let up: ReorderRequest = serde_json::from_value(json!({"op": "up", "key": 2})).unwrap();
    assert_eq!(up, ReorderRequest::Up(Key::from(2)));
    assert_eq!(up.keys(), [Key::from(2)]);
    assert_eq!(up.op(), "up");
    let down: ReorderRequest =
        serde_json::from_value(json!({"op": "down", "key": "item-7"})).unwrap();
    assert_eq!(down, ReorderRequest::Down(Key::Str("item-7".into())));
    let order: ReorderRequest =
        serde_json::from_value(json!({"op": "order", "keys": [5, "a", 1]})).unwrap();
    assert_eq!(order.op(), "order");
    assert_eq!(order.keys().len(), 3);
    for request in [&up, &down, &order] {
        assert_valid("table", Some("reorderRequest"), &to_json(request));
    }

    let long = "k".repeat(192);
    let many: Vec<Value> = (0..=MAX_REORDER_KEYS).map(|i| json!(i)).collect();
    let most: Vec<Value> = (0..MAX_REORDER_KEYS).map(|i| json!(i)).collect();
    assert!(serde_json::from_value::<ReorderRequest>(json!({"op": "order", "keys": most})).is_ok());
    for hostile in [
        json!({"op": "move", "key": 1, "after": 3}),
        json!({"op": "order", "keys": [5]}),
        json!({"op": "order", "keys": []}),
        json!({"op": "up", "key": 2, "keys": [1, 2]}),
        json!({"op": "up"}),
        json!({"op": "order", "key": 1}),
        json!({"op": "order", "keys": [1, 1]}),
        json!({"op": "order", "keys": [1, "1"]}),
        json!({"op": "order", "keys": many}),
        json!({"op": "UP", "key": 1}),
        json!({"op": "up", "key": 1, "extra": true}),
        json!({"op": "up", "key": "/"}),
        json!({"op": "up", "key": "a/b"}),
        json!({"op": "up", "key": "a\\b"}),
        json!({"op": "up", "key": "."}),
        json!({"op": "up", "key": ".."}),
        json!({"op": "up", "key": ""}),
        json!({"op": "up", "key": long}),
        json!({"op": "up", "key": 9_007_199_254_740_992_i64}),
        json!({"op": "up", "key": 1.5}),
        json!({"op": "up", "key": null}),
        json!({"op": "up", "key": [1]}),
        json!({"op": "order", "keys": [1, {"id": 2}]}),
        json!({"op": "order", "keys": "1,2"}),
        json!({"key": 1}),
        json!([]),
        json!("up"),
    ] {
        assert!(
            serde_json::from_value::<ReorderRequest>(hostile.clone()).is_err(),
            "{hostile}"
        );
    }
    // Written: the same rules.
    for bad in [
        ReorderRequest::Order(vec![Key::from(1)]),
        ReorderRequest::Order(vec![Key::from(1), Key::Str("1".into())]),
        ReorderRequest::Up(Key::Str("..".into())),
    ] {
        assert!(bad.problem().is_some(), "{bad:?}");
        assert!(serde_json::to_value(&bad).is_err(), "{bad:?}");
    }
}

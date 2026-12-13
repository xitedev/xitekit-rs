//! XIT-516: form value and field checks reach into groups and repeaters, upload values are
//! kept media only, a masked field has no confirmation, and an emptied rules list goes.

use serde_json::{Value, json};
use xitekit_core::{Field, Form, Mask, Media};

fn sent(form: Form) -> Result<Value, String> {
    serde_json::to_value(form).map_err(|error| error.to_string())
}

fn form() -> Form {
    Form::new("contacts.edit", "/_xk/form/contacts")
}

#[test]
fn a_stray_non_geographic_phone_inside_a_group_or_repeater_is_refused() {
    let regionless = json!({"number": "+80012345678", "country": null});
    let local = json!({"number": "+380501234567", "country": "UA"});
    let group = || Field::group("office", [Field::text("city"), Field::phone("hotline")]);
    let error = sent(
        form()
            .field(group())
            .value("office", json!({"city": "Kyiv", "hotline": regionless})),
    )
    .unwrap_err();
    assert!(
        error.contains("non-geographic value without `nonGeographic`"),
        "{error}"
    );
    assert!(
        sent(
            form()
                .field(group())
                .value("office", json!({"city": "Kyiv", "hotline": local}))
        )
        .is_ok()
    );

    let repeater = |phone: Field| Field::repeater("offices", [Field::text("city"), phone]);
    let rows = json!([{"city": "Kyiv", "hotline": local}, {"city": "Lviv", "hotline": regionless}]);
    assert!(
        sent(
            form()
                .field(repeater(Field::phone("hotline")))
                .value("offices", rows.clone())
        )
        .is_err()
    );
    assert!(
        sent(
            form()
                .field(repeater(Field::phone("hotline").non_geographic()))
                .value("offices", rows.clone())
        )
        .is_ok()
    );
    // Two levels deep.
    let deep = Field::group(
        "branch",
        [Field::group("office", [Field::phone("hotline")])],
    );
    assert!(
        sent(
            form()
                .field(deep)
                .value("branch", json!({"office": {"hotline": regionless}}))
        )
        .is_err()
    );

    // A stored value is sent with only the stray child cleared.
    let cleaned = repeater(Field::phone("hotline")).sendable_phone_value(rows);
    assert_eq!(
        cleaned,
        json!([{"city": "Kyiv", "hotline": local}, {"city": "Lviv", "hotline": null}])
    );
    assert_eq!(
        Field::group("office", [Field::phone("hotline")])
            .phone_value_problem(&json!({"hotline": regionless})),
        Some("non_geographic")
    );
}

#[test]
fn auth_and_profile_forms_never_accept_a_nested_non_geographic_phone() {
    let profile = xitekit_core::Form::preset(
        xitekit_core::FormPreset::ProfileEdit,
        "profile.edit",
        "/_xk/profile",
    )
    .field(
        Field::group(
            "contact",
            [Field::phone("mobile").label("Mobile").non_geographic()],
        )
        .label("Contact"),
    );
    let error = sent(profile).unwrap_err();
    assert!(error.contains("accepts non-geographic numbers"), "{error}");
}

#[test]
fn upload_values_are_kept_media_ids_only() {
    let single = || Field::file("cover", ["image/*"]).existing([Media::new(3, "/m/3.png")]);
    let gallery = || {
        Field::media_gallery("photos", "photos")
            .existing([Media::new(1, "/m/1.png"), Media::new(2, "/m/2.png")])
    };
    assert!(sent(form().field(single()).value("cover", json!({"id": 3}))).is_ok());
    assert!(sent(form().field(single()).value("cover", Value::Null)).is_ok());
    assert!(
        sent(
            form()
                .field(gallery())
                .value("photos", json!([{"id": 1}, {"id": "2"}]))
        )
        .is_ok()
    );
    // D69 item 9: a server may keep the uploads of a failed submit; a token is no credential.
    let token = "a".repeat(43);
    assert!(
        sent(
            form()
                .field(single())
                .value("cover", json!({"token": token}))
        )
        .is_ok()
    );
    let kept = json!([{"id": 1}, {"token": token}]);
    assert!(sent(form().field(gallery()).value("photos", kept)).is_ok());
    let twice = json!([{"token": token}, {"token": token}]);
    let error = sent(form().field(gallery()).value("photos", twice)).unwrap_err();
    assert!(error.contains("twice"), "{error}");
    // A resolve patch is held to the same rule.
    let mut answer = xitekit_core::ResolveResponse::default();
    answer.fields = vec![single()];
    answer
        .values
        .insert("cover".into(), json!({"id": 9, "url": "/m/9.png"}));
    assert!(answer.problem().unwrap().contains("upload field `cover`"));
    for (field, value, reason) in [
        (single(), json!(3), "not exactly `{id}`"),
        (single(), json!("3"), "not exactly `{id}`"),
        (
            single(),
            json!({"id": 3, "url": "/m/3.png"}),
            "not exactly `{id}`",
        ),
        (single(), json!({"id": 4}), "outside `existing`"),
        (single(), json!({"token": "a/b"}), "malformed upload token"),
        (gallery(), json!({"id": 1}), "takes a list"),
        (
            gallery().max_files(1),
            json!([{"id": 1}, {"id": 2}]),
            "more items",
        ),
        (
            gallery(),
            json!([{"id": 1, "token": "a".repeat(43)}]),
            "not exactly",
        ),
        (single(), json!([{"id": 3}]), "takes one file"),
        (gallery(), json!([[{"id": 1}]]), "not exactly `{id}`"),
        (gallery(), json!([{"id": 1}, {"id": 1}]), "twice"),
        (gallery(), json!([{"id": 1}, 2]), "not exactly `{id}`"),
        (gallery(), json!([{}]), "not exactly `{id}`"),
    ] {
        let name = field.name.clone();
        let error = sent(form().field(field).value(name, value.clone())).unwrap_err();
        assert!(error.contains(reason), "{value}: {error}");
    }
}

#[test]
fn a_nested_not_secret_child_clears_its_own_value_only() {
    let group = || {
        Field::group(
            "service",
            [
                Field::text("api_token").not_secret(),
                Field::key_value("meta"),
            ],
        )
    };
    assert!(
        sent(
            form()
                .field(group())
                .value("service", json!({"api_token": "public-id"}))
        )
        .is_ok()
    );
    let error = sent(form().field(group()).value(
        "service",
        json!({"api_token": "public-id", "meta": {"password": "x"}}),
    ))
    .unwrap_err();
    assert!(error.contains("service.meta.password"), "{error}");
    // `.not_secret()` on a container child clears its whole value, as at the top level.
    let outer = Field::group(
        "outer",
        [Field::group("secret", [Field::text("value")]).not_secret()],
    );
    assert!(
        sent(
            form()
                .field(outer)
                .value("outer", json!({"secret": {"value": "x"}}))
        )
        .is_ok()
    );
    let rows = Field::repeater("services", [Field::text("api_token").not_secret()]);
    assert!(
        sent(
            form()
                .field(rows)
                .value("services", json!([{"api_token": "a"}]))
        )
        .is_ok()
    );
}

#[test]
fn a_masked_field_has_no_confirmation() {
    let field = Field::text("iban").confirmation().masked(Mask::full());
    let problem = field.problem().unwrap();
    assert!(problem.contains("no `_confirmation`"), "{problem}");
    assert!(sent(form().field(field)).is_err());
}

#[test]
fn a_rules_list_emptied_by_a_hidden_field_is_not_sent() {
    // `same:` is never sent to the client, so with `never` shown the list is omitted; with
    // `never` hidden the list is emptied, and it must be omitted the same way.
    let build = |hidden: bool| {
        form()
            .field(Field::text("note").rules(["same:never"]))
            .field(Field::text("never").visible_if(!hidden))
    };
    let shown = sent(build(false)).unwrap();
    assert!(
        shown["fields"][0].get("rules").is_none(),
        "{}",
        shown["fields"][0]
    );
    let hidden = sent(build(true)).unwrap();
    assert!(
        hidden["fields"][0].get("rules").is_none(),
        "{}",
        hidden["fields"][0]
    );
    let kept = sent(
        form()
            .field(Field::text("note").rules(["required", "same:never"]))
            .field(Field::text("never").visible_if(false)),
    )
    .unwrap();
    assert_eq!(kept["fields"][0]["rules"], json!(["required"]));
    // A list written empty stays as written.
    let empty = sent(form().field(Field::text("note").rules(Vec::<String>::new()))).unwrap();
    assert_eq!(empty["fields"][0]["rules"], json!([]));
}

#[test]
fn a_nested_stray_phone_is_a_save_error_under_its_own_key() {
    let offices = Field::repeater(
        "offices",
        [
            Field::text("city"),
            Field::phone("hotline").label("Hotline"),
        ],
    );
    let errors = offices
        .nested_errors(
            &json!([{"city": "Kyiv", "hotline": {"number": "+80012345678", "country": null}}]),
        )
        .unwrap();
    assert!(
        errors.errors.contains_key("offices.0.hotline"),
        "{:?}",
        errors.errors
    );
}

#[test]
fn a_resolve_patch_clears_a_nested_stray_phone_and_refuses_one_sent_raw() {
    let regionless = json!({"number": "+80012345678", "country": null});
    let local = json!({"number": "+380501234567", "country": "UA"});
    let built = form()
        .field(Field::group(
            "office",
            [Field::text("city"), Field::phone("hotline")],
        ))
        .field(Field::repeater("offices", [Field::phone("hotline")]));
    let mut values = serde_json::Map::new();
    values.insert(
        "office".into(),
        json!({"city": "Kyiv", "hotline": regionless.clone()}),
    );
    values.insert(
        "offices".into(),
        json!([{"hotline": local.clone()}, {"hotline": regionless.clone()}]),
    );
    let answer = xitekit_core::ResolveResponse::for_form(&built, ["office", "offices"], values);
    let sent = serde_json::to_value(&answer).unwrap();
    assert_eq!(
        sent["values"]["office"],
        json!({"city": "Kyiv", "hotline": null})
    );
    assert_eq!(
        sent["values"]["offices"],
        json!([{"hotline": local}, {"hotline": null}])
    );

    // A patch built by hand with the raw value is refused when read or sent.
    let raw = json!({
        "fields": [{"name": "office", "type": "group", "label": "Office",
                    "fields": [{"name": "hotline", "type": "phone", "label": "Hotline"}]}],
        "values": {"office": {"hotline": regionless}},
    });
    let error = serde_json::from_value::<xitekit_core::ResolveResponse>(raw).unwrap_err();
    assert!(
        error.to_string().contains("carries a non-geographic value"),
        "{error}"
    );
    // A repeater row, and a toll-free number sent with a region, are refused too.
    let raw = json!({
        "fields": [{"name": "offices", "type": "repeater", "label": "Offices",
                    "fields": [{"name": "hotline", "type": "phone", "label": "Hotline"}]}],
        "values": {"offices": [{"hotline": {"number": "+80012345678", "country": "UA"}}]},
    });
    let error = serde_json::from_value::<xitekit_core::ResolveResponse>(raw).unwrap_err();
    assert!(
        error.to_string().contains("carries a non-geographic value"),
        "{error}"
    );
}

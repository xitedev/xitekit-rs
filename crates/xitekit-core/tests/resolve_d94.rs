//! D94 (spec 0.6.0-alpha.16): the record of `/resolve` and of field options requests.

use serde_json::{Map, Value, json};
use xitekit_core::{
    Field, Form, Key, Mask, OptionsRequest, ResolveDependent, ResolveRequest, ResolveResponse,
    ValidateRefusal,
};

fn map(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

fn form() -> Form {
    let mut sensitive = Field::text("note");
    sensitive.sensitive = Some(true);
    Form::new("products", "/products")
        .field(Field::text("name"))
        .field(Field::text("sku").readonly_unless(false))
        .field(Field::text("phone").masked(Mask::phone(4)))
        .field(Field::password("secret"))
        .field(Field::text("cost").visible_if(false))
        .field(sensitive)
}

#[test]
fn options_read_one_valid_key_and_refuse_the_rest() {
    let request = OptionsRequest::parse("search=a&limit=5&key=12&values[brand]=3");
    assert_eq!(request.key, Some(Key::from(12)));
    assert!(!request.key_refused());
    assert_eq!(OptionsRequest::parse("key=a-1").key, Some(Key::from("a-1")));
    assert!(!OptionsRequest::parse("search=a").key_refused());
    for bad in [
        "key=",
        "key=.",
        "key=..",
        "key=a%2Fb",
        "key=a%5Cb",
        "key=1&key=1",
        "key=1&key=2",
        "key[]=1",
        "key[0]=1&key=1",
    ] {
        let request = OptionsRequest::parse(bad);
        assert!(request.key_refused(), "{bad}");
        assert_eq!(request.key, None, "{bad}");
    }
    let long = format!("key={}", "a".repeat(192));
    assert!(OptionsRequest::parse(&long).key_refused());
    // A key past the pair cap is still a key.
    let late = format!("{}key=..", "x=1&".repeat(1001));
    assert!(OptionsRequest::parse(&late).key_refused());
    // Filters have no record.
    let filter = OptionsRequest::parse("key=..").without_key();
    assert!(!filter.key_refused());
    assert_eq!(filter.key, None);
}

#[test]
fn resolve_reads_the_key_as_validate_does() {
    let request =
        ResolveRequest::read(br#"{"values": {"name": "x"}, "changed": "name", "key": 7}"#).unwrap();
    assert_eq!(request.key, Some(Key::from(7)));
    for bad in [
        &br#"{"values": {}, "changed": "name", "key": null}"#[..],
        br#"{"values": {}, "changed": "name", "key": ".."}"#,
        br#"{"values": {}, "changed": "name", "key": {"id": 1}}"#,
        br#"{"values": {}, "changed": "name", "key": 9007199254740992}"#,
    ] {
        assert_eq!(
            ResolveRequest::read(bad),
            Err(ValidateRefusal::UnknownRecord)
        );
        assert!(ResolveRequest::read_ignoring_key(bad).is_ok());
    }
    assert_eq!(
        ResolveRequest::read(br#"{"values": {}, "changed": "a b"}"#),
        Err(ValidateRefusal::Malformed)
    );
}

#[test]
fn resolve_rules_never_see_values_the_actor_cannot_see() {
    let form = form();
    let request = ResolveRequest::new(
        map(json!({
            "name": "sent", "sku": "sent", "phone": "sent", "secret": "sent",
            "cost": "sent", "note": "sent", "extra": "sent"
        })),
        "name",
    );
    let stored = map(json!({
        "name": "stored", "sku": "stored", "phone": "+380501112233", "secret": "hash",
        "cost": 10, "note": "stored"
    }));
    assert_eq!(
        Value::Object(request.values_for_rules(&form, &stored)),
        json!({"name": "sent", "sku": "stored"})
    );
    assert_eq!(
        request.changed_field(&form).map(|f| f.name.as_str()),
        Some("name")
    );
    for unchangeable in ["sku", "phone", "cost", "nope"] {
        let request = ResolveRequest::new(Map::new(), unchangeable);
        assert!(request.changed_field(&form).is_none(), "{unchangeable}");
    }
}

#[test]
fn resolve_answers_patch_only_fields_the_actor_sees() {
    let form = form();
    let answer = ResolveResponse::for_form(
        &form,
        ["sku", "nope"],
        map(json!({
            "name": "n", "sku": "s", "phone": "p", "secret": "x", "cost": 1, "note": "y",
            "nope": 1
        })),
    );
    let json = serde_json::to_value(&answer).unwrap();
    assert_eq!(json["values"], json!({"name": "n", "sku": "s"}));
    assert_eq!(json["fields"].as_array().unwrap().len(), 1);
    assert_eq!(json["fields"][0]["name"], "sku");
}

#[test]
fn resolved_fields_never_name_a_field_the_actor_is_not_sent() {
    let mut dependent = Field::text("review_note");
    dependent.depends_on = Some(vec!["internal_code".into(), "name".into()]);
    let form = Form::new("items", "/items")
        .field(Field::text("name"))
        .field(Field::text("internal_code").can("items.internal.view"))
        .field(dependent)
        .authorize(&Vec::<String>::new());
    let answer = ResolveResponse::for_form(&form, ["review_note"], Map::new());
    let json = serde_json::to_value(&answer).unwrap();
    assert_eq!(json["fields"][0]["dependsOn"], json!(["name"]));
    assert!(!json.to_string().contains("internal_code"));
    // D103: a dependent with an input the actor does not see does not move at all.
    let request = ResolveRequest::new(map(json!({"name": "x"})), "name");
    let answer = request.answer(
        &form,
        [ResolveDependent::new("review_note").patch(Value::Null)],
    );
    assert_eq!(answer, ResolveResponse::empty());
}

fn dependents_form() -> Form {
    let mut note = Field::text("note");
    note.depends_on = Some(vec!["name".into(), "sku".into()]);
    let mut shown = Field::text("shown");
    shown.depends_on = Some(vec!["status".into()]);
    let mut gated = Field::text("gated");
    gated.depends_on = Some(vec!["name".into()]);
    Form::new("items", "/items")
        .field(Field::text("name"))
        .field(Field::text("sku").readonly_unless(false))
        .field(Field::text("status"))
        .field(Field::text("phone").masked(Mask::phone(4)))
        .field(Field::text("unrelated"))
        .field(note)
        .field(shown)
        .field(gated)
        .authorize(&Vec::<String>::new())
}

#[test]
fn a_resolve_answer_fails_closed() {
    let form = dependents_form();
    let all = || {
        [
            ResolveDependent::new("note").patch(json!("n")),
            ResolveDependent::new("shown")
                .display_if("status", false)
                .patch(json!("x")),
            ResolveDependent::new("unrelated").patch(json!("u")),
        ]
    };
    // A change the actor cannot write answers nothing, whatever the handler computed.
    for changed in ["sku", "phone", "nope"] {
        let request = ResolveRequest::new(Map::new(), changed);
        assert_eq!(request.answer(&form, all()), ResolveResponse::empty());
    }
    // A readonly input does not block; a field that does not depend on the change never moves.
    let request = ResolveRequest::new(map(json!({"name": "n"})), "name");
    let json = serde_json::to_value(request.answer(&form, all())).unwrap();
    assert_eq!(json["values"], json!({"note": "n"}));
    assert_eq!(json["fields"].as_array().unwrap().len(), 1);
    // A displayIf dependent of the change: listed with its visibility, patched only to null,
    // even when its dependsOn does not name the change.
    let request = ResolveRequest::new(map(json!({"status": "a"})), "status");
    let json = serde_json::to_value(request.answer(&form, all())).unwrap();
    assert_eq!(json["fields"][0]["name"], "shown");
    assert_eq!(json["fields"][0]["visible"], false);
    assert_eq!(json["values"], json!({"shown": null}));
    let json = serde_json::to_value(request.answer(
        &form,
        [ResolveDependent::new("unrelated").display_if("status", true)],
    ))
    .unwrap();
    assert!(json["fields"][0].get("visible").is_none(), "{json}");
    // A dependent whose displayIf reads another field: only when that field is read, and
    // sent without `visible`.
    let request = ResolveRequest::new(map(json!({"name": "n"})), "name");
    for (input, listed) in [("status", 1), ("phone", 0)] {
        let json = serde_json::to_value(request.answer(
            &form,
            [ResolveDependent::new("gated").display_if(input, false)],
        ))
        .unwrap();
        assert_eq!(json["fields"].as_array().unwrap().len(), listed, "{input}");
        assert!(json["fields"][0].get("visible").is_none());
    }
    assert!(ResolveRequest::reads(&form, "sku"));
    assert!(!ResolveRequest::reads(&form, "phone"));
}

#[test]
fn an_emptied_dependency_list_is_not_sent() {
    let mut only_hidden = Field::text("only_hidden");
    only_hidden.depends_on = Some(vec!["secret_code".into()]);
    only_hidden.disable_until_dependencies_set = Some(true);
    let form = Form::new("items", "/items")
        .field(Field::text("secret_code").can("items.internal.view"))
        .field(only_hidden)
        .authorize(&Vec::<String>::new());
    let json = serde_json::to_value(&form).unwrap();
    let field = &json["fields"][0];
    assert_eq!(field["name"], "only_hidden");
    assert!(field.get("dependsOn").is_none(), "{field}");
    assert!(
        field.get("disableUntilDependenciesSet").is_none(),
        "{field}"
    );
}

#[test]
fn a_hidden_field_named_like_a_confirmation_never_leaks() {
    let mut email = Field::text("email");
    email.confirmation = Some(true);
    let mut hidden = Field::text("email_confirmation");
    hidden.sensitive = Some(true);
    let sent = map(json!({"email": "e", "email_confirmation": "sent"}));
    let stored = map(json!({"email": "old", "email_confirmation": "stored"}));
    for form in [
        Form::new("f", "/f")
            .field(email.clone())
            .field(hidden.clone()),
        Form::new("f", "/f").field(hidden).field(email),
    ] {
        let request = ResolveRequest::new(sent.clone(), "email");
        assert_eq!(
            Value::Object(request.values_for_rules(&form, &stored)),
            json!({"email": "e"})
        );
    }
    let mut email = Field::text("email");
    email.confirmation = Some(true);
    let form = Form::new("f", "/f").field(email);
    let request = ResolveRequest::new(sent, "email");
    assert_eq!(
        Value::Object(request.values_for_rules(&form, &stored)),
        json!({"email": "e", "email_confirmation": "sent"})
    );
}

#[test]
fn a_field_hidden_by_display_if_still_resolves_from_its_sent_value() {
    let mut later = Field::text("vat");
    later.visible = Some(false);
    let form = Form::new("f", "/f").field(later);
    let request = ResolveRequest::new(map(json!({"vat": "sent"})), "vat");
    assert_eq!(
        request.changed_field(&form).map(|f| f.name.as_str()),
        Some("vat")
    );
    assert_eq!(
        Value::Object(request.values_for_rules(&form, &map(json!({"vat": "stored"})))),
        json!({"vat": "sent"})
    );
}

#[test]
fn option_dependencies_take_stored_readonly_values_and_never_hidden_ones() {
    let mut brand = Field::async_select("model_id", "models");
    brand.depends_on = Some(vec![
        "name".into(),
        "sku".into(),
        "phone".into(),
        "secret".into(),
        "note".into(),
        "nope".into(),
    ]);
    let form = form().field(brand.clone());
    let request = OptionsRequest::parse(
        "values[name]=n&values[sku]=sent&values[phone]=p&values[secret]=s&values[note]=x&values[nope]=1&values[cost]=1",
    );
    let stored = map(json!({"sku": "stored", "phone": "+380501112233", "note": "y"}));
    let values = request.values_for_options(&form, &brand, &stored);
    assert_eq!(
        serde_json::to_value(values).unwrap(),
        json!({"name": "n", "sku": "stored"})
    );
}

/// D150: the request to answer a field's options with keeps only its own dependencies, a
/// select's value only when the select offers it, a readonly one from the record (sent
/// without a key), never an unseen one.
#[test]
fn options_for_a_field_keep_only_checked_dependency_values() {
    let mut picker = Field::async_select("model_id", "models");
    picker.depends_on = Some(vec!["status".into(), "sku".into(), "note".into()]);
    let status = Field::select(
        "status",
        [
            xitekit_core::SelectOption::new("draft", "Draft"),
            xitekit_core::SelectOption::new("archived", "Archived"),
        ],
    );
    let form = form().field(status).field(picker.clone());
    let stored = map(json!({"status": "draft", "sku": "stored", "note": "kept"}));
    let request = OptionsRequest::parse(
        "values[status]=archived&values[sku]=sent&values[note]=x&values[name]=n",
    );
    let keyless = request.for_field(&form, &picker, None);
    assert_eq!(keyless.value("status"), Some("archived"));
    assert_eq!(keyless.value("sku"), Some("sent"));
    assert_eq!(keyless.value("note"), None);
    assert_eq!(keyless.value("name"), None);
    let keyed = request.for_field(&form, &picker, Some(&stored));
    assert_eq!(keyed.value("sku"), Some("stored"));
    assert_eq!(keyed.value("note"), None);
    let unknown = OptionsRequest::parse("values[status]=review").for_field(&form, &picker, None);
    assert_eq!(unknown.value("status"), None);
    assert!(
        keyless.has_invalid_values(),
        "the unseen `note` answers empty"
    );
    let mut by_status = Field::async_select("model_id", "models");
    by_status.depends_on = Some(vec!["status".into()]);
    let ignored = OptionsRequest::parse("values[name]=%00").for_field(&form, &by_status, None);
    assert!(!ignored.has_invalid_values());
}

/// D150: dependency values compare as text with the field's options, stored numbers and
/// booleans read as their wire text, and a refused value answers empty even when optional.
#[test]
fn dependency_values_compare_as_text_and_refusals_stay_refused() {
    let mut picker = Field::async_select("model_id", "models");
    picker.depends_on = Some(vec!["size".into(), "flag".into(), "note".into()]);
    let size = Field::select(
        "size",
        [
            xitekit_core::SelectOption::new(10, "Ten"),
            xitekit_core::SelectOption::new(20, "Twenty"),
        ],
    );
    let flag = Field::text("flag").readonly_unless(false);
    let picker_form = form().field(size).field(flag).field(picker.clone());
    let sent = OptionsRequest::parse("values[size]=10&values[flag]=0");
    let keyless = sent.for_field(&picker_form, &picker, None);
    assert_eq!(keyless.value("size"), Some("10"));
    assert!(
        keyless.has_invalid_values(),
        "the sensitive `note` is refused"
    );
    let stored = map(json!({"flag": true}));
    let keyed = sent.for_field(&picker_form, &picker, Some(&stored));
    assert_eq!(keyed.value("flag"), Some("1"));
    let mut open = Field::async_select("model_id", "models");
    open.depends_on = Some(vec!["size".into()]);
    let form = form()
        .field(Field::select(
            "size",
            [xitekit_core::SelectOption::new(10, "Ten")],
        ))
        .field(open.clone());
    let unoffered = OptionsRequest::parse("values[size]=30").for_field(&form, &open, None);
    assert_eq!(unoffered.value("size"), None);
    assert!(unoffered.has_invalid_values());
    let list = OptionsRequest::parse("values[size][]=10").for_field(&form, &open, None);
    assert!(list.has_invalid_values(), "a list for a single select");
    let missing = OptionsRequest::parse("").for_field(&form, &open, None);
    assert!(!missing.has_invalid_values());
}

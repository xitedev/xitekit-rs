//! D121 groups, D122 repeaters and D123 wizard steps.

mod support;

use serde_json::{Value, json};
use support::assert_valid;
use xitekit_core::{
    Command, CommandKind, CommandScope, Field, Form, FormStep, Permissions, ValidateRequest,
};

struct Actor(&'static [&'static str]);

impl Permissions for Actor {
    fn allows(&self, permission: &str) -> bool {
        self.0.contains(&permission)
    }
}

fn order() -> Form {
    Form::new("admin.orders.create", "/_xk/form/admin.orders.create")
        .field(Field::text("customer").required())
        .field(Field::group(
            "address",
            [
                Field::text("street").required(),
                Field::text("city"),
                Field::text("vat").can("orders.vat"),
            ],
        ))
        .field(
            Field::repeater(
                "lines",
                [
                    Field::text("sku").required(),
                    Field::text("cost").can("orders.cost"),
                ],
            )
            .min_rows(1)
            .max_rows(20)
            .sortable_rows()
            .add_row_label("Add line"),
        )
        .value(
            "address",
            json!({"street": "1 Main St", "city": "Springfield", "vat": "X1"}),
        )
        .value("lines", json!([{"sku": "A-1", "cost": "4.10"}]))
}

fn json(form: Form) -> Result<Value, String> {
    serde_json::to_value(form).map_err(|error| error.to_string())
}

#[test]
fn groups_and_repeaters_go_out_per_actor() {
    let wide = json(order().authorize(&Actor(&["orders.vat", "orders.cost"]))).unwrap();
    assert_valid("form", None, &wide);
    assert_eq!(wide["fields"][2]["type"], "repeater");
    assert_eq!(wide["fields"][2]["max"], 20);
    assert!(wide["fields"][2].get("readonly").is_none());
    assert_eq!(wide["values"]["address"]["vat"], "X1");

    // A hidden child is absent with its value; a repeater the actor cannot fully edit goes out
    // readonly, so a save never drops what the actor cannot see.
    let narrow = json(order().authorize(&Actor(&[]))).unwrap();
    assert_valid("form", None, &narrow);
    let address = &narrow["fields"][1];
    assert_eq!(address["fields"].as_array().unwrap().len(), 2);
    assert!(narrow["values"]["address"].get("vat").is_none());
    assert_eq!(narrow["fields"][2]["readonly"], true);
    assert_eq!(narrow["values"]["lines"], json!([{"sku": "A-1"}]));

    // Unresolved gates fail the render.
    assert!(json(order()).is_err());
}

#[test]
fn a_group_left_without_children_is_not_sent() {
    let form = Form::new("f", "/_xk/form/f")
        .field(Field::text("name"))
        .field(Field::group("extras", [Field::text("a").can("x")]))
        .value("extras", json!({"a": "1"}))
        .authorize(&Actor(&[]));
    let wire = json(form).unwrap();
    assert_eq!(wire["fields"].as_array().unwrap().len(), 1);
    assert!(wire["values"].get("extras").is_none());
}

#[test]
fn nested_rules_fail_closed() {
    let form = |field: Field| json(Form::new("f", "/_xk/form/f").field(field));
    let refused = [
        Field::group("g", []),
        Field::group("g", [Field::text("a"), Field::text("a")]),
        Field::group("g", [Field::file("doc", [".pdf"])]),
        Field::group("g", [Field::async_select("brand", "brands")]),
        Field::group("g", [Field::password("secret")]),
        Field::group(
            "g",
            [{
                let mut field = Field::text("a");
                field.depends_on = Some(vec!["b".to_owned()]);
                field
            }],
        ),
        Field::group("g", [Field::text("slug").generator("slug")]),
        Field::group("g", [Field::text("a")]).placeholder("x"),
        Field::repeater("r", [Field::repeater("inner", [Field::text("a")])]),
        Field::repeater(
            "r",
            [Field::group(
                "g",
                [Field::repeater("inner", [Field::text("a")])],
            )],
        ),
        Field::repeater("r", [Field::text("a").readonly_unless(false)]),
        Field::repeater("r", [Field::text("a")]).max_rows(101),
        Field::repeater("r", [Field::text("a")])
            .min_rows(5)
            .max_rows(2),
        Field::group(
            "g1",
            [Field::group(
                "g2",
                [Field::group("g3", [Field::group("g4", [Field::text("a")])])],
            )],
        ),
        {
            let mut field = Field::text("a");
            field.fields = Some(vec![Field::text("b")]);
            field
        },
        Field::group("g", [Field::text("api_token")]),
    ];
    for field in refused {
        let name = field.name.clone();
        assert!(form(field).is_err(), "{name}");
    }
    // Depth 3 is fine; a readonly repeater may hold readonly children.
    let deep = Field::group(
        "g1",
        [Field::group(
            "g2",
            [Field::repeater("r", [Field::text("a")])],
        )],
    );
    assert_valid("form", None, &form(deep).unwrap());
    let readonly =
        Field::repeater("r", [Field::text("a").readonly_unless(false)]).readonly_unless(false);
    assert_valid("form", None, &form(readonly).unwrap());

    // Values of the wrong shape, unknown keys and too many rows are refused.
    let lines = || Field::repeater("lines", [Field::text("sku")]).max_rows(1);
    for value in [
        json!({"sku": "A"}),
        json!([{"sku": "A"}, {"sku": "B"}]),
        json!([{"sku": "A", "price": 1}]),
        json!(["A"]),
    ] {
        let form = Form::new("f", "/_xk/form/f")
            .field(lines())
            .value("lines", value.clone());
        assert!(json(form).is_err(), "{value}");
    }

    // No group or repeater among bulk parameters.
    let bulk = Command::new("tag", CommandScope::Bulk, CommandKind::Action)
        .icon("i-lucide-circle")
        .title("Tag")
        .fields([Field::group("g", [Field::text("a")])]);
    assert!(serde_json::to_value(bulk).is_err());
}

#[test]
fn nested_errors_use_dotted_keys() {
    let field = Field::repeater(
        "lines",
        [
            Field::text("sku").required(),
            Field::group("dims", [Field::text("width").required()]),
        ],
    )
    .min_rows(1)
    .max_rows(3);
    let errors = field
        .nested_errors(&json!([{"sku": "A", "dims": {"width": "2"}}, {"sku": " ", "dims": {}}, 4]))
        .unwrap();
    let keys: Vec<&str> = errors.errors.keys().map(String::as_str).collect();
    assert_eq!(keys, ["lines.1.dims.width", "lines.1.sku", "lines.2"]);
    assert!(
        field
            .nested_errors(&json!([{"sku": "A", "dims": {"width": "1"}}]))
            .is_none()
    );
    assert!(
        field
            .nested_errors(&json!([]))
            .unwrap()
            .errors
            .contains_key("lines")
    );
    assert!(
        field
            .nested_errors(&json!(null))
            .unwrap()
            .errors
            .contains_key("lines")
    );
    let group = Field::group("address", [Field::text("city").required()]);
    assert_eq!(
        group
            .nested_errors(&json!({}))
            .unwrap()
            .errors
            .keys()
            .next()
            .unwrap(),
        "address.city"
    );
    assert!(Field::text("sku").nested_errors(&json!(1)).is_none());
}

#[test]
fn live_validation_sees_the_whole_value_with_stored_children() {
    let form = Form::new("f", "/_xk/form/f")
        .field(Field::group(
            "address",
            [
                Field::text("street"),
                Field::text("city").readonly_unless(false),
            ],
        ))
        .field(Field::repeater(
            "lines",
            [Field::text("sku"), Field::text("cost").can("orders.cost")],
        ))
        .authorize(&Actor(&[]));
    let sent = json!({
        "address": {"street": "2 Elm St", "city": "Forged", "extra": 1},
        "lines": [{"sku": "B-2"}],
    });
    let stored = json!({
        "address": {"street": "1 Main St", "city": "Springfield"},
        "lines": [{"sku": "A-1", "cost": "4.10"}],
    });
    let request = ValidateRequest::new(sent.as_object().unwrap().clone(), "address");
    assert_eq!(request.target(&form).unwrap().name, "address");
    let values = request.values_for_rules(&form, stored.as_object().unwrap());
    assert_eq!(
        values["address"],
        json!({"street": "2 Elm St", "city": "Springfield"})
    );
    // The actor cannot see `cost`: the repeater is readonly for them, so the stored list stands.
    assert_eq!(values["lines"], stored["lines"]);
    let lines = ValidateRequest::new(sent.as_object().unwrap().clone(), "lines");
    assert!(lines.target(&form).is_none());
}

fn wizard() -> Form {
    Form::new("signup", "/_xk/form/signup")
        .field(Field::text("name"))
        .field(Field::text("email"))
        .field(Field::text("plan").can("plans.pick"))
        .field(Field::text("notes"))
        .step(FormStep::new("who", "Who", ["name", "email"]).description("About you"))
        .step(FormStep::new("plan", "Plan", ["plan"]))
        .step(FormStep::new("more", "More", ["notes"]))
}

#[test]
fn wizard_steps_follow_the_sent_fields() {
    let wire = json(wizard().authorize(&Actor(&["plans.pick"]))).unwrap();
    assert_valid("form", None, &wire);
    assert_eq!(wire["steps"].as_array().unwrap().len(), 3);
    // A step left without fields is not sent.
    let wire = json(wizard().authorize(&Actor(&[]))).unwrap();
    assert_valid("form", None, &wire);
    let ids: Vec<&str> = wire["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["who", "more"]);

    let refused = [
        Form::new("f", "/_xk/form/f")
            .field(Field::text("a"))
            .step(FormStep::new("one", "One", ["a"])),
        Form::new("f", "/_xk/form/f")
            .field(Field::text("a"))
            .field(Field::text("b"))
            .step(FormStep::new("one", "One", ["a"]))
            .step(FormStep::new("two", "Two", ["a", "b"])),
        Form::new("f", "/_xk/form/f")
            .field(Field::text("a"))
            .field(Field::text("b"))
            .step(FormStep::new("one", "One", ["a"]))
            .step(FormStep::new("one", "Two", ["b"])),
        Form::new("f", "/_xk/form/f")
            .field(Field::text("a"))
            .field(Field::text("b"))
            .step(FormStep::new("one", "One", ["a"]))
            .step(FormStep::new("two", "Two", ["c"])),
        xitekit_core::auth::login()
            .step(FormStep::new("one", "One", ["email"]))
            .step(FormStep::new("two", "Two", ["password", "remember"])),
    ];
    for form in refused {
        assert!(json(form.authorize(&Actor(&[]))).is_err());
    }
}

fn narrow_form() -> Form {
    Form::new("f", "/_xk/form/f")
        .field(Field::text("note"))
        .field(Field::group(
            "address",
            [Field::text("street"), Field::text("vat").can("orders.vat")],
        ))
        .field(Field::repeater(
            "lines",
            [
                Field::text("sku"),
                Field::group(
                    "dims",
                    [Field::text("w"), Field::text("cost").can("orders.cost")],
                ),
            ],
        ))
        .authorize(&Actor(&[]))
}

fn stored() -> Value {
    json!({
        "address": {"street": "1 Main St", "vat": "V-1"},
        "lines": [{"sku": "A", "dims": {"w": "1", "cost": "9"}}],
    })
}

#[test]
fn a_hidden_grandchild_locks_the_repeater() {
    let form = narrow_form();
    let wire = json(form.clone()).unwrap();
    assert_valid("form", None, &wire);
    assert_eq!(wire["fields"][2]["readonly"], true);
    let sent = json!({"lines": [{"sku": "B", "dims": {"w": "2"}}]});
    let request = ValidateRequest::new(sent.as_object().unwrap().clone(), "lines");
    assert!(request.target(&form).is_none());
    let values = request.values_for_rules(&form, stored().as_object().unwrap());
    assert_eq!(values["lines"], stored()["lines"]);
}

#[test]
fn a_group_sent_as_no_object_keeps_its_stored_children() {
    let form = narrow_form();
    for sent in [json!(null), json!("x"), json!([])] {
        let body = json!({"address": sent});
        let request = ValidateRequest::new(body.as_object().unwrap().clone(), "address");
        let values = request.values_for_rules(&form, stored().as_object().unwrap());
        assert_eq!(values["address"], stored()["address"], "{sent}");
    }
}

#[test]
fn resolve_never_sees_or_sends_hidden_children() {
    use xitekit_core::{ResolveRequest, ResolveResponse};

    let form = narrow_form();
    let sent = json!({"address": {"street": "2 Elm St", "vat": "forged"}});
    let request = ResolveRequest::new(sent.as_object().unwrap().clone(), "note");
    let values = request.values_for_rules(&form, stored().as_object().unwrap());
    assert_eq!(values["address"], json!({"street": "2 Elm St"}));
    assert_eq!(values["lines"], json!([{"sku": "A", "dims": {"w": "1"}}]));

    let answer = ResolveResponse::for_form(
        &form,
        ["address", "lines"],
        stored().as_object().unwrap().clone(),
    );
    let wire = serde_json::to_value(&answer).unwrap();
    assert_valid("form", Some("resolveResponse"), &wire);
    assert_eq!(wire["values"]["address"], json!({"street": "1 Main St"}));
    assert_eq!(wire["values"]["lines"][0]["dims"], json!({"w": "1"}));
    assert_eq!(wire["fields"][1]["readonly"], true);
}

#[test]
fn hidden_parts_fail_and_vanish_for_every_actor() {
    // A broken child fails even for an actor who cannot see it.
    let broken = Form::new("f", "/_xk/form/f")
        .field(Field::group(
            "g",
            [
                Field::text("ok"),
                Field::group("h", [Field::password("p")]).can("x"),
            ],
        ))
        .authorize(&Actor(&[]));
    assert!(json(broken).is_err());

    // Nothing names a group that is not sent.
    let mut dependent = Field::select("city", []);
    dependent.depends_on = Some(vec!["region".to_owned()]);
    let form = Form::new("f", "/_xk/form/f")
        .field(Field::group("region", [Field::text("code").can("x")]))
        .field(dependent)
        .authorize(&Actor(&[]));
    let wire = json(form).unwrap();
    assert_eq!(wire["fields"].as_array().unwrap().len(), 1);
    assert!(wire["fields"][0].get("dependsOn").is_none());

    // A child with `disableUntilDependenciesSet`, a repeater add label outside 1..=64.
    let mut waiting = Field::text("a");
    waiting.disable_until_dependencies_set = Some(true);
    assert!(json(Form::new("f", "/_xk/form/f").field(Field::group("g", [waiting]))).is_err());
    for label in [String::new(), "x".repeat(65)] {
        let form = Form::new("f", "/_xk/form/f")
            .field(Field::repeater("r", [Field::text("a")]).add_row_label(label));
        assert!(json(form).is_err());
    }
}

#[test]
fn spec_valid_shapes_read() {
    let form: Form = serde_json::from_value(json!({
        "$v": 1, "kind": "form", "id": "f", "mode": "page", "endpoint": "/_xk/form/f",
        "values": {"address": null, "lines": null},
        "fields": [
            {"type": "group", "name": "address", "fields": [
                {"type": "text", "name": "street", "sensitive": false}
            ]},
            {"type": "repeater", "name": "lines", "disabled": true, "fields": [
                {"type": "text", "name": "sku", "readonly": true}
            ]}
        ]
    }))
    .unwrap();
    assert_eq!(form.fields.len(), 2);
}

#[test]
fn resolve_answers_and_bare_fields_settle_too() {
    use xitekit_core::{ResolveResponse, ValidateResponse, ValidationError};

    let mut city = Field::select("city", []);
    city.depends_on = Some(vec!["region".to_owned()]);
    let form = Form::new("f", "/_xk/form/f")
        .field(Field::group("region", [Field::text("code").can("x")]))
        .field(city)
        .authorize(&Actor(&[]));
    let answer = ResolveResponse::for_form(&form, ["city", "region"], serde_json::Map::new());
    let wire = serde_json::to_value(&answer).unwrap();
    assert_eq!(wire["fields"].as_array().unwrap().len(), 1);
    assert!(wire["fields"][0].get("dependsOn").is_none());

    // A bare field: a partial repeater goes out readonly, an empty group fails.
    let authorized = |field: Field| {
        Form::new("f", "/_xk/form/f")
            .field(field)
            .authorize(&Actor(&[]))
            .fields
            .remove(0)
    };
    let lines = authorized(Field::repeater(
        "lines",
        [Field::text("a").can("x"), Field::text("b")],
    ));
    let wire = serde_json::to_value(&lines).unwrap();
    assert_eq!(wire["readonly"], true);
    let empty = authorized(Field::group("g", [Field::text("a").can("x")]));
    assert!(serde_json::to_value(&empty).is_err());

    // Live validation answers no key below a child the actor cannot see or change.
    let address = narrow_form().fields.remove(1);
    let error = ValidationError::new()
        .error("address.vat", "Invalid.")
        .error("address.street", "Required.")
        .error("address", "Bad.");
    let answer = ValidateResponse::for_target(&address, &error);
    let keys: Vec<&str> = answer.errors.keys().map(String::as_str).collect();
    assert_eq!(keys, ["address", "address.street"]);
}

//! Spec 0.6.0-alpha.10 and alpha.11 builders: page tabs (D85), user menu (D86), `confirm:
//! false` (D87), time zone settings (D88), brand version (D89), palette search (D79),
//! generators (D81), realtime names (D82) and client rules (D84).

use serde_json::{Value, json};
use xitekit_core::{
    Command, CommandKind, CommandScope, DatetimeSettings, Field, Form, GenerateRequest,
    GenerateResponse, Layout, MenuDivider, PageChrome, PageTab, PaletteModule, PaletteRequest,
    PaletteResponse, PaletteResult, RunId, SharedProps, UserMenu, UserMenuItem,
};

struct Holds(&'static [&'static str]);

impl xitekit_core::Permissions for Holds {
    fn allows(&self, permission: &str) -> bool {
        self.0.contains(&permission)
    }
}

#[test]
fn tabs_the_actor_may_not_open_are_absent() {
    let chrome = PageChrome::new()
        .tabs([
            PageTab::new("profile", "Profile", "/profile"),
            PageTab::new("password", "Password", "/profile/password"),
            PageTab::new("keys", "API keys", "/profile/keys").can("keys.manage"),
        ])
        .authorize(&Holds(&[]));
    let json = serde_json::to_value(&chrome).unwrap();
    let ids: Vec<&str> = json["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tab| tab["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["profile", "password"]);
    assert!(!json.to_string().contains("keys"));
}

#[test]
fn a_single_visible_tab_sends_no_bar_and_unresolved_permissions_fail() {
    let one = PageChrome::new().tabs([
        PageTab::new("profile", "Profile", "/profile"),
        PageTab::new("keys", "API keys", "/profile/keys").visible_if(false),
    ]);
    assert!(serde_json::to_value(&one).unwrap().get("tabs").is_none());
    let unresolved = PageChrome::new().tabs([
        PageTab::new("profile", "Profile", "/profile"),
        PageTab::new("keys", "API keys", "/profile/keys").can("keys.manage"),
    ]);
    assert!(serde_json::to_value(&unresolved).is_err());
}

#[test]
fn tabs_refuse_duplicates_two_active_and_external_links() {
    let duplicate =
        PageChrome::new().tabs([PageTab::new("a", "A", "/a"), PageTab::new("a", "B", "/b")]);
    assert!(serde_json::to_value(&duplicate).is_err());
    let active = PageChrome::new().tabs([
        PageTab::new("a", "A", "/a").active(true),
        PageTab::new("b", "B", "/b").active(true),
    ]);
    assert!(serde_json::to_value(&active).is_err());
    let external = PageChrome::new().tabs([
        PageTab::new("a", "A", "/a"),
        PageTab::new("b", "B", "https://evil.example/"),
    ]);
    assert!(serde_json::to_value(&external).is_err());
    let thirteen =
        PageChrome::new().tabs((0..13).map(|i| PageTab::new(format!("t{i}"), "T", "/t")));
    assert!(serde_json::to_value(&thirteen).is_err());
}

#[test]
fn the_user_menu_drops_gated_entries_and_refuses_external_links() {
    let menu = UserMenu::new()
        .item(UserMenuItem::new("profile", "Profile", "/profile"))
        .divider(MenuDivider::new("d1"))
        .item(UserMenuItem::new("billing", "Billing", "/billing").can("billing.view"))
        .authorize(&Holds(&[]));
    let json = serde_json::to_value(&menu).unwrap();
    assert_eq!(json.as_array().unwrap().len(), 2);
    assert!(!json.to_string().contains("billing"));
    let external = UserMenu::new().item(UserMenuItem::new("x", "X", "//evil.example/"));
    assert!(serde_json::to_value(&external).is_err());
    let many = (0..21).fold(UserMenu::new(), |menu, i| {
        menu.item(UserMenuItem::new(format!("i{i}"), "I", "/i"))
    });
    assert!(serde_json::to_value(&many).is_err());
    let props = SharedProps::guest("en")
        .user_menu(UserMenu::new().item(UserMenuItem::new("profile", "Profile", "/profile")));
    assert_eq!(
        serde_json::to_value(&props).unwrap()["userMenu"][0]["type"],
        "item"
    );
}

#[test]
fn the_brand_version_is_only_on_app_layouts() {
    let app = Layout::app()
        .brand("PriceCore", "/")
        .brand_version("0.2.0+81a1f5a");
    assert_eq!(
        serde_json::to_value(&app).unwrap()["brand"]["version"],
        "0.2.0+81a1f5a"
    );
    // Switching kinds drops it; a guest layout built with it fails.
    let auth = serde_json::to_value(app.clone().for_auth()).unwrap();
    assert!(auth["brand"].get("version").is_none());
    let guest =
        serde_json::to_value(app.clone().with_kind(xitekit_core::LayoutKind::Guest)).unwrap();
    assert!(guest["brand"].get("version").is_none());
    let mut forced = Layout::guest().brand("PriceCore", "/");
    forced.brand.as_mut().unwrap().version = Some("1.0".into());
    assert!(serde_json::to_value(&forced).is_err());
    let markup = Layout::app()
        .brand("PriceCore", "/")
        .brand_version("<b>1</b>");
    assert!(serde_json::to_value(&markup).is_err());
    assert!(
        serde_json::from_value::<Layout>(json!({
            "kind": "auth", "brand": {"title": "P", "version": "1.0"}
        }))
        .is_err()
    );
}

#[test]
fn confirm_false_is_the_only_opt_out() {
    let star = Command::new("star", CommandScope::Row, CommandKind::Action).no_confirm();
    assert_eq!(serde_json::to_value(&star).unwrap()["confirm"], false);
    let read: Result<Command, _> = serde_json::from_value(json!({
        "key": "star", "label": "Star", "scope": "row", "kind": "action", "confirm": true
    }));
    assert!(read.is_err());
}

#[test]
fn time_zones_are_checked_by_shape() {
    for zone in [
        "UTC",
        "Europe/Kyiv",
        "America/Argentina/Buenos_Aires",
        "Etc/GMT+3",
    ] {
        assert!(xitekit_core::is_time_zone_name(zone), "{zone}");
    }
    for zone in [
        "+02:00",
        "Europe",
        "Europe/Kyiv/A/B",
        "Europe/<b>",
        "utc",
        "",
    ] {
        assert!(!xitekit_core::is_time_zone_name(zone), "{zone}");
    }
    let bad = DatetimeSettings::new().time_zone("Europe/Kyiv;drop");
    assert!(serde_json::to_value(&bad).is_err());
}

#[test]
fn palette_requests_outside_the_contract_read_as_none() {
    let read = |query: &str| PaletteRequest::parse(query, 2);
    assert_eq!(read("q=alpha").unwrap().q, "alpha");
    assert!(
        read("q=alpha&module=orders&cursor=c2lk")
            .unwrap()
            .is_next_page()
    );
    for refused in [
        "",
        "q=",
        "q=%20%20",
        "q=a",
        "q=alpha&module=orders",
        "q=alpha&cursor=c2lk",
        "q=alpha&module=Orders!&cursor=c2lk",
        "q=alpha&module=orders&cursor=a%2Fb",
        "q=al%00pha",
    ] {
        assert!(read(refused).is_none(), "{refused}");
    }
    let long = format!("q={}", "x".repeat(201));
    assert!(read(&long).is_none());
    assert_eq!(read("q=x&q=alpha"), None, "the first q counts");
    assert_eq!(PaletteRequest::parse("q=a", 1).unwrap().q, "a");
}

#[test]
fn palette_answers_drop_empty_modules_and_refuse_duplicates() {
    let answer = PaletteResponse::empty()
        .module(PaletteModule::new(
            "orders",
            "Orders",
            [PaletteResult::link("o1", "Order 1", "/orders/1").subtitle("Alpha")],
        ))
        .module(PaletteModule::new("pages", "Pages", []));
    let json = serde_json::to_value(&answer).unwrap();
    assert_eq!(json["modules"].as_array().unwrap().len(), 1);
    let duplicate = PaletteResponse::empty().module(PaletteModule::new(
        "orders",
        "Orders",
        [
            PaletteResult::link("o1", "A", "/a"),
            PaletteResult::link("o1", "B", "/b"),
        ],
    ));
    assert!(serde_json::to_value(&duplicate).is_err());
    let external = PaletteResponse::empty().module(PaletteModule::new(
        "orders",
        "Orders",
        [PaletteResult::link("o1", "A", "https://evil.example/")],
    ));
    assert!(serde_json::to_value(&external).is_err());
    let bad_cursor = PaletteResponse::empty().module(
        PaletteModule::new("orders", "Orders", [PaletteResult::link("o1", "A", "/a")])
            .cursor("a/b"),
    );
    assert!(serde_json::to_value(&bad_cursor).is_err());
    assert_eq!(
        serde_json::to_value(PaletteResponse::empty()).unwrap(),
        json!({"modules": []})
    );
}

fn generator_form() -> Form {
    let mut internal = Field::text("internal").generator("code");
    internal.sensitive = Some(true);
    [
        Field::text("title"),
        Field::text("slug").generator("slug").max_length(8),
        Field::text("code").generator("code").readonly_unless(false),
        Field::text("secret_code")
            .generator("code")
            .masked(xitekit_core::Mask::phone(2)),
        internal,
        Field::hidden("token").generator("code"),
        Field::text("gated").generator("code").visible_if(false),
        Field::password("password").generator("password"),
    ]
    .into_iter()
    .fold(Form::new("items", "/_xk/form/items"), Form::field)
}

#[test]
fn generators_run_only_for_fields_the_save_would_write() {
    let form = generator_form();
    let request = GenerateRequest::read(br#"{"values": {"title": "Alpha"}}"#).unwrap();
    assert_eq!(request.target(&form, "slug").unwrap().name, "slug");
    assert_eq!(request.target(&form, "password").unwrap().name, "password");
    for refused in [
        "title",
        "code",
        "secret_code",
        "internal",
        "token",
        "gated",
        "nope",
    ] {
        assert!(request.target(&form, refused).is_none(), "{refused}");
    }
    assert_eq!(
        GenerateRequest::read(br#"{"values": {}, "key": {"a": 1}}"#),
        Err(xitekit_core::ValidateRefusal::UnknownRecord)
    );
    assert_eq!(
        GenerateRequest::read(br#"{"values": {}, "field": "slug"}"#),
        Err(xitekit_core::ValidateRefusal::Malformed)
    );
}

#[test]
fn generator_values_never_carry_what_the_save_would_not_write() {
    let form = generator_form();
    let request = GenerateRequest::read(
        br#"{"values": {"title": "Alpha", "code": "forged", "secret_code": "guess", "extra": 1}}"#,
    )
    .unwrap();
    let stored: serde_json::Map<String, Value> =
        serde_json::from_value(json!({"code": "C-1", "secret_code": "S-1"})).unwrap();
    let values = request.values_for_generator(&form, &stored);
    assert_eq!(values["title"], "Alpha");
    assert_eq!(values["code"], "C-1");
    assert_eq!(values["secret_code"], "S-1");
    assert!(values.get("extra").is_none());
}

#[test]
fn generated_values_fit_the_field() {
    let form = generator_form();
    let slug = form
        .fields
        .iter()
        .find(|field| field.name == "slug")
        .unwrap();
    assert!(GenerateResponse::for_field(slug, "alpha").is_ok());
    assert!(GenerateResponse::for_field(slug, "alpha-widget").is_err());
}

#[test]
fn revealing_client_rules_are_never_sent() {
    let field = Field::text("email").rules(["required", "unique:users,email"]);
    assert!(serde_json::to_value(&field).is_err());
    let mut form = Form::new("items", "/_xk/form/items").field(Field::text("sku"));
    form.rules_client = Some([("sku".to_owned(), vec!["regex:/^A/".to_owned()])].into());
    assert!(serde_json::to_value(&form).is_err());
    form.rules_client = Some([("sku".to_owned(), vec!["between:2,120".to_owned()])].into());
    assert!(serde_json::to_value(&form).is_ok());
}

#[test]
fn realtime_names() {
    assert_eq!(
        RunId::new("run_01HX").unwrap().channel(),
        "private-xk.run.run_01HX"
    );
    assert_eq!(xitekit_core::RUN_PROGRESS_EVENT, "xk.run.progress");
    assert_eq!(
        xitekit_core::NOTIFICATIONS_CHANGED_EVENT,
        "xk.notifications.changed"
    );
}

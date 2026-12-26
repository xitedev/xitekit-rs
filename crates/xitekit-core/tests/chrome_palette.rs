//! Spec 0.6.0-alpha.10 and alpha.11 builders: page tabs (D85), user menu (D86), `confirm:
//! false` (D87), time zone settings (D88), brand version (D89), palette search (D79),
//! generators (D81), realtime names (D82) and client rules (D84).

mod support;

use serde_json::{Value, json};
use xitekit_core::{
    Command, CommandKind, CommandScope, DatetimeSettings, Field, Form, GenerateRequest,
    GenerateResponse, Layout, Menu, MenuDivider, NotificationSettings, PageChrome, PageTab,
    PaletteModule, PaletteRequest, PaletteResponse, PaletteResult, PaletteSettings, RunId,
    SharedProps, SharedUser, UserMenu, UserMenuItem,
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
}

fn profile_menu() -> UserMenu {
    UserMenu::new().item(UserMenuItem::new("profile", "Profile", "/profile"))
}

#[test]
fn signed_in_only_props_reach_only_a_signed_in_app_page() {
    let user = || SharedUser::new(7, "Ada");
    let app = SharedProps::app("en", user(), Menu::new())
        .layout(Layout::app().brand("Acme", "/").brand_version("1.2.3"))
        .user_menu(profile_menu())
        .palette(PaletteSettings::search());
    let json = serde_json::to_value(&app).unwrap();
    assert_eq!(json["userMenu"][0]["type"], "item");
    assert_eq!(json["palette"]["search"], true);
    assert_eq!(json["layout"]["brand"]["version"], "1.2.3");

    // A guest, even on an app layout, and a signed-in actor on another layout get none of them.
    let guest = SharedProps::guest("en")
        .layout(Layout::app().brand("Acme", "/").brand_version("1.2.3"))
        .user_menu(profile_menu())
        .palette(PaletteSettings::search());
    let auth_page = SharedProps::app("en", user(), Menu::new())
        .layout(Layout::guest().brand("Acme", "/"))
        .user_menu(profile_menu())
        .palette(PaletteSettings::search());
    for props in [guest, auth_page] {
        let json = serde_json::to_value(&props).unwrap();
        assert!(json.get("userMenu").is_none(), "{json}");
        assert!(json.get("palette").is_none(), "{json}");
        assert!(!json.to_string().contains("1.2.3"), "{json}");
    }
}

#[test]
fn notification_settings_reach_only_a_signed_in_user() {
    let mut settings = NotificationSettings::default();
    settings.channel = Some("private-xk.notifications.user-7".into());
    settings.poll_ms = Some(45_000);
    let mut signed_in = SharedProps::app("en", SharedUser::new(7, "Ada"), Menu::new());
    signed_in.notifications = Some(settings.clone());
    let json = serde_json::to_value(&signed_in).unwrap();
    assert_eq!(
        json["notifications"]["channel"],
        "private-xk.notifications.user-7"
    );

    let mut guest = SharedProps::guest("en").layout(Layout::app());
    guest.notifications = Some(settings.clone());
    let mut no_user = SharedProps::guest("en");
    no_user.user = None;
    no_user.notifications = Some(settings);
    for props in [guest, no_user] {
        let json = serde_json::to_value(&props).unwrap();
        assert!(json.get("notifications").is_none(), "{json}");
        assert!(!json.to_string().contains("user-7"), "{json}");
        assert!(!json.to_string().contains("45000"), "{json}");
    }
}

#[test]
fn notification_channels_are_private_names() {
    let mut settings = NotificationSettings::default();
    settings.channel = Some("private-xk.notifications.7".into());
    assert!(serde_json::to_value(&settings).is_ok());
    for bad in [
        "presence-Bad Channel",
        "xk.notifications.7",
        "private-",
        "private-A",
        // D137 amended: never a run channel nor an encrypted one.
        "private-xk.run.abc",
        "private-encrypted-xk.notifications.7",
        "private-encrypted-xk.run.abc",
        "private-encrypted-",
        "private-xk.run.",
    ] {
        settings.channel = Some(bad.into());
        assert!(serde_json::to_value(&settings).is_err(), "{bad}");
        assert!(
            serde_json::from_value::<NotificationSettings>(json!({ "channel": bad })).is_err(),
            "{bad}"
        );
        assert!(
            !support::errors(
                "notifications",
                Some("settings"),
                &json!({ "channel": bad })
            )
            .is_empty(),
            "{bad}"
        );
    }
    // Only the exact prefixes are reserved, as the schema's lookahead reads them.
    for good in ["private-xk.runs.7", "private-encrypted", "private-xk.run"] {
        settings.channel = Some(good.into());
        assert!(serde_json::to_value(&settings).is_ok(), "{good}");
        let wire = json!({ "channel": good });
        assert!(serde_json::from_value::<NotificationSettings>(wire.clone()).is_ok());
        assert!(
            support::errors("notifications", Some("settings"), &wire).is_empty(),
            "{good}"
        );
    }
    assert!(
        serde_json::from_value::<NotificationSettings>(json!({"channel": "public-x"})).is_err()
    );
}

#[test]
fn the_brand_version_is_only_on_app_layouts() {
    let app = Layout::app()
        .brand("Acme", "/")
        .brand_version("0.2.0+81a1f5a");
    assert_eq!(
        serde_json::to_value(&app).unwrap()["brand"]["version"],
        "0.2.0+81a1f5a"
    );
    // Switching kinds drops it; a guest layout built with it fails.
    let auth = serde_json::to_value(app.clone().for_auth()).unwrap();
    assert!(auth["brand"].get("version").is_none());
    let guest = serde_json::to_value(app.with_kind(xitekit_core::LayoutKind::Guest)).unwrap();
    assert!(guest["brand"].get("version").is_none());
    let mut forced = Layout::guest().brand("Acme", "/");
    forced.brand.as_mut().unwrap().version = Some("1.0".into());
    assert!(serde_json::to_value(&forced).is_err());
    let markup = Layout::app().brand("Acme", "/").brand_version("<b>1</b>");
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
    let star = Command::new("star", CommandScope::Row, CommandKind::Action)
        .icon("i-lucide-circle")
        .no_confirm();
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
fn datetime_settings_carry_a_formatting_locale_and_numeric_dates_d252() {
    let settings = DatetimeSettings::new()
        .time_zone("Europe/Kyiv")
        .hour_cycle(xitekit_core::HourCycle::H23)
        .date_style(xitekit_core::DateStyle::Numeric)
        .locale("uk");
    assert_eq!(
        serde_json::to_value(&settings).unwrap(),
        json!({"timeZone": "Europe/Kyiv", "hourCycle": "h23", "dateStyle": "numeric", "locale": "uk"})
    );
    for tag in ["uk", "en-GB", "fil"] {
        assert!(xitekit_core::is_locale_tag(tag), "{tag}");
    }
    for tag in [
        "en_US", "EN", "en-gb", "e", "engl", "en-GBR", "uk-", "", "ük", "uk-ÜA", "en-GB-x",
        "en--GB", "-GB", "uk\n",
    ] {
        assert!(!xitekit_core::is_locale_tag(tag), "{tag}");
    }
    assert!(serde_json::to_value(DatetimeSettings::new().locale("en_US")).is_err());
    assert!(serde_json::from_value::<DatetimeSettings>(json!({"locale": "en_US"})).is_err());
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
    // Tab and newline are White_Space, trimmed before the control check.
    assert_eq!(read("q=%09alpha%0A").unwrap().q, "alpha");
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
    let mut gated = Field::text("gated").generator("code");
    gated.visible = Some(false);
    [
        Field::text("title"),
        Field::text("slug").generator("slug").max_length(8),
        Field::text("code").generator("code").readonly_unless(false),
        Field::text("secret_code")
            .generator("code")
            .masked(xitekit_core::Mask::phone(2)),
        internal,
        Field::hidden("token").generator("code"),
        gated,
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
    // A sensitive field the actor may edit is a target: only its value stays out of `values`.
    assert_eq!(request.target(&form, "internal").unwrap().name, "internal");
    for refused in ["title", "code", "secret_code", "token", "gated", "nope"] {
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
        br#"{"values": {"title": "Alpha", "code": "forged", "secret_code": "guess",
             "internal": "sent", "token": "t", "gated": "g", "password": "p", "extra": 1}}"#,
    )
    .unwrap();
    let stored: serde_json::Map<String, Value> = serde_json::from_value(json!({
        "code": "C-1", "secret_code": "S-1", "internal": "I-1", "token": "T-1", "gated": "G-1",
        "password": "P-1"
    }))
    .unwrap();
    let values = request.values_for_generator(&form, &stored);
    assert_eq!(values["title"], "Alpha");
    // Readonly but shown in clear: the stored value, never the sent one.
    assert_eq!(values["code"], "C-1");
    // Masked, sensitive, hidden, not visible and password values never reach a generator.
    for absent in [
        "secret_code",
        "internal",
        "token",
        "gated",
        "password",
        "extra",
    ] {
        assert!(values.get(absent).is_none(), "{absent}");
    }
    assert!(!format!("{request:?}").contains("forged"));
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
    let password = GenerateResponse::for_field(slug, "Pw-1").unwrap();
    assert!(!format!("{password:?}").contains("Pw-1"));
}

#[test]
fn generators_are_names_on_text_fields_and_never_on_guest_forms() {
    assert!(serde_json::to_value(Field::text("slug").generator("<script>")).is_err());
    assert!(serde_json::to_value(Field::textarea("body").generator("slug")).is_err());
    assert!(serde_json::to_value(Field::text("slug").generator("slug_2")).is_ok());
    let register = Form::preset(xitekit_core::FormPreset::Register, "register", "/register")
        .field(Field::text("username").generator("username"));
    let request = GenerateRequest::read(br#"{"values": {}}"#).unwrap();
    assert!(request.target(&register, "username").is_none());
}

#[test]
fn revealing_client_rules_are_never_sent() {
    let field = Field::text("email").rules(["required", "unique:users,email"]);
    assert!(serde_json::to_value(&field).is_err());
    for variant in ["IN:a,b", " in:a", "Regex:x", "EXISTS:users,id"] {
        assert!(
            serde_json::to_value(Field::text("x").rules([variant])).is_err(),
            "{variant}"
        );
    }
    // Rules outside the vocabulary are left out, whatever they say.
    let field = Field::text("role").rules([
        "required",
        "required_if:role,admin",
        "starts_with:secret",
        "same:password",
        "Required",
        "max:120",
    ]);
    assert_eq!(
        serde_json::to_value(&field).unwrap()["rules"],
        json!(["required", "max:120"])
    );
    let mut form = Form::new("items", "/_xk/form/items").field(Field::text("sku"));
    form.rules_client = Some([("sku".to_owned(), vec!["regex:/^A/".to_owned()])].into());
    assert!(serde_json::to_value(&form).is_err());
    form.rules_client = Some(
        [(
            "sku".to_owned(),
            vec!["between:2,120".to_owned(), "in_array:other".to_owned()],
        )]
        .into(),
    );
    assert_eq!(
        serde_json::to_value(&form).unwrap()["rulesClient"],
        json!({"sku": ["between:2,120"]})
    );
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

#[test]
fn fill_on_create_never_carries_a_secret_filter() {
    let secret = xitekit_core::Table::new("keys")
        .endpoint("/_xk/table/keys")
        .column(xitekit_core::Column::text("name"))
        .filter(xitekit_core::Filter::text("api_token").fill_on_create());
    assert!(serde_json::to_value(&secret).is_err());
}

/// D79 item 2, D106 item 6: the term is trimmed of Unicode White_Space (U+00A0, U+3000,
/// U+0085 ...), not of U+FEFF, which is no white space and stays (and is then no ASCII term).
#[test]
fn the_palette_term_is_trimmed_of_unicode_white_space() {
    for query in [
        "q=%C2%A0alpha%E3%80%80",
        "q=%C2%85alpha%09",
        "q=%E2%80%A8alpha%E2%80%AF",
    ] {
        assert_eq!(
            PaletteRequest::parse(query, 2).map(|request| request.q),
            Some("alpha".to_owned()),
            "{query}"
        );
    }
    assert_ne!(
        PaletteRequest::parse("q=%EF%BB%BFalpha", 2).map(|request| request.q),
        Some("alpha".to_owned())
    );
}

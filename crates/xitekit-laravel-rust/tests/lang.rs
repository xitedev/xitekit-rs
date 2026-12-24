//! XIT-580: the texts xitekit shows, translated through laravel-rust's `lang` by
//! [`XitekitServiceProvider`].

use std::collections::BTreeSet;
use std::path::Path;

use laravel::Application;
use laravel::lang;
use laravel::testing::MakesHttpRequests;
use serde_json::{Map, Value};
use xitekit_laravel_rust::XitekitServiceProvider;

fn app() -> Application {
    // An application directory of its own, whose `lang/uk.json` changes one line.
    Application::configure()
        .for_testing(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/lang_app"))
        .with_providers(|providers| {
            providers.add(XitekitServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/uk/missing", async || -> laravel::Result<()> {
                    lang::set_locale("uk");
                    Err(xitekit_laravel_rust::not_found())
                });
                route.get("/en/missing", async || -> laravel::Result<()> {
                    Err(xitekit_laravel_rust::not_found())
                });
            });
        })
        .create()
}

#[laravel::test(app = app)]
fn english_stays_as_written() {
    assert_eq!(xitekit_core::not_found().message, "Not Found");
    assert_eq!(
        xitekit_laravel_rust::throttle_message(1),
        "Too many attempts. Please try again in 1 second."
    );
    assert_eq!(
        xitekit_laravel_rust::throttle_message(30),
        "Too many attempts. Please try again in 30 seconds."
    );
}

#[laravel::test(app = app)]
fn ukrainian_texts_with_placeholders_and_plurals() {
    lang::set_locale("uk");
    assert_eq!(
        xitekit_core::forbidden().message,
        "Немає доступу до цієї дії."
    );
    assert_eq!(
        xitekit_core::lang::text("The :label field is required.", &[("label", &"Назва")]),
        "Поле «Назва» обов'язкове."
    );
    let rows = |count: u32| {
        xitekit_core::lang::choice(
            count,
            "The :label field has at most :count row.",
            "The :label field has at most :count rows.",
            &[("label", &"Позиції")],
        )
    };
    assert_eq!(rows(1), "У полі «Позиції» може бути до 1 рядка.");
    assert_eq!(rows(5), "У полі «Позиції» може бути до 5 рядків.");
    assert_eq!(
        xitekit_laravel_rust::throttle_message(3),
        "Забагато спроб. Спробуйте знову через 3 с."
    );
}

#[laravel::test(app = app)]
fn the_applications_line_wins() {
    lang::set_locale("uk");
    assert_eq!(
        xitekit_core::lang::text("Server Error", &[]),
        "Щось пішло не так"
    );
}

#[laravel::test(app = app)]
fn an_untranslated_text_stays_english() {
    lang::set_locale("uk");
    assert_eq!(
        xitekit_core::lang::text("No line for :x.", &[("x", &1)]),
        "No line for 1."
    );
}

#[laravel::test]
async fn a_refusal_body_reads_in_the_requests_language() {
    let app = app();
    let uk = app
        .get("/uk/missing")
        .header("Accept", "application/json")
        .await;
    uk.assert_status(404);
    assert_eq!(uk.json()["message"], "Не знайдено");
    let en = app
        .get("/en/missing")
        .header("Accept", "application/json")
        .await;
    assert_eq!(en.json()["message"], "Not Found");
}

#[test]
fn outside_the_application_the_text_is_english() {
    // The provider has installed the translator; a thread outside the application still reads
    // English instead of panicking in `lang::get!`.
    drop(app());
    let texts = std::thread::spawn(|| {
        (
            xitekit_core::lang::text("Not Found", &[]),
            xitekit_laravel_rust::throttle_message(2),
        )
    })
    .join()
    .unwrap();
    assert_eq!(texts.0, "Not Found");
    assert_eq!(texts.1, "Too many attempts. Please try again in 2 seconds.");
}

#[laravel::test(app = app)]
fn provider_texts_with_braced_names_read_in_ukrainian() {
    use xitekit_laravel_rust::social::{LINK_TAKEN, PROVIDER_FAILED};

    lang::set_locale("uk");
    let named = |template: &str| {
        xitekit_core::lang::text(
            &template.replace("{provider}", ":provider"),
            &[("provider", &"Google")],
        )
    };
    assert_eq!(
        named(PROVIDER_FAILED),
        "Не вдалося увійти через Google. Увійдіть за допомогою пароля, а потім під'єднайте Google у профілі."
    );
    assert_eq!(
        named(LINK_TAKEN),
        "Цей акаунт Google уже під'єднано до іншого користувача."
    );
}

fn sources() -> String {
    let mut text = String::new();
    for dir in ["src", "../xitekit-core/src"] {
        collect(&Path::new(env!("CARGO_MANIFEST_DIR")).join(dir), &mut text);
    }
    text
}

fn collect(dir: &Path, text: &mut String) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, text);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            text.push_str(&std::fs::read_to_string(path).unwrap());
        }
    }
}

fn catalog() -> Map<String, Value> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/lang/uk.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// `"text"` as a Rust literal, or with `:name` written `{name}` (the constants of D215 texts).
fn in_sources(sources: &str, key: &str) -> bool {
    let braced = key
        .split(':')
        .enumerate()
        .map(|(index, part)| {
            if index == 0 {
                return part.to_owned();
            }
            let end = part
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .unwrap_or(part.len());
            if end == 0 {
                format!(":{part}")
            } else {
                format!("{{{}}}{}", &part[..end], &part[end..])
            }
        })
        .collect::<String>();
    sources.contains(&format!("\"{key}\"")) || sources.contains(&format!("\"{braced}\""))
}

#[test]
fn every_line_is_a_text_xitekit_shows() {
    let sources = sources();
    let catalog = catalog();
    let unused: Vec<&String> = catalog
        .keys()
        .filter(|key| !in_sources(&sources, key))
        .collect();
    assert!(unused.is_empty(), "lines no code shows: {unused:#?}");
}

#[test]
fn every_translated_literal_has_a_line() {
    let catalog = catalog();
    let sources = sources();
    let mut missing = BTreeSet::new();
    for call in [
        "lang::text(",
        "crate::tr(\"",
        "crate::tr(&\"",
        "lang::choice(",
        "unprocessable(",
    ] {
        for (start, _) in sources.match_indices(call) {
            let rest = &sources[start + call.len()..];
            let literals: Vec<&str> = rest
                .split(')')
                .next()
                .unwrap_or_default()
                .split('"')
                .skip(1)
                .step_by(2)
                .collect();
            // `text(template, ..)` and `tr(text)`: the first literal; `choice(count, singular,
            // plural, ..)` and `unprocessable(field, message)`: the second.
            let key = if call == "lang::choice(" || call == "unprocessable(" {
                literals.get(1)
            } else {
                literals.first()
            };
            if let Some(key) = key
                && !key.is_empty()
                && !key.starts_with('{')
                && !key.starts_with("No line")
                && !catalog.contains_key(*key)
            {
                missing.insert((*key).to_owned());
            }
        }
    }
    // Doc examples and tests of `xitekit_core::lang` itself.
    for example in [
        "At most :max items.",
        "The :label field has at most :max rows.",
        "Ratio :x: 1",
        "Send confirm: true",
        ":a",
        ":count items",
        ":count rows",
        "At most :count :noun.",
    ] {
        missing.remove(example);
    }
    // Constants handed to the translator: every `*_MESSAGE` and those passed to `tr`.
    let mut names: BTreeSet<String> = BTreeSet::new();
    for (start, _) in sources.match_indices("crate::tr(") {
        let rest = sources[start + "crate::tr(".len()..].trim_start_matches('&');
        let name: String = rest
            .chars()
            .take_while(|c| c.is_ascii_uppercase() || *c == '_')
            .collect();
        if !name.is_empty() {
            names.insert(name);
        }
    }
    for (start, _) in sources.match_indices("pub const ") {
        let name: String = sources[start + "pub const ".len()..]
            .chars()
            .take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_')
            .collect();
        if name.ends_with("_MESSAGE") {
            names.insert(name);
        }
    }
    for name in names {
        let value = const_value(&sources, &name).unwrap_or_else(|| panic!("no &str const {name}"));
        let key = value
            .replace("{max}", ":max")
            .replace("{provider}", ":provider");
        if !catalog.contains_key(&key) {
            missing.insert(format!("{name} = {value}"));
        }
    }
    assert!(missing.is_empty(), "texts without a line: {missing:#?}");
}

/// The text of `const NAME: &str = "…";`, the literal possibly on the next line.
fn const_value(sources: &str, name: &str) -> Option<String> {
    let start = sources.find(&format!("const {name}: &str ="))?;
    let rest = &sources[start..];
    let open = rest.find('"')? + 1;
    let close = open + rest[open..].find('"')?;
    Some(rest[open..close].to_owned())
}

#[test]
fn plural_lines_give_every_ukrainian_form() {
    for (key, value) in catalog() {
        if let Value::Object(forms) = value {
            for form in ["one", "few", "many", "other"] {
                assert!(forms.contains_key(form), "{key}: no {form}");
            }
        }
    }
}

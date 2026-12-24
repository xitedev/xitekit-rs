//! The texts xitekit itself shows (validation messages, refusals, error texts), in the
//! language of the request (XIT-580).
//!
//! Each text is written in English with `:name` placeholders, the key of laravel-rust's JSON
//! translations (`lang/<locale>.json`). This crate knows no framework: an adapter installs a
//! [`Translator`] once per process with [`set_translator`]; until then, and whenever the translator
//! has no line, the English text is used as written.
//!
//! ```
//! use xitekit_core::lang;
//!
//! assert_eq!(lang::text("At most :max items.", &[("max", &3)]), "At most 3 items.");
//! assert_eq!(lang::choice(1, ":count row", ":count rows", &[]), "1 row");
//! ```

use std::fmt::Display;
use std::sync::OnceLock;

/// What a [`Translator`] is asked to translate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Template<'a> {
    /// A text whose English is the key.
    Text(&'a str),
    /// A text whose wording depends on `count`; `plural` is the key.
    Plural {
        /// The number, as shown.
        count: &'a str,
        /// The English singular.
        singular: &'a str,
        /// The English plural, the key of the translation.
        plural: &'a str,
    },
}

/// Translates a [`Template`] into the current language, keeping its `:name` placeholders (a
/// plural may already hold its count). `None` when there is no translation, or outside the
/// application, so the English text is used.
pub type Translator = fn(Template<'_>) -> Option<String>;

static TRANSLATOR: OnceLock<Translator> = OnceLock::new();

/// Installs the translator of this process. The first call wins; later calls change nothing and
/// return `false`.
pub fn set_translator(translator: Translator) -> bool {
    TRANSLATOR.set(translator).is_ok()
}

fn translate(template: Template<'_>) -> Option<String> {
    TRANSLATOR.get().and_then(|translator| translator(template))
}

/// `template` in the current language, with its `:name` placeholders filled from `values`.
#[must_use]
pub fn text(template: &str, values: &[(&str, &dyn Display)]) -> String {
    let translated = translate(Template::Text(template));
    fill(translated.as_deref().unwrap_or(template), values, None)
}

/// The form of `singular` or `plural` that `count` needs in the current language, with `:count`
/// and the other placeholders filled. Untranslated, English picks `singular` for exactly 1.
#[must_use]
pub fn choice(
    count: impl Display,
    singular: &str,
    plural: &str,
    values: &[(&str, &dyn Display)],
) -> String {
    let count = count.to_string();
    let translated = translate(Template::Plural {
        count: &count,
        singular,
        plural,
    });
    let english = if count == "1" { singular } else { plural };
    fill(
        translated.as_deref().unwrap_or(english),
        values,
        Some(&count),
    )
}

/// Fills `:name` placeholders (letters, digits and `_` after the colon); `:Name` capitalizes the
/// value's first letter and `:NAME` all of it; a placeholder without a value stays as written, as
/// in laravel-rust.
fn fill(template: &str, values: &[(&str, &dyn Display)], count: Option<&str>) -> String {
    let mut output = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find(':') {
        output.push_str(&rest[..start]);
        rest = &rest[start + 1..];
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(rest.len());
        let (placeholder, after) = rest.split_at(end);
        if let Some(value) = value_of(placeholder, values, count) {
            output.push_str(&value);
        } else {
            output.push(':');
            output.push_str(placeholder);
        }
        rest = after;
    }
    output.push_str(rest);
    output
}

fn value_of(
    placeholder: &str,
    values: &[(&str, &dyn Display)],
    count: Option<&str>,
) -> Option<String> {
    let named = |name: &str| {
        values
            .iter()
            .find(|(value_name, _)| *value_name == name)
            .map(|(_, value)| value.to_string())
            .or_else(|| {
                if name == "count" {
                    count.map(str::to_owned)
                } else {
                    None
                }
            })
    };
    if let Some(value) = named(placeholder) {
        return Some(value);
    }
    if placeholder.chars().count() > 1 && placeholder == placeholder.to_uppercase() {
        return named(&placeholder.to_lowercase()).map(|value| value.to_uppercase());
    }
    let mut chars = placeholder.chars();
    let first = chars.next()?;
    let rest = chars.as_str();
    if first.is_uppercase() && rest == rest.to_lowercase() {
        let name = format!("{}{rest}", first.to_lowercase());
        return named(&name).map(|value| {
            let mut chars = value.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_placeholders_and_keeps_unknown_ones() {
        assert_eq!(
            text(
                "The :label field has at most :max rows.",
                &[("label", &"items"), ("max", &5)]
            ),
            "The items field has at most 5 rows."
        );
        assert_eq!(text("Ratio :x: 1", &[]), "Ratio :x: 1");
        assert_eq!(text("Send confirm: true", &[]), "Send confirm: true");
    }

    #[test]
    fn capitalized_placeholders() {
        assert_eq!(
            text(":Name and :NAME", &[("name", &"telegram")]),
            "Telegram and TELEGRAM"
        );
        assert_eq!(text(":X", &[("x", &"a")]), "A");
    }

    #[test]
    fn a_value_is_never_read_as_a_placeholder() {
        assert_eq!(text(":a", &[("a", &":b"), ("b", &"no")]), ":b");
    }

    #[test]
    fn english_plurals_without_a_translator() {
        assert_eq!(choice(1, ":count item", ":count items", &[]), "1 item");
        assert_eq!(choice(0, ":count item", ":count items", &[]), "0 items");
        assert_eq!(
            choice(
                2,
                "At most :count :noun.",
                "At most :count :noun.",
                &[("noun", &"x")]
            ),
            "At most 2 x."
        );
    }
}

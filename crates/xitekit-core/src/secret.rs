//! Secure defaults for values that must never reach the client (XIT-154).
//!
//! Page props stay in the browser: Inertia keeps them in the history state, and a client
//! cabinet serves untrusted users. So the builders refuse to send what looks like a secret:
//!
//! - [`Secret`] holds a value that never serializes: putting it into a page, a cell or a form
//!   value fails the render, and its `Debug` / `Display` show `[redacted]`.
//! - A name that looks like a secret ([`looks_secret`]: `password`, `api_key`, `accessToken`,
//!   `client_secret`, `otp`, ...) is refused, when the page is serialized, as an unmasked
//!   column, a detail item with an unmasked value, a filter, a search key, or a form value that
//!   is not the mask string. Mask the value, leave it out, or mark the entry with
//!   `.not_secret()` (the name only looks like a secret, such as `token_count`).
//! - A password input, a masked or sensitive field, or a field whose name looks like a secret
//!   is never the target of another field's `dependsOn`: the client would send its value to
//!   `/resolve` and in options URLs.
//!
//! These checks run when a page is serialized, not when one is read, so payloads from other
//! servers and the spec fixtures still parse.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Words that make a name a secret on their own.
const SECRET_WORDS: &[&str] = &[
    "password",
    "passwords",
    "passwd",
    "pwd",
    "pass",
    "passcode",
    "passphrase",
    "pin",
    "secret",
    "secrets",
    "token",
    "tokens",
    "apikey",
    "apikeys",
    "otp",
    "totp",
    "hotp",
    "jwt",
    "bearer",
    "authorization",
    "credential",
    "credentials",
    "privatekey",
    "salt",
    "ssn",
    "mnemonic",
    "csrf",
    "xsrf",
    "cvv",
    "cvc",
];

/// Stems that make any word containing them a secret (`accesstoken`, `dbpassword`,
/// `SECRETKEY`), except the words in [`STEM_EXCEPTIONS`].
const SECRET_STEMS: &[&str] = &[
    "password",
    "passwd",
    "passphrase",
    "secret",
    "token",
    "apikey",
    "privatekey",
    "credential",
];

/// Ordinary words that contain a stem.
const STEM_EXCEPTIONS: &[&str] = &["secretary", "secretaries", "secretariat", "secretion"];

/// Word prefixes that contain a stem without being a secret (`tokenizer`, `tokenized`).
const STEM_EXCEPTION_PREFIXES: &[&str] = &["tokeniz", "tokenis"];

/// Two words in a row that make a name a secret (`api_key`, `privateKey`, `recovery-codes`).
const SECRET_PAIRS: &[(&str, &str)] = &[
    ("api", "key"),
    ("api", "keys"),
    ("private", "key"),
    ("private", "pem"),
    ("access", "key"),
    ("signing", "key"),
    ("encryption", "key"),
    ("session", "id"),
    ("session", "key"),
    ("auth", "code"),
    ("verification", "code"),
    ("mfa", "code"),
    ("factor", "code"),
    ("recovery", "code"),
    ("recovery", "codes"),
    ("backup", "code"),
    ("backup", "codes"),
    ("security", "answer"),
    ("card", "number"),
    ("seed", "phrase"),
];

/// Words before a final `key` / `keys` that make it an ordinary key (`sort_key`, `public_key`,
/// `idempotency_key`); any other `*_key` (`stripe_key`, `license_key`) is a secret.
const ORDINARY_KEYS: &[&str] = &[
    "public",
    "primary",
    "foreign",
    "sort",
    "idempotency",
    "partition",
    "cache",
    "group",
    "lookup",
    "unique",
    "natural",
    "composite",
    "row",
    "record",
    "item",
    "model",
    "parent",
    "map",
    "translation",
    "i18n",
    "route",
    "hot",
    "short",
    "shortcut",
    "keyboard",
];

/// Whether `name` looks like the name of a secret.
///
/// The name is split into words at every character that is not a letter or a digit, between
/// letters and digits, and at camelCase humps (`APIToken` is `api`, `token`), then lowercased.
/// It is a secret when a word is a secret word (`password`, `pin`, `jwt`, `otp`, ...), contains
/// a secret stem (`accesstoken`, `SECRETKEY`; not `tokenizer`, `secretary`), two words in a row
/// form a secret pair (`api_key`, `recovery_codes`, `card_number`), or the last word is `key` /
/// `keys` after a word that does not make it an ordinary key (`stripe_key`, not `sort_key`).
/// The check is a safety net, not a classifier: a false positive is cleared with
/// `.not_secret()` on the entry.
#[must_use]
pub fn looks_secret(name: &str) -> bool {
    let words = words(name);
    let secret_word = |word: &str| {
        SECRET_WORDS.contains(&word)
            || (SECRET_STEMS.iter().any(|stem| word.contains(stem))
                && !STEM_EXCEPTIONS.contains(&word)
                && !STEM_EXCEPTION_PREFIXES
                    .iter()
                    .any(|prefix| word.starts_with(prefix)))
    };
    let pair = |first: &str, second: &str| {
        SECRET_PAIRS
            .iter()
            .any(|(a, b)| first == *a && second == *b)
    };
    let final_key = match words.as_slice() {
        [.., before, last] if last == "key" || last == "keys" => {
            !ORDINARY_KEYS.contains(&before.as_str())
        }
        _ => false,
    };
    final_key
        || words.iter().any(|word| secret_word(word))
        || words.windows(2).any(|w| pair(&w[0], &w[1]))
}

fn words(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut words = Vec::new();
    let mut word = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            continue;
        }
        let previous = i
            .checked_sub(1)
            .map(|i| chars[i])
            .filter(|p| p.is_alphanumeric());
        let next = chars.get(i + 1).copied();
        let split = previous.is_some_and(|p| {
            // `fooBar`, `foo2`, `2foo`, and `APIToken` before the `T`.
            (c.is_uppercase() && p.is_lowercase())
                || (c.is_numeric() != p.is_numeric())
                || (c.is_uppercase() && p.is_uppercase() && next.is_some_and(char::is_lowercase))
        });
        if split && !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
        word.extend(c.to_lowercase());
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// A value that must never leave the server: an API key, a token, a password hash.
///
/// Serializing it always fails, so a `Secret` that ends up in a page, a table cell, a form
/// value or a JSON answer fails the render instead of reaching the client. `Debug` and
/// `Display` print `[redacted]`, so it stays out of logs and panic messages too. Reading one
/// (`Deserialize`) is transparent, so a request body can carry it in.
///
/// ```
/// use xitekit_core::Secret;
///
/// let key = Secret::new("sk_live_example".to_owned());
/// assert_eq!(format!("{key:?}"), "[redacted]");
/// assert!(serde_json::to_value(&key).is_err());
/// assert_eq!(key.expose(), "sk_live_example");
/// ```
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Secret<T>(T);

impl<T> Secret<T> {
    /// Wrap `value`.
    pub const fn new(value: T) -> Self {
        Self(value)
    }

    /// The value, for the server-side code that needs it (a gateway call, a hash check).
    pub const fn expose(&self) -> &T {
        &self.0
    }

    /// The value, unwrapped.
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T> From<T> for Secret<T> {
    fn from(value: T) -> Self {
        Self(value)
    }
}

impl<T> std::fmt::Debug for Secret<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[redacted]")
    }
}

impl<T> std::fmt::Display for Secret<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[redacted]")
    }
}

impl<T> Serialize for Secret<T> {
    fn serialize<S: Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom(
            "a `Secret` is never serialized: mask it or leave it out of the page",
        ))
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Secret<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Self)
    }
}

/// The path of the first non-empty value under a secret-looking object key inside `value`
/// (`settings.api_key`), for structured form values such as `key_value`.
pub(crate) fn nested_secret(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Object(map) => map.iter().find_map(|(key, inner)| {
            if looks_secret(key) && !is_empty(inner) {
                return Some(key.clone());
            }
            nested_secret(inner).map(|path| format!("{key}.{path}"))
        }),
        serde_json::Value::Array(items) => items
            .iter()
            .enumerate()
            .find_map(|(index, item)| nested_secret(item).map(|path| format!("{index}.{path}"))),
        _ => None,
    }
}

/// [`nested_secret`] for the value of a group or repeater `field`, walked by its children: a
/// child marked `.not_secret()` clears its own key and value (a container child its whole
/// value, as at the top level), another nested child is walked the same way, and a key that
/// names no child is read like [`nested_secret`].
pub(crate) fn nested_secret_of(field: &crate::Field, value: &serde_json::Value) -> Option<String> {
    let row = |object: &serde_json::Map<String, serde_json::Value>| {
        object.iter().find_map(|(key, inner)| {
            let child = field.children().iter().find(|child| child.name == *key);
            let path = match child {
                // As at the top level, `.not_secret()` on a container clears its whole value.
                Some(child) if child.not_secret => None,
                Some(child) if child.is_nested() => nested_secret_of(child, inner),
                _ if looks_secret(key) && !is_empty(inner) => Some(String::new()),
                _ => nested_secret(inner),
            };
            path.map(|path| {
                if path.is_empty() {
                    key.clone()
                } else {
                    format!("{key}.{path}")
                }
            })
        })
    };
    match (field.field_type, value) {
        (crate::FieldType::Group, serde_json::Value::Object(object)) => row(object),
        (crate::FieldType::Repeater, serde_json::Value::Array(rows)) => {
            rows.iter().enumerate().find_map(|(index, item)| {
                let path = match item {
                    serde_json::Value::Object(object) => row(object),
                    other => nested_secret(other),
                };
                path.map(|path| format!("{index}.{path}"))
            })
        }
        _ => nested_secret(value),
    }
}

/// `null`, `""`, `[]` or `{}`.
pub(crate) fn is_empty(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => true,
        serde_json::Value::String(text) => text.is_empty(),
        serde_json::Value::Array(items) => items.is_empty(),
        serde_json::Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

/// A sent field whose `dependsOn` names a password input (or its `_confirmation`), a one-time
/// input (`one_time`, D112 item 1), a masked or `sensitive` field, or a field whose name looks
/// like a secret: the client would send that
/// value to `/resolve` and in options URLs. `sends` tells which names are sent.
pub(crate) fn secret_dependency(
    fields: &[crate::Field],
    sends: impl Fn(&str) -> bool,
    one_time: impl Fn(&str) -> bool,
) -> Option<String> {
    let password = |name: &str| {
        fields.iter().any(|field| {
            field.field_type == crate::FieldType::Text
                && field.input_type == Some(crate::InputType::Password)
                && (field.name == name
                    || (field.confirmation == Some(true)
                        && name.strip_suffix("_confirmation") == Some(field.name.as_str())))
        })
    };
    for dependent in fields.iter().filter(|field| field.is_visible()) {
        for target in dependent
            .depends_on
            .iter()
            .flatten()
            .filter(|target| sends(target))
        {
            let refused = password(target)
                || one_time(target)
                || fields
                    .iter()
                    .find(|field| field.name == *target)
                    .map_or_else(
                        || looks_secret(target),
                        |target| {
                            target.masked == Some(true)
                                || target.sensitive == Some(true)
                                || target.is_secret_name()
                        },
                    );
            if refused {
                return Some(format!(
                    "field `{}` depends on `{}`, a password, one-time, masked, sensitive or \
                     secret field; its value would travel to `/resolve` and options URLs (D112)",
                    dependent.name.escape_debug(),
                    target.escape_debug()
                ));
            }
        }
    }
    None
}

/// The error for an entry whose name looks like a secret.
pub(crate) fn refused(what: &str, name: &str) -> String {
    format!(
        "{what} `{}` looks like a secret (XIT-154): mask it, leave it out, or mark it \
         `.not_secret()`",
        name.escape_debug()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_names() {
        for name in [
            "password",
            "password_hash",
            "current_password",
            "client_secret",
            "apiKey",
            "api_key",
            "X-Api-Key",
            "accessToken",
            "refresh_token",
            "filter[accessToken]",
            "user.password",
            "PRIVATE_KEY",
            "privateKey",
            "otp",
            "two_factor_secret",
            "recovery_codes",
            "sessionId",
            "webhook_secret",
            "token",
            "credentials",
            "APIToken",
            "HTTPPassword",
            "SECRETKEY",
            "accesstoken",
            "password2",
            "cvv2",
            "dbPassword",
            "pin_code",
            "jwt",
            "authorization",
            "verification_code",
            "two_factor_code",
            "card_number",
            "stripe_key",
            "license_key",
            "ssh_keys",
            "salt",
        ] {
            assert!(looks_secret(name), "{name}");
        }
        for name in [
            "name",
            "email",
            "tokenizer",
            "secretary",
            "keyboard",
            "key",
            "api",
            "monkey",
            "passenger",
            "status",
            "created_at",
            "session",
            "sort_key",
            "public_key",
            "idempotency_key",
            "key_id",
            "tokenized",
            "Tokenizer",
            "secretaries",
            "passenger",
            "compass",
            "spinner",
            "keys",
            "",
        ] {
            assert!(!looks_secret(name), "{name}");
        }
    }

    #[test]
    fn secret_never_serializes_and_redacts() {
        let secret = Secret::new(String::from("hunter2"));
        assert!(serde_json::to_string(&secret).is_err());
        assert!(serde_json::to_value(vec![secret.clone()]).is_err());
        assert_eq!(format!("{secret:?} {secret}"), "[redacted] [redacted]");
        assert_eq!(secret.expose(), "hunter2");
        let read: Secret<String> = serde_json::from_str("\"hunter2\"").unwrap();
        assert_eq!(read, secret);
    }
}

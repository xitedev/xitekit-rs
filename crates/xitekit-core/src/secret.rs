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
    "passwd",
    "pwd",
    "passphrase",
    "secret",
    "secrets",
    "token",
    "tokens",
    "apikey",
    "apikeys",
    "otp",
    "totp",
    "hotp",
    "credential",
    "credentials",
    "privatekey",
    "cvv",
    "cvc",
];

/// Two words in a row that make a name a secret (`api_key`, `privateKey`, `recovery-codes`).
const SECRET_PAIRS: &[(&str, &str)] = &[
    ("api", "key"),
    ("api", "keys"),
    ("private", "key"),
    ("access", "key"),
    ("signing", "key"),
    ("encryption", "key"),
    ("session", "id"),
    ("session", "key"),
    ("recovery", "code"),
    ("recovery", "codes"),
];

/// Whether `name` looks like the name of a secret.
///
/// The name is split into words at every character that is not a letter or a digit and at
/// camelCase humps, then lowercased: `client_secret`, `apiKey`, `X-Api-Key`,
/// `filter[accessToken]` and `user.password_hash` look like secrets; `tokenizer`, `secretary`
/// and `keyboard` do not. The check is a safety net, not a classifier: a false positive is
/// cleared with `.not_secret()` on the entry.
#[must_use]
pub fn looks_secret(name: &str) -> bool {
    let words = words(name);
    words
        .iter()
        .any(|word| SECRET_WORDS.contains(&word.as_str()))
        || words.windows(2).any(|pair| {
            SECRET_PAIRS
                .iter()
                .any(|(first, second)| pair[0] == *first && pair[1] == *second)
        })
}

fn words(name: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut previous: Option<char> = None;
    for c in name.chars() {
        if !c.is_alphanumeric() {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            previous = None;
            continue;
        }
        let hump = c.is_uppercase() && previous.is_some_and(|p| p.is_lowercase() || p.is_numeric());
        if hump && !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
        word.extend(c.to_lowercase());
        previous = Some(c);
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

//! Shared definitions from `common.schema.json`.

use std::collections::BTreeMap;
use std::fmt;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::number::{SafeInt, checked, int_or_string, safe_u64_opt};
use crate::serde_util::wire_enum;

/// The contract generation marker `$v`, always `1`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct SchemaVersion;

impl Serialize for SchemaVersion {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(1)
    }
}

impl<'de> Deserialize<'de> for SchemaVersion {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match u64::deserialize(deserializer)? {
            1 => Ok(Self),
            other => Err(D::Error::custom(format!(
                "unsupported `$v` {other}, expected 1"
            ))),
        }
    }
}

/// Primary key of a row or model: an integer or a string of 1 to 191 characters that is never
/// `.` or `..` and never contains `/` or `\` (the client appends keys to endpoints as one
/// `encodeURIComponent` segment, and a same-origin target never carries `%2F` or `%5C`).
///
/// Integers beyond ±(2^53 − 1) become string keys (see [`crate::number`]). A string key that
/// breaks the rule fails to serialize and to deserialize.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "KeyWire")]
pub enum Key {
    /// Integer key, a safe integer.
    Int(SafeInt),
    /// String key (1..=191 characters).
    Str(String),
}

impl Key {
    /// Why this key breaks `common.schema.json#/$defs/key`, if it does.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        match self {
            Self::Int(_) => None,
            Self::Str(key) if !(1..=191).contains(&key.chars().count()) => {
                Some(format!("key `{key}` must have 1 to 191 characters"))
            }
            Self::Str(key) if key == "." || key == ".." => {
                Some(format!("key `{key}` is a dot segment"))
            }
            Self::Str(key) if key.contains(['/', '\\']) => Some(format!(
                "key `{}` contains `/` or `\\`: a same-origin path cannot carry it",
                key.escape_debug()
            )),
            Self::Str(_) => None,
        }
    }

    /// A key as a URL carries it (a route parameter such as `/items/{id}`, a `key=` query
    /// value): a safe integer when the text is one in canonical decimal (`12`, not `012` or
    /// `-0`), else a string key; `None` for text that breaks the key rule (`..`, a `/`, a
    /// control character), which names no record.
    ///
    /// ```
    /// use xitekit_core::Key;
    ///
    /// assert_eq!(Key::from_url("12"), Some(Key::from(12)));
    /// assert_eq!(Key::from_url("012"), Some(Key::from("012".to_owned())));
    /// assert_eq!(Key::from_url(".."), None);
    /// ```
    #[must_use]
    pub fn from_url(value: &str) -> Option<Self> {
        if value.chars().any(char::is_control) {
            return None;
        }
        let digits = value.strip_prefix('-').unwrap_or(value);
        // `String(-0)` is `"0"`, so `-0` is no integer a client sends.
        let decimal = !digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
            && (digits == "0" || !digits.starts_with('0'))
            && value != "-0";
        let key = match value.parse::<i64>().ok().and_then(SafeInt::new) {
            Some(int) if decimal => Self::Int(int),
            _ => Self::Str(value.to_owned()),
        };
        key.problem().is_none().then_some(key)
    }
}

/// The wire form of [`Key`]; [`Key`] converts through it to check the string rule.
#[derive(Deserialize)]
#[serde(untagged)]
enum KeyWire {
    Int(SafeInt),
    Str(String),
}

impl TryFrom<KeyWire> for Key {
    type Error = String;

    fn try_from(wire: KeyWire) -> Result<Self, String> {
        let key = match wire {
            KeyWire::Int(int) => Self::Int(int),
            KeyWire::Str(text) => Self::Str(text),
        };
        key.problem().map_or(Ok(key), Err)
    }
}

impl Serialize for Key {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        match self {
            Self::Int(int) => int.serialize(serializer),
            Self::Str(text) => serializer.serialize_str(text),
        }
    }
}

macro_rules! key_from_int {
    ($($t:ty),*) => {$(
        impl From<$t> for Key {
            fn from(value: $t) -> Self {
                int_or_string(value).map_or_else(Self::Str, Self::Int)
            }
        }
    )*};
}
key_from_int!(i8, i16, i32, i64, u8, u16, u32, u64, isize, usize);

impl From<SafeInt> for Key {
    fn from(value: SafeInt) -> Self {
        Self::Int(value)
    }
}

impl From<&str> for Key {
    fn from(value: &str) -> Self {
        Self::Str(value.to_owned())
    }
}

impl From<String> for Key {
    fn from(value: String) -> Self {
        Self::Str(value)
    }
}

/// The trait impls the checked link types share: deref, display, conversions from strings,
/// comparison with `str`, and serde that runs `$check` both ways.
macro_rules! href_impls {
    ($type:ident, $check:ident) => {
        impl std::ops::Deref for $type {
            type Target = str;

            fn deref(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $type {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<&str> for $type {
            fn from(value: &str) -> Self {
                Self::new(value)
            }
        }

        impl From<String> for $type {
            fn from(value: String) -> Self {
                Self(value)
            }
        }

        impl From<&String> for $type {
            fn from(value: &String) -> Self {
                Self(value.clone())
            }
        }

        impl PartialEq<str> for $type {
            fn eq(&self, other: &str) -> bool {
                self.0 == other
            }
        }

        impl PartialEq<&str> for $type {
            fn eq(&self, other: &&str) -> bool {
                self.0 == *other
            }
        }

        impl Serialize for $type {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                $check(&self.0).map_err(serde::ser::Error::custom)?;
                serializer.serialize_str(&self.0)
            }
        }

        impl<'de> Deserialize<'de> for $type {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                Self::parse(String::deserialize(deserializer)?).map_err(D::Error::custom)
            }
        }
    };
}

/// A link that failed the shared href rule (`common.schema.json#/$defs/href`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidHref(pub String);

impl fmt::Display for InvalidHref {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` is not an allowed link: use an app-relative path, `?query`, `#fragment`, \
             http(s)://, mailto: or tel:, without whitespace or control characters",
            self.0.escape_debug()
        )
    }
}

impl std::error::Error for InvalidHref {}

/// Checks `href` against the rule every link in the contract shares
/// (`common.schema.json#/$defs/href`):
///
/// - it starts with `/` (but not `//` or `/\`), `?`, `#`, `http://`, `https://`, `mailto:` or
///   `tel:`, so `javascript:`, `data:`, other schemes and protocol-relative links fail;
/// - it has no control character (C0, DEL, C1) and no whitespace anywhere, including tab, CR,
///   LF, NBSP, U+2028 and U+FEFF (URL parsers strip tab and newline, so `/\t/host` would become
///   `//host`); spaces are sent as `%20`;
/// - it is 1 to 2048 characters long.
///
/// ```
/// use xitekit_core::check_href;
///
/// assert!(check_href("/admin/items?filter[status]=open").is_ok());
/// assert!(check_href("mailto:team@example.test").is_ok());
/// assert!(check_href("javascript:alert(1)").is_err());
/// assert!(check_href("//evil.example").is_err());
/// assert!(check_href("/\t/evil.example").is_err());
/// ```
///
/// # Errors
///
/// [`InvalidHref`] when the rule is broken.
pub fn check_href(href: &str) -> Result<(), InvalidHref> {
    let forbidden = |c: char| c.is_control() || c.is_whitespace() || c == '\u{feff}';
    let length = href.chars().count();
    let allowed_start = match href.strip_prefix('/') {
        Some(rest) => !rest.starts_with(['/', '\\']),
        None => ["?", "#", "http://", "https://", "mailto:", "tel:"]
            .iter()
            .any(|prefix| href.starts_with(prefix)),
    };
    if (1..=2048).contains(&length) && allowed_start && !href.chars().any(forbidden) {
        Ok(())
    } else {
        Err(InvalidHref(href.to_owned()))
    }
}

/// A link (`common.schema.json#/$defs/href`): every `href`, redirect, logo, avatar and media URL
/// in the contract.
///
/// Builders accept any string; the rule ([`check_href`]) is checked when the value is
/// serialized, which fails instead of sending `javascript:`, `data:`, `//host` or a link with
/// control characters, and when it is deserialized.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Href(String);

impl Href {
    /// A link; checked when serialized. Use [`Href::parse`] to check it now.
    pub fn new(href: impl Into<String>) -> Self {
        Self(href.into())
    }

    /// A checked link.
    ///
    /// # Errors
    ///
    /// [`InvalidHref`] when `href` breaks the shared href rule.
    pub fn parse(href: impl Into<String>) -> Result<Self, InvalidHref> {
        let href = href.into();
        check_href(&href)?;
        Ok(Self(href))
    }

    /// The link.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

href_impls!(Href, check_href);

/// A same-origin target that failed `common.schema.json#/$defs/localHref`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidLocalHref(pub String);

impl fmt::Display for InvalidLocalHref {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` is not a same-origin target: use an app-relative path (`/a/b?q#f`) without \
             a scheme, `//`, backslashes, whitespace, control characters, empty, `.` or `..` \
             segments, or `%2e` / `%2f` / `%5c` in the path",
            self.0.escape_debug()
        )
    }
}

impl std::error::Error for InvalidLocalHref {}

/// Checks a same-origin navigation target against `common.schema.json#/$defs/localHref`
/// (spec "Same-origin action URLs"): redirects, command `href`, client action `url`, row links
/// and the Inertia page `url`.
///
/// - It starts with a single `/`: no scheme (`https:`, `javascript:`, `mailto:`), no `//host`,
///   `/\host` or `\\host`, no relative path, query-only or fragment-only target.
/// - No backslash, whitespace or control character anywhere.
/// - Path segments are RFC 3986 `pchar`s, never empty, `.` or `..`; a percent-escape in the
///   path is two hex digits and never encodes `.`, `/` or `\` (`%2e`, `%2f`, `%5c`). The path
///   may end with `/`.
/// - Then an optional `?query` and `#fragment`.
/// - 1 to 2048 characters.
///
/// ```
/// use xitekit_core::check_local_href;
///
/// assert!(check_local_href("/admin/items/7?tab=log#top").is_ok());
/// assert!(check_local_href("/").is_ok());
/// assert!(check_local_href("https://evil.example/x").is_err());
/// assert!(check_local_href("/%2e%2e/logout").is_err());
/// assert!(check_local_href("/a/../b").is_err());
/// ```
///
/// # Errors
///
/// [`InvalidLocalHref`] when the rule is broken.
pub fn check_local_href(href: &str) -> Result<(), InvalidLocalHref> {
    let invalid = || InvalidLocalHref(href.to_owned());
    if !(1..=2048).contains(&href.chars().count()) || href.chars().any(local_href_forbidden) {
        return Err(invalid());
    }
    let rest = href.strip_prefix('/').ok_or_else(invalid)?;
    let path_end = rest.find(['?', '#']).unwrap_or(rest.len());
    let path = &rest[..path_end];
    if path.is_empty() {
        return Ok(());
    }
    let path = path.strip_suffix('/').unwrap_or(path);
    let segment_ok = |segment: &str| {
        if segment.is_empty() || segment == "." || segment == ".." {
            return false;
        }
        let bytes = segment.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' {
                let Some(hex) = segment.get(i + 1..i + 3) else {
                    return false;
                };
                if !hex.bytes().all(|b| b.is_ascii_hexdigit())
                    || ["2e", "2f", "5c"].contains(&hex.to_ascii_lowercase().as_str())
                {
                    return false;
                }
                i += 3;
            } else if is_pchar(bytes[i]) {
                i += 1;
            } else {
                return false;
            }
        }
        true
    };
    if path.split('/').all(segment_ok) {
        Ok(())
    } else {
        Err(invalid())
    }
}

/// A character a `localHref` never holds raw: a control or whitespace character, U+FEFF or a
/// backslash.
fn local_href_forbidden(c: char) -> bool {
    c.is_control() || c.is_whitespace() || c == '\u{feff}' || c == '\\'
}

/// An RFC 3986 `pchar` other than a percent-escape: unreserved, sub-delims, `:` and `@`.
fn is_pchar(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'-' | b'.'
                | b'_'
                | b'~'
                | b'!'
                | b'$'
                | b'&'
                | b'\''
                | b'('
                | b')'
                | b'*'
                | b'+'
                | b','
                | b';'
                | b'='
                | b':'
                | b'@'
        )
}

/// `href` (an origin-form path, query and fragment, such as the path and query of a request)
/// with what [`check_local_href`] refuses but percent-encoding can fix encoded, so it reads the
/// same to a browser:
///
/// - in the path, every byte that is not a `pchar`, a `/`, a backslash or the `%` of a
///   two-hex-digit escape (`[ ] " { } | ^`, the backtick, a lone `%`, any non-ASCII byte);
/// - in the query and fragment, backslashes, whitespace, control characters and U+FEFF (which
///   browsers send raw in a query).
///
/// What encoding cannot fix stays as it is, and [`check_local_href`] still refuses it: a path
/// that does not start with a single `/`, an empty, `.` or `..` segment, `%2e` / `%2f` / `%5c`,
/// or a backslash in the path (a browser reads it as `/`, and `%5c` is refused too), and a
/// target longer than 2048 characters. A valid `localHref` comes back unchanged.
///
/// ```
/// use xitekit_core::{check_local_href, encode_local_href};
///
/// assert_eq!(encode_local_href("/items?search=C:\\x y"), "/items?search=C:%5Cx%20y");
/// assert_eq!(encode_local_href("/reset/a[b]"), "/reset/a%5Bb%5D");
/// assert_eq!(encode_local_href("/a/b?c=d"), "/a/b?c=d");
/// // Encoding cannot make these same-origin targets.
/// assert!(check_local_href(&encode_local_href("/a/../b")).is_err());
/// assert!(check_local_href(&encode_local_href("/a\\b")).is_err());
/// ```
#[must_use]
pub fn encode_local_href(href: &str) -> String {
    let path_end = href.find(['?', '#']).unwrap_or(href.len());
    let (path, rest) = href.split_at(path_end);
    let mut out = String::with_capacity(href.len());
    let bytes = path.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        let escape = b == b'%'
            && bytes
                .get(i + 1..i + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit));
        if is_pchar(b) || escape || b == b'/' || b == b'\\' {
            out.push(char::from(b));
        } else {
            push_percent_encoded(&mut out, b);
        }
    }
    for c in rest.chars() {
        if local_href_forbidden(c) {
            let mut utf8 = [0; 4];
            for &b in c.encode_utf8(&mut utf8).as_bytes() {
                push_percent_encoded(&mut out, b);
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn push_percent_encoded(out: &mut String, byte: u8) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push('%');
    out.push(char::from(HEX[usize::from(byte >> 4)]));
    out.push(char::from(HEX[usize::from(byte & 0xf)]));
}

/// One path segment for a same-origin target or an endpoint parameter: every byte outside
/// `A-Z a-z 0-9 - . _ ~` is percent-encoded (like `encodeURIComponent`, which the client uses
/// for `{key}`). `None` for an empty, `.` or `..` segment, which no encoding can make safe.
///
/// ```
/// use xitekit_core::{check_local_href, path_segment};
///
/// let token = path_segment("a/b c").unwrap();
/// assert_eq!(token, "a%2Fb%20c");
/// // %2F is never accepted in a same-origin path: a decoded `/` could move it.
/// assert!(check_local_href(&format!("/reset-password/{token}")).is_err());
/// assert_eq!(path_segment("tok-123_~.x").unwrap(), "tok-123_~.x");
/// assert!(path_segment("..").is_none());
/// ```
#[must_use]
pub fn path_segment(text: &str) -> Option<String> {
    if text.is_empty() || text == "." || text == ".." {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    Some(out)
}

/// A same-origin navigation target (`common.schema.json#/$defs/localHref`): redirects after a
/// save, an auth step or a row command, command `href`, client action `url`, row links and the
/// Inertia page `url`. Display links that may leave the app are [`Href`].
///
/// Like [`Href`], builders accept any string and [`check_local_href`] runs when the value is
/// serialized or deserialized, so an off-site or dot-segment target fails closed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocalHref(String);

impl LocalHref {
    /// A target; checked when serialized. Use [`LocalHref::parse`] to check it now.
    pub fn new(href: impl Into<String>) -> Self {
        Self(href.into())
    }

    /// A checked target.
    ///
    /// # Errors
    ///
    /// [`InvalidLocalHref`] when `href` breaks the rule.
    pub fn parse(href: impl Into<String>) -> Result<Self, InvalidLocalHref> {
        let href = href.into();
        check_local_href(&href)?;
        Ok(Self(href))
    }

    /// The target.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

href_impls!(LocalHref, check_local_href);

/// An auth link that failed `common.schema.json#/$defs/navHref` (D21).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidNavHref(pub String);

impl fmt::Display for InvalidNavHref {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` is not a navigation link: use a same-origin path or `https://host[:port]` \
             plus path, query and fragment, without userinfo, backslashes, whitespace or \
             control characters",
            self.0.escape_debug()
        )
    }
}

impl std::error::Error for InvalidNavHref {}

/// Checks a navigation-only link against `common.schema.json#/$defs/navHref` (D21), the rule of
/// the auth `links`: a same-origin target ([`check_local_href`]), or an absolute `https://` URL
/// whose host is letters, digits, `-` and `.` (no empty label), with an optional port of one to
/// five digits and then an optional path, query or fragment. `http:`, other schemes, `//host`,
/// userinfo (`https://user@host`, `https://app.example@evil.example`), backslashes, whitespace
/// and control characters fail; so does anything longer than 2048 characters.
///
/// ```
/// use xitekit_core::check_nav_href;
///
/// assert!(check_nav_href("/register").is_ok());
/// assert!(check_nav_href("https://id.example.test:8443/sign-up?from=app#top").is_ok());
/// assert!(check_nav_href("http://id.example.test/sign-up").is_err());
/// assert!(check_nav_href("https://app.example@evil.example/").is_err());
/// assert!(check_nav_href("//evil.example").is_err());
/// ```
///
/// # Errors
///
/// [`InvalidNavHref`] when the rule is broken.
pub fn check_nav_href(href: &str) -> Result<(), InvalidNavHref> {
    let invalid = || InvalidNavHref(href.to_owned());
    if href.starts_with('/') {
        return check_local_href(href).map_err(|_| invalid());
    }
    let forbidden = |c: char| c.is_control() || c.is_whitespace() || c == '\u{feff}' || c == '\\';
    if !(1..=2048).contains(&href.chars().count()) || href.chars().any(forbidden) {
        return Err(invalid());
    }
    let rest = href.strip_prefix("https://").ok_or_else(invalid)?;
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, port) = match rest[..authority_end].split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (&rest[..authority_end], None),
    };
    let label_ok = |label: &str| {
        !label.is_empty()
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    let port_ok = port.is_none_or(|port| {
        (1..=5).contains(&port.len()) && port.bytes().all(|b| b.is_ascii_digit())
    });
    if host.split('.').all(label_ok) && port_ok {
        Ok(())
    } else {
        Err(invalid())
    }
}

/// A navigation-only link (`common.schema.json#/$defs/navHref`, D21): the auth `links`, which
/// may point at an external identity provider over `https://`. It is rendered as a link and
/// never used as a submit, load or redirect target; those are [`LocalHref`] and endpoints.
///
/// Like [`Href`], builders accept any string and [`check_nav_href`] runs when the value is
/// serialized or deserialized.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NavHref(String);

impl NavHref {
    /// A link; checked when serialized. Use [`NavHref::parse`] to check it now.
    pub fn new(href: impl Into<String>) -> Self {
        Self(href.into())
    }

    /// A checked link.
    ///
    /// # Errors
    ///
    /// [`InvalidNavHref`] when `href` breaks the rule.
    pub fn parse(href: impl Into<String>) -> Result<Self, InvalidNavHref> {
        let href = href.into();
        check_nav_href(&href)?;
        Ok(Self(href))
    }

    /// The link.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

href_impls!(NavHref, check_nav_href);

/// `encodeURIComponent` of ECMAScript: every UTF-8 byte outside `A-Z a-z 0-9 - _ . ! ~ * ' ( )`
/// is percent-encoded with upper-case hex. This is how the client turns a path parameter
/// (`{key}`, `{runId}`, `{name}`) into one segment of a computed target (D25).
///
/// ```
/// use xitekit_core::encode_uri_component;
///
/// assert_eq!(encode_uri_component("a b/c"), "a%20b%2Fc");
/// assert_eq!(encode_uri_component("it's(1)!*~"), "it's(1)!*~");
/// assert_eq!(encode_uri_component("ключ"), "%D0%BA%D0%BB%D1%8E%D1%87");
/// ```
#[must_use]
pub fn encode_uri_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            )
        {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The URL the client computes from an endpoint (D25): exactly `endpoint + "/" + suffix`, no
/// slash stripped, added or normalized. Build a parameter suffix with
/// [`encode_uri_component`], e.g. `format!("buttons/{}", encode_uri_component(key))`.
#[must_use]
pub fn computed_target(endpoint: &str, suffix: &str) -> String {
    format!("{endpoint}/{suffix}")
}

/// Why the computed target `endpoint + "/" + suffix` is not a same-origin target (D25), if it
/// is not. With a valid endpoint and a valid parameter only the length can fail: an endpoint
/// near its 2048-character limit pushes the target past the limit of `localHref`.
///
/// ```
/// use xitekit_core::{encode_uri_component, target_problem};
///
/// assert!(target_problem("/_xk/form/items", &encode_uri_component("12")).is_none());
/// // The endpoint `/` would give `//12`, a protocol-relative URL.
/// assert!(target_problem("/", "12").is_some());
/// let long = format!("/{}", "a".repeat(2046));
/// assert!(target_problem(&long, "12").is_some());
/// ```
#[must_use]
pub fn target_problem(endpoint: &str, suffix: &str) -> Option<String> {
    let target = computed_target(endpoint, suffix);
    check_local_href(&target).err().map(|_| {
        let shown: String = target.chars().take(64).collect();
        format!(
            "computed target `{}` ({} characters) is not a same-origin target (D25)",
            shown.escape_debug(),
            target.chars().count()
        )
    })
}

/// Whether `path` is a protocol endpoint (`common.schema.json#/$defs/endpoint`): one or more
/// `/`-separated segments of `A-Z a-z 0-9 . _ ~ -`, none empty, `.` or `..`, at most 2048
/// characters. So no `%`, `\`, whitespace, control character, query or fragment can move the
/// path elsewhere.
///
/// ```
/// use xitekit_core::is_endpoint;
///
/// assert!(is_endpoint("/_xk/table/admin.items"));
/// assert!(!is_endpoint("/_xk/a/../logout"));
/// assert!(!is_endpoint("//evil.example/x"));
/// ```
#[must_use]
pub fn is_endpoint(path: &str) -> bool {
    let segment_ok = |segment: &str| {
        !segment.is_empty()
            && segment != "."
            && segment != ".."
            && segment
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-'))
    };
    path.len() <= 2048
        && path
            .strip_prefix('/')
            .is_some_and(|rest| rest.split('/').all(segment_ok))
}

/// Whether `name` is a field, column, filter or attribute name (`common.schema.json#/$defs/name`):
/// `^[A-Za-z_][A-Za-z0-9_]*$`, at most 128 characters. The client puts field names in endpoint
/// paths (`{endpoint}/upload/{name}`), so a name is always one plain segment.
#[must_use]
pub fn is_name(name: &str) -> bool {
    name.len() <= 128 && is_name_segment(name)
}

/// Whether `id` is an identifier (`common.schema.json#/$defs/identifier`) of a form, table,
/// dashboard, widget or menu entry: `^[a-z0-9][a-z0-9_.-]*$`, at most 191 characters. The
/// client opens a form by its id (`FormRef`), so an id is never a path (`/`) or a dot segment.
///
/// ```
/// use xitekit_core::is_identifier;
///
/// assert!(is_identifier("admin.items.edit-form"));
/// assert!(!is_identifier("../logout"));
/// assert!(!is_identifier("a/b"));
/// ```
#[must_use]
pub fn is_identifier(id: &str) -> bool {
    id.len() <= 191
        && id
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && id.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-')
        })
}

/// Whether `path` is a dotted attribute path (`common.schema.json#/$defs/path`): names joined
/// by `.` (`brand.name`), at most 255 characters. Sort keys and search keys are paths.
#[must_use]
pub fn is_path(path: &str) -> bool {
    path.len() <= 255 && path.split('.').all(is_name_segment)
}

fn is_name_segment(name: &str) -> bool {
    name.bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Whether `sort` is a sort expression (`table.schema.json#/$defs/sortExpression`):
/// comma-separated keys, each with an optional `-` (`-createdAt,name`).
#[must_use]
pub fn is_sort_expression(sort: &str) -> bool {
    sort.split(',').all(|key| {
        let key = key.strip_prefix('-').unwrap_or(key);
        key.bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
    })
}

/// Whether `key` is a command key (`command.schema.json`, `key`): `^[a-z][a-zA-Z0-9_-]*$`, at
/// most 64 characters. The client appends it to the table endpoint
/// (`{endpoint}/buttons/{key}`), so it is always one plain segment.
#[must_use]
pub fn is_command_key(key: &str) -> bool {
    key.len() <= 64
        && key.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

macro_rules! checked_string {
    ($ser:ident, $de:ident, $check:ident, $what:literal) => {
        pub(crate) fn $ser<S: Serializer>(value: &str, serializer: S) -> Result<S::Ok, S::Error> {
            if !$check(value) {
                return Err(serde::ser::Error::custom(format!(
                    concat!("`{}` is not a ", $what),
                    value.escape_debug()
                )));
            }
            serializer.serialize_str(value)
        }

        pub(crate) fn $de<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
            let value = String::deserialize(deserializer)?;
            if $check(&value) {
                Ok(value)
            } else {
                Err(D::Error::custom(format!(
                    concat!("`{}` is not a ", $what),
                    value.escape_debug()
                )))
            }
        }
    };
}
checked_string!(
    ser_name,
    de_name,
    is_name,
    "name (`^[A-Za-z_][A-Za-z0-9_]*$`)"
);
checked_string!(
    ser_identifier,
    de_identifier,
    is_identifier,
    "identifier (`^[a-z0-9][a-z0-9_.-]*$`)"
);
checked_string!(
    ser_command_key,
    de_command_key,
    is_command_key,
    "command key (`^[a-z][a-zA-Z0-9_-]*$`)"
);

/// Whether `class` is a CSS class list (`common.schema.json#/$defs/cssClass`): none of
/// `<`, `>`, `"`, `'` and the backtick, so it cannot break out of an HTML attribute, and at
/// most 512 characters.
///
/// ```
/// use xitekit_core::is_css_class;
///
/// assert!(is_css_class("font-mono text-sm md:w-1/2"));
/// assert!(!is_css_class("x\" onmouseover=\"a"));
/// ```
#[must_use]
pub fn is_css_class(class: &str) -> bool {
    class.chars().count() <= 512 && !class.contains(['<', '>', '"', '\'', '`'])
}

/// Whether `name` may be an `attrs` key of a field (`common.schema.json#/$defs/attrs`):
/// `^[A-Za-z][A-Za-z0-9_:-]*$`, but no event handler (`on*`, any case) and not `style`.
///
/// ```
/// use xitekit_core::is_attr_name;
///
/// assert!(is_attr_name("inputmode"));
/// assert!(!is_attr_name("onFocus"));
/// assert!(!is_attr_name("STYLE"));
/// ```
#[must_use]
pub fn is_attr_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.first().is_some_and(u8::is_ascii_alphabetic)
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b':' | b'-'))
        && !bytes
            .get(..2)
            .is_some_and(|start| start.eq_ignore_ascii_case(b"on"))
        && !name.eq_ignore_ascii_case("style")
}

/// `serialize_with` / `deserialize_with` for an optional `class` ([`is_css_class`]).
#[allow(clippy::ref_option)]
pub(crate) fn ser_css_class<S: Serializer>(
    class: &Option<String>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match class {
        Some(class) if !is_css_class(class) => Err(serde::ser::Error::custom(format!(
            "`{}` is not a CSS class list (no `<>\"'` or backtick, at most 512 characters)",
            class.escape_debug()
        ))),
        _ => class.serialize(serializer),
    }
}

pub(crate) fn de_css_class<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    let class = String::deserialize(deserializer)?;
    if is_css_class(&class) {
        Ok(Some(class))
    } else {
        Err(D::Error::custom(format!(
            "`{}` is not a CSS class list (no `<>\"'` or backtick, at most 512 characters)",
            class.escape_debug()
        )))
    }
}

/// `can`: UI hints computed by server policies, only booleans.
pub type Can = BTreeMap<String, bool>;

/// Breadcrumb `{title, href?}`; `href` is a same-origin [`LocalHref`] (D68).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Breadcrumb {
    /// Text.
    pub title: String,
    /// Link; the last crumb usually has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<LocalHref>,
}

impl Breadcrumb {
    /// A crumb without a link.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            href: None,
        }
    }

    /// A crumb with a link.
    pub fn link(title: impl Into<String>, href: impl Into<LocalHref>) -> Self {
        Self {
            title: title.into(),
            href: Some(href.into()),
        }
    }
}

/// Explicit back link `{href}` (§8.5); pages use `Option<Back>` where `None` is `null`, "no
/// back link" (there is no automatic back). The `href` is a same-origin [`LocalHref`] (D68):
/// checked when serialized and read, so external URLs, `mailto:`, `javascript:`, `//host`,
/// query- or fragment-only links and dot segments never reach the client.
///
/// ```
/// use xitekit_core::Back;
///
/// assert!(Back::parse("/admin/items").is_ok());
/// assert!(Back::parse("javascript:alert(1)").is_err());
/// assert!(Back::parse("https://example.com/").is_err());
/// assert!(serde_json::to_value(Back::new("//evil.example")).is_err());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Back {
    /// Target.
    pub href: LocalHref,
}

impl Back {
    /// A back link to `href`, checked when serialized ([`Back::parse`] checks it now).
    pub fn new(href: impl Into<LocalHref>) -> Self {
        Self { href: href.into() }
    }

    /// A checked back link.
    ///
    /// # Errors
    ///
    /// [`InvalidLocalHref`] when `href` is not a same-origin target ([`check_local_href`]).
    pub fn parse(href: impl Into<String>) -> Result<Self, InvalidLocalHref> {
        LocalHref::parse(href).map(|href| Self { href })
    }
}

/// Badge `{text, color?}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Badge {
    /// 1..=32 characters (checked when serialized and read).
    #[serde(with = "badge_text")]
    pub text: String,
    /// Semantic color token ([`is_color_token`]; checked when serialized and read).
    #[serde(default, skip_serializing_if = "Option::is_none", with = "badge_color")]
    pub color: Option<String>,
}

/// `common.schema.json#/$defs/color`: a semantic token (`primary`, `success`), never a raw CSS
/// color.
pub(crate) fn is_color_token(color: &str) -> bool {
    color.len() <= 32
        && color.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && color
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

crate::serde_util::checked_with! {
    /// `common.schema.json#/$defs/badge/color`: a semantic color token.
    mod badge_color: Option<String> = |color| {
        color.as_deref().filter(|color| !is_color_token(color)).map(|color| {
            format!("badge color `{}` is not a color token (`^[a-z][a-z0-9-]*$`)", color.escape_debug())
        })
    };
}

impl Badge {
    /// A badge with the default color.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            color: None,
        }
    }

    /// Set the color token (`primary`, `success`, ...).
    #[must_use]
    pub fn color(mut self, color: impl Into<String>) -> Self {
        self.color = Some(color.into());
        self
    }
}

/// Choice for select, checkbox, radio and async options.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct SelectOption {
    /// String, integer or boolean.
    #[serde(serialize_with = "checked")]
    pub value: serde_json::Value,
    /// Text.
    pub label: String,
    /// Secondary text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Not selectable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,
    /// Nesting level for tree options.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<u32>,
    /// Icon token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Color token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

impl SelectOption {
    /// An option.
    pub fn new(value: impl Into<serde_json::Value>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            description: None,
            disabled: None,
            depth: None,
            icon: None,
            color: None,
        }
    }

    /// Mark the option disabled.
    #[must_use]
    pub fn disabled(mut self) -> Self {
        self.disabled = Some(true);
        self
    }
}

wire_enum! {
    /// `mask.kind` (D113).
    pub enum MaskKind {
        /// `•••• ••`, plus a space and the last `keep` digits of a long enough E.164 number.
        Phone = "phone",
        /// Always `••••••••`.
        Full = "full",
        /// `•••• ` plus the last `keep` ASCII letters or digits of a long enough value, else
        /// `••••••••`.
        Partial = "partial",
    }
}

/// How a sensitive value is masked before it leaves the server (§6a.3, D113).
///
/// Build one with [`Mask::phone`], [`Mask::full`] or [`Mask::partial`], and turn the raw value
/// into its masked form with [`Mask::apply`] or [`Mask::cell`]: the raw value never travels.
/// A mask whose `keep` does not fit its kind fails to serialize and to read.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "RawMask")]
#[non_exhaustive]
pub struct Mask {
    /// Mask kind.
    pub kind: MaskKind,
    /// What the mask keeps at the end: `phone` 0..=8 digits, `partial` 1..=4 code points;
    /// `full` keeps nothing and has no `keep`.
    pub keep: Option<u8>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMask {
    kind: MaskKind,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "de_keep"
    )]
    keep: Option<u8>,
}

/// `keep` is an integer when present, never `null`.
fn de_keep<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u8>, D::Error> {
    u8::deserialize(deserializer).map(Some)
}

impl TryFrom<RawMask> for Mask {
    type Error = String;

    fn try_from(raw: RawMask) -> Result<Self, String> {
        let mask = Self {
            kind: raw.kind,
            keep: raw.keep,
        };
        mask.problem().map_or(Ok(mask), Err)
    }
}

impl Serialize for Mask {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        RawMask {
            kind: self.kind,
            keep: self.keep,
        }
        .serialize(serializer)
    }
}

/// The `phone` mask without its tail.
const PHONE_MASK: &str = "•••• ••";
/// The `full` mask: eight U+2022.
const FULL_MASK: &str = "••••••••";
/// The prefix of a `partial` mask with its tail.
const PARTIAL_PREFIX: &str = "•••• ";

impl Mask {
    /// The `phone` mask (`keep` 0..=8): `•••• ••`, followed by a space and the last `keep`
    /// digits only when `keep` ≥ 1 and the number is E.164 with at least `keep + 7` digits.
    #[must_use]
    pub fn phone(keep: u8) -> Self {
        Self {
            kind: MaskKind::Phone,
            keep: Some(keep),
        }
    }

    /// The `full` mask: always `••••••••`, whatever the value. The right kind for secrets,
    /// tokens, document numbers and any value whose tail identifies it.
    #[must_use]
    pub fn full() -> Self {
        Self {
            kind: MaskKind::Full,
            keep: None,
        }
    }

    /// The `partial` mask (`keep` 1..=4): `•••• ` plus the last `keep` code points of the value
    /// trimmed of White_Space when it has at least `2 × keep + 4` code points and those are all
    /// ASCII letters or digits, else `••••••••`. For IBANs, card and account numbers; a short
    /// value with `keep` 4 should use [`Mask::full`].
    #[must_use]
    pub fn partial(keep: u8) -> Self {
        Self {
            kind: MaskKind::Partial,
            keep: Some(keep),
        }
    }

    /// Why this mask may not be sent, if it may not: a `phone` `keep` above 8, a `full` mask
    /// with `keep`, or a `partial` mask without `keep` or with one outside 1..=4.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        match (&self.kind, self.keep) {
            (MaskKind::Phone, Some(keep)) if keep > 8 => {
                Some(format!("phone mask `keep` {keep} is above 8"))
            }
            (MaskKind::Full, Some(_)) => Some("a full mask has no `keep`".into()),
            (MaskKind::Partial, None) => Some("a partial mask needs `keep`".into()),
            (MaskKind::Partial, Some(keep)) if !(1..=4).contains(&keep) => {
                Some(format!("partial mask `keep` {keep} is outside 1..=4"))
            }
            _ => None,
        }
    }

    /// The masked string for `value`, the value an unmasked actor would receive (a cell's `v`
    /// or a form's `values[name]`; a phone value is masked by its `number`). A null value stays
    /// null (`None`). For `full` and `partial`, a value that is not a string gets `••••••••`.
    #[must_use]
    pub fn apply(&self, value: &serde_json::Value) -> Option<String> {
        if value.is_null() {
            return None;
        }
        // A `keep` outside its kind's range (a public field set by hand) keeps nothing.
        if self.problem().is_some() {
            return Some(
                match self.kind {
                    MaskKind::Phone => PHONE_MASK,
                    MaskKind::Full | MaskKind::Partial => FULL_MASK,
                }
                .to_owned(),
            );
        }
        let keep = usize::from(self.keep.unwrap_or(0));
        let masked = match self.kind {
            MaskKind::Phone => {
                let number = match value {
                    serde_json::Value::Object(phone) => phone.get("number"),
                    other => Some(other),
                };
                match number.and_then(serde_json::Value::as_str) {
                    Some(number) if keep > 0 && is_e164(number) && number.len() > keep + 7 => {
                        format!("{PHONE_MASK} {}", &number[number.len() - keep..])
                    }
                    _ => PHONE_MASK.to_owned(),
                }
            }
            MaskKind::Full => FULL_MASK.to_owned(),
            MaskKind::Partial => match value.as_str() {
                Some(text) => partial(text.trim(), keep),
                None => FULL_MASK.to_owned(),
            },
        };
        Some(masked)
    }

    /// The table cell for `value`: `{v: null}` for a null value, else the
    /// [masked cell](crate::Cell::masked) of [`Mask::apply`].
    #[must_use]
    pub fn cell(&self, value: &serde_json::Value) -> crate::Cell {
        self.apply(value)
            .map_or_else(crate::Cell::null, crate::Cell::masked)
    }

    /// Whether `masked` has a shape this mask can produce (`maskShapeOk`); never for a mask
    /// with a [`problem`](Self::problem).
    #[must_use]
    pub fn fits(&self, masked: &str) -> bool {
        if self.problem().is_some() {
            return false;
        }
        let keep = usize::from(self.keep.unwrap_or(0));
        let tail = |prefix: &str, ok: fn(&u8) -> bool| {
            masked.strip_prefix(prefix).is_some_and(|tail| {
                keep > 0 && tail.len() == keep && tail.as_bytes().iter().all(ok)
            })
        };
        match self.kind {
            MaskKind::Phone => {
                masked == PHONE_MASK || tail(&format!("{PHONE_MASK} "), u8::is_ascii_digit)
            }
            MaskKind::Full => masked == FULL_MASK,
            MaskKind::Partial => {
                masked == FULL_MASK || tail(PARTIAL_PREFIX, u8::is_ascii_alphanumeric)
            }
        }
    }
}

/// `^\+[1-9][0-9]{6,14}$`.
fn is_e164(number: &str) -> bool {
    let Some(digits) = number.strip_prefix('+') else {
        return false;
    };
    (7..=15).contains(&digits.len())
        && !digits.starts_with('0')
        && digits.bytes().all(|byte| byte.is_ascii_digit())
}

/// The `partial` mask of a value already trimmed of White_Space (`str::trim` uses the same
/// property, which leaves U+FEFF in place).
fn partial(text: &str, keep: usize) -> String {
    let points: Vec<char> = text.chars().collect();
    if points.len() < 2 * keep + 4 {
        return FULL_MASK.to_owned();
    }
    let tail = &points[points.len() - keep..];
    if tail.iter().all(char::is_ascii_alphanumeric) {
        format!("{PARTIAL_PREFIX}{}", tail.iter().collect::<String>())
    } else {
        FULL_MASK.to_owned()
    }
}

/// Confirmation dialog shown before a command runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct ConfirmDialog {
    /// Title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Message.
    pub message: String,
    /// Confirm button label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm_label: Option<String>,
    /// Cancel button label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel_label: Option<String>,
    /// Destructive styling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub danger: Option<bool>,
}

/// `confirm`: a message, a dialog, or `false` (D87).
///
/// An `action` command that runs without a form (every row and global `action`, a bulk
/// `action` without `fields`) is confirmed by default since spec 0.6.0-alpha.11: without
/// `confirm` the renderer shows its default dialog. [`Confirm::Off`] (`false`, built with
/// [`Command::no_confirm`](crate::Command::no_confirm)) runs it in one click; use it only for
/// harmless, easily undone actions, and keep an explicit `confirm` on destructive ones.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum Confirm {
    /// Plain message.
    Message(String),
    /// Dialog.
    Dialog(ConfirmDialog),
    /// `false`: no dialog (D87).
    Off(NoConfirm),
}

/// The wire value `false` of [`Confirm::Off`]; any other value is refused.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoConfirm;

impl Serialize for NoConfirm {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bool(false)
    }
}

impl<'de> Deserialize<'de> for NoConfirm {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if bool::deserialize(deserializer)? {
            Err(D::Error::custom(
                "`confirm: true` is not a confirmation (D87)",
            ))
        } else {
            Ok(Self)
        }
    }
}

impl From<&str> for Confirm {
    fn from(value: &str) -> Self {
        Self::Message(value.to_owned())
    }
}

impl From<String> for Confirm {
    fn from(value: String) -> Self {
        Self::Message(value)
    }
}

impl ConfirmDialog {
    /// A dialog with `message`.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            title: None,
            message: message.into(),
            confirm_label: None,
            cancel_label: None,
            danger: None,
        }
    }

    /// The title.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// The confirm and cancel button labels.
    #[must_use]
    pub fn labels(mut self, confirm: impl Into<String>, cancel: impl Into<String>) -> Self {
        self.confirm_label = Some(confirm.into());
        self.cancel_label = Some(cancel.into());
        self
    }

    /// Destructive styling (focus starts on cancel, D87).
    #[must_use]
    pub fn danger(mut self) -> Self {
        self.danger = Some(true);
        self
    }
}

impl From<ConfirmDialog> for Confirm {
    fn from(value: ConfirmDialog) -> Self {
        Self::Dialog(value)
    }
}

wire_enum! {
    /// `modal.mode`.
    pub enum ModalMode {
        /// Centered modal.
        Modal = "modal",
        /// Drawer.
        Slideover = "slideover",
    }
}

wire_enum! {
    /// `modal.side` of a drawer.
    pub enum ModalSide {
        /// Right.
        Right = "right",
        /// Left.
        Left = "left",
    }
}

wire_enum! {
    /// `modal.maxWidth`.
    pub enum ModalWidth {
        /// sm
        Sm = "sm",
        /// md
        Md = "md",
        /// lg
        Lg = "lg",
        /// xl
        Xl = "xl",
        /// 2xl
        Xl2 = "2xl",
        /// 3xl
        Xl3 = "3xl",
        /// 4xl
        Xl4 = "4xl",
        /// 5xl
        Xl5 = "5xl",
        /// 6xl
        Xl6 = "6xl",
        /// 7xl
        Xl7 = "7xl",
        /// full
        Full = "full",
    }
}

/// Modal and drawer presentation (§8.7).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct ModalOptions {
    /// Modal or drawer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModalMode>,
    /// Drawer side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<ModalSide>,
    /// Maximum width.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<ModalWidth>,
    /// Close on Escape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_on_escape: Option<bool>,
    /// Close on a click outside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_on_click_away: Option<bool>,
    /// Destroy the content on close.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destroy_on_close: Option<bool>,
    /// Skip the previous modal on close.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_previous: Option<bool>,
    /// Ask before closing a dirty form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm_dirty_close: Option<bool>,
}

wire_enum! {
    /// `formRef.mode`.
    pub enum FormRefMode {
        /// Modal.
        Modal = "modal",
        /// Drawer.
        Slideover = "slideover",
        /// Full page.
        Page = "page",
    }
}

/// Reference to a form opened by id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct FormRef {
    /// Form identifier (checked when serialized and read, [`is_identifier`]).
    #[serde(serialize_with = "ser_identifier", deserialize_with = "de_identifier")]
    pub form: String,
    /// Presentation override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<FormRefMode>,
    /// Prefill map; `$q` is the current search text. Keys are field names ([`is_name`];
    /// checked when serialized and read).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "ser_fill",
        deserialize_with = "fill_keys::deserialize"
    )]
    pub fill: Option<BTreeMap<String, serde_json::Value>>,
    /// Endpoint the client loads the form from (D59); without it the client loads
    /// `/_xk/form/{form}`. A plain path ([`is_endpoint`]; checked when serialized and read).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "ser_endpoint_opt",
        deserialize_with = "de_endpoint_opt"
    )]
    pub endpoint: Option<String>,
    /// D73: prefill the child form from the opening form's current values: child field name
    /// → field name of the opening form. Only on the `create` and `edit` refs of an
    /// `async_select` field; the sources must be key-like fields of the same form (checked by
    /// [`Form`](crate::Form)). Names are checked when serialized and read; a child name that
    /// looks like a secret is refused when serialized (it travels in the load query).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "ser_fill_from",
        deserialize_with = "fill_from_names::deserialize"
    )]
    pub fill_from: Option<BTreeMap<String, String>>,
    /// D73: the handle of the child form opened from this ref. Only on the `create` and `edit`
    /// refs of an `async_select` field. The adapter's `issue_parent_handles` makes them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<ParentHandle>,
    /// D95: load the form without the page's `key`, so it creates (the owner travels in the
    /// `endpoint`). Only on the `modal` ref of a `scope: "global"` `modal` command (checked by
    /// [`Command`](crate::Command), [`Column`](crate::Column), [`Table`](crate::Table), which
    /// also keeps every command in the list of its scope, [`Detail`](crate::Detail) and
    /// [`Field`](crate::Field), hidden commands included); `false` is valid anywhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyless: Option<bool>,
}

impl FormRef {
    /// A reference to form `form`.
    pub fn new(form: impl Into<String>) -> Self {
        Self {
            form: form.into(),
            mode: None,
            fill: None,
            endpoint: None,
            fill_from: None,
            parent: None,
            keyless: None,
        }
    }

    /// D95: the client loads this form without the page's `key`, so it creates. Name the
    /// owner in the [`endpoint`](Self::endpoint) (`/_xk/form/invitations/7`) and serve the form
    /// from a create-only endpoint: its every call re-authorizes the owner through the actor's
    /// scope (`404`), then the form's create ability (`403`). Only for the `modal` ref of a
    /// global command (a detail page's buttons, a toolbar). Sending it only to renderers on
    /// 0.6.0-alpha.17 or later is the application's job: an older renderer sends the page's
    /// key, which the create-only endpoint answers `404`.
    #[must_use]
    pub fn keyless(mut self) -> Self {
        self.keyless = Some(true);
        self
    }

    /// Whether this ref is loaded without a key (D95).
    #[must_use]
    pub fn is_keyless(&self) -> bool {
        self.keyless == Some(true)
    }

    /// D73: send the opening form's current value of field `source` as `fill[child]`.
    #[must_use]
    pub fn fill_from(mut self, child: impl Into<String>, source: impl Into<String>) -> Self {
        self.fill_from
            .get_or_insert_with(BTreeMap::new)
            .insert(child.into(), source.into());
        self
    }

    /// D73: the handle of the child form opened from this ref.
    #[must_use]
    pub fn parent(mut self, handle: ParentHandle) -> Self {
        self.parent = Some(handle);
        self
    }

    /// Whether this ref carries `fillFrom` or `parent`, which only the `create` and `edit`
    /// refs of an `async_select` field may (D73).
    #[must_use]
    pub fn is_child_ref(&self) -> bool {
        self.fill_from.is_some() || self.parent.is_some()
    }

    /// Load the form from `endpoint` (D59: servers should send it).
    #[must_use]
    pub fn endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.endpoint = Some(endpoint.into());
        self
    }

    /// The path the client loads the form from: `endpoint`, else
    /// `/_xk/form/` + `encodeURIComponent(form)` (D59).
    #[must_use]
    pub fn load_endpoint(&self) -> String {
        match &self.endpoint {
            Some(endpoint) => endpoint.clone(),
            None => format!("/_xk/form/{}", encode_uri_component(&self.form)),
        }
    }

    /// Set the presentation.
    #[must_use]
    pub fn mode(mut self, mode: FormRefMode) -> Self {
        self.mode = Some(mode);
        self
    }
}

/// Navigate to a URL or emit a named client event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub enum ClientAction {
    /// `{url}`.
    Url(LocalHref),
    /// `{event}`.
    Event(String),
}

/// Opaque handle for locked state (`common.schema.json#/$defs/lockedState`, D66): table state
/// (the selection and the run on it) or locked form values. The token names server storage and
/// never carries the state. Checked both ways: the token has 16 to 1024 characters of
/// `[A-Za-z0-9._~-]` and `expiresAt` is a UTC instant. `Debug` leaves the token out, so it
/// never reaches a log through a `{:?}`.
///
/// The adapter's `issue_locked_state` and `check_locked_state` issue and resolve tokens bound
/// to actor, login session, target, use and record.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct LockedState {
    /// Token.
    pub token: String,
    /// Expiry instant, a hint: the server is authoritative.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
}

impl LockedState {
    /// The handle `token`, without an expiry hint (checked when serialized).
    pub fn new(token: impl Into<String>) -> Self {
        Self {
            token: token.into(),
            expires_at: None,
        }
    }

    /// The instant after which the server no longer resolves the token.
    #[must_use]
    pub fn expires_at(mut self, instant: impl Into<String>) -> Self {
        self.expires_at = Some(instant.into());
        self
    }

    /// The handle a request sent, read without failing (D66 item 8): a malformed one (not an
    /// object, a token of the wrong type, length or characters, a bad `expiresAt`) becomes a
    /// handle that never resolves, so it gets the same refusal as an unknown token instead of
    /// an earlier `400`. `expiresAt` is a hint from the server and is not read back.
    #[must_use]
    pub fn read(value: &serde_json::Value) -> Self {
        let token = value
            .get("token")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        Self::new(token)
    }

    /// Why this handle breaks `lockedState`, if it does. The message never quotes the token.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let token_ok = (16..=1024).contains(&self.token.len())
            && self.token.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'~' | b'-')
            });
        if !token_ok {
            return Some(
                "a locked state token has 16 to 1024 characters of [A-Za-z0-9._~-]".to_owned(),
            );
        }
        match &self.expires_at {
            Some(instant) if !crate::form::is_instant(instant) => Some(format!(
                "locked state `expiresAt` `{}` is not a UTC instant (YYYY-MM-DDTHH:MM:SSZ)",
                instant.escape_debug()
            )),
            _ => None,
        }
    }
}

impl std::fmt::Debug for LockedState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LockedState")
            .field("token", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

impl Serialize for LockedState {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        LockedState::serialize(self, serializer)
    }
}

/// `deserialize_with` for a handle in a request body: [`LockedState::read`], never an error.
pub(crate) fn read_locked<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<LockedState>, D::Error> {
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.map(|value| LockedState::read(&value)))
}

impl<'de> Deserialize<'de> for LockedState {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let state = LockedState::deserialize(deserializer)?;
        match state.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(state),
        }
    }
}

/// Stored file or image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct Media {
    /// Id.
    pub id: Key,
    /// URL.
    pub url: Href,
    /// Thumbnail URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<Href>,
    /// File name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// MIME type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    /// Bytes.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "safe_u64_opt"
    )]
    pub size: Option<u64>,
}

impl Media {
    /// Stored media `id` served at `url` (checked when serialized).
    pub fn new(id: impl Into<Key>, url: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            url: Href::new(url),
            thumbnail: None,
            name: None,
            mime: None,
            size: None,
        }
    }
}

wire_enum! {
    /// Link target.
    pub enum Target {
        /// Same tab.
        SelfTab = "_self",
        /// New tab.
        Blank = "_blank",
    }
}

crate::serde_util::checked_with! {
    /// `common.schema.json#/$defs/badge/text`: 1 to 32 characters.
    mod badge_text: String = |text| {
        (!crate::serde_util::chars_between(text, 1, 32))
            .then(|| "a badge text has 1 to 32 characters".to_owned())
    };
}

crate::serde_util::checked_with! {
    /// `common.schema.json#/$defs/formRef/fill`: keys are field names.
    mod fill_keys: Option<BTreeMap<String, serde_json::Value>> = |fill| {
        fill.iter().flat_map(BTreeMap::keys).find(|key| !is_name(key)).map(|key| {
            format!("form fill key `{}` is not a field name", key.escape_debug())
        })
    }, via crate::number::checked;
}

crate::serde_util::checked_with! {
    /// `common.schema.json#/$defs/formRef/fillFrom`: at least one entry, names on both sides.
    mod fill_from_names: Option<BTreeMap<String, String>> = |fill_from| {
        let map = fill_from.as_ref()?;
        if map.is_empty() {
            return Some("`fillFrom` names no field (minProperties 1; leave it out)".to_owned());
        }
        map.iter()
            .flat_map(|(child, source)| [child, source])
            .find(|name| !is_name(name))
            .map(|name| format!("`fillFrom` entry `{}` is not a field name", name.escape_debug()))
    };
}

/// D73 and D74: `fillFrom` child names travel in the load query as `fill[name]`, like `fill`
/// keys, so none may look like a secret. Checked when serialized only.
#[allow(clippy::ref_option)]
fn ser_fill_from<S: Serializer>(
    fill_from: &Option<BTreeMap<String, String>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    if let Some(name) = fill_from
        .iter()
        .flat_map(BTreeMap::keys)
        .find(|name| crate::looks_secret(name))
    {
        return Err(serde::ser::Error::custom(crate::secret::refused(
            "`fillFrom` child name",
            name,
        )));
    }
    fill_from_names::serialize(fill_from, serializer)
}

/// A `formRef` outside the `create` and `edit` refs of an `async_select` field: no
/// `fillFrom`, no `parent` (D73). For `serialize_with` / `deserialize_with` on
/// `Option<FormRef>`.
pub(crate) mod plain_form_ref {
    use super::*;

    fn problem(form_ref: Option<&FormRef>) -> Option<String> {
        form_ref
            .filter(|form_ref| form_ref.is_child_ref())
            .map(|form_ref| {
                format!(
                    "form ref `{}`: `fillFrom` and `parent` are only for the create / edit refs of \
                 an async_select field (D73)",
                    form_ref.form
                )
            })
    }

    #[allow(clippy::ref_option)]
    pub(crate) fn serialize<S: Serializer>(
        form_ref: &Option<FormRef>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        if let Some(problem) = problem(form_ref.as_ref()) {
            return Err(serde::ser::Error::custom(problem));
        }
        form_ref.serialize(serializer)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<FormRef>, D::Error> {
        let form_ref = Option::<FormRef>::deserialize(deserializer)?;
        match problem(form_ref.as_ref()) {
            Some(problem) => Err(D::Error::custom(problem)),
            None => Ok(form_ref),
        }
    }
}

/// D73: the opaque handle that binds a child form to the form that opened it
/// (`common.schema.json#/$defs/parentHandle`): 22 to 256 characters of `[A-Za-z0-9._~-]`,
/// checked both ways. The client sends it back only in the `X-Xitekit-Parent` header.
/// `Debug` leaves it out, so it never reaches a log through a `{:?}`.
#[derive(Clone, PartialEq, Eq)]
pub struct ParentHandle(String);

impl ParentHandle {
    /// The handle `handle`, if it has the shape of `parentHandle`.
    #[must_use]
    pub fn parse(handle: &str) -> Option<Self> {
        is_parent_handle(handle).then(|| Self(handle.to_owned()))
    }

    /// The handle as sent.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Whether `handle` has the shape of `common.schema.json#/$defs/parentHandle`.
#[must_use]
pub fn is_parent_handle(handle: &str) -> bool {
    (22..=256).contains(&handle.len())
        && handle
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-'))
}

impl fmt::Debug for ParentHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ParentHandle(<redacted>)")
    }
}

impl Serialize for ParentHandle {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if !is_parent_handle(&self.0) {
            return Err(serde::ser::Error::custom(PARENT_HANDLE_SHAPE));
        }
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ParentHandle {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let handle = String::deserialize(deserializer)?;
        Self::parse(&handle).ok_or_else(|| D::Error::custom(PARENT_HANDLE_SHAPE))
    }
}

const PARENT_HANDLE_SHAPE: &str = "a parent handle has 22 to 256 characters of [A-Za-z0-9._~-]";

/// XIT-154: `fill` values travel in the modal load's GET query (`fill[name]=`), so no key
/// may look like a secret. Checked when serialized only.
#[allow(clippy::ref_option)]
fn ser_fill<S: Serializer>(
    fill: &Option<BTreeMap<String, serde_json::Value>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    if let Some(key) = fill
        .iter()
        .flat_map(BTreeMap::keys)
        .find(|key| crate::looks_secret(key))
    {
        return Err(serde::ser::Error::custom(crate::secret::refused(
            "form fill key",
            key,
        )));
    }
    fill_keys::serialize(fill, serializer)
}

/// `$defs/plainText` `maxLength`.
pub(crate) const MAX_PLAIN_TEXT: usize = 4000;

/// `common.schema.json#/$defs/icon`: `^[a-z0-9]+([:-][a-z0-9]+)*$`, at most 128 characters.
pub(crate) fn is_icon(icon: &str) -> bool {
    icon.len() <= 128
        && !icon.is_empty()
        && icon.split([':', '-']).all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// `common.schema.json#/$defs/plainText` for a title: not empty, at most [`MAX_PLAIN_TEXT`]
/// characters.
pub(crate) fn is_title(text: &str) -> bool {
    !text.is_empty() && text.chars().count() <= MAX_PLAIN_TEXT
}

checked_string!(ser_icon, de_icon, is_icon, "icon token");
checked_string!(
    ser_title,
    de_title,
    is_title,
    "title (plain text, 1 to 4000 characters)"
);

#[allow(clippy::ref_option)]
pub(crate) fn ser_opt_icon<S: Serializer>(
    value: &Option<String>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match value {
        Some(icon) => ser_icon(icon, serializer),
        None => serializer.serialize_none(),
    }
}

pub(crate) fn de_opt_icon<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    struct Icon(#[serde(deserialize_with = "de_icon")] String);
    Ok(Option::<Icon>::deserialize(deserializer)?.map(|Icon(icon)| icon))
}

/// `$defs/componentName`: `^[A-Z][A-Za-z0-9]*$`, at most 128 characters.
pub(crate) fn is_component_name(name: &str) -> bool {
    name.len() <= 128
        && name.bytes().next().is_some_and(|b| b.is_ascii_uppercase())
        && name.bytes().all(|b| b.is_ascii_alphanumeric())
}

#[allow(clippy::ref_option)]
fn ser_endpoint_opt<S: Serializer>(
    endpoint: &Option<String>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match endpoint {
        Some(path) if !is_endpoint(path) => Err(serde::ser::Error::custom(format!(
            "endpoint `{}` is not a plain path",
            path.escape_debug()
        ))),
        _ => endpoint.serialize(serializer),
    }
}

fn de_endpoint_opt<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let path = String::deserialize(deserializer)?;
    if is_endpoint(&path) {
        Ok(Some(path))
    } else {
        Err(serde::de::Error::custom(format!(
            "endpoint `{}` is not a plain path",
            path.escape_debug()
        )))
    }
}

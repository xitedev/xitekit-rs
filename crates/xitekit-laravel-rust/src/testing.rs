//! Test helpers for xitekit pages on laravel-rust's testing client (feature `testing`).
//!
//! Every xitekit page is the Inertia component `Xitekit`, which lives in the renderer package
//! (`@xitedev/xitekit`), not in the application's `resources/js/pages`. laravel-rust's
//! `TestResponse::assert_inertia().component("Xitekit")` checks for a page file there as soon as
//! the directory exists, so it fails for every xitekit page. [`AssertXitekit::assert_xitekit`]
//! checks the component without that file, plus what tells xitekit pages apart: the `kind`,
//! `preset` and `id` of `props.schema`.
//!
//! ```no_run
//! use laravel::testing::MakesHttpRequests;
//! use xitekit_laravel_rust::testing::{AssertXitekit, inertia_visit};
//!
//! # async fn test(app: laravel::Application) {
//! inertia_visit(app.get("/login"), "")
//!     .await
//!     .assert_xitekit()
//!     .kind("form")
//!     .preset("auth.login")
//!     .id("auth.login");
//! # }
//! ```
//!
//! Enable it for tests only:
//!
//! ```toml
//! [dev-dependencies]
//! xitekit-laravel-rust = { git = "https://github.com/xitedev/xitekit-rs", rev = "<commit>", features = ["testing"] }
//! ```

use laravel::inertia::{AssertablePage, PageObject};
use laravel::testing::{TestRequest, TestResponse};
use serde_json::Value;

pub mod cases;
#[cfg(feature = "model-options")]
mod database;
mod export_file;

#[cfg(feature = "model-options")]
pub use database::{TEST_DATABASE_URL, TestDatabase, TestEngine};

/// A fake [`OtpSender`](crate::phone::OtpSender) for tests (D109 item 5): it records what would
/// be sent and delivers nothing. It is only compiled with the `testing` feature, and with
/// `APP_ENV=production` it records nothing and fails every send, so it can never stand in for a
/// real sender in production.
#[derive(Debug, Clone, Default)]
pub struct FakeOtpSender {
    sent: std::sync::Arc<std::sync::Mutex<Vec<crate::phone::OtpMessage>>>,
}

impl FakeOtpSender {
    /// An empty fake.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Every message so far, oldest first.
    #[must_use]
    pub fn sent(&self) -> Vec<crate::phone::OtpMessage> {
        self.sent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// The codes so far, oldest first: number and purpose, without notices (messages without
    /// a code) and never the code itself, as a phone case's `effects.sms` lists them (D111).
    #[must_use]
    pub fn codes(&self) -> Vec<(String, crate::phone::Purpose)> {
        self.sent()
            .into_iter()
            .filter(|message| message.code.is_some())
            .map(|message| (message.number, message.purpose))
            .collect()
    }

    /// The code of the latest message to `number`, if it carried one.
    #[must_use]
    pub fn last_code(&self, number: &str) -> Option<String> {
        self.sent()
            .into_iter()
            .rev()
            .find(|message| message.number == number)
            .and_then(|message| message.code)
    }

    /// Record a code to `number` as if one had been sent, for a test control that sends where
    /// an application must not (D227).
    pub fn record_code(&self, number: &str, purpose: crate::phone::Purpose) {
        self.sent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(crate::phone::OtpMessage {
                number: number.to_owned(),
                code: Some("000000".to_owned()),
                purpose,
                locale: "en".to_owned(),
            });
    }

    /// Forget every message.
    pub fn clear(&self) {
        self.sent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }
}

impl crate::phone::OtpSender for FakeOtpSender {
    async fn send(&self, message: crate::phone::OtpMessage) -> Result<(), String> {
        if laravel::config().app.env.is_production() {
            return Err("the test fake sends nothing in production".into());
        }
        self.sent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(message);
        Ok(())
    }
}

/// `assert_xitekit()` on laravel-rust's [`TestResponse`].
pub trait AssertXitekit {
    /// Assert that the response is a xitekit page: an Inertia page (the JSON of an Inertia
    /// visit, or the page data of a first visit's HTML document) whose component is `Xitekit`.
    /// Unlike `assert_inertia().component("Xitekit")`, it needs no `Xitekit` page file in
    /// `resources/js/pages`.
    ///
    /// # Panics
    ///
    /// When the response is not an Inertia page (with its status and body, and a hint for a
    /// `409` asset-version conflict), or the component is not `Xitekit`.
    #[track_caller]
    fn assert_xitekit(&self) -> XitekitPage;
}

impl AssertXitekit for TestResponse {
    #[track_caller]
    fn assert_xitekit(&self) -> XitekitPage {
        let status = self.status();
        if status.as_u16() == 409 {
            panic!(
                "expected a xitekit page, but the response is a 409 asset-version conflict \
                 (`X-Inertia-Location: {}`): an Inertia visit must send the current asset \
                 version as `X-Inertia-Version` (here `{}`); see `inertia_visit`",
                self.header("x-inertia-location").unwrap_or_default(),
                self.header("x-inertia-version").unwrap_or_default(),
            );
        }
        let body = self.text();
        let is_page =
            self.header("x-inertia").is_some() || body.contains(r#"type="application/json">"#);
        assert!(
            is_page,
            "expected a xitekit page, but the response is not an Inertia page: status {status}\n\n{}",
            excerpt(&body)
        );
        XitekitPage::from_body(&body)
    }
}

/// The xitekit page of a response, for assertions on its schema; see [`AssertXitekit`].
#[derive(Clone)]
pub struct XitekitPage {
    page: AssertablePage,
}

impl std::fmt::Debug for XitekitPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("XitekitPage")
            .field("url", &self.page().url)
            .field(
                "schema",
                &self.schema().and_then(|schema| schema.get("kind")),
            )
            .finish_non_exhaustive()
    }
}

impl XitekitPage {
    /// The page in a response body: Inertia JSON, or an HTML document with the page data.
    ///
    /// # Panics
    ///
    /// When the body holds no Inertia page, or its component is not `Xitekit`.
    #[track_caller]
    #[must_use]
    pub fn from_body(body: &str) -> Self {
        let page = AssertablePage::from_body(body);
        let component = page.page().component.as_str();
        assert!(
            component == xitekit_core::XITEKIT_COMPONENT,
            "expected the Inertia component `{}`, but it's `{component}`\n\n{}",
            xitekit_core::XITEKIT_COMPONENT,
            props_of(&page)
        );
        Self { page }
    }

    /// Assert `props.schema.kind`, such as `form`, `table` or `dashboard`.
    ///
    /// # Panics
    ///
    /// When the page has no `schema` (a partial reload carries only `data` and `errors`), or
    /// another kind.
    #[track_caller]
    pub fn kind(&self, expected: &str) -> &Self {
        self.schema_key("kind", Some(expected))
    }

    /// Assert `props.schema.preset`, such as `auth.login`; see [`no_preset`](Self::no_preset)
    /// for a form without one.
    ///
    /// # Panics
    ///
    /// When the schema has no preset or another one.
    #[track_caller]
    pub fn preset(&self, expected: &str) -> &Self {
        self.schema_key("preset", Some(expected))
    }

    /// Assert that `props.schema` has no `preset`.
    ///
    /// # Panics
    ///
    /// When it has one.
    #[track_caller]
    pub fn no_preset(&self) -> &Self {
        self.schema_key("preset", None)
    }

    /// Assert `props.schema.id`, such as `auth.login` or `admin.items`.
    ///
    /// # Panics
    ///
    /// When the schema has another id.
    #[track_caller]
    pub fn id(&self, expected: &str) -> &Self {
        self.schema_key("id", Some(expected))
    }

    /// `props.schema`, when the page has it.
    #[must_use]
    pub fn schema(&self) -> Option<&Value> {
        self.page.page().props.get("schema")
    }

    /// The page object: component, props, `url`, asset `version`.
    #[must_use]
    pub fn page(&self) -> &PageObject {
        self.page.page()
    }

    /// The page as laravel-rust's [`AssertablePage`], for its prop assertions (`has`,
    /// `where_`, `missing`, ...). It does not check page files, and cannot reload the page.
    #[must_use]
    pub fn inertia(&self) -> &AssertablePage {
        &self.page
    }

    #[track_caller]
    fn schema_key(&self, key: &str, expected: Option<&str>) -> &Self {
        let Some(schema) = self.schema() else {
            panic!(
                "expected a xitekit page with `props.schema`, but it has none (a partial reload \
                 carries only `data` and `errors`)\n\n{}",
                props_of(&self.page)
            );
        };
        let actual = schema.get(key).and_then(Value::as_str);
        assert!(
            actual == expected,
            "expected `props.schema.{key}` {}, but it's {}\n\n{}",
            describe(expected),
            describe(actual),
            props_of(&self.page)
        );
        self
    }
}

/// `request` as an Inertia visit: `X-Inertia: true`, `X-Inertia-Version: version`,
/// `X-Requested-With: XMLHttpRequest` and the `Accept` of Inertia's client.
///
/// Pass the asset version the application answers with (`inertia::Middleware::version`, or by
/// default the hash of `public/build/manifest.json`, `""` without a build). A visit with
/// another version, or without the header, is a stale client to Inertia: a `GET` gets `409`
/// with `X-Inertia-Location` (`docs/laravel-rust-gaps.md`, gap 15). The page of a first visit
/// carries the version (`assert_xitekit().page().version`).
pub fn inertia_visit(request: TestRequest, version: &str) -> TestRequest {
    request
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", version)
        .header("X-Requested-With", "XMLHttpRequest")
        .header("Accept", "text/html, application/xhtml+xml")
}

fn describe(value: Option<&str>) -> String {
    value.map_or_else(|| "absent".to_owned(), |value| format!("`{value}`"))
}

/// The props of `page`, pretty-printed and shortened, for a failure message.
fn props_of(page: &AssertablePage) -> String {
    let props = Value::Object(page.page().props.clone());
    excerpt(&serde_json::to_string_pretty(&props).unwrap_or_default())
}

fn excerpt(text: &str) -> String {
    const LIMIT: usize = 4000;
    match text.char_indices().nth(LIMIT) {
        Some((end, _)) => format!("{}\n... ({} more bytes)", &text[..end], text.len() - end),
        None => text.to_owned(),
    }
}

/// Assert that none of `needles` (a unique marker per record the actor must not see: another
/// tenant's name, number or e-mail) appears anywhere in the response: the body and every header
/// name and value (a `Permissions-Policy` without its feature names, a CSP without its nonce).
/// Each text is searched as sent and decoded: JSON string escapes (`\u0042`,
/// `\/`), HTML entities (an Inertia first load embeds the page in an attribute) and percent
/// encoding (a `Location`). Use it in the denial tests of every resource (XIT-158,
/// `docs/security.md`): actor A asks for B's key, option, tag, upload or notification, and
/// nothing of B comes back.
///
/// A `303` can flash data (a toast naming the record) that only the next page shows: follow it
/// and check that page too.
///
/// ```no_run
/// use laravel::testing::MakesHttpRequests;
/// use xitekit_laravel_rust::testing::assert_no_leak;
///
/// # async fn test(app: laravel::Application) {
/// let response = app.get("/admin/items/99").header("X-Xitekit", "1").await;
/// response.assert_status(404);
/// assert_no_leak(&response, &["Other tenant's item", "B-0099"]);
/// # }
/// ```
///
/// # Panics
///
/// When a needle is found (naming the needle and where, not the whole body), or a needle is
/// empty (it would match everything).
#[track_caller]
pub fn assert_no_leak(response: &TestResponse, needles: &[&str]) {
    assert_no_leak_in(response, response.text(), needles);
}

/// The part of a header value the leak scan searches: the allowlists of a `Permissions-Policy`
/// without its feature names (`microphone=()` is not a leaked `phone`), a CSP without its
/// random `'nonce-…'` sources, an `X-Request-Id` without an ID laravel-rust made up (32 random
/// hex digits, which hold a short needle such as `1200` now and then), any other header whole.
fn scanned_header(name: &str, value: &str) -> String {
    match name {
        "permissions-policy" => value
            .split(',')
            .map(|entry| entry.split_once('=').map_or("", |(_, allowlist)| allowlist))
            .collect::<Vec<_>>()
            .join(", "),
        "content-security-policy" | "content-security-policy-report-only" => value
            .split(' ')
            .filter(|token| !token.starts_with("'nonce-"))
            .collect::<Vec<_>>()
            .join(" "),
        "x-request-id"
            if value.len() == 32
                && value
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) =>
        {
            String::new()
        }
        _ => value.to_owned(),
    }
}

/// [`assert_no_leak`] over `body` in place of the response's own body (a case runner's view
/// without the parts a case excludes), and the response's headers.
#[track_caller]
pub(crate) fn assert_no_leak_in(response: &TestResponse, body: String, needles: &[&str]) {
    let mut texts = vec![("the body".to_owned(), body)];
    for (name, value) in response.headers() {
        let value = scanned_header(name.as_str(), &String::from_utf8_lossy(value.as_bytes()));
        texts.push((format!("the header `{name}`"), format!("{name}: {value}")));
    }
    let texts: Vec<(String, Vec<String>)> = texts
        .into_iter()
        .map(|(place, text)| (place, decoded(&text)))
        .collect();
    for needle in needles {
        assert!(!needle.is_empty(), "an empty needle matches every response");
        for (place, forms) in &texts {
            assert!(
                !forms.iter().any(|text| text.contains(needle)),
                "{place} leaks `{needle}` (status {})",
                response.status()
            );
        }
    }
}

/// `text` as sent, and decoded as JSON strings, HTML entities and percent encoding, in every
/// order that matters for a page embedded in HTML or a URL.
fn decoded(text: &str) -> Vec<String> {
    let mut forms = vec![text.to_owned()];
    let html = html_unescape(text);
    forms.push(percent_decode(text));
    forms.push(percent_decode(&html));
    for source in [text, html.as_str()] {
        forms.extend(json_strings(source));
    }
    forms.push(html);
    forms
}

/// Every string of `text` read as JSON (keys and values), or of each JSON value embedded in it
/// (`data-page="{..}"`), joined.
fn json_strings(text: &str) -> Option<String> {
    json_texts(text, false).map(|texts| {
        let mut out = String::new();
        for text in texts {
            out.push_str(&text);
            out.push('\n');
        }
        out
    })
}

/// The strings (keys included) and integers of `text` read as JSON: the whole text when it is
/// one JSON value, else every object or array embedded in it (an Inertia `data-page`, a value
/// followed by stray bytes), outermost only. Duplicate keys keep every value; with
/// `skip_ignored` the `ignored` list of any `meta` object is left out (it echoes the client's
/// own input). `None` when nothing in `text` is JSON.
pub(crate) fn json_texts(text: &str, skip_ignored: bool) -> Option<Vec<String>> {
    if let Some(texts) = whole_json_texts(text, skip_ignored) {
        return Some(texts);
    }
    let mut out = Vec::new();
    let mut found = false;
    let mut from = 0;
    while let Some(offset) = text[from..].find(['{', '[']) {
        let start = from + offset;
        let mut stream =
            serde_json::Deserializer::from_str(&text[start..]).into_iter::<serde::de::IgnoredAny>();
        let parsed = matches!(stream.next(), Some(Ok(_)));
        let end = start + stream.byte_offset();
        if parsed && let Some(texts) = whole_json_texts(&text[start..end], skip_ignored) {
            out.extend(texts);
            found = true;
            from = end;
        } else {
            from = start + 1;
        }
    }
    found.then_some(out)
}

/// The texts of `text` when all of it is one JSON value.
pub(crate) fn whole_json_texts(text: &str, skip_ignored: bool) -> Option<Vec<String>> {
    use serde::de::DeserializeSeed;
    let mut out = Vec::new();
    let mut deserializer = serde_json::Deserializer::from_str(text);
    Texts {
        out: &mut out,
        skip_ignored,
        in_meta: false,
    }
    .deserialize(&mut deserializer)
    .ok()?;
    deserializer.end().ok()?;
    Some(out)
}

/// Collects strings and integers of a JSON value as it streams, so duplicate keys keep every
/// value.
struct Texts<'o> {
    out: &'o mut Vec<String>,
    skip_ignored: bool,
    in_meta: bool,
}

impl<'de> serde::de::DeserializeSeed<'de> for Texts<'_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> serde::de::Visitor<'de> for Texts<'_> {
    type Value = ();

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("any JSON value")
    }

    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E>(self, value: i64) -> Result<(), E> {
        self.out.push(value.to_string());
        Ok(())
    }

    fn visit_u64<E>(self, value: u64) -> Result<(), E> {
        self.out.push(value.to_string());
        Ok(())
    }

    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }

    fn visit_str<E>(self, value: &str) -> Result<(), E> {
        self.out.push(value.to_owned());
        Ok(())
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while seq
            .next_element_seed(Texts {
                out: &mut *self.out,
                skip_ignored: self.skip_ignored,
                in_meta: false,
            })?
            .is_some()
        {}
        Ok(())
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map.next_key::<String>()? {
            if self.skip_ignored && self.in_meta && key == "ignored" {
                map.next_value::<serde::de::IgnoredAny>()?;
                continue;
            }
            let in_meta = key == "meta";
            self.out.push(key);
            map.next_value_seed(Texts {
                out: &mut *self.out,
                skip_ignored: self.skip_ignored,
                in_meta,
            })?;
        }
        Ok(())
    }
}

fn html_unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find(';').filter(|end| *end <= 10);
        let decoded = end.and_then(|end| {
            let entity = &rest[1..end];
            let char = match entity {
                "quot" => Some('"'),
                "amp" => Some('&'),
                "apos" => Some('\''),
                "lt" => Some('<'),
                "gt" => Some('>'),
                _ => entity
                    .strip_prefix("#x")
                    .or_else(|| entity.strip_prefix("#X"))
                    .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                    .or_else(|| entity.strip_prefix('#').and_then(|dec| dec.parse().ok()))
                    .and_then(char::from_u32),
            };
            char.map(|char| (char, end))
        });
        match decoded {
            Some((char, end)) => {
                out.push(char);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = |at: usize| {
            bytes
                .get(at)
                .and_then(|byte| char::from(*byte).to_digit(16))
                .and_then(|digit| u8::try_from(digit).ok())
        };
        match (bytes[index], hex(index + 1), hex(index + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push(high * 16 + low);
                index += 3;
            }
            (b'+', _, _) => {
                out.push(b' ');
                index += 1;
            }
            (byte, _, _) => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Headers that differ between any two answers: the clock and per-request ids.
const VOLATILE_HEADERS: &[&str] = &["date", "x-request-id", "x-trace-id"];

/// Assert that two responses are the same answer: status, body byte for byte, and every header
/// (names and values) except the clock and request ids; `set-cookie` is compared by cookie
/// names only, since session ids differ per request. The per-response CSP nonce of
/// [`SecurityHeaders`](crate::SecurityHeaders) is masked in the headers and the body first.
/// Use it to show that a key outside the actor's scope is answered exactly as a key that does
/// not exist (XIT-158).
///
/// # Panics
///
/// When the status, the body or a header differ.
#[track_caller]
pub fn assert_same_answer(denied: &TestResponse, unknown: &TestResponse) {
    assert_eq!(
        denied.status(),
        unknown.status(),
        "out of scope and unknown answer different statuses"
    );
    let (denied_nonces, unknown_nonces) = (csp_nonces(denied), csp_nonces(unknown));
    assert_eq!(
        masked(&denied.text(), &denied_nonces),
        masked(&unknown.text(), &unknown_nonces),
        "out of scope and unknown answer different bodies"
    );
    assert_eq!(
        comparable_headers(denied, &denied_nonces),
        comparable_headers(unknown, &unknown_nonces),
        "out of scope and unknown answer different headers"
    );
}

/// The nonces of the response's `Content-Security-Policy` headers (`'nonce-<value>'`); only
/// a long random one (16 or more letters and digits) is masked, so a short value can never
/// hide a real difference.
fn csp_nonces(response: &TestResponse) -> Vec<String> {
    response
        .headers()
        .get_all("content-security-policy")
        .iter()
        .filter_map(|policy| policy.to_str().ok())
        .flat_map(|policy| policy.split("'nonce-").skip(1))
        .filter_map(|rest| rest.split_once('\'').map(|(nonce, _)| nonce.to_owned()))
        .filter(|nonce| nonce.len() >= 16 && nonce.bytes().all(|byte| byte.is_ascii_alphanumeric()))
        .collect()
}

fn masked(text: &str, nonces: &[String]) -> String {
    nonces.iter().fold(text.to_owned(), |text, nonce| {
        text.replace(nonce.as_str(), "{nonce}")
    })
}

fn comparable_headers(response: &TestResponse, nonces: &[String]) -> Vec<(String, String)> {
    let mut headers: Vec<(String, String)> = response
        .headers()
        .iter()
        .filter(|(name, _)| !VOLATILE_HEADERS.contains(&name.as_str()))
        .map(|(name, value)| {
            let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
            let value = if name == "set-cookie" {
                value.split('=').next().unwrap_or_default().to_owned()
            } else {
                masked(&value, nonces)
            };
            (name.as_str().to_owned(), value)
        })
        .collect();
    headers.sort();
    headers
}

/// Assert that `source` serves the `async_select` field `field` (feature `model-options`): the
/// source is well formed ([`ModelOptions::problem`](crate::options::ModelOptions::problem)),
/// follows the field's `search` exactly (unless it uses `search_with`), and reads exactly the
/// field's `dependsOn` names.
///
/// # Panics
///
/// On the first mismatch, naming it.
#[cfg(feature = "model-options")]
#[track_caller]
pub fn assert_field_source(field: &xitekit_core::Field, source: &crate::options::ModelOptions) {
    if let Some(problem) = source.problem() {
        panic!(
            "the options source of `{}` is broken: {problem}",
            field.name
        );
    }
    assert_eq!(
        field.field_type,
        xitekit_core::FieldType::AsyncSelect,
        "`{}` is not an `async_select` field",
        field.name
    );
    assert_eq!(
        field.tree == Some(true),
        source.is_tree(),
        "the options source of `{}` and the field disagree on `tree` (a tree source needs a `tree: true` field, and back)",
        field.name
    );
    if source.has_custom_search() {
        // `search_with` replaces the column match; `enabled` and `minLength` still come from
        // the source's spec and must agree with the field's.
        let gate = |spec: Option<&xitekit_core::SearchSpec>| {
            spec.map(|spec| (spec.enabled, spec.min_length.unwrap_or(0)))
        };
        assert_eq!(
            gate(field.search.as_ref()),
            gate(source.search_declaration()),
            "the options source of `{}` gates its custom search differently from the field's `search` (`enabled`, `minLength`)",
            field.name
        );
    } else {
        assert_eq!(
            field.search.as_ref(),
            source.search_declaration(),
            "the options source of `{}` does not follow the field's `search`",
            field.name
        );
    }
    let mut declared: Vec<&str> = field
        .depends_on
        .iter()
        .flatten()
        .map(String::as_str)
        .collect();
    let mut read = source.dependency_names();
    declared.sort_unstable();
    read.sort_unstable();
    assert_eq!(
        declared, read,
        "the options source of `{}` reads other `dependsOn` values than the field declares",
        field.name
    );
}

/// Assert that `source` can serve an async filter (feature `model-options`): it is well formed
/// and depends on no field (a filter sends no `values[name]`).
///
/// # Panics
///
/// On the first mismatch, naming it.
#[cfg(feature = "model-options")]
#[track_caller]
pub fn assert_filter_source(filter: &xitekit_core::Filter, source: &crate::options::ModelOptions) {
    if let Some(problem) = source.problem() {
        panic!(
            "the options source of filter `{}` is broken: {problem}",
            filter.name
        );
    }
    assert_eq!(
        filter.filter_type,
        xitekit_core::FilterType::AsyncSelect,
        "filter `{}` is not an `async_select` filter",
        filter.name
    );
    assert!(
        !source.is_tree(),
        "the options source of filter `{}` is a tree, which a filter cannot draw",
        filter.name
    );
    assert!(
        source.dependency_names().is_empty(),
        "the options source of filter `{}` depends on fields, which a filter cannot send",
        filter.name
    );
}

/// Assert that the tree source `source` answers correctly on the current data (feature
/// `model-options`; run inside the application, after seeding): the tree queries run on the
/// base (an aliased base, an unqualified join or a column of another table fails here instead
/// of in production), no tree scope column, key or value is `NULL` in a scoped row, the value
/// is unique within the scope, and the tree key is unique in the whole table.
///
/// # Panics
///
/// On the first problem, naming it; on a database error.
#[cfg(feature = "model-options")]
pub async fn assert_tree_source(source: &crate::options::ModelOptions) {
    if let Some(problem) = source.problem() {
        panic!("the tree source is broken: {problem}");
    }
    match source.tree_integrity().await {
        Ok(None) => {}
        Ok(Some(problem)) => panic!("the tree source would answer wrongly: {problem}"),
        Err(error) => panic!("the tree source could not be checked: {error}"),
    }
}

/// One development MCP server call (D248, feature `dev-mcp`) as the stdio server runs it, with
/// the run-time lock `XITEKIT_DEV_MCP` taken as open, so tests need not change the process
/// environment. The environment lock still holds: the application's `APP_ENV` must be `local`
/// or `testing`. Run it inside `Application::scope`. The answer is the tool's
/// `structuredContent`, or its error text.
///
/// # Errors
///
/// Returns the tool error's text.
#[cfg(feature = "dev-mcp")]
pub async fn dev_mcp_call(
    application: &laravel::Application,
    tool: &str,
    arguments: serde_json::Value,
) -> Result<serde_json::Value, String> {
    crate::dev_mcp::call_unlocked(application, tool, arguments).await
}

/// A signed media signer that honours `minutes` past the 15-minute clamp, for a conformance
/// suite's negative control only (D171: a URL configured to live 20 minutes must still be
/// refused after 15). Never in an application.
#[must_use]
pub fn unclamped_signed_media(minutes: u32) -> crate::SignedMedia {
    crate::SignedMedia::unclamped(minutes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panic_message(f: impl FnOnce() + std::panic::UnwindSafe) -> String {
        let error = std::panic::catch_unwind(f).expect_err("panics");
        error
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| error.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_default()
    }

    const LOGIN: &str = r#"{"component":"Xitekit","props":{"schema":{"kind":"form","preset":"auth.login","id":"auth.login"},"errors":{}},"url":"/login","version":""}"#;

    #[test]
    fn a_xitekit_page_passes_its_assertions() {
        let page = XitekitPage::from_body(LOGIN);
        page.kind("form").preset("auth.login").id("auth.login");
        assert_eq!(page.page().url, "/login");
        assert_eq!(page.schema().unwrap()["kind"], "form");
        page.inertia().has("errors");

        let html = format!(
            r#"<html><body><script data-page="app" type="application/json">{}</script></body></html>"#,
            LOGIN.replace('/', "\\/")
        );
        XitekitPage::from_body(&html)
            .kind("form")
            .preset("auth.login");

        let table = r#"{"component":"Xitekit","props":{"schema":{"kind":"table","id":"admin.items"},"data":{}},"url":"/x","version":"1"}"#;
        XitekitPage::from_body(table)
            .kind("table")
            .id("admin.items")
            .no_preset();
    }

    #[test]
    fn failures_say_what_differs() {
        let message = panic_message(|| {
            XitekitPage::from_body(LOGIN).kind("table");
        });
        assert!(
            message.contains("expected `props.schema.kind` `table`, but it's `form`"),
            "{message}"
        );
        assert!(message.contains("\"preset\": \"auth.login\""), "{message}");

        let message = panic_message(|| {
            XitekitPage::from_body(LOGIN).no_preset();
        });
        assert!(
            message.contains("absent, but it's `auth.login`"),
            "{message}"
        );

        let message = panic_message(|| {
            XitekitPage::from_body(LOGIN).id("auth.forgot");
        });
        assert!(
            message.contains("`props.schema.id` `auth.forgot`"),
            "{message}"
        );

        let other = r#"{"component":"Welcome","props":{},"url":"/","version":""}"#;
        let message = panic_message(|| {
            let _ = XitekitPage::from_body(other);
        });
        assert!(
            message.contains("expected the Inertia component `Xitekit`, but it's `Welcome`"),
            "{message}"
        );

        let partial =
            r#"{"component":"Xitekit","props":{"data":{},"errors":{}},"url":"/x","version":""}"#;
        let message = panic_message(|| {
            XitekitPage::from_body(partial).kind("table");
        });
        assert!(message.contains("partial reload"), "{message}");

        let message = panic_message(|| {
            let _ = XitekitPage::from_body(r#"{"message":"Not Found"}"#);
        });
        assert!(message.contains("valid Inertia page"), "{message}");
    }

    #[test]
    fn long_props_are_shortened() {
        let long = "x".repeat(10_000);
        let shortened = excerpt(&long);
        assert!(shortened.len() < 4100);
        assert!(shortened.ends_with("(6000 more bytes)"));
        assert_eq!(excerpt("short"), "short");
    }

    #[test]
    fn leak_search_reads_policy_values_but_not_their_names() {
        let permissions = super::scanned_header(
            "permissions-policy",
            "camera=(), microphone=(), payment=(self \"https://tenant-b.example\")",
        );
        assert!(!permissions.contains("phone"));
        assert!(permissions.contains("tenant-b"));
        let generated = super::scanned_header("x-request-id", "00f1200ab3c4d5e6f7a8b9c0d1e2f3a4");
        assert_eq!(generated, "");
        // An ID of any other shape is scanned whole.
        for id in ["order-1200", "00F1200AB3C4D5E6F7A8B9C0D1E2F3A4", "1200"] {
            assert_eq!(super::scanned_header("x-request-id", id), id);
        }
        let csp = super::scanned_header(
            "content-security-policy",
            "default-src 'self'; script-src 'self' 'nonce-B0002xyz'; connect-src https://tenant-b.example",
        );
        assert!(!csp.contains("B0002"));
        assert!(csp.contains("tenant-b"));
    }

    #[test]
    fn leak_search_decodes_the_usual_encodings() {
        let marker = "Bravo secret / B-0002";
        for sent in [
            r#"{"message":"Bravo secret \/ B-0002"}"#,
            r#"{"message":"Bravo secret \u002F B\u002d0002"}"#,
            r#"<div data-page="{&quot;t&quot;:&quot;Bravo secret &#x2F; B-0002&quot;}">"#,
            "/next?name=Bravo%20secret%20%2F%20B-0002",
            "/next?name=Bravo+secret+%2F+B-0002",
        ] {
            assert!(
                super::decoded(sent)
                    .iter()
                    .any(|form| form.contains(marker)),
                "{sent}"
            );
        }
        assert!(
            !super::decoded("{\"message\":\"Not Found\"}")
                .iter()
                .any(|form| form.contains(marker))
        );
    }
}

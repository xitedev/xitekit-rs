//! Server search of the command palette (D79): `xk.palette` settings, the request
//! `GET /_xk/palette?q=&module=&cursor=` and its answer.
//!
//! The server answers every request it cannot use with `{modules: []}`, never a 4xx:
//! [`PaletteRequest::parse`] returns `None` for those, and [`PaletteResponse::empty`] is the
//! answer. Results come only from what the actor may open, matched only on values the actor
//! sees unmasked, re-scoped on every page; the adapter seals cursors to the actor, the module
//! and the term.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::common::ClientAction;

/// Most code points of a palette term (D79).
pub const MAX_PALETTE_TERM: usize = 200;
/// Most modules in one answer.
pub const MAX_PALETTE_MODULES: usize = 20;
/// Most results in one module.
pub const MAX_PALETTE_RESULTS: usize = 50;
/// Most characters of a palette cursor.
pub const MAX_PALETTE_CURSOR: usize = 512;
/// The default `minLength` of a palette term.
pub const DEFAULT_PALETTE_MIN_LENGTH: u8 = 2;

/// `xk.palette` (`shared-props.schema.json#/$defs/paletteSettings`, D79), sent on `app` layout
/// pages only: `search: true` turns on the server search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct PaletteSettings {
    /// Whether the renderer calls `GET /_xk/palette`.
    pub search: bool,
    /// Least code points of the trimmed term, 1 to 10 (default 2). Checked when serialized
    /// and read.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "ser_min_length",
        deserialize_with = "de_min_length"
    )]
    pub min_length: Option<u8>,
}

impl PaletteSettings {
    /// Server search on, with the default minimum term length.
    #[must_use]
    pub fn search() -> Self {
        Self {
            search: true,
            min_length: None,
        }
    }

    /// Server search off.
    #[must_use]
    pub fn off() -> Self {
        Self {
            search: false,
            min_length: None,
        }
    }

    /// Least code points of the term, 1 to 10.
    #[must_use]
    pub fn min_length(mut self, length: u8) -> Self {
        self.min_length = Some(length);
        self
    }

    /// The minimum term length in effect.
    #[must_use]
    pub fn effective_min_length(&self) -> u8 {
        self.min_length.unwrap_or(DEFAULT_PALETTE_MIN_LENGTH)
    }
}

#[allow(clippy::ref_option, clippy::trivially_copy_pass_by_ref)]
fn ser_min_length<S: serde::Serializer>(
    length: &Option<u8>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match length {
        Some(length) if !(1..=10).contains(length) => Err(serde::ser::Error::custom(format!(
            "palette minLength {length} is outside 1 to 10"
        ))),
        Some(length) => serializer.serialize_u8(*length),
        None => serializer.serialize_none(),
    }
}

fn de_min_length<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u8>, D::Error> {
    let length = Option::<u8>::deserialize(deserializer)?;
    match length {
        Some(length) if !(1..=10).contains(&length) => Err(serde::de::Error::custom(format!(
            "palette minLength {length} is outside 1 to 10"
        ))),
        length => Ok(length),
    }
}

/// Whether `cursor` is a palette cursor (`[A-Za-z0-9._~-]{1,512}`).
#[must_use]
pub fn is_palette_cursor(cursor: &str) -> bool {
    (1..=MAX_PALETTE_CURSOR).contains(&cursor.len())
        && cursor
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-'))
}

/// The decoded query of `GET /_xk/palette` (`paletteRequest`, D79): the trimmed term and, for
/// the next page of one module, the module and its cursor (both or neither). Its `Debug`
/// shows neither the term nor the cursor (`q` may hold personal data).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    deny_unknown_fields,
    try_from = "PaletteRequestWire"
)]
#[non_exhaustive]
pub struct PaletteRequest {
    /// The term, trimmed of Unicode White_Space, 1 to 200 code points, no control character.
    pub q: String,
    /// The module of a next-page request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    /// The cursor of a next-page request, as the server issued it (open it before use).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PaletteRequestWire {
    q: String,
    #[serde(default)]
    module: Option<String>,
    #[serde(default)]
    cursor: Option<String>,
}

impl TryFrom<PaletteRequestWire> for PaletteRequest {
    type Error = String;

    fn try_from(wire: PaletteRequestWire) -> Result<Self, String> {
        Self::checked(wire.q, wire.module, wire.cursor, 1)
            .ok_or_else(|| "not a palette request (D79)".to_owned())
    }
}

impl PaletteRequest {
    /// Read the raw query string. `None` for everything the server answers with
    /// `{modules: []}` (D79 item 2): no `q`, a term that is blank, shorter than `min_length`
    /// code points, longer than 200 or with a control character, `module` without `cursor` or
    /// the reverse, a malformed module or cursor. Unknown parameters are ignored; the first
    /// occurrence of a parameter counts.
    ///
    /// ```
    /// use xitekit_core::PaletteRequest;
    ///
    /// let request = PaletteRequest::parse("q=%20alpha%20", 2).unwrap();
    /// assert_eq!(request.q, "alpha");
    /// assert!(PaletteRequest::parse("q=a", 2).is_none());
    /// assert!(PaletteRequest::parse("q=alpha&module=orders", 2).is_none());
    /// ```
    #[must_use]
    pub fn parse(query: &str, min_length: u8) -> Option<Self> {
        let (mut q, mut module, mut cursor) = (None, None, None);
        for (name, value) in crate::query::split_query(query).take(crate::query::MAX_QUERY_PAIRS) {
            let slot = match name.as_str() {
                "q" => &mut q,
                "module" => &mut module,
                "cursor" => &mut cursor,
                _ => continue,
            };
            if slot.is_none() {
                *slot = Some(value);
            }
        }
        Self::checked(q?, module, cursor, usize::from(min_length.max(1)))
    }

    fn checked(
        q: String,
        module: Option<String>,
        cursor: Option<String>,
        min_length: usize,
    ) -> Option<Self> {
        let q = q.trim().to_owned();
        if q.chars().any(char::is_control) {
            return None;
        }
        let length = q.chars().count();
        if length < min_length || length > MAX_PALETTE_TERM {
            return None;
        }
        match (&module, &cursor) {
            (None, None) => {}
            (Some(module), Some(cursor))
                if crate::is_identifier(module) && is_palette_cursor(cursor) => {}
            _ => return None,
        }
        Some(Self { q, module, cursor })
    }

    /// Whether this asks for the next page of one module.
    #[must_use]
    pub fn is_next_page(&self) -> bool {
        self.module.is_some()
    }
}

/// One palette result (`paletteResult`, D79): plain text from values the actor sees unmasked,
/// and a same-origin link or a named client event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct PaletteResult {
    /// Identifier, unique within its module.
    #[serde(
        serialize_with = "crate::common::ser_identifier",
        deserialize_with = "crate::common::de_identifier"
    )]
    pub id: String,
    /// Title.
    #[serde(
        serialize_with = "crate::common::ser_title",
        deserialize_with = "crate::common::de_title"
    )]
    pub title: String,
    /// Subtitle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    /// Icon token.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::common::ser_opt_icon",
        deserialize_with = "crate::common::de_opt_icon"
    )]
    pub icon: Option<String>,
    /// What choosing it does; a URL target re-authorizes on visit.
    pub action: ClientAction,
}

impl PaletteResult {
    /// A result that visits `url`.
    pub fn link(
        id: impl Into<String>,
        title: impl Into<String>,
        url: impl Into<crate::LocalHref>,
    ) -> Self {
        Self::new(id, title, ClientAction::Url(url.into()))
    }

    /// A result with its action.
    pub fn new(id: impl Into<String>, title: impl Into<String>, action: ClientAction) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            icon: None,
            action,
        }
    }

    /// Subtitle (plain text the actor sees unmasked).
    #[must_use]
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Icon token.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }
}

/// One group of results (`paletteModule`, D79).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct PaletteModule {
    /// Identifier, unique in the answer; the `module` of a next-page request.
    #[serde(
        serialize_with = "crate::common::ser_identifier",
        deserialize_with = "crate::common::de_identifier"
    )]
    pub id: String,
    /// Heading.
    #[serde(
        serialize_with = "crate::common::ser_title",
        deserialize_with = "crate::common::de_title"
    )]
    pub title: String,
    /// Icon token.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::common::ser_opt_icon",
        deserialize_with = "crate::common::de_opt_icon"
    )]
    pub icon: Option<String>,
    /// Results in display order, at most 50.
    pub items: Vec<PaletteResult>,
    /// The cursor of the next page; `None` (absent) or `Some(None)` (`null`) on the last page.
    #[serde(
        default,
        deserialize_with = "crate::serde_util::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub cursor: Option<Option<String>>,
}

impl PaletteModule {
    /// A module with its results.
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        items: impl IntoIterator<Item = PaletteResult>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon: None,
            items: items.into_iter().collect(),
            cursor: None,
        }
    }

    /// Icon token.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// The cursor of the next page (sealed by the adapter).
    #[must_use]
    pub fn cursor(mut self, cursor: impl Into<String>) -> Self {
        self.cursor = Some(Some(cursor.into()));
        self
    }
}

/// The answer of `GET /_xk/palette` (`paletteResponse`, D79), checked when serialized and
/// read: at most 20 modules with unique ids, at most 50 results each with unique ids, valid
/// cursors. A module without results is left out when serialized.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(
    rename_all = "camelCase",
    deny_unknown_fields,
    try_from = "PaletteWire"
)]
#[non_exhaustive]
pub struct PaletteResponse {
    /// Modules in display order.
    pub modules: Vec<PaletteModule>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PaletteWire {
    modules: Vec<PaletteModule>,
}

impl PaletteResponse {
    /// `{modules: []}`: the answer to every request the server cannot use.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Add a module.
    #[must_use]
    pub fn module(mut self, module: PaletteModule) -> Self {
        self.modules.push(module);
        self
    }

    fn check<'a>(modules: impl IntoIterator<Item = &'a PaletteModule>) -> Result<(), String> {
        let mut ids = BTreeSet::new();
        for (count, module) in modules.into_iter().enumerate() {
            if count >= MAX_PALETTE_MODULES {
                return Err(format!("palette: more than {MAX_PALETTE_MODULES} modules"));
            }
            if !ids.insert(module.id.as_str()) {
                return Err(format!("palette: duplicate module id `{}`", module.id));
            }
            if module.items.len() > MAX_PALETTE_RESULTS {
                return Err(format!(
                    "palette module `{}`: more than {MAX_PALETTE_RESULTS} results",
                    module.id
                ));
            }
            if module
                .cursor
                .as_ref()
                .and_then(Option::as_deref)
                .is_some_and(|cursor| !is_palette_cursor(cursor))
            {
                return Err(format!("palette module `{}`: malformed cursor", module.id));
            }
            let mut results = BTreeSet::new();
            for result in &module.items {
                if !results.insert(result.id.as_str()) {
                    return Err(format!(
                        "palette module `{}`: duplicate result id `{}`",
                        module.id, result.id
                    ));
                }
                if result.subtitle.as_deref().is_some_and(|subtitle| {
                    subtitle.chars().count() > crate::common::MAX_PLAIN_TEXT
                }) {
                    return Err(format!("palette result `{}`: subtitle too long", result.id));
                }
            }
        }
        Ok(())
    }
}

impl TryFrom<PaletteWire> for PaletteResponse {
    type Error = String;

    fn try_from(wire: PaletteWire) -> Result<Self, String> {
        Self::check(&wire.modules)?;
        Ok(Self {
            modules: wire.modules,
        })
    }
}

impl Serialize for PaletteResponse {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let sent: Vec<&PaletteModule> = self
            .modules
            .iter()
            .filter(|module| !module.items.is_empty())
            .collect();
        Self::check(sent.iter().copied()).map_err(serde::ser::Error::custom)?;
        #[derive(Serialize)]
        struct Wire<'a> {
            modules: Vec<&'a PaletteModule>,
        }
        Wire { modules: sent }.serialize(serializer)
    }
}

impl std::fmt::Debug for PaletteRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PaletteRequest")
            .field("q", &"<redacted>")
            .field("module", &self.module)
            .field("cursor", &self.cursor.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

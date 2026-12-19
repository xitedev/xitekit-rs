//! Search declaration (`search.schema.json`). The SQL driver's condition lives in the
//! adapter (`xitekit_laravel_rust::search`); an `engine` driver (D124) only proposes candidate
//! keys that the server re-reads through SQL with the actor's scope and filters.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::serde_util::wire_enum;

wire_enum! {
    /// Search mode.
    pub enum SearchMode {
        /// Tokens, LIKE across fields.
        Hybrid = "hybrid",
        /// Whole term with `=`.
        Exact = "exact",
        /// Caller-supplied LIKE pattern on root fields.
        Strict = "strict",
    }
}

wire_enum! {
    /// Search driver (D124).
    pub enum SearchDriver {
        /// Search in the same SELECT as scope and filters (the default).
        Sql = "sql",
        /// An external full-text engine proposes candidate keys and their rank; the server
        /// re-reads them through SQL with scope and filters.
        Engine = "engine",
    }
}

wire_enum! {
    /// Per-field normalizer.
    pub enum SearchNormalizer {
        /// Keep 0-9.
        Digits = "digits",
        /// Keep ASCII letters and digits, uppercased.
        AlnumUpper = "alnum_upper",
    }
}

wire_enum! {
    /// Per-field match strategy.
    pub enum SearchStrategy {
        /// `%term%`.
        Like = "like",
        /// `term%`.
        Prefix = "prefix",
        /// Engine full-text index.
        FullText = "full_text",
    }
}

/// Related columns searched through `EXISTS`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct SearchRelation {
    /// Relation path.
    pub path: String,
    /// Fields of the relation.
    pub fields: Vec<String>,
}

impl SearchRelation {
    /// Search `fields` of the relation at `path` (`brand` with `name` searches `brand.name`).
    pub fn new(
        path: impl Into<String>,
        fields: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            path: path.into(),
            fields: fields.into_iter().map(Into::into).collect(),
        }
    }
}

/// SearchSpec of a table or async select.
///
/// An `engine` driver (D124) searches in hybrid mode over `fields` and `relations` only;
/// serializing or reading a spec that pairs it with another control fails:
///
/// ```
/// use xitekit_core::SearchSpec;
///
/// let spec = SearchSpec::fields(["name", "sku"]).engine();
/// assert!(spec.is_engine());
/// assert_eq!(serde_json::to_value(&spec).unwrap()["driver"], "engine");
///
/// let broken = SearchSpec::fields(["name"]).allowlist(["name"]).engine();
/// assert!(serde_json::to_value(&broken).is_err());
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
// `remote = "Self"`: the derives become inherent functions wrapped by the checked impls below.
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct SearchSpec {
    /// Search on or off.
    pub enabled: bool,
    /// Driver; absent is `sql`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver: Option<SearchDriver>,
    /// Default mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<SearchMode>,
    /// Allow `strict=1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strict_toggle: Option<bool>,
    /// Placeholder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    /// Root fields searched with LIKE.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Vec<String>>,
    /// Root fields compared with `=`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exact: Option<Vec<String>>,
    /// Relations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relations: Option<Vec<SearchRelation>>,
    /// Keys accepted as `search[key]=`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowlist: Option<Vec<String>>,
    /// Digits also match the primary key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_exact: Option<bool>,
    /// Commas split into OR fragments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_by_comma: Option<bool>,
    /// Minimum term length in code points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_length: Option<u32>,
    /// Normalizers by field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize: Option<BTreeMap<String, SearchNormalizer>>,
    /// Strategies by field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategy: Option<BTreeMap<String, SearchStrategy>>,
    /// D247: fold the accents of Latin letters on both sides ([`fold_accents`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fold_accents: Option<bool>,
}

impl SearchSpec {
    /// Search over `fields` with the default mode.
    pub fn fields(fields: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            enabled: true,
            fields: Some(fields.into_iter().map(Into::into).collect()),
            ..Self::default()
        }
    }

    /// D247: also fold the accents of Latin letters (`é` matches `e`); Cyrillic `й ї ё ў` never
    /// fold. The application compares both sides through [`fold_accents`] (or a database
    /// function that passes the `search/fold` vectors).
    #[must_use]
    pub fn fold_accents(mut self, fold: bool) -> Self {
        self.fold_accents = Some(fold);
        self
    }

    /// Whether accents fold (D247; default off).
    #[must_use]
    pub fn folds_accents(&self) -> bool {
        self.fold_accents == Some(true)
    }

    /// Add a searched relation.
    #[must_use]
    pub fn relation(mut self, relation: SearchRelation) -> Self {
        self.relations.get_or_insert_with(Vec::new).push(relation);
        self
    }

    /// Keys accepted as `search[key]=`, each declared in `fields`, `exact` or a relation.
    #[must_use]
    pub fn allowlist(mut self, keys: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.allowlist = Some(keys.into_iter().map(Into::into).collect());
        self
    }

    /// D124: search through an external engine ([`SearchDriver::Engine`]): hybrid over
    /// `fields` and `relations` only. The engine indexes only what every actor of the table may
    /// search: a table refuses a field or relation path that is not one of its columns (so a
    /// dotted path), or whose column is gated, masked, revealable or derived from sensitive
    /// columns.
    #[must_use]
    pub fn engine(mut self) -> Self {
        self.driver = Some(SearchDriver::Engine);
        self
    }

    /// Trimmed terms shorter than `min` Unicode code points add no constraint.
    #[must_use]
    pub fn min_length(mut self, min: u32) -> Self {
        self.min_length = Some(min);
        self
    }

    /// Search off: `search=`, `search[key]=` and `strict=` are ignored as `disabled`.
    #[must_use]
    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }

    /// Whether the driver is [`SearchDriver::Engine`].
    #[must_use]
    pub fn is_engine(&self) -> bool {
        self.driver == Some(SearchDriver::Engine)
    }

    /// Whether a cleaned `search=` term ([`crate::TableQuery`]'s `search.term`) adds a
    /// constraint: search is on, the term is not empty and has at least `minLength` code points.
    #[must_use]
    pub fn applies(&self, term: &str) -> bool {
        let min = self
            .min_length
            .map_or(0, |min| usize::try_from(min).unwrap_or(usize::MAX));
        self.enabled && !term.is_empty() && term.chars().count() >= min
    }

    /// The declaration rules `search.schema.json` states for an `engine` driver (D124): hybrid
    /// mode over `fields` and `relations` only, at least one of them while enabled.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if !self.is_engine() {
            return None;
        }
        let refused = [
            (
                !matches!(self.mode, None | Some(SearchMode::Hybrid)),
                "a mode other than `hybrid`",
            ),
            (self.strict_toggle == Some(true), "`strictToggle`"),
            (self.exact.is_some(), "`exact`"),
            (self.allowlist.is_some(), "`allowlist`"),
            // Absent, not merely false: the schema's `then` makes these keys false schemas.
            (self.key_exact.is_some(), "`keyExact`"),
            (self.split_by_comma == Some(true), "`splitByComma`"),
            (self.normalize.is_some(), "`normalize`"),
            (self.strategy.is_some(), "`strategy`"),
        ];
        if let Some((_, what)) = refused.iter().find(|(used, _)| *used) {
            return Some(format!(
                "search: the `engine` driver searches in hybrid mode over `fields` and `relations` only, not with {what}"
            ));
        }
        let nothing = self.fields.as_ref().is_none_or(Vec::is_empty)
            && self.relations.as_ref().is_none_or(Vec::is_empty);
        (self.enabled && nothing)
            .then(|| "search: an enabled `engine` driver needs `fields` or `relations`".to_owned())
    }

    /// Placeholder.
    #[must_use]
    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    /// The rule JSON Schema cannot express (the spec's `searchSpecProblems`): every key of
    /// `allowlist`, `normalize` and `strategy` is declared in `fields`, `exact` or a relation
    /// (`path.field`). The first undeclared key, if any.
    #[must_use]
    pub fn undeclared_key(&self) -> Option<String> {
        let mut declared: Vec<String> = self
            .fields
            .iter()
            .chain(self.exact.iter())
            .flatten()
            .cloned()
            .collect();
        for relation in self.relations.iter().flatten() {
            declared.extend(
                relation
                    .fields
                    .iter()
                    .map(|field| format!("{}.{field}", relation.path)),
            );
        }
        let keys = self
            .allowlist
            .iter()
            .flatten()
            .chain(self.normalize.iter().flat_map(BTreeMap::keys))
            .chain(self.strategy.iter().flat_map(BTreeMap::keys));
        keys.into_iter()
            .find(|key| !declared.contains(key))
            .cloned()
    }
}

impl Serialize for SearchSpec {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        SearchSpec::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for SearchSpec {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let spec = SearchSpec::deserialize(deserializer)?;
        match spec.problem() {
            Some(problem) => Err(serde::de::Error::custom(problem)),
            None => Ok(spec),
        }
    }
}

/// Whether `c` is a letter of the Latin script (Script=Latin, the blocks that hold it).
fn is_latin(c: char) -> bool {
    c.is_ascii_alphabetic()
        || matches!(u32::from(c),
            0x00AA | 0x00BA
            | 0x00C0..=0x00D6
            | 0x00D8..=0x00F6
            | 0x00F8..=0x024F
            | 0x0250..=0x02AF
            | 0x1D00..=0x1D25
            | 0x1D2C..=0x1D5C
            | 0x1D62..=0x1D65
            | 0x1D6B..=0x1D77
            | 0x1D79..=0x1DBE
            | 0x1E00..=0x1EFF
            | 0x2071 | 0x207F
            | 0x2090..=0x209C
            | 0x212A | 0x212B | 0x2132 | 0x214E
            | 0x2160..=0x2188
            | 0x2C60..=0x2C7F
            | 0xA722..=0xA787
            | 0xA78B..=0xA7FF
            | 0xAB30..=0xAB5A
            | 0xAB5C..=0xAB64
            | 0xFB00..=0xFB06
            | 0xFF21..=0xFF3A
            | 0xFF41..=0xFF5A)
}

/// D247 item 3: `text` with the accents of Latin letters folded: decomposed (NFD), every
/// nonspacing mark that follows a Latin base letter removed, recomposed (NFC). Marks after any
/// other base stay, so `й Й ї Ї ё Ё ў Ў` never fold; letters without a canonical decomposition
/// (`ø`, `ł`, `đ`, `ß`, `æ`) stay. Apply it after the case folding of Q9, to both the term and
/// the stored text.
///
/// ```
/// use xitekit_core::fold_accents;
///
/// assert_eq!(fold_accents("Café"), "Cafe");
/// assert_eq!(fold_accents("Łódź"), "Łodz");
/// assert_eq!(fold_accents("Гайка Їжак Ёлка Ўзбек"), "Гайка Їжак Ёлка Ўзбек");
/// ```
#[must_use]
pub fn fold_accents(text: &str) -> String {
    use unicode_normalization::UnicodeNormalization as _;
    use unicode_normalization::char::is_combining_mark;

    let mut out = String::with_capacity(text.len());
    let mut latin_base = false;
    for c in text.nfd() {
        if is_combining_mark(c) {
            if !latin_base {
                out.push(c);
            }
            continue;
        }
        latin_base = is_latin(c);
        out.push(c);
    }
    out.nfc().collect()
}

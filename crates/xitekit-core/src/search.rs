//! Search declaration (`search.schema.json`). Only the declaration is covered; the SQL search
//! driver (§8.14) is deferred.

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
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct SearchSpec {
    /// Search on or off.
    pub enabled: bool,
    /// Driver (`sql`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver: Option<String>,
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

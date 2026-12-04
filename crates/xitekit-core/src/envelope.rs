//! The Inertia page object (`envelope.schema.json`).

use serde::{Deserialize, Serialize};

use crate::number::checked;

/// Minimal Inertia page object. Adapters build it; this type is for tests and clients.
/// Extra protocol keys (`flash`, `deferredProps`, ...) are allowed and kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Envelope {
    /// Page component.
    pub component: String,
    /// Page props.
    #[serde(serialize_with = "checked")]
    pub props: serde_json::Map<String, serde_json::Value>,
    /// Request path and query.
    pub url: String,
    /// Asset version; empty when unversioned.
    pub version: String,
    /// Other protocol keys.
    #[serde(flatten, serialize_with = "checked")]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

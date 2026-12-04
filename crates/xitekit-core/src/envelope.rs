//! The Inertia page object (`envelope.schema.json`).

use serde::{Deserialize, Serialize};

/// Minimal Inertia page object. Adapters build it; this type is for tests and clients.
/// Extra protocol keys (`flash`, `deferredProps`, ...) are allowed and kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope {
    /// Page component.
    pub component: String,
    /// Page props.
    pub props: serde_json::Map<String, serde_json::Value>,
    /// Request path and query.
    pub url: String,
    /// Asset version; empty when unversioned.
    pub version: String,
    /// Other protocol keys.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

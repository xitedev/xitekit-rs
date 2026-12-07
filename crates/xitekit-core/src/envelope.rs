//! The Inertia page object (`envelope.schema.json`).

use serde::ser::Error as _;
use serde::{Deserialize, Serialize, Serializer};

use crate::number::checked;

/// The keys [`Envelope`] writes from its own fields, never from `extra`.
const OWN_KEYS: [&str; 4] = ["component", "props", "url", "version"];

/// Minimal Inertia page object. Adapters build it; this type is for tests and clients.
/// Extra protocol keys (`flash`, `deferredProps`, ...) are allowed and kept; `extra` holding
/// `component`, `props`, `url` or `version` fails to serialize, since it would write the key
/// twice.
///
/// The `url` of a `Xitekit` page is same-origin (`page.schema.json`,
/// [`check_local_href`](crate::check_local_href)): such an envelope with another `url` fails to
/// serialize and to read.
#[derive(Debug, Clone, PartialEq, Deserialize)]
// `remote = "Self"`: the derived `Deserialize` becomes an inherent function, wrapped by the
// checked impl.
#[serde(remote = "Self", rename_all = "camelCase")]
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

impl<'de> serde::Deserialize<'de> for Envelope {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let envelope = Envelope::deserialize(deserializer)?;
        if envelope.component == crate::page::XITEKIT_COMPONENT
            || envelope.component == crate::page::XITEKIT_ERROR_COMPONENT
        {
            crate::check_local_href(&envelope.url).map_err(serde::de::Error::custom)?;
        }
        Ok(envelope)
    }
}

impl Serialize for Envelope {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Out<'a> {
            component: &'a str,
            #[serde(serialize_with = "checked")]
            props: &'a serde_json::Map<String, serde_json::Value>,
            url: &'a str,
            version: &'a str,
            #[serde(flatten, serialize_with = "checked")]
            extra: &'a serde_json::Map<String, serde_json::Value>,
        }
        if self.component == crate::page::XITEKIT_COMPONENT {
            crate::check_local_href(&self.url).map_err(S::Error::custom)?;
        }
        // A key of the envelope itself in `extra` would be written twice, and a JSON parser
        // keeps the last one: `extra.url` would replace the checked `url`.
        if let Some(key) = OWN_KEYS.iter().find(|key| self.extra.contains_key(**key)) {
            return Err(S::Error::custom(format!(
                "`{key}` is a field of the envelope, not an extra key"
            )));
        }
        Out {
            component: &self.component,
            props: &self.props,
            url: &self.url,
            version: &self.version,
            extra: &self.extra,
        }
        .serialize(serializer)
    }
}

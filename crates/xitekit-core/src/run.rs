//! Bulk action runs (`command.schema.json#/$defs/runRequest`, `runStarted`, `runProgress`,
//! §8.3.1, §8.3.2): `POST {endpoint}/actions/{key}` starts a run on the stored selection,
//! `GET {endpoint}/actions/runs/{runId}` reports its progress.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::command::Command;
use crate::common::LockedState;
use crate::number::safe_u64;
use crate::table::Table;

/// A run id: 1 to 64 characters of `A-Z a-z 0-9 _ -` (`runStarted.runId`), so it is one plain
/// path segment of `{endpoint}/actions/runs/{runId}`. Checked when it is built, read and written.
/// A server's run ids are unguessable, at least 128 bits from a CSPRNG (`docs/security.md`,
/// D132): build them with `xitekit_laravel_rust::new_run_id`, never from a counter or a time.
///
/// ```
/// use xitekit_core::RunId;
///
/// assert!(RunId::new("run_01HX").is_some());
/// assert!(RunId::new("../etc").is_none());
/// assert!(RunId::new("").is_none());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RunId(String);

impl RunId {
    /// `id` when it is a run id.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Option<Self> {
        let id = id.into();
        is_run_id(&id).then_some(Self(id))
    }

    /// The id.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for RunId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn is_run_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

impl Serialize for RunId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if !is_run_id(&self.0) {
            return Err(serde::ser::Error::custom(
                "run id breaks `^[A-Za-z0-9_-]{1,64}$`",
            ));
        }
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for RunId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(String::deserialize(deserializer)?)
            .ok_or_else(|| serde::de::Error::custom("run id breaks `^[A-Za-z0-9_-]{1,64}$`"))
    }
}

/// The body of `POST {endpoint}/actions/{key}` (`command.schema.json#/$defs/runRequest`). It
/// names no rows: the run takes the selection stored for this table and actor
/// ([`crate::SelectedRows`]). `fields` are the values of the action's parameter form, to be
/// validated like any form input (`422` with their keys).
///
/// The type follows the schema (`additionalProperties: false`), so a body with `keys` or
/// `filter` does not deserialize. A server ignores such keys instead (the schema's
/// description, the spec's `access/locked-selection`): read the body with
/// [`RunRequest::from_body`], as the adapter's `run_request` does.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct RunRequest {
    /// Parameter values.
    #[serde(serialize_with = "crate::number::checked")]
    pub fields: Map<String, Value>,
    /// Run in the background (answer with the run id only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<bool>,
    /// Locked state handle, returned unchanged. Read with [`LockedState::read`]: a malformed
    /// one does not fail the body, it fails to resolve (D66 item 8).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::common::read_locked"
    )]
    pub state: Option<LockedState>,
}

impl RunRequest {
    /// Read a request body as a server does: keys other than `fields`, `background` and `state`
    /// (a forged `keys` list, a `filter`) are dropped, never applied.
    ///
    /// ```
    /// use xitekit_core::RunRequest;
    ///
    /// let body = serde_json::json!({"fields": {}, "keys": [3, 6], "filter": {"team": 20}});
    /// assert!(serde_json::from_value::<RunRequest>(body.clone()).is_err());
    /// let run = RunRequest::from_body(body).unwrap();
    /// assert!(run.fields.is_empty());
    /// ```
    ///
    /// # Errors
    ///
    /// When the body is not an object, or `fields`, `background` or `state` break the schema.
    pub fn from_body(body: Value) -> Result<Self, serde_json::Error> {
        let Value::Object(mut map) = body else {
            return serde_json::from_value(body);
        };
        map.retain(|key, _| matches!(key.as_str(), "fields" | "background" | "state"));
        serde_json::from_value(Value::Object(map))
    }
}

/// Progress of a run (`command.schema.json#/$defs/runProgress`). `failed` counts rows the
/// per-row policy refused or the handler failed on. Counts are safe integers on the wire.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct RunProgress {
    /// Rows done (succeeded or failed).
    #[serde(serialize_with = "safe_u64")]
    pub done: u64,
    /// Rows in the run.
    #[serde(serialize_with = "safe_u64")]
    pub total: u64,
    /// Rows refused or failed.
    #[serde(serialize_with = "safe_u64")]
    pub failed: u64,
    /// The run is over.
    pub finished: bool,
}

impl RunProgress {
    /// `done` of `total` rows, `failed` of them refused or failed.
    #[must_use]
    pub fn new(done: u64, total: u64, failed: u64, finished: bool) -> Self {
        Self {
            done,
            total,
            failed,
            finished,
        }
    }
}

/// The answer of `POST {endpoint}/actions/{key}` (`command.schema.json#/$defs/runStarted`): the
/// run id, and for a foreground run its final progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[non_exhaustive]
pub struct RunStarted {
    /// Run id.
    pub run_id: RunId,
    /// Final progress of a foreground run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<RunProgress>,
}

impl RunStarted {
    /// A background run.
    #[must_use]
    pub fn background(run_id: RunId) -> Self {
        Self {
            run_id,
            progress: None,
        }
    }

    /// A foreground run that is over.
    #[must_use]
    pub fn finished(run_id: RunId, progress: RunProgress) -> Self {
        Self {
            run_id,
            progress: Some(progress),
        }
    }
}

impl Table {
    /// The bulk action `key` the actor is sent (visible, every permission resolved and held), the
    /// target of `POST {endpoint}/actions/{key}`. Call it on the table as authorized.
    #[must_use]
    pub fn bulk_action(&self, key: &str) -> Option<&Command> {
        self.actions
            .iter()
            .flatten()
            .find(|command| command.key == key && command.is_visible())
    }
}

/// The broadcast event of run progress (D82), with a [`RunProgress`] payload.
pub const RUN_PROGRESS_EVENT: &str = "xk.run.progress";

impl RunId {
    /// The private channel of this run's progress (D82), `private-xk.run.{runId}` on the wire
    /// (a Laravel-style broadcaster names it `xk.run.{runId}` and adds the prefix). Authorize
    /// it only for the actor and login session that started the run. Broadcast
    /// [`RUN_PROGRESS_EVENT`] when the counts change (at most about four a second) and once
    /// with `finished: true`; polling stays the authority.
    ///
    /// ```
    /// let id = xitekit_core::RunId::new("run_01HX").unwrap();
    /// assert_eq!(id.channel(), "private-xk.run.run_01HX");
    /// ```
    #[must_use]
    pub fn channel(&self) -> String {
        format!("private-xk.run.{}", self.0)
    }
}

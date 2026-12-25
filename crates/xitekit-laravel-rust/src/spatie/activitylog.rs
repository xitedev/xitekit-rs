//! Change-log writes (D249 items 1 to 5) through [`spatie_activitylog`]: the PHP package's
//! v5 `activity_log` table, written by spatie's observers inside the model write's
//! transaction, read back by [`crate::change_log`].
//!
//! A model opts in with [`ChangeLogged`] and the [`change_logged!`](crate::change_logged)
//! macro (one declaration), and one registration, `spatie_activitylog::observe::<Item>`:
//!
//! ```ignore
//! use xitekit_laravel_rust::spatie::activitylog::ChangeLogged;
//!
//! #[laravel::model(morph = "item")]
//! struct Item { id: i64, name: String, team_id: i64, api_token: String }
//!
//! impl ChangeLogged for Item {
//!     const SECRET: &'static [&'static str] = &["vault_code"];
//!     fn change_log_scope(&self) -> serde_json::Map<String, serde_json::Value> {
//!         serde_json::Map::from_iter([("team_id".into(), self.team_id.into())])
//!     }
//! }
//! xitekit_laravel_rust::change_logged!(Item);
//!
//! // In the application's events setup:
//! // spatie_activitylog::observe::<Item>(events);
//! ```
//!
//! What an entry holds: the attributes that changed (all of them on `created` and
//! `deleted`) without `created_at` and `updated_at`; no value of a secret attribute, in any
//! form, only its name in `properties.xitekit.secretChanged`; no attribute whose value is not
//! a JSON scalar unless [`ChangeLogged::JSON`] names it (then its canonical JSON text with every
//! secret-named member dropped); `properties.xitekit.origin` from
//! [`crate::change_log::current_origin`] and the scope snapshot of
//! [`ChangeLogged::change_log_scope`]. The subject type is the model's morph name: give it in
//! `#[model(morph = "..")]`, never a type path, so PHP and Rust agree.
//!
//! Writes that bypass the model (bulk query updates, raw SQL) write nothing; log them with
//! [`record`], which applies the same rules.

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};
pub use spatie_activitylog::{ActivityDraft, ActivityModel, Error as ActivityError, LogOptions};
use xitekit_core::{canonical_json, change_log_name, change_log_secret};

use crate::change_log::current_origin;

/// Opt a model into the change log (D249 item 1). Implement it, then call
/// [`change_logged!`](crate::change_logged) for the model.
pub trait ChangeLogged: spatie_activitylog::Model {
    /// Secret attributes beyond those secret by name ([`change_log_secret`]): never stored.
    /// A name cannot be made non-secret.
    const SECRET: &'static [&'static str] = &[];
    /// Attributes whose value is not a JSON scalar (JSON, array, object columns) that are
    /// logged anyway, as canonical JSON text without secret-named members.
    const JSON: &'static [&'static str] = &[];
    /// Attributes left out of the log, beyond `created_at` and `updated_at`.
    const IGNORE: &'static [&'static str] = &[];
    /// The log the model's entries go to (the `log_name` column), which
    /// [`ChangeLog::log`](crate::change_log::ChangeLog::log) reads by. Without it, the
    /// package's `default_log_name`. Either must be a D250 name ([`change_log_name`]) to be read
    /// by `ChangeLog::log`; a `LOG` that is not one is refused when the entry is written, the
    /// configured default is not checked.
    const LOG: Option<&'static str> = None;

    /// The scope snapshot written into `properties.xitekit.scope` (D249 item 7.3): the scope
    /// columns of the record, such as `{"team_id": 10}`, so an entry of a deleted record stays
    /// visible to the actors of its scope. Empty by default (then it is not written).
    fn change_log_scope(&self) -> Map<String, Value> {
        Map::new()
    }
}

/// The log options of a [`ChangeLogged`] model: every attribute, only dirty ones on update,
/// nothing when nothing changed, without `created_at`, `updated_at` and [`ChangeLogged::IGNORE`].
pub fn log_options<M: ChangeLogged>() -> LogOptions {
    let options = LogOptions::defaults()
        .log_all()
        .log_only_dirty()
        .dont_log_empty_changes()
        .log_except(
            ["created_at", "updated_at"]
                .into_iter()
                .chain(M::IGNORE.iter().copied()),
        );
    match M::LOG {
        Some(name) => options.use_log_name(name),
        None => options,
    }
}

/// The before-logging hook of a [`ChangeLogged`] model: secrets out, non-scalars out or
/// canonical, origin and scope in.
///
/// # Errors
///
/// A [`ChangeLogged::LOG`] that is not a D250 name ([`change_log_name`],
/// D250): nothing is written, so the write fails.
pub fn prepare<M: ChangeLogged>(
    model: &M,
    activity: &mut ActivityDraft,
    event: &str,
) -> spatie_activitylog::Result<()> {
    check_log::<M>()?;
    let secret_changed = clean(&mut activity.attribute_changes, event, M::SECRET, M::JSON);
    let mut xitekit = Map::new();
    xitekit.insert("v".into(), json!(1));
    xitekit.insert("origin".into(), json!(current_origin().as_str()));
    if !secret_changed.is_empty() {
        xitekit.insert(
            "secretChanged".into(),
            Value::Array(secret_changed.into_iter().map(Value::String).collect()),
        );
    }
    let scope = model.change_log_scope();
    if !scope.is_empty() {
        xitekit.insert("scope".into(), Value::Object(scope));
    }
    activity
        .properties
        .insert("xitekit".into(), Value::Object(xitekit));
    Ok(())
}

fn check_log<M: ChangeLogged>() -> spatie_activitylog::Result<()> {
    match M::LOG {
        Some(name) if !change_log_name(name) => Err(refused("log", name)),
        _ => Ok(()),
    }
}

fn refused(what: &str, name: &str) -> ActivityError {
    ActivityError::Framework(laravel::Error::msg(format!(
        "change log: the {what} name {name:?} is not lower-case letters, digits and `_`, starting with a letter, at most 64 characters (D250)"
    )))
}

/// D249 item 3 on `changes` (`{attributes?, old?}`): the names of the secret attributes that
/// changed (or, on `created` and `deleted`, are not null), sorted.
fn clean(
    changes: &mut Map<String, Value>,
    event: &str,
    secret: &[&str],
    json: &[&str],
) -> BTreeSet<String> {
    let is_secret = |name: &str| secret.contains(&name) || change_log_secret(name);
    let mut changed = BTreeSet::new();
    let old = changes
        .get("old")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let new = changes
        .get("attributes")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for name in old.keys().chain(new.keys()) {
        if !is_secret(name) {
            continue;
        }
        let before = old.get(name).unwrap_or(&Value::Null);
        let after = new.get(name).unwrap_or(&Value::Null);
        let logged = match event {
            "updated" => before != after,
            _ => !before.is_null() || !after.is_null(),
        };
        if logged {
            changed.insert(name.clone());
        }
    }
    for side in ["old", "attributes"] {
        let Some(Value::Object(values)) = changes.get_mut(side) else {
            continue;
        };
        let names: Vec<String> = values.keys().cloned().collect();
        for name in names {
            if is_secret(&name) {
                values.remove(&name);
                continue;
            }
            let value = &values[&name];
            if json.contains(&name.as_str()) {
                // A declared JSON attribute may reach the draft as its text: parse it, so its
                // secret members are dropped too; text that is not JSON is not logged.
                let parsed = match value {
                    Value::String(text) => serde_json::from_str::<Value>(text).ok(),
                    Value::Null => continue,
                    other => Some(other.clone()),
                };
                match parsed {
                    Some(parsed) => {
                        let kept = Value::String(canonical_json(&without_secrets(&parsed)));
                        values.insert(name, kept);
                    }
                    None => {
                        values.remove(&name);
                    }
                }
            } else if value.is_object() || value.is_array() {
                values.remove(&name);
            }
        }
    }
    changed
}

/// `value` without any member whose name is secret, at any depth.
fn without_secrets(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(name, _)| !change_log_secret(name))
                .map(|(name, value)| (name.clone(), without_secrets(value)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(without_secrets).collect()),
        other => other.clone(),
    }
}

/// Log a write that bypassed the model (a bulk update, raw SQL) by the rules of a
/// [`ChangeLogged`] model `M` (D249 item 1): `old` and `new` are the record's attributes
/// before and after (`created`: `old` empty; `deleted`: `new` empty), of the record of morph
/// name `M::META.morph` with key `key`. Only changed attributes are kept on `updated`;
/// nothing is written when none changed. Any other `event` is the application's own (name it
/// with [`ChangeLog::event`](crate::change_log::ChangeLog::event)); with `old` and `new` empty
/// it is a note without changes. Call it inside the write's transaction.
///
/// # Errors
///
/// A database error from the insert. An own event or a [`ChangeLogged::LOG`] that is not
/// lower-case letters, digits and `_` ([`change_log_name`], D250) is refused before anything
/// is written.
pub async fn record<M: ChangeLogged>(
    log: &spatie_activitylog::ActivityLog,
    key: impl ToString,
    event: &str,
    old: Map<String, Value>,
    new: Map<String, Value>,
    scope: Map<String, Value>,
) -> spatie_activitylog::Result<Option<i64>> {
    let own = !matches!(event, "created" | "updated" | "deleted");
    if own && !change_log_name(event) {
        return Err(refused("event", event));
    }
    check_log::<M>()?;
    let skip =
        |name: &str| ["created_at", "updated_at"].contains(&name) || M::IGNORE.contains(&name);
    let mut before: Map<String, Value> = old.into_iter().filter(|(n, _)| !skip(n)).collect();
    let mut after: Map<String, Value> = new.into_iter().filter(|(n, _)| !skip(n)).collect();
    if event == "updated" {
        after.retain(|name, value| before.get(name) != Some(value));
        before.retain(|name, _| after.contains_key(name));
        if after.is_empty() {
            return Ok(None);
        }
    }
    let mut changes = Map::new();
    if event != "created" {
        changes.insert("old".into(), Value::Object(before));
    }
    if event != "deleted" {
        changes.insert("attributes".into(), Value::Object(after));
    }
    let secret_changed = clean(&mut changes, event, M::SECRET, M::JSON);
    // The three events of D249 keep their sides even when empty; a note stores no changes.
    if own {
        changes.retain(|_, side| side.as_object().is_none_or(|side| !side.is_empty()));
    }
    let mut xitekit = Map::new();
    xitekit.insert("v".into(), json!(1));
    xitekit.insert("origin".into(), json!(current_origin().as_str()));
    if !secret_changed.is_empty() {
        xitekit.insert(
            "secretChanged".into(),
            Value::Array(secret_changed.into_iter().map(Value::String).collect()),
        );
    }
    if !scope.is_empty() {
        xitekit.insert("scope".into(), Value::Object(scope));
    }
    let mut activity = log.activity();
    if let Some(name) = M::LOG {
        activity = activity.in_log(name);
    }
    activity
        .performed_on(spatie_activitylog::ModelRef::new(M::META.morph, key))
        .event(event)
        .with_changes(changes)
        .with_properties(Map::from_iter([("xitekit".into(), Value::Object(xitekit))]))
        .log(event)
        .await
}

/// Implement spatie's `ActivityModel` for a [`ChangeLogged`] model (the orphan rule rules out a
/// blanket impl): `change_logged!(Item);`.
#[macro_export]
macro_rules! change_logged {
    ($model:ty) => {
        impl $crate::spatie::activitylog::ActivityModel for $model {
            fn get_activitylog_options(&self) -> $crate::spatie::activitylog::LogOptions {
                $crate::spatie::activitylog::log_options::<$model>()
            }

            fn before_activity_logged(
                &self,
                activity: &mut $crate::spatie::activitylog::ActivityDraft,
                event: &str,
            ) -> ::std::result::Result<(), $crate::spatie::activitylog::ActivityError> {
                $crate::spatie::activitylog::prepare(self, activity, event)
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_leave_only_their_names() {
        let mut changes = json!({
            "old": {"name": "A", "api_token": "tok-1", "price": "1.00"},
            "attributes": {"name": "B", "api_token": "tok-2", "price": "1.00", "meta": {"x": 1}}
        })
        .as_object()
        .cloned()
        .unwrap();
        let changed = clean(&mut changes, "updated", &[], &[]);
        assert_eq!(changed, BTreeSet::from(["api_token".to_owned()]));
        let text = serde_json::to_string(&changes).unwrap();
        assert!(!text.contains("tok-"), "{text}");
        assert!(!text.contains("meta"), "{text}");
    }

    #[test]
    fn declared_json_is_canonical_without_secret_members() {
        let mut changes = json!({
            "attributes": {"settings": {"b": 2, "password": "p", "a": {"token": "t", "z": 1}}}
        })
        .as_object()
        .cloned()
        .unwrap();
        let changed = clean(&mut changes, "created", &[], &["settings"]);
        assert!(changed.is_empty());
        assert_eq!(changes["attributes"]["settings"], r#"{"a":{"z":1},"b":2}"#);
    }

    #[test]
    fn declared_json_as_text_is_parsed_and_unparsable_text_dropped() {
        let mut changes = json!({
            "attributes": {"settings": r#"{"token":"t","b":1}"#, "meta": "not json"}
        })
        .as_object()
        .cloned()
        .unwrap();
        clean(&mut changes, "created", &[], &["settings", "meta"]);
        assert_eq!(changes["attributes"]["settings"], r#"{"b":1}"#);
        assert!(changes["attributes"].get("meta").is_none());
    }

    #[test]
    fn a_null_secret_on_create_is_not_listed() {
        let mut changes = json!({"attributes": {"vault": null, "pin": "1234"}})
            .as_object()
            .cloned()
            .unwrap();
        let changed = clean(&mut changes, "created", &["vault"], &[]);
        assert_eq!(changed, BTreeSet::from(["pin".to_owned()]));
        assert_eq!(changes["attributes"], json!({}));
    }
}

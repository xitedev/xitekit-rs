//! Data scoping: the records an actor may reach through a key the client sent.
//!
//! The core filters what a page *declares* (gated columns, fields, commands, the cells of the
//! columns that are sent). It cannot know which *records* an actor may see. Every key that
//! comes from the client (a modal load, a live validation, a row button, a reveal, a reorder,
//! a selection, a route parameter) names a record the actor may not own, so the adapter's
//! helpers never hand the raw key to the handler: they hand a [`Reached`] record, built only
//! by asking the resource's [`Scope`].
//!
//! A key outside the scope gets the answer of a key that does not exist (`404` with the shared
//! not-found body). Nothing tells the two apart.
//!
//! ```
//! use xitekit_core::{Key, Reached, Scope};
//!
//! struct Invoice { id: i64, team: i64, number: String }
//!
//! /// The invoices of one team: built per request from the actor.
//! struct TeamInvoices<'a> { team: i64, rows: &'a [Invoice] }
//!
//! impl Scope for TeamInvoices<'_> {
//!     type Record = String;
//!     type Error = std::convert::Infallible;
//!
//!     async fn reach(&self, key: &Key) -> Result<Option<String>, Self::Error> {
//!         let Key::Int(id) = key else { return Ok(None) };
//!         Ok(self.rows.iter()
//!             .find(|row| row.id == id.get() && row.team == self.team)
//!             .map(|row| row.number.clone()))
//!     }
//! }
//!
//! # futures_executor_free(async {
//! let rows = [Invoice { id: 1, team: 10, number: "A-1".into() },
//!             Invoice { id: 2, team: 20, number: "B-1".into() }];
//! let scope = TeamInvoices { team: 10, rows: &rows };
//! let mine = xitekit_core::reach(&scope, &Key::from(1)).await.unwrap();
//! assert_eq!(mine.map(Reached::into_record).as_deref(), Some("A-1"));
//! let theirs = xitekit_core::reach(&scope, &Key::from(2)).await.unwrap();
//! assert!(theirs.is_none());
//! # });
//! # fn futures_executor_free(f: impl std::future::Future<Output = ()>) {
//! #     let waker = std::task::Waker::noop();
//! #     let mut cx = std::task::Context::from_waker(waker);
//! #     let mut f = std::pin::pin!(f);
//! #     assert!(f.as_mut().poll(&mut cx).is_ready());
//! # }
//! ```

use std::future::Future;
use std::ops::Deref;

use crate::common::Key;

/// The records one actor may reach in one resource, implemented once per resource and built
/// per request from the actor (its tenant, team or ownership).
///
/// [`reach`](Self::reach) answers `None` both for a key that names no record and for a record
/// the actor may not see: the caller cannot tell them apart, and must not try. Scope by the
/// actor in the query itself (`WHERE id = ? AND team_id = ?`), not by loading the record and
/// comparing afterwards, so a record outside the scope is never read into memory.
///
/// The futures are `Send` so a scope works in every handler of a multi-threaded server.
pub trait Scope: Sync {
    /// What the handler gets for a key in scope: the model, or only what the handler needs.
    type Record: Send;
    /// The scope's failure (a database error), distinct from "not in scope".
    type Error: Send;

    /// The record `key` names, when the actor may reach it.
    fn reach(
        &self,
        key: &Key,
    ) -> impl Future<Output = Result<Option<Self::Record>, Self::Error>> + Send;

    /// The records of `keys` the actor may reach, each with the key it answers, in any order;
    /// keys outside the scope are simply left out. The default asks [`reach`](Self::reach)
    /// once per key; override it with one query (`WHERE id IN (..) AND team_id = ?`) for
    /// selections and reorders, returning each row with its key. It is never called with an
    /// empty slice. A returned key that was not asked for is ignored, and each returned record
    /// answers one occurrence of its key.
    fn reach_many(
        &self,
        keys: &[Key],
    ) -> impl Future<Output = Result<Vec<(Key, Self::Record)>, Self::Error>> + Send {
        async move {
            let mut records = Vec::with_capacity(keys.len());
            for key in keys {
                if let Some(record) = self.reach(key).await? {
                    records.push((key.clone(), record));
                }
            }
            Ok(records)
        }
    }
}

/// A scope that reaches nothing: the scope of a form that only creates, so a load or a live
/// validation that names a record is `404`.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoRecords;

impl Scope for NoRecords {
    type Record = ();
    type Error = std::convert::Infallible;

    async fn reach(&self, _key: &Key) -> Result<Option<()>, Self::Error> {
        Ok(None)
    }
}

/// A record the client named by key and the actor's [`Scope`] reached. Only [`reach`] and
/// [`reach_each`] build one, so a handler holding a `Reached` holds a record that went through
/// a scope; helpers that act on a record (a reveal's audit entry, a media collection) take one
/// instead of a bare key. This is a guard by convention, not a proof: a scope that reaches
/// everything, or a [`map`](Self::map) to unrelated data, still type-checks. Keep scopes in
/// one place per resource, and review them like the queries they are.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use]
pub struct Reached<R> {
    key: Key,
    record: R,
}

impl<R> Reached<R> {
    /// The key as the client sent it; it names [`record`](Self::record).
    pub fn key(&self) -> &Key {
        &self.key
    }

    /// The record.
    pub fn record(&self) -> &R {
        &self.record
    }

    /// The record, without the key.
    pub fn into_record(self) -> R {
        self.record
    }

    /// The key and the record.
    pub fn into_parts(self) -> (Key, R) {
        (self.key, self.record)
    }

    /// The same reached record, borrowed.
    pub fn as_ref(&self) -> Reached<&R> {
        Reached {
            key: self.key.clone(),
            record: &self.record,
        }
    }

    /// Something derived from the reached record (its media owner, its id), still marked as
    /// reached: derive it from the record, never from other input.
    pub fn map<U>(self, derive: impl FnOnce(R) -> U) -> Reached<U> {
        Reached {
            key: self.key,
            record: derive(self.record),
        }
    }
}

impl<R> Deref for Reached<R> {
    type Target = R;

    fn deref(&self) -> &R {
        &self.record
    }
}

/// Ask `scope` for the record `key` names. A key that breaks
/// `common.schema.json#/$defs/key` is never passed to the scope and reaches nothing.
///
/// # Errors
///
/// The scope's error.
pub async fn reach<S: Scope>(scope: &S, key: &Key) -> Result<Option<Reached<S::Record>>, S::Error> {
    if key.problem().is_some() {
        return Ok(None);
    }
    Ok(scope.reach(key).await?.map(|record| Reached {
        key: key.clone(),
        record,
    }))
}

/// Ask `scope` for the records `keys` name, in one [`Scope::reach_many`] call: one entry per
/// key, in order, `None` outside the scope (and for a key that breaks the key rule, which the
/// scope never sees). Records are paired with keys by key, never by position, so a scope that
/// answers in database order is fine. The scope is not called when no key is valid.
///
/// # Errors
///
/// The scope's error.
pub async fn reach_each<S: Scope>(
    scope: &S,
    keys: &[Key],
) -> Result<Vec<Option<Reached<S::Record>>>, S::Error> {
    let valid: Vec<Key> = keys
        .iter()
        .filter(|key| key.problem().is_none())
        .cloned()
        .collect();
    let mut found: Vec<Option<(Key, S::Record)>> = if valid.is_empty() {
        Vec::new()
    } else {
        scope
            .reach_many(&valid)
            .await?
            .into_iter()
            .map(Some)
            .collect()
    };
    Ok(keys
        .iter()
        .map(|key| {
            if key.problem().is_some() {
                return None;
            }
            let slot = found
                .iter_mut()
                .find(|entry| entry.as_ref().is_some_and(|(found, _)| found == key))?;
            slot.take().map(|(_, record)| Reached {
                key: key.clone(),
                record,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Even;

    impl Scope for Even {
        type Record = i64;
        type Error = ();

        async fn reach(&self, key: &Key) -> Result<Option<i64>, ()> {
            Ok(match key {
                Key::Int(id) if id.get() % 2 == 0 => Some(id.get()),
                _ => None,
            })
        }
    }

    /// A one-query scope that answers in reverse order, with a key nobody asked for.
    struct Shuffled;

    impl Scope for Shuffled {
        type Record = i64;
        type Error = ();

        async fn reach(&self, _key: &Key) -> Result<Option<i64>, ()> {
            unreachable!("reach_many only")
        }

        async fn reach_many(&self, keys: &[Key]) -> Result<Vec<(Key, i64)>, ()> {
            assert!(!keys.is_empty(), "never asked for nothing");
            let mut rows: Vec<(Key, i64)> = keys
                .iter()
                .filter_map(|key| match key {
                    Key::Int(id) if id.get() % 2 == 0 => Some((key.clone(), id.get())),
                    _ => None,
                })
                .collect();
            rows.reverse();
            rows.push((Key::from(100), 100));
            Ok(rows)
        }
    }

    fn block<F: Future>(future: F) -> F::Output {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let mut future = std::pin::pin!(future);
        match future.as_mut().poll(&mut context) {
            std::task::Poll::Ready(output) => output,
            std::task::Poll::Pending => panic!("pending"),
        }
    }

    #[test]
    fn reach_keeps_the_client_key_and_drops_out_of_scope() {
        let reached = block(reach(&Even, &Key::from(4))).unwrap().unwrap();
        assert_eq!(reached.key(), &Key::from(4));
        assert_eq!(*reached, 4);
        assert!(block(reach(&Even, &Key::from(3))).unwrap().is_none());
        assert!(block(reach(&NoRecords, &Key::from(4))).unwrap().is_none());
    }

    #[test]
    fn a_key_that_breaks_the_rule_never_reaches_the_scope() {
        struct Everything;
        impl Scope for Everything {
            type Record = ();
            type Error = ();
            async fn reach(&self, _key: &Key) -> Result<Option<()>, ()> {
                Ok(Some(()))
            }
        }
        for key in ["..", "a/b", ""] {
            let key = Key::Str(key.into());
            assert!(block(reach(&Everything, &key)).unwrap().is_none());
            assert_eq!(
                block(reach_each(&Everything, &[key, Key::from(1)])).unwrap()[0],
                None
            );
        }
    }

    #[test]
    fn reach_each_answers_one_entry_per_key_in_order() {
        let keys = [
            Key::from(2),
            Key::from(3),
            Key::Str("..".into()),
            Key::from(6),
        ];
        let reached = block(reach_each(&Even, &keys)).unwrap();
        let records: Vec<Option<i64>> = reached
            .into_iter()
            .map(|r| r.map(Reached::into_record))
            .collect();
        assert_eq!(records, [Some(2), None, None, Some(6)]);
        let shuffled = block(reach_each(&Shuffled, &keys)).unwrap();
        let records: Vec<Option<(Key, i64)>> = shuffled
            .into_iter()
            .map(|r| r.map(Reached::into_parts))
            .collect();
        assert_eq!(
            records,
            [Some((Key::from(2), 2)), None, None, Some((Key::from(6), 6))]
        );
    }

    #[test]
    fn each_record_answers_one_key_and_nothing_asks_for_nothing() {
        let keys = [Key::from(2), Key::from(2)];
        let twice: Vec<bool> = block(reach_each(&Shuffled, &keys))
            .unwrap()
            .iter()
            .map(Option::is_some)
            .collect();
        // `Shuffled` answers each occurrence; a SQL `IN` answers one row, so the second
        // occurrence would reach nothing: never one record for two keys.
        assert_eq!(twice, [true, true]);
        assert!(block(reach_each(&Shuffled, &[])).unwrap().is_empty());
        let broken = [Key::Str("..".into())];
        assert_eq!(block(reach_each(&Shuffled, &broken)).unwrap(), [None]);
    }

    #[test]
    fn map_keeps_the_key() {
        let reached = block(reach(&Even, &Key::from(8))).unwrap().unwrap();
        let mapped = reached.as_ref().map(|id| id * 10);
        assert_eq!((mapped.key(), *mapped.record()), (&Key::from(8), 80));
    }
}

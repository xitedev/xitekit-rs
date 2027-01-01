//! Where the registry of sign-ins is kept: the [`SignInStore`] trait and the memory store.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// The future a [`SignInStore`] method returns.
pub type StoreFuture<'a, T> = Pin<Box<dyn Future<Output = laravel::Result<T>> + Send + 'a>>;

/// Keeps the entries of [`SignIns`](super::SignIns): one text per handle, and the handles of
/// each owner. The texts are encrypted before they come here; a handle is random, an owner is
/// a digest that whoever knows a user's id can make.
/// A handle is a secret of its session: never log one.
///
/// Every value expires by itself after its `ttl`. Every server of the application must see the
/// same store, and a write must be visible to the next read: nothing is kept in the process.
/// An implementation must not evict entries; a lost entry signs its session out.
pub trait SignInStore: Send + Sync + 'static {
    /// The entry under `handle`.
    fn entry<'a>(&'a self, handle: &'a str) -> StoreFuture<'a, Option<String>>;

    /// Add `handle` to the handles of `owner`, **then** write `entry` under it **only if there
    /// is none**; whether it was written. In this order no entry is missing from its owner's
    /// handles when the second write fails.
    fn create<'a>(
        &'a self,
        owner: &'a str,
        handle: &'a str,
        entry: String,
        ttl: Duration,
    ) -> StoreFuture<'a, bool>;

    /// Renew `handle` among the handles of `owner`, then replace the entry **only if it is
    /// still there**; whether it was.
    fn update<'a>(
        &'a self,
        owner: &'a str,
        handle: &'a str,
        entry: String,
        ttl: Duration,
    ) -> StoreFuture<'a, bool>;

    /// Delete the entry under `handle`, and `handle` from the handles of `owner`.
    fn remove<'a>(&'a self, owner: &'a str, handle: &'a str) -> StoreFuture<'a, ()>;

    /// The handles of `owner` that have not expired. One may have no entry (ended, or not
    /// written yet); never drop it for that, or an entry being written would be in no list.
    fn handles<'a>(&'a self, owner: &'a str) -> StoreFuture<'a, Vec<String>>;

    /// Remember that the sign-in under `handle` is over, for `ttl`.
    fn close<'a>(&'a self, handle: &'a str, ttl: Duration) -> StoreFuture<'a, ()>;

    /// Whether [`close`](Self::close) was called for `handle`.
    fn closed<'a>(&'a self, handle: &'a str) -> StoreFuture<'a, bool>;

    /// Remember for `ttl` that `owner` ended every sign-in the registry does not know.
    fn close_unlisted<'a>(&'a self, owner: &'a str, ttl: Duration) -> StoreFuture<'a, ()>;

    /// Whether [`close_unlisted`](Self::close_unlisted) was called for `owner`.
    fn unlisted_closed<'a>(&'a self, owner: &'a str) -> StoreFuture<'a, bool>;
}

/// Keeps the sign-ins in this process, for tests and a local run: a restart signs everybody
/// out, and a second process does not see them.
#[derive(Default)]
pub struct MemorySignIns {
    data: Mutex<Data>,
}

#[derive(Default)]
struct Data {
    entries: HashMap<String, (String, i64)>,
    handles: HashMap<String, BTreeMap<String, i64>>,
    closed: HashMap<String, i64>,
    unlisted: HashMap<String, i64>,
}

impl MemorySignIns {
    fn data(&self) -> MutexGuard<'_, Data> {
        self.data.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl std::fmt::Debug for MemorySignIns {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemorySignIns").finish_non_exhaustive()
    }
}

fn now() -> i64 {
    laravel::now().timestamp().as_millisecond()
}

fn until(ttl: Duration) -> i64 {
    now().saturating_add(i64::try_from(ttl.as_millis()).unwrap_or(i64::MAX))
}

fn live(at: Option<&i64>) -> bool {
    at.is_some_and(|until| *until > now())
}

fn ready<'a, T: Send + 'a>(value: T) -> StoreFuture<'a, T> {
    Box::pin(std::future::ready(Ok(value)))
}

impl SignInStore for MemorySignIns {
    fn entry<'a>(&'a self, handle: &'a str) -> StoreFuture<'a, Option<String>> {
        ready(
            self.data()
                .entries
                .get(handle)
                .filter(|(_, until)| live(Some(until)))
                .map(|(entry, _)| entry.clone()),
        )
    }

    fn create<'a>(
        &'a self,
        owner: &'a str,
        handle: &'a str,
        entry: String,
        ttl: Duration,
    ) -> StoreFuture<'a, bool> {
        let mut data = self.data();
        data.handles
            .entry(owner.to_owned())
            .or_default()
            .insert(handle.to_owned(), until(ttl));
        let free = !live(data.entries.get(handle).map(|(_, until)| until));
        if free {
            data.entries.insert(handle.to_owned(), (entry, until(ttl)));
        }
        ready(free)
    }

    fn update<'a>(
        &'a self,
        owner: &'a str,
        handle: &'a str,
        entry: String,
        ttl: Duration,
    ) -> StoreFuture<'a, bool> {
        let mut data = self.data();
        data.handles
            .entry(owner.to_owned())
            .or_default()
            .insert(handle.to_owned(), until(ttl));
        let there = live(data.entries.get(handle).map(|(_, until)| until));
        if there {
            data.entries.insert(handle.to_owned(), (entry, until(ttl)));
        }
        ready(there)
    }

    fn remove<'a>(&'a self, owner: &'a str, handle: &'a str) -> StoreFuture<'a, ()> {
        let mut data = self.data();
        data.entries.remove(handle);
        if let Some(handles) = data.handles.get_mut(owner) {
            handles.remove(handle);
        }
        ready(())
    }

    fn handles<'a>(&'a self, owner: &'a str) -> StoreFuture<'a, Vec<String>> {
        let mut data = self.data();
        let handles = data.handles.entry(owner.to_owned()).or_default();
        handles.retain(|_, until| live(Some(until)));
        ready(handles.keys().cloned().collect())
    }

    fn close<'a>(&'a self, handle: &'a str, ttl: Duration) -> StoreFuture<'a, ()> {
        self.data().closed.insert(handle.to_owned(), until(ttl));
        ready(())
    }

    fn closed<'a>(&'a self, handle: &'a str) -> StoreFuture<'a, bool> {
        ready(live(self.data().closed.get(handle)))
    }

    fn close_unlisted<'a>(&'a self, owner: &'a str, ttl: Duration) -> StoreFuture<'a, ()> {
        self.data().unlisted.insert(owner.to_owned(), until(ttl));
        ready(())
    }

    fn unlisted_closed<'a>(&'a self, owner: &'a str) -> StoreFuture<'a, bool> {
        ready(live(self.data().unlisted.get(owner)))
    }
}

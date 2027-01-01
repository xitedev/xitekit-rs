//! The registry of sign-ins in Redis, beside the sessions.

use std::time::Duration;

use laravel::redis::client::{ExistenceCheck, SetExpiry, SetOptions};
use laravel::redis::{Commands, Connection};

use super::REMEMBERED_MAX;
use super::store::{SignInStore, StoreFuture};

/// Keeps the sign-ins on the session's own Redis connection (`SESSION_CONNECTION`) under the
/// cache prefix, as laravel-rust 0.7 keeps the sessions, so clearing the cache signs nobody
/// out: one key per sign-in, which expires by itself, and one sorted set of handles per user.
/// No command over two keys, so a cluster works, and one script over one key (`EVAL`), which
/// replaces the record of a remembered browser (D255). The keys have a `:`, which no
/// session id has.
///
/// Redis must not evict (`maxmemory-policy noeviction`, as for sessions): a lost entry signs
/// its session out, a lost marker of an ended sign-in from before the registry lets it back.
#[derive(Debug, Clone, Copy, Default)]
pub struct RedisSignIns;

fn connection() -> laravel::Result<Connection> {
    match &laravel::config().session.connection {
        Some(name) => laravel::redis::connection(name),
        None => laravel::redis::default_connection(),
    }
}

fn key(kind: &str, name: &str) -> String {
    format!("{}xk-sign-in:{kind}:{name}", laravel::config().cache.prefix)
}

fn now() -> i64 {
    laravel::now().timestamp().as_second()
}

fn milliseconds(ttl: Duration) -> u64 {
    u64::try_from(ttl.as_millis()).unwrap_or(u64::MAX).max(1)
}

fn expires(ttl: Duration, only: Option<ExistenceCheck>) -> SetOptions {
    let options = SetOptions::default().with_expiration(SetExpiry::PX(milliseconds(ttl)));
    match only {
        Some(check) => options.conditional_set(check),
        None => options,
    }
}

/// Put `handle` into the owner's set with the time it expires at, and drop what expired long
/// ago (an hour, so that clocks may differ). The set itself never expires before its members:
/// `keep` is the longest `ttl` of any writer of the set.
async fn enlist(set: &str, handle: &str, ttl: Duration, keep: Duration) -> laravel::Result<()> {
    let seconds = i64::try_from(ttl.as_secs()).unwrap_or(i64::MAX / 2);
    let mut redis = connection()?;
    redis
        .zadd(set, handle, now().saturating_add(seconds))
        .await?;
    let keep = i64::try_from(keep.as_secs()).unwrap_or(i64::MAX / 2);
    redis.expire(set, keep.saturating_add(3600)).await?;
    redis
        .zrembyscore(set, "-inf", now().saturating_sub(3600))
        .await?;
    Ok(())
}

/// Compare the record with the one that was read, and replace it: one atomic step.
const SWAP: &str = "if redis.call('GET', KEYS[1]) == ARGV[1] then \
    redis.call('SET', KEYS[1], ARGV[2], 'PX', ARGV[3]) return 1 end return 0";

async fn write(
    handle: &str,
    entry: String,
    ttl: Duration,
    only: ExistenceCheck,
) -> laravel::Result<bool> {
    let written = connection()?
        .set_options(key("entry", handle), entry, expires(ttl, Some(only)))
        .await?;
    Ok(written.is_some())
}

impl SignInStore for RedisSignIns {
    fn entry<'a>(&'a self, handle: &'a str) -> StoreFuture<'a, Option<String>> {
        Box::pin(async move { Ok(connection()?.get(key("entry", handle)).await?) })
    }

    fn create<'a>(
        &'a self,
        owner: &'a str,
        handle: &'a str,
        entry: String,
        ttl: Duration,
    ) -> StoreFuture<'a, bool> {
        Box::pin(async move {
            enlist(&key("of", owner), handle, ttl, ttl).await?;
            write(handle, entry, ttl, ExistenceCheck::NX).await
        })
    }

    fn update<'a>(
        &'a self,
        owner: &'a str,
        handle: &'a str,
        entry: String,
        ttl: Duration,
    ) -> StoreFuture<'a, bool> {
        Box::pin(async move {
            enlist(&key("of", owner), handle, ttl, ttl).await?;
            write(handle, entry, ttl, ExistenceCheck::XX).await
        })
    }

    fn remove<'a>(&'a self, owner: &'a str, handle: &'a str) -> StoreFuture<'a, ()> {
        Box::pin(async move {
            let mut redis = connection()?;
            redis.del(key("entry", handle)).await?;
            redis.zrem(key("of", owner), handle).await?;
            Ok(())
        })
    }

    fn handles<'a>(&'a self, owner: &'a str) -> StoreFuture<'a, Vec<String>> {
        Box::pin(async move {
            Ok(connection()?
                .zrangebyscore(key("of", owner), now(), "+inf")
                .await?)
        })
    }

    fn close<'a>(&'a self, handle: &'a str, ttl: Duration) -> StoreFuture<'a, ()> {
        Box::pin(async move {
            connection()?
                .set_options(key("closed", handle), 1, expires(ttl, None))
                .await?;
            Ok(())
        })
    }

    fn closed<'a>(&'a self, handle: &'a str) -> StoreFuture<'a, bool> {
        Box::pin(async move { Ok(connection()?.exists(key("closed", handle)).await?) })
    }

    fn close_unlisted<'a>(&'a self, owner: &'a str, ttl: Duration) -> StoreFuture<'a, ()> {
        Box::pin(async move {
            connection()?
                .set_options(key("unlisted", owner), 1, expires(ttl, None))
                .await?;
            Ok(())
        })
    }

    fn unlisted_closed<'a>(&'a self, owner: &'a str) -> StoreFuture<'a, bool> {
        Box::pin(async move { Ok(connection()?.exists(key("unlisted", owner)).await?) })
    }

    fn browser<'a>(&'a self, name: &'a str) -> StoreFuture<'a, Option<String>> {
        Box::pin(async move { Ok(connection()?.get(key("browser", name)).await?) })
    }

    fn create_browser<'a>(
        &'a self,
        owner: &'a str,
        name: &'a str,
        record: String,
        ttl: Duration,
    ) -> StoreFuture<'a, ()> {
        Box::pin(async move {
            enlist(&key("browsers", owner), name, ttl, REMEMBERED_MAX).await?;
            connection()?
                .set_options(key("browser", name), record, expires(ttl, None))
                .await?;
            Ok(())
        })
    }

    fn swap_browser<'a>(
        &'a self,
        name: &'a str,
        old: &'a str,
        record: String,
        ttl: Duration,
    ) -> StoreFuture<'a, bool> {
        Box::pin(async move {
            let swapped: i64 = connection()?
                .eval(SWAP)
                .key(key("browser", name))
                .arg(old)
                .arg(record)
                .arg(milliseconds(ttl))
                .await?;
            Ok(swapped == 1)
        })
    }

    fn remove_browser<'a>(&'a self, owner: &'a str, name: &'a str) -> StoreFuture<'a, ()> {
        Box::pin(async move {
            let mut redis = connection()?;
            redis.del(key("browser", name)).await?;
            redis.zrem(key("browsers", owner), name).await?;
            Ok(())
        })
    }

    fn browsers<'a>(&'a self, owner: &'a str) -> StoreFuture<'a, Vec<String>> {
        Box::pin(async move {
            Ok(connection()?
                .zrangebyscore(key("browsers", owner), now(), "+inf")
                .await?)
        })
    }
}

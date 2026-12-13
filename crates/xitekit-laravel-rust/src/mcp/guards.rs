//! [`Guards`] on laravel-rust: idempotency keys in [`IDEMPOTENCY`](super::schema::IDEMPOTENCY),
//! confirm tokens sealed with the application key, spent confirm tokens in the cache store
//! (shared and durable across processes: Redis or the database in production).

use hmac::{Hmac, KeyInit, Mac};
use laravel::db;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde_json::Value;
use sha2::Sha256;
use xitekit_mcp::tool::{ConfirmClaims, Guards, Reserved, Settle};
use xitekit_mcp::{BoxFuture, ToolError};

/// How long an idempotency key holds.
pub const KEY_HOURS: i64 = 24;

/// The guards of tool calls on laravel-rust.
#[derive(Debug, Clone, Copy, Default)]
pub struct LaravelGuards;

fn internal(error: &laravel::Error) -> ToolError {
    tracing::error!(error = %error, "MCP guard storage failed");
    ToolError::internal()
}

/// The arguments' digest keyed with the application key, so the stored digest of low-entropy
/// arguments cannot be guessed by someone who reads the table.
fn keyed(args_sha256: &str) -> Result<String, ToolError> {
    let config = laravel::config();
    let Some(key) = config.app.key.as_deref().filter(|key| !key.is_empty()) else {
        tracing::error!("APP_KEY is not set: MCP idempotency keys are refused");
        return Err(ToolError::internal());
    };
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key.as_bytes())
        .map_err(|_| ToolError::internal())?;
    mac.update(b"xkmcp-idempotency:");
    mac.update(args_sha256.as_bytes());
    Ok(mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[derive(db::FromRow)]
struct Row {
    tool: String,
    args_digest: String,
    state: String,
    outcome: Option<String>,
}

impl Guards for LaravelGuards {
    fn reserve<'a>(
        &'a self,
        principal: &'a str,
        key: &'a str,
        tool: &'a str,
        args_sha256: &'a str,
    ) -> BoxFuture<'a, Result<Reserved, ToolError>> {
        Box::pin(async move {
            let digest = keyed(args_sha256)?;
            let now = Timestamp::from(laravel::now());
            let since = now - KEY_HOURS.hours();
            // Expired keys of the principal go first, so an old key can be used again. An
            // unsettled key is kept like any other for its whole life: its outcome is unknown.
            db::query!(
                "DELETE FROM xk_mcp_idempotency WHERE principal = {principal} AND created_at <= {since}"
            )
            .delete()
            .await
            .map_err(|error| internal(&error))?;
            // The insert is the lock: of two concurrent calls with one key, one reserves it. A
            // savepoint keeps a unique violation from aborting the caller's transaction.
            let inserted = db::transaction(async |_| {
                db::query!(
                    "INSERT INTO xk_mcp_idempotency (principal, idempotency_key, tool, args_digest, state, created_at) \
                     VALUES ({principal}, {key}, {tool}, {digest}, 'running', {now})"
                )
                .insert()
                .await
                .map(|_| ())
            })
            .await;
            match inserted {
                Ok(()) => return Ok(Reserved::Fresh),
                Err(error) if db::is_unique_violation(&error) => {}
                Err(error) => return Err(internal(&error)),
            }
            let row = db::query!(
                "SELECT tool, args_digest, state, outcome FROM xk_mcp_idempotency \
                 WHERE principal = {principal} AND idempotency_key = {key}"
            )
            .select_one_as::<Row>()
            .await
            .map_err(|error| internal(&error))?;
            let Some(row) = row else {
                // Freed between the insert and the read: the caller may retry.
                return Ok(Reserved::Running);
            };
            if row.tool != tool || row.args_digest != digest {
                return Ok(Reserved::Mismatch);
            }
            let outcome = row
                .outcome
                .as_deref()
                .map(serde_json::from_str::<Value>)
                .transpose()
                .map_err(|_| ToolError::internal())?;
            Ok(match (row.state.as_str(), outcome) {
                ("answer", Some(answer)) => Reserved::Replay(answer),
                ("failed", Some(error)) => Reserved::ReplayError(
                    serde_json::from_value(error).map_err(|_| ToolError::internal())?,
                ),
                _ => Reserved::Running,
            })
        })
    }

    fn settle<'a>(
        &'a self,
        principal: &'a str,
        key: &'a str,
        outcome: Settle<'a>,
    ) -> BoxFuture<'a, Result<(), ToolError>> {
        Box::pin(async move {
            let stored = match outcome {
                Settle::Answer(answer) => Some(("answer", answer.to_string())),
                Settle::Failed(error) => Some(("failed", error.to_value().to_string())),
                _ => None,
            };
            let done = match stored {
                Some((state, outcome)) => {
                    db::query!(
                        "UPDATE xk_mcp_idempotency SET state = {state}, outcome = {outcome} \
                         WHERE principal = {principal} AND idempotency_key = {key} AND state = 'running'"
                    )
                    .update()
                    .await
                }
                None => {
                    db::query!(
                        "DELETE FROM xk_mcp_idempotency WHERE principal = {principal} \
                         AND idempotency_key = {key} AND state = 'running'"
                    )
                    .delete()
                    .await
                }
            };
            done.map(|_| ()).map_err(|error| internal(&error))
        })
    }

    fn seal(&self, claims: &ConfirmClaims) -> Result<String, ToolError> {
        laravel::crypt::encrypt(claims).map_err(|error| internal(&error))
    }

    fn open(&self, sealed: &str) -> Option<ConfirmClaims> {
        laravel::crypt::decrypt(sealed).ok()
    }

    fn spend_once<'a>(
        &'a self,
        nonce: &'a str,
        expires_at: i64,
    ) -> BoxFuture<'a, Result<bool, ToolError>> {
        Box::pin(async move {
            let now = Timestamp::from(laravel::now()).as_second();
            // Kept past the expiry by a minute and more: clock skew never replays a token.
            let seconds = (expires_at - now).max(0) + 120;
            laravel::cache::add(&format!("xkmcp:confirm:{nonce}"), true, seconds.seconds())
                .await
                .map_err(|error| internal(&error))
        })
    }

    fn now(&self) -> i64 {
        Timestamp::from(laravel::now()).as_second()
    }
}

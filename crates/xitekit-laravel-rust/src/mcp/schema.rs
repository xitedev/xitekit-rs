//! The MCP tables (D243). Call [`migrate`] from a migration of the application, after its users
//! table:
//!
//! ```ignore
//! pub async fn migrate(tx: &mut laravel::db::Transaction<'_>) -> laravel::Result<()> {
//!     xitekit_laravel_rust::mcp::schema::migrate(tx).await
//! }
//! ```

use laravel::db::{Driver, Transaction};

/// Tokens: personal tokens now, OAuth access and refresh tokens with the authorization server.
pub const TOKENS: &str = "xk_mcp_tokens";
/// Reserved idempotency keys of write tools and their outcomes, 24 hours.
pub const IDEMPOTENCY: &str = "xk_mcp_idempotency";

/// Creates [`TOKENS`] and [`IDEMPOTENCY`].
///
/// # Errors
///
/// A database error.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // Owners, principals and keys compare byte for byte on every engine: MySQL's default
    // collation would make ids and keys that differ in case collide.
    let binary = matches!(tx.driver(), Driver::MySql | Driver::MariaDb).then_some("utf8mb4_bin");
    tx.schema()
        .create(TOKENS, |table| {
            table.comment("MCP tokens (D243): only the SHA-256 of a secret is kept");
            table.id();
            table
                .string("kind")
                .length(16)
                .comment("personal, access or refresh");
            table.char("token_hash").length(64).unique();
            table
                .string("prefix")
                .length(16)
                .comment("The fixed prefix and the first characters, for display");
            let user_type = table
                .string("user_type")
                .length(64)
                .comment("The application's name for the user model");
            if let Some(collation) = binary {
                user_type.collation(collation);
            }
            let user_id = table.string("user_id").length(64);
            if let Some(collation) = binary {
                user_id.collation(collation);
            }
            table
                .big_integer("grant_id")
                .nullable()
                .comment("The OAuth grant of an access or refresh token");
            table.string("name").length(80).nullable();
            table
                .string("resource")
                .length(255)
                .nullable()
                .comment("The resource (RFC 8707) an OAuth token is bound to");
            table
                .string("level")
                .length(8)
                .comment("read, write or full");
            table.timestamp("created_at");
            table.timestamp("expires_at");
            table.timestamp("last_used_at").nullable();
            table.string("last_ip").length(45).nullable();
            table.string("user_agent").length(255).nullable();
            table.timestamp("revoked_at").nullable();
            table
                .timestamp("used_at")
                .nullable()
                .comment("When a refresh token was spent (rotation leeway)");
            table.index(["user_type", "user_id"]);
            table.index("grant_id");
            table.index("expires_at");
            table.index("revoked_at");
        })
        .await?;
    tx.schema()
        .create(IDEMPOTENCY, |table| {
            table.comment("Idempotency keys of MCP write tools by principal, kept 24 hours");
            table.id();
            let principal = table.string("principal").length(200);
            if let Some(collation) = binary {
                principal.collation(collation);
            }
            let key = table.string("idempotency_key").length(64);
            if let Some(collation) = binary {
                key.collation(collation);
            }
            table.string("tool").length(64);
            table.char("args_digest").length(64);
            table
                .string("state")
                .length(8)
                .comment("running, answer or failed");
            table
                .long_text("outcome")
                .nullable()
                .comment("The answer or the error, JSON");
            table.timestamp("created_at").index();
            table.unique(["principal", "idempotency_key"]);
        })
        .await?;

    Ok(())
}

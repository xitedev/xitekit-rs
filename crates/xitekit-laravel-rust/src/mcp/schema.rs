//! The MCP tables (D243, brief §5.2). Call [`migrate`] from a migration of the application, after its users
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
/// OAuth clients: client ID metadata documents, pre-registered and registered clients.
pub const CLIENTS: &str = "xk_mcp_clients";
/// OAuth grants: one consent each, the family of its access and refresh tokens.
pub const GRANTS: &str = "xk_mcp_grants";
/// Authorization codes, 60 seconds, single use.
pub const CODES: &str = "xk_mcp_codes";
/// Validated authorization requests waiting for the actor's decision, 10 minutes.
pub const REQUESTS: &str = "xk_mcp_requests";

/// Creates every MCP table: [`TOKENS`], [`IDEMPOTENCY`], [`CLIENTS`], [`GRANTS`], [`CODES`]
/// and [`REQUESTS`].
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
            table.text("successor").nullable().comment(
                "A spent refresh token's answer, sealed with the application key, for the \
                 30-second leeway; cleared by prune",
            );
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
    tx.schema()
        .create(CLIENTS, |table| {
            table.comment("MCP OAuth clients (brief 5.2, 5.3)");
            table.id();
            let client_id = table
                .string("client_id")
                .length(512)
                .unique()
                .comment("The OAuth client id: a metadata document URL or a generated id");
            if let Some(collation) = binary {
                client_id.collation(collation);
            }
            table
                .string("kind")
                .length(16)
                .comment("cimd, dcr or preregistered");
            table.string("name").length(100);
            table.string("client_uri").length(255).nullable();
            table
                .string("logo_uri")
                .length(255)
                .nullable()
                .comment("Never fetched");
            table
                .text("redirect_uris")
                .comment("JSON list of exact redirect URIs");
            table
                .string("auth_method")
                .length(16)
                .comment("none (public) or secret (confidential)");
            table
                .char("secret_hash")
                .length(64)
                .nullable()
                .comment("SHA-256 of a confidential client's secret");
            table.timestamp("created_at");
            table.timestamp("metadata_fetched_at").nullable();
            table
                .timestamp("metadata_expires_at")
                .nullable()
                .comment("When a metadata document is fetched again");
            table.timestamp("disabled_at").nullable();
            table.timestamp("last_used_at").nullable();
        })
        .await?;
    tx.schema()
        .create(GRANTS, |table| {
            table.comment("MCP OAuth grants: one consent, one token family");
            table.id();
            let user_type = table.string("user_type").length(64);
            if let Some(collation) = binary {
                user_type.collation(collation);
            }
            let user_id = table.string("user_id").length(64);
            if let Some(collation) = binary {
                user_id.collation(collation);
            }
            table
                .big_integer("client_ref")
                .comment("The row id in xk_mcp_clients");
            table
                .string("level")
                .length(8)
                .comment("read, write or full: read live on every call");
            table
                .string("resource")
                .length(255)
                .comment("The canonical resource (RFC 8707) the grant is bound to");
            table.timestamp("created_at");
            table
                .timestamp("activated_at")
                .nullable()
                .comment("The first code exchange; pending before it");
            table
                .timestamp("expires_at")
                .comment("The ceiling: consent again after it");
            table.timestamp("revoked_at").nullable();
            table.string("revoked_reason").length(32).nullable();
            table.timestamp("last_used_at").nullable();
            table.string("created_ip").length(45).nullable();
            table
                .string("redirect_uri")
                .length(1024)
                .nullable()
                .comment("The redirect URI approved, to show the client's host and mark");
            table.index(["user_type", "user_id"]);
            table.index("client_ref");
            table.index("expires_at");
            table.index("revoked_at");
        })
        .await?;
    tx.schema()
        .create(CODES, |table| {
            table.comment("MCP OAuth authorization codes: only the SHA-256 is kept");
            table.id();
            table.char("code_hash").length(64).unique();
            table.big_integer("grant_id").index();
            table
                .string("redirect_uri")
                .length(1024)
                .comment("Exactly as sent at authorize");
            table.char("code_challenge").length(43);
            table.timestamp("expires_at").index();
            table.timestamp("used_at").nullable();
        })
        .await?;
    tx.schema()
        .create(REQUESTS, |table| {
            table.comment("Validated MCP authorization requests waiting for a decision");
            table.id();
            table.char("request_hash").length(64).unique();
            let session = table
                .char("session_hash")
                .length(64)
                .comment("SHA-256 of the login session that may decide it");
            if let Some(collation) = binary {
                session.collation(collation);
            }
            let user_type = table.string("user_type").length(64);
            if let Some(collation) = binary {
                user_type.collation(collation);
            }
            let user_id = table.string("user_id").length(64);
            if let Some(collation) = binary {
                user_id.collation(collation);
            }
            table.big_integer("client_ref");
            table.string("redirect_uri").length(1024);
            table.char("code_challenge").length(43);
            table.string("resource").length(255);
            table.string("state").length(1024).nullable();
            table
                .string("level")
                .length(8)
                .comment("The level asked for");
            table.timestamp("created_at");
            table.timestamp("expires_at").index();
            table.timestamp("used_at").nullable();
            table.index("session_hash");
        })
        .await?;

    Ok(())
}

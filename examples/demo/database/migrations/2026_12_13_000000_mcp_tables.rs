//! The MCP tables of `xitekit-laravel-rust` (D243): personal tokens and idempotency keys.

pub async fn migrate(tx: &mut laravel::db::Transaction<'_>) -> laravel::Result<()> {
    xitekit_laravel_rust::mcp::schema::migrate(tx).await
}

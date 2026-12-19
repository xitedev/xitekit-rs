//! The saved views table of `xitekit-laravel-rust` (D246).

pub async fn migrate(tx: &mut laravel::db::Transaction<'_>) -> laravel::Result<()> {
    xitekit_laravel_rust::views::schema::migrate(tx).await
}

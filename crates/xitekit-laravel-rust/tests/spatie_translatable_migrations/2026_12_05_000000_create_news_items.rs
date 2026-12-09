pub async fn migrate(tx: &mut laravel::db::Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("news_items", |table| {
            table.id();
            table.json("name");
            table.json("keywords");
        })
        .await
}

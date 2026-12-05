pub async fn migrate(tx: &mut laravel::db::AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("news_items", |table| {
            table.id();
            table.json("name");
            table.json("keywords");
        })
        .await
}

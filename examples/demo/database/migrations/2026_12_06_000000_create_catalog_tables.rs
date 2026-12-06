//! The demo catalog for `ModelOptions` (synthetic data): brands, their models, and a
//! nested-set category tree.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("brands", |table| {
            table.id();
            table.string("name");
            table.string("country");
        })
        .await?;
    tx.schema()
        .create("models", |table| {
            table.id();
            table.foreign_id("brand_id").constrained();
            table.string("name");
            table.string("code");
            table.index(["brand_id", "name"]);
        })
        .await?;
    tx.schema()
        .create("categories", |table| {
            table.id();
            table.string("name");
            table.integer("parent_id").nullable();
            table.integer("lft");
            table.integer("rgt");
            table.boolean("archived").default(false);
            table.index(["lft"]);
            table.index(["rgt"]);
        })
        .await?;
    tx.query(
        "INSERT INTO brands (id, name, country) VALUES
            (1, 'Acme', 'Ukraine'), (2, 'Globex', 'Poland'), (3, 'Initech', 'Ukraine')",
    )
    .statement()
    .await?;
    tx.query(
        "INSERT INTO models (id, brand_id, name, code) VALUES
            (1, 1, 'Roadster', 'AC-R1'), (2, 1, 'Tourer', 'AC-T2'),
            (3, 2, 'Compact', 'GX-C1'), (4, 3, 'Cargo', 'IN-K9')",
    )
    .statement()
    .await?;
    tx.query(
        "INSERT INTO categories (id, name, parent_id, lft, rgt, archived) VALUES
            (1, 'Vehicles', NULL, 1, 10, false),
            (2, 'Cars', 1, 2, 7, false),
            (3, 'Sedans', 2, 3, 4, false),
            (4, 'Coupes', 2, 5, 6, false),
            (5, 'Bikes', 1, 8, 9, false),
            (6, 'Archive', NULL, 11, 12, true)",
    )
    .statement()
    .await?;
    Ok(())
}

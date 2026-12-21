//! `ModelOptions` sources (XIT-162) over the demo catalog tables (synthetic data, SQLite by default; run
//! `migrate` first): a flat `multiple` source with search over two columns that depends on
//! another field, and a nested-set category tree with search, `label_path` and
//! `exclude_subtree` on the category's own edit form.
//!
//! The order in a create form's handler: the options name (`404`), the ability (`403`), then
//! the answer. In the edit form's: the record (`404` for a path id or sent `key` outside its
//! scope, or a `key` that is not the path's record), the ability (`403`), the options name
//! (`404`), then the answer (D94, D102). Options are a hint: a save handler (not part of
//! the demo) reaches the chosen ids through the same scopes and refuses a parent inside the
//! category's own subtree again.

use laravel::auth::Authenticated;
use laravel::db::{self, col};
use laravel::inertia;
use laravel::model::model;
use laravel::prelude::*;
use std::collections::BTreeMap;

use xitekit_core::{
    Cell, Column, Field, Form, FormPage, Included, Key, OptionsResponse, Page, RelatedRow, Row,
    SearchSpec, Table, TableData,
};
use xitekit_laravel_rust::options::{ModelOptions, NestedSet};
use xitekit_laravel_rust::render;

use crate::pages::ItemPolicy;
use crate::users::User;

/// The catalog form page.
pub const CATALOG_PAGE: &str = "/admin/catalog";
/// The catalog form endpoint; its options are `{endpoint}/options/{name}`.
pub const CATALOG_ENDPOINT: &str = "/_xk/form/admin.catalog";

/// Brands: shared reference data, so every actor sees every row.
pub fn brands() -> ModelOptions {
    ModelOptions::unscoped("brands")
        .label("name")
        .description("country")
        .search_spec(&brand_search())
}

fn brand_search() -> SearchSpec {
    SearchSpec::fields(["name", "country"])
}

/// Models of the chosen brands, searched by name and code. The brand ids are client keys, so
/// they go through the brands source.
pub fn models() -> ModelOptions {
    ModelOptions::unscoped("models")
        .label("name")
        .description("code")
        .search_spec(&model_search())
        .min_search(2)
        .depends_on_scoped("brand_id", "brand_id", &brands())
}

fn model_search() -> SearchSpec {
    SearchSpec::fields(["name", "code"])
}

/// Live categories (archived ones are out of scope), as a tree.
pub fn categories() -> ModelOptions {
    ModelOptions::scoped(|| db::table("categories").filter(col("archived").eq(false)))
        .label("name")
        .search_spec(&category_search())
        .tree(NestedSet::new("categories", "lft", "rgt"))
        .label_path(" / ")
}

fn category_search() -> SearchSpec {
    SearchSpec::fields(["name"])
}

pub fn catalog_form() -> Form {
    let mut models = Field::async_select("model_ids", "models")
        .label("Models")
        .multiple()
        .search(model_search());
    models.depends_on = Some(vec!["brand_id".into()]);
    Form::new("admin.catalog", CATALOG_ENDPOINT)
        .title("Catalog")
        .field(
            Field::async_select("brand_id", "brands")
                .label("Brand")
                .search(brand_search()),
        )
        .field(models)
        .page(FormPage::new())
}

/// `GET /admin/catalog`.
pub async fn catalog(Authenticated(user): Authenticated<User>) -> laravel::Result<inertia::Page> {
    user.authorize(ItemPolicy::manage, ()).await?;
    Ok(render(Page::form(catalog_form())))
}

/// `GET /_xk/form/admin.catalog/options/{name}`.
pub async fn catalog_options(
    Authenticated(user): Authenticated<User>,
    Params(name): Params<String>,
    request: Request,
) -> laravel::Result<Json<OptionsResponse>> {
    let form = catalog_form();
    let (field, query) = xitekit_laravel_rust::field_options(&request, &form, &name)?;
    user.authorize(ItemPolicy::manage, ()).await?;
    let source = match field.name.as_str() {
        "brand_id" => brands(),
        "model_ids" => models(),
        _ => return Err(xitekit_laravel_rust::not_found()),
    };
    xitekit_laravel_rust::options_answer(&source, &query).await
}

/// A live category, reached by id.
pub struct Categories;

/// A row of `models`: the table and its data name their columns through it (XIT-570), so
/// renaming a field breaks the build, not the page.
#[model(table = "models")]
pub struct CarModel {
    pub id: i64,
    pub brand_id: i64,
    pub name: String,
    pub code: String,
}

/// A row of `categories`: the category form names its parent field through it (XIT-570).
#[model(table = "categories")]
pub struct CategoryRow {
    pub id: i64,
    pub name: String,
    pub parent_id: Option<i64>,
    pub lft: i64,
    pub rgt: i64,
    pub archived: bool,
}

/// The reached category: its id and parent.
#[derive(Debug, Clone, Copy)]
pub struct Category {
    pub id: i64,
    pub parent_id: Option<i64>,
}

impl xitekit_core::Scope for Categories {
    type Record = Category;
    type Error = laravel::Error;

    async fn reach(&self, key: &Key) -> laravel::Result<Option<Category>> {
        let Some(Key::Int(id)) = (match key {
            Key::Str(text) => Key::from_url(text),
            other => Some(other.clone()),
        }) else {
            return Ok(None);
        };
        let row: Option<(i64, Option<i64>)> = db::table("categories")
            .filter(col("id").eq(id.get()) & col("archived").eq(false))
            .select(["id", "parent_id"])
            .first()
            .await?;
        Ok(row.map(|(id, parent_id)| Category { id, parent_id }))
    }
}

fn category_endpoint(id: i64) -> String {
    format!("/_xk/form/admin.category/{id}")
}

pub fn category_form(id: i64) -> Form {
    let mut parent = Field::async_select(CategoryRow::parent_id, "parents")
        .label("Parent")
        .search(category_search());
    parent.tree = Some(true);
    Form::new("admin.category", category_endpoint(id))
        .title("Category")
        .field(parent)
        .page(FormPage::new())
}

/// The parent picker of `category`: never the category itself or one of its descendants.
fn parents(category: &Category) -> ModelOptions {
    categories().exclude_subtree([category.id])
}

/// `GET /admin/categories/{id}/edit`: the stored parent's label goes through the same source.
pub async fn edit_category(
    Authenticated(user): Authenticated<User>,
    request: Request,
) -> laravel::Result<inertia::Page> {
    user.authorize(ItemPolicy::manage, ()).await?;
    let category = xitekit_laravel_rust::reach_param(&request, "id", &Categories).await?;
    let mut form = category_form(category.id);
    let parent = serde_json::Value::from(category.parent_id);
    let labels = xitekit_laravel_rust::selected(&parents(&category), &parent).await?;
    form.values.insert("parent_id".into(), parent);
    form.fields = std::mem::take(&mut form.fields)
        .into_iter()
        .map(|field| field.selected(labels.clone()))
        .collect();
    Ok(render(Page::form(form)))
}

/// `GET /_xk/form/admin.category/{id}/options/{name}`: a sent `key` is reached through the
/// scope too (D102).
pub async fn category_options(
    Authenticated(user): Authenticated<User>,
    Params((id, name)): Params<(i64, String)>,
    request: Request,
) -> laravel::Result<Json<OptionsResponse>> {
    let options = xitekit_laravel_rust::field_options_request(&request, &Categories).await?;
    let category = xitekit_laravel_rust::reach_param(&request, "id", &Categories).await?;
    if options
        .record()
        .is_some_and(|record| record.record().id != category.record().id)
    {
        return Err(xitekit_laravel_rust::not_found());
    }
    user.authorize(ItemPolicy::manage, ()).await?;
    options.field(&category_form(id), &name)?;
    xitekit_laravel_rust::options_answer(&parents(&category), options.query()).await
}

/// D120: the models table's data endpoint, a plain-JSON call (`include=brand` asks for each
/// model's brand record).
pub const MODELS_ENDPOINT: &str = "/_xk/table/admin.models";

/// The models table: a `brand` relation cell per row, and the brand record on request.
pub fn models_table() -> Table {
    Table::new("admin.models")
        .column(Column::text(CarModel::name).title("Name"))
        .column(Column::text(CarModel::code).title("Code"))
        .column(Column::relation("brand").title("Brand"))
        .per_page(4)
        .per_page_options([1, 4])
        .include("brand")
}

/// The brand table as the actor sees it: what a related brand record carries.
fn brands_table() -> Table {
    Table::new("admin.brands")
        .column(Column::text("name").title("Name"))
        .column(Column::text("country").title("Country"))
}

/// `GET /_xk/table/admin.models`: one page of models. Every relation the columns read is
/// loaded for the whole page in one query (D120 item 1), so a page of 1 row and a page of 4
/// run the same number of queries.
pub async fn models_data(
    Authenticated(user): Authenticated<User>,
    request: Request,
) -> laravel::Result<Json<TableData>> {
    user.authorize(ItemPolicy::manage, ()).await?;
    let table = models_table().authorize(&user);
    let query = xitekit_laravel_rust::table_query(&request, &table)?;
    let total = db::table("models").count().await?;
    let models: Vec<(i64, i64, String, String)> = db::table("models")
        .select([
            CarModel::id.name(),
            CarModel::brand_id.name(),
            CarModel::name.name(),
            CarModel::code.name(),
        ])
        .order_by(col("id").asc())
        .for_page(query.page, query.per_page)
        .get()
        .await?;
    // Every relation a column reads, for the whole page at once; a relation without a loader
    // here is a bug, not an empty cell.
    let mut brands: BTreeMap<i64, (String, String)> = BTreeMap::new();
    for relation in table.relations() {
        match relation.as_str() {
            "brand" => brands = load_brands(&models).await?,
            other => {
                return Err(laravel::Error::new(
                    500,
                    std::io::Error::other(format!(
                        "the models table has no loader for relation `{other}`"
                    )),
                ));
            }
        }
    }
    let rows = models
        .iter()
        .map(|(id, brand_id, name, code)| {
            let brand = brands.get(brand_id).map_or_else(Cell::null, |(name, _)| {
                let mut cell = Cell::relation(name.as_str(), None);
                cell.id = Some(Key::from(*brand_id));
                cell
            });
            Row::new(*id)
                .cell(CarModel::name, Cell::new(name.as_str()))
                .cell(CarModel::code, Cell::new(code.as_str()))
                .cell("brand", brand)
        })
        .collect();
    let mut data = TableData::new(rows, query.meta(total));
    if query.includes.iter().any(|name| name == "brand") {
        let related = brands_table().authorize(&user);
        let mut entries = Vec::with_capacity(models.len());
        for (id, brand_id, _, _) in &models {
            let record = match brands.get(brand_id) {
                Some((name, country)) => Some(
                    RelatedRow::for_table(
                        &related,
                        *brand_id,
                        [
                            ("name".to_owned(), Cell::new(name.as_str())),
                            ("country".to_owned(), Cell::new(country.as_str())),
                        ],
                    )
                    .map_err(|error| laravel::Error::new(500, error))?,
                ),
                None => None,
            };
            entries.push((Key::from(*id), Included::one(record)));
        }
        data = data.include("brand", entries);
    }
    Ok(Json(
        table
            .visible_data(&data)
            .map_err(|error| laravel::Error::new(500, error))?,
    ))
}

/// The brands of a page of models, by id: one query whatever the page size (D120 item 1).
async fn load_brands(
    models: &[(i64, i64, String, String)],
) -> laravel::Result<BTreeMap<i64, (String, String)>> {
    let mut ids: Vec<i64> = models.iter().map(|model| model.1).collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    Ok(db::table("brands")
        .filter(col("id").is_in(ids))
        .select(["id", "name", "country"])
        .get::<(i64, String, String)>()
        .await?
        .into_iter()
        .map(|(id, name, country)| (id, (name, country)))
        .collect())
}

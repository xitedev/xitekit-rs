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
use laravel::prelude::*;
use xitekit_core::{Field, Form, FormPage, Key, OptionsResponse, Page, SearchSpec};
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
    let mut parent = Field::async_select("parent_id", "parents")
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

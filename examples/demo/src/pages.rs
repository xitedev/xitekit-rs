//! Handlers. Pages are built with xitekit-core and rendered through laravel-rust's Inertia
//! middleware with `xitekit_laravel_rust::render`.

use std::sync::atomic::{AtomicU64, Ordering};

use laravel::auth::{Auth, Authenticated, policy};
use laravel::hash::Password;
use laravel::inertia::{self, Inertia};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::validation::ValidRequest;
use rust_decimal::Decimal;
use xitekit_core::{
    Breadcrumb, Cell, Column, Command, Currency, FormRef, Menu, MenuGroup, MenuItem, MenuMethod,
    Money, Page, Row, SearchSpec, Table, TableData, TableMeta, TextFormat, Toast, ToastType,
    ValidationError, auth,
};
use xitekit_laravel_rust::render;

use crate::users::User;

/// Session flash key for the next page's toast; `HandleInertiaRequests` moves it to `xk.notify`.
pub const TOAST: &str = "xk.toast";

/// A toast with a unique id, so the client shows a flashed toast once.
pub fn toast(toast_type: ToastType, message: &str) -> Toast {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = format!("demo-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    Toast::new(id, toast_type, message)
}

/// Permission code for managing items (synthetic).
pub const MANAGE_ITEMS: &str = "admin.items.manage";

/// Abilities, checked on every call. The permission codes are the same ones xitekit uses to
/// hide commands and menu entries.
pub struct ItemPolicy;

#[policy]
impl ItemPolicy {
    pub fn manage(user: &User) -> bool {
        xitekit_core::Permissions::allows(user, MANAGE_ITEMS)
    }
}

pub fn menu(path: &str) -> Menu {
    Menu::new()
        .item(MenuItem::new("dashboard", "Dashboard", "/dashboard").icon("i-heroicons-home"))
        .group(
            MenuGroup::new("account", "Account")
                .icon("i-heroicons-user")
                .entry(MenuItem::new("account.profile", "Profile", "/profile"))
                .entry(MenuItem::new(
                    "account.password",
                    "Change password",
                    "/profile/password",
                )),
        )
        .group(
            MenuGroup::new("admin", "Admin")
                .icon("i-heroicons-cog-6-tooth")
                .entry(
                    MenuItem::new("admin.items", "Manage items", "/admin/items").can(MANAGE_ITEMS),
                ),
        )
        .item(
            MenuItem::new("logout", "Sign out", auth::LOGOUT)
                .method(MenuMethod::Post)
                .icon("i-heroicons-arrow-right-on-rectangle"),
        )
        .activate(path)
}

#[laravel::auth::page(login)]
pub async fn show_login() -> inertia::Page {
    render(Page::form(auth::login()))
}

#[laravel::input]
#[validate(anyone)]
pub struct Login {
    #[transform(lowercase)]
    #[validate(required, email)]
    email: String,
    #[validate(required)]
    password: Password,
    #[serde(default)]
    remember: bool,
}

/// `POST /_xk/auth/login` (and `/login`). Failed attempts are limited to 5 a minute per email
/// and IP with the framework rate limiter; over the limit, the error is a 422 on `email`. A wrong password is a 422 with the error on `email`; success redirects to the page
/// the guest wanted, or `/dashboard`.
pub async fn login(auth: Auth<User>, login: ValidRequest<Login>) -> laravel::Result<Redirect> {
    let limit = Limit::per_minute(5);
    let key = format!("login:{}|{}", login.email, login.request().ip());
    if let Err(throttled) = rate_limit::check(&key, limit).await? {
        // Like Laravel's own login throttle: a 422 on `email`, so the form shows it (the spec
        // has no 429 body; see the questions file).
        let seconds = std::time::Duration::from(throttled.retry_after())
            .as_secs()
            .max(1);
        return Err(xitekit_laravel_rust::invalid(
            &ValidationError::new().error(
                "email",
                format!("Too many login attempts. Please try again in {seconds} seconds."),
            ),
        ));
    }

    if let Err(error) = auth
        .attempt(&login.email, &login.password)
        .remember(login.remember)
        .await
    {
        rate_limit::hit(&key, limit).await?;
        return Err(error);
    }
    rate_limit::clear(&key).await?;
    Ok(Redirect::intended(dashboard, ()).with(TOAST, toast(ToastType::Success, "Signed in.")))
}

pub async fn logout(auth: Auth<User>, inertia: Inertia) -> laravel::Result<Redirect> {
    auth.logout().await?;
    inertia.clear_history();
    Ok(Redirect::to("/login"))
}

pub async fn show_forgot() -> inertia::Page {
    render(Page::form(auth::forgot()))
}

#[laravel::input]
#[validate(anyone)]
pub struct Forgot {
    #[validate(required, email)]
    email: String,
}

/// Demo only: no mail is sent. Answers like a real endpoint would, without revealing whether
/// the address exists.
pub async fn forgot(Valid(_form): Valid<Forgot>) -> Redirect {
    Redirect::to("/login").with(
        "status",
        "If the address is registered, a reset link is on its way.",
    )
}

#[laravel::auth::page(reset_password)]
pub async fn show_reset(Params(token): Params<String>) -> inertia::Page {
    render(Page::form(auth::reset(token, "")))
}

/// Demo only: there are no reset tokens, so every token is rejected with a 422 on `email`.
pub async fn reset() -> laravel::Result<Redirect> {
    Err(xitekit_laravel_rust::invalid(
        &ValidationError::new().error("email", "This password reset token is invalid."),
    ))
}

#[laravel::auth::page(home)]
pub async fn dashboard(Authenticated(user): Authenticated<User>) -> laravel::Result<inertia::Page> {
    let table = items_table().authorize(&user);
    let data = items_data(&table);
    Ok(render(dashboard_page(table, data)))
}

/// `GET /admin/items`: the same table, behind the `manage` policy (403 for the viewer).
pub async fn admin_items(
    Authenticated(user): Authenticated<User>,
) -> laravel::Result<inertia::Page> {
    // A denial is laravel-rust's 403 `{"message": "This action is unauthorized."}`, which is
    // the spec's 403 body.
    user.authorize(ItemPolicy::manage, ()).await?;
    let table = items_table().authorize(&user);
    let data = items_data(&table);
    Ok(render(Page::table(table, data)))
}

#[cfg(not(feature = "provisional-dashboard"))]
fn dashboard_page(table: Table, data: TableData) -> Page {
    // Spec 0.2.0-alpha.0 has no dashboard kind: the protected page is a table page.
    Page::table(table, data)
}

#[cfg(feature = "provisional-dashboard")]
fn dashboard_page(table: Table, data: TableData) -> Page {
    use xitekit_core::provisional::dashboard::{Dashboard, Widget};

    let total = data.meta.total;
    let dashboard = Dashboard::new("dashboard")
        .title("Dashboard")
        .widget(Widget::stat("Items", total).icon("i-heroicons-cube"))
        .widget(
            Widget::stat(
                "Revenue",
                Money::new(Decimal::new(125_000, 2), Currency::UAH),
            )
            .delta(Decimal::new(125, 1), "up", "positive"),
        )
        .widget(Widget::table(table));
    Page::dashboard(dashboard).data(data)
}

fn items_table() -> Table {
    Table::new("admin.items")
        .title("Items")
        .breadcrumbs([Breadcrumb::new("Dashboard")])
        .column(
            Column::formatted("id", TextFormat::Id)
                .title("ID")
                .sortable()
                .width(1),
        )
        .column(Column::text("name").title("Name").sortable())
        .column(Column::badge("status").title("Status"))
        .column(Column::formatted("price", TextFormat::Money).title("Price"))
        .column(Column::actions("actions"))
        .search(SearchSpec::fields(["name"]).placeholder("Search"))
        .sort("-id", ["id", "name"])
        .per_page(25)
        .command(Command::link("create", "Create", "/admin/items/create").can(MANAGE_ITEMS))
        .command(
            Command::row_modal("edit", "Edit", FormRef::new("admin.items.edit-form"))
                .can(MANAGE_ITEMS),
        )
        .command(
            Command::row_action("archive", "Archive")
                .confirm("Archive this item?")
                .can(MANAGE_ITEMS),
        )
}

fn items_data(table: &Table) -> TableData {
    let items = [
        (3, "Gamma Widget", "draft", 990),
        (2, "Beta Widget", "active", 2500),
        (1, "Alpha Widget", "active", 1250),
    ];
    let buttons = table.row_button_keys();
    let rows = items
        .into_iter()
        .map(|(id, name, status, cents)| {
            let price = Money::new(Decimal::new(cents, 2), Currency::UAH);
            let formatted = format!("{} ₴", price.amount_string().replace('.', ","));
            let (text, color) = if status == "active" {
                ("Active", "success")
            } else {
                ("Draft", "gray")
            };
            Row::new(id)
                .cell("id", Cell::new(id))
                .cell("name", Cell::new(name))
                .cell("status", Cell::new(status).text(text).color(color))
                .cell("price", Cell::money(price, formatted))
                .buttons(buttons.clone())
        })
        .collect::<Vec<_>>();
    let total = rows.len() as u64;
    TableData::new(rows, TableMeta::paginate(1, 25, total).sort("-id"))
}

/// `POST {endpoint}/buttons/archive`: the policy is checked on every call (403 for the viewer).
pub async fn archive_item(Authenticated(user): Authenticated<User>) -> laravel::Result<Redirect> {
    // A denial is laravel-rust's 403 `{"message": "This action is unauthorized."}`, which is
    // the spec's 403 body.
    user.authorize(ItemPolicy::manage, ()).await?;
    Ok(Redirect::to("/dashboard").with(
        TOAST,
        toast(ToastType::Info, "Demo only: nothing was archived."),
    ))
}

pub async fn show_profile(Authenticated(user): Authenticated<User>) -> inertia::Page {
    render(Page::form(auth::profile_edit(
        user.name.clone(),
        user.email.clone(),
    )))
}

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateProfile {
    #[validate(required, max_length(255))]
    name: String,
    #[validate(required, email)]
    email: String,
}

/// Demo only: the demo users are fixed, so the profile is validated and not stored.
pub async fn update_profile(Valid(_form): Valid<UpdateProfile>) -> Redirect {
    Redirect::to("/profile").with(
        TOAST,
        toast(ToastType::Info, "Demo only: the profile was not changed."),
    )
}

pub async fn show_profile_password() -> inertia::Page {
    render(Page::form(auth::profile_password()))
}

#[laravel::input]
#[validate(authenticated)]
pub struct UpdatePassword {
    #[validate(required, current_password)]
    current_password: Password,
    #[validate(required, password, confirmed)]
    password: Password,
}

pub async fn update_password(
    auth: Auth<User>,
    Valid(form): Valid<UpdatePassword>,
) -> laravel::Result<Redirect> {
    auth.update_password(&form.password).await?;
    Ok(Redirect::to("/profile/password")
        .with(TOAST, toast(ToastType::Success, "Password updated.")))
}

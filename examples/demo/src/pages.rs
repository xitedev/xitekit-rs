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
    Breadcrumb, Cell, Column, Command, CommandResponse, Currency, Dashboard, FormRef, Menu,
    MenuGroup, MenuItem, MenuMethod, Money, Page, Row, SearchSpec, StatDelta, Table, TableData,
    TableMeta, TableWidgetResponse, TextFormat, Toast, ToastType, Tone, ValidationError, Widget,
    auth,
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

/// The items table page.
pub const ITEMS_PAGE: &str = "/admin/items";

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
                .entry(MenuItem::new("admin.items", "Manage items", ITEMS_PAGE).can(MANAGE_ITEMS)),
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
    // No `register` link: the demo has no registration, and an absent link is not rendered.
    render(Page::form(
        auth::login().links(auth::AuthLinks::new().forgot("/forgot-password")),
    ))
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
    // Not `Redirect::intended`: that sends the absolute URL remembered from the guest's request,
    // and redirects after an auth step are same-origin `localHref`s.
    let target = xitekit_laravel_rust::intended_page(login.request(), "/dashboard");
    Ok(Redirect::to(target.as_str()).with(TOAST, toast(ToastType::Success, "Signed in.")))
}

/// `POST /_xk/auth/logout`: an action, not a preset form. Behind `PageForm` (see `web`), an
/// Inertia visit gets `303 /login`, so the browser follows with a `GET`, and a JSON client gets
/// `{"redirect": "/login"}` (D22).
pub async fn logout(auth: Auth<User>, inertia: Inertia) -> laravel::Result<Redirect> {
    auth.logout().await?;
    inertia.clear_history();
    Ok(Redirect::to("/login").status(StatusCode::SEE_OTHER))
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
        TOAST,
        toast(
            ToastType::Info,
            "If the address is registered, a reset link is on its way.",
        ),
    )
}

#[laravel::auth::page(reset_password)]
pub async fn show_reset(Params(token): Params<String>) -> inertia::Page {
    render(Page::form(auth::reset(token, "")))
}

#[laravel::input]
#[validate(anyone)]
pub struct ResetToken {
    token: String,
}

/// The page of a failed reset: `/reset-password/{token}` with the submitted token as one
/// encoded path segment; `None` (so `/forgot-password`) when there is no usable token.
pub fn reset_page(request: &Request) -> Option<String> {
    let ResetToken { token } = request.parse().ok()?;
    Some(format!(
        "/reset-password/{}",
        xitekit_core::path_segment(&token)?
    ))
}

#[laravel::input]
#[validate(anyone)]
pub struct Reset {
    #[validate(required)]
    token: String,
    #[validate(required, email)]
    email: String,
    #[validate(required, password, confirmed)]
    password: Password,
}

/// Demo only: there are no reset tokens, so every valid request is rejected with a 422 on
/// `email`.
pub async fn reset(Valid(_form): Valid<Reset>) -> laravel::Result<Redirect> {
    Err(xitekit_laravel_rust::invalid(
        &ValidationError::new().error("email", "This password reset token is invalid."),
    ))
}

/// Dashboard id; lazy widget URLs live under `/_xk/dashboard/{id}/widgets/`.
pub const DASHBOARD: &str = "dashboard";
/// Lazy widget endpoint (admin only).
pub const TOP_ITEMS_URL: &str = "/_xk/dashboard/dashboard/widgets/top-items";

/// Every plain-JSON call under this prefix carries `X-Xitekit: 1` (spec D24): widgets, the
/// row action, JSON clients of the preset endpoints. Inertia visits pass.
pub const XK_PREFIX: &str = "/_xk/";

/// `GET /dashboard`: stat cards, the latest items as an embedded table widget and, for admins,
/// a lazily loaded table widget. Widgets the user may not see are absent.
#[laravel::auth::page(home)]
pub async fn dashboard(Authenticated(user): Authenticated<User>) -> laravel::Result<inertia::Page> {
    let recent = recent_items_table().authorize(&user);
    let recent_data = items_data(&recent, 5);
    let revenue = ITEMS
        .iter()
        .map(|item| Decimal::new(item.cents, 2))
        .sum::<Decimal>();
    let active = ITEMS.iter().filter(|item| item.status == "active").count();

    let dashboard = Dashboard::new(DASHBOARD)
        .title("Dashboard")
        .grid(12)
        .widget({
            let items = Widget::stat("items", "Items", ITEMS.len())
                .icon("i-heroicons-cube")
                .span(4);
            // Only link to the page the user may open; the viewer would get a 403 there.
            if xitekit_core::Permissions::allows(&user, MANAGE_ITEMS) {
                items.href(ITEMS_PAGE)
            } else {
                items
            }
        })
        .widget(Widget::stat("active-items", "Active items", active).span(4))
        .widget(
            Widget::stat(
                "revenue",
                "Revenue (30 days)",
                // Sums of whole kopiykas: already at the minor unit, nothing to round.
                Money::new(revenue, Currency::UAH).expect("whole kopiykas"),
            )
            .delta(
                StatDelta::change(Decimal::new(125, 1))
                    .tone(Tone::Success)
                    .percent(),
            )
            .span(4)
            .can(MANAGE_ITEMS),
        )
        .widget(
            Widget::table("recent-items", recent, recent_data)
                .title("Recent items")
                .span(8),
        )
        .widget(
            Widget::lazy_table("top-items", TOP_ITEMS_URL)
                .title("Top items")
                .span(4)
                .can(MANAGE_ITEMS),
        )
        .authorize(&user);
    Ok(render(Page::dashboard(dashboard)))
}

/// `GET /_xk/dashboard/dashboard/widgets/top-items`: the lazy widget's `{table, data}`. A URL on
/// the wire is not a grant, so the policy is checked again (403 `{message}` for the viewer).
pub async fn top_items(
    Authenticated(user): Authenticated<User>,
) -> laravel::Result<Json<TableWidgetResponse>> {
    user.authorize(ItemPolicy::manage, ()).await?;
    let table = Table::new("dashboard.top-items")
        .column(Column::text("name").title("Name"))
        .column(Column::formatted("price", TextFormat::Money).title("Price"))
        .per_page(3);
    let mut items: Vec<&Item> = ITEMS.iter().collect();
    items.sort_by_key(|item| std::cmp::Reverse(item.cents));
    let rows = items
        .into_iter()
        .take(3)
        .map(|item| {
            Row::new(item.id)
                .cell("name", Cell::new(item.name))
                .cell("price", price_cell(item.cents))
        })
        .collect();
    let data = TableData::new(rows, TableMeta::paginate(1, 3, 3).sort("-price"));
    Ok(Json(TableWidgetResponse::new(table, data)))
}

/// `GET /admin/items`: the items table page, behind the `manage` policy (403 for the viewer).
pub async fn admin_items(
    Authenticated(user): Authenticated<User>,
) -> laravel::Result<inertia::Page> {
    // A denial is laravel-rust's 403 `{"message": "This action is unauthorized."}`, which is
    // the spec's 403 body.
    user.authorize(ItemPolicy::manage, ()).await?;
    let table = items_table().authorize(&user);
    let data = items_data(&table, 25);
    Ok(render(Page::table(table, data)))
}

/// A demo item (synthetic).
pub struct Item {
    id: i64,
    name: &'static str,
    status: &'static str,
    cents: i64,
}

const ITEMS: &[Item] = &[
    Item {
        id: 4,
        name: "Delta Widget",
        status: "active",
        cents: 4_200,
    },
    Item {
        id: 3,
        name: "Gamma Widget",
        status: "draft",
        cents: 990,
    },
    Item {
        id: 2,
        name: "Beta Widget",
        status: "active",
        cents: 2_500,
    },
    Item {
        id: 1,
        name: "Alpha Widget",
        status: "active",
        cents: 1_250,
    },
];

fn price_cell(cents: i64) -> Cell {
    // Whole kopiykas: already at the minor unit, nothing to round.
    let price = Money::new(Decimal::new(cents, 2), Currency::UAH).expect("whole kopiykas");
    let formatted = format!("{} ₴", price.amount_string().replace('.', ","));
    Cell::money(price, formatted)
}

/// The table inside the dashboard: latest items, no commands.
fn recent_items_table() -> Table {
    Table::new("dashboard.recent-items")
        .column(Column::formatted("id", TextFormat::Id).title("ID"))
        .column(Column::text("name").title("Name"))
        .column(Column::badge("status").title("Status"))
        .column(Column::formatted("price", TextFormat::Money).title("Price"))
        .per_page(5)
}

fn items_table() -> Table {
    Table::new("admin.items")
        .title("Items")
        .breadcrumbs([
            Breadcrumb::link("Dashboard", "/dashboard"),
            Breadcrumb::new("Items"),
        ])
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

fn items_data(table: &Table, per_page: u64) -> TableData {
    let buttons = table.row_button_keys();
    let rows: Vec<Row> = ITEMS
        .iter()
        .take(usize::try_from(per_page).unwrap_or(usize::MAX))
        .map(|item| {
            let (text, color) = if item.status == "active" {
                ("Active", "success")
            } else {
                ("Draft", "gray")
            };
            let row = Row::new(item.id)
                .cell("id", Cell::new(item.id))
                .cell("name", Cell::new(item.name))
                .cell("status", Cell::new(item.status).text(text).color(color))
                .cell("price", price_cell(item.cents));
            if buttons.is_empty() {
                row
            } else {
                row.buttons(buttons.clone())
            }
        })
        .collect();
    let total = ITEMS.len() as u64;
    TableData::new(rows, TableMeta::paginate(1, per_page, total).sort("-id"))
}

/// The row command request `{rowKey}` (`command.schema.json#/$defs/buttonRequest`).
#[laravel::input]
#[validate(authenticated)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveRequest {
    #[validate(required)]
    row_key: i64,
}

/// `POST {endpoint}/buttons/archive` with `{rowKey}`: the policy is checked on every call (403
/// for the viewer), then the row is looked up (404 for a key that is not a row). An Inertia
/// visit is sent back to the table with a toast (`303`, so the browser follows with a `GET`);
/// any other client, which sends `X-Xitekit: 1`, gets the spec's `CommandResponse`
/// (`buttonResponse`).
pub async fn archive_item(
    Authenticated(user): Authenticated<User>,
    body: ValidRequest<ArchiveRequest>,
) -> laravel::Result<Response> {
    // A denial is laravel-rust's 403 `{"message": "This action is unauthorized."}`, which is
    // the spec's 403 body.
    user.authorize(ItemPolicy::manage, ()).await?;
    let Some(item) = ITEMS.iter().find(|item| item.id == body.row_key) else {
        return Err(xitekit_laravel_rust::not_found());
    };
    let message = format!("Demo only: “{}” was not archived.", item.name);
    if body.request().header("x-inertia").is_some() {
        return Ok(Redirect::to(ITEMS_PAGE)
            .status(StatusCode::SEE_OTHER)
            .with(TOAST, toast(ToastType::Info, &message))
            .into_response());
    }
    let answer = CommandResponse::new()
        .redirect(ITEMS_PAGE)
        .toast(toast(ToastType::Info, &message));
    Ok(Json(answer).into_response())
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

//! Handlers. Pages are built with xitekit-core and rendered through laravel-rust's Inertia
//! middleware with `xitekit_laravel_rust::render`.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use laravel::auth::{Auth, Authenticated, policy};
use laravel::axum::extract::Query;
use laravel::hash::Password;
use laravel::inertia::{self, Inertia};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::validation::ValidRequest;
use rust_decimal::Decimal;
use xitekit_core::{
    Breadcrumb, Cell, Column, Command, CommandResponse, Currency, Dashboard, FormRef, IgnoreReason,
    IgnoredParam, Menu, MenuGroup, MenuItem, MenuMethod, Money, Page, Row, SearchSpec, StatDelta,
    Table, TableData, TableMeta, TableWidgetResponse, TextFormat, Toast, ToastType, Tone,
    ValidationError, Widget, auth,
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

/// The message of a throttled login, under `email` (`PageForm::on_throttle`).
pub fn login_throttle(seconds: u64) -> String {
    let unit = if seconds == 1 { "second" } else { "seconds" };
    format!("Too many login attempts. Please try again in {seconds} {unit}.")
}

#[laravel::auth::page(login)]
pub async fn show_login() -> laravel::Result<inertia::Page> {
    // No `register` link: the demo has no registration, and an absent link is not rendered.
    let form = auth::login().links(auth::AuthLinks::new().forgot("/forgot-password"));
    // Without remember-me (`DEMO_REMEMBER_ME=false`), the checkbox is not on the form.
    let form = if crate::DemoOptions::current().await?.remember {
        form
    } else {
        form.without_remember()
    };
    Ok(render(Page::form(form)))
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
/// and IP with the framework rate limiter. Over the limit, `TooManyAttempts` goes to
/// `page_form_errors`: an Inertia visit is sent back to `/login` with the message under `email`
/// (see [`login_throttle`]), a JSON client gets `429` with `Retry-After`. A wrong password is a
/// 422 with the error on `email`; success redirects to the page the guest wanted, or
/// `/dashboard`.
pub async fn login(auth: Auth<User>, login: ValidRequest<Login>) -> laravel::Result<Redirect> {
    let limit = Limit::per_minute(5);
    let key = format!("login:{}|{}", login.email, login.request().ip());
    rate_limit::check(&key, limit).await??;

    // Remember-me only where the demo offers it (`DemoOptions`), whatever the client posts.
    let remember = login.remember && crate::DemoOptions::current().await?.remember;
    if let Err(error) = auth
        .attempt(&login.email, &login.password)
        .remember(remember)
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
    let mut latest = TableQuery::first_page(&recent, 5);
    "-id".clone_into(&mut latest.sort);
    let recent_data = items_data(&recent, &latest);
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
///
/// The widget enables no `features`, so every table parameter on its URL is ignored with
/// reason `disabled` (`meta.ignored`, D17).
pub async fn top_items(
    Authenticated(user): Authenticated<User>,
    Query(query): Query<Vec<(String, String)>>,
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
    let mut meta = TableMeta::paginate(1, 3, 3).sort("-price");
    meta.ignored = TableQuery::all_disabled(&query);
    Ok(Json(TableWidgetResponse::new(
        table,
        TableData::new(rows, meta),
    )))
}

/// `GET /admin/items`: the items table page, behind the `manage` policy (403 for the viewer).
/// It applies the table query (`?page=2&sort=name&search=beta&search[name]=..`) and lists what
/// it drops in `meta.ignored` ([`TableQuery`]).
pub async fn admin_items(
    Authenticated(user): Authenticated<User>,
    Query(query): Query<Vec<(String, String)>>,
) -> laravel::Result<inertia::Page> {
    // A denial is laravel-rust's 403 `{"message": "This action is unauthorized."}`, which is
    // the spec's 403 body.
    user.authorize(ItemPolicy::manage, ()).await?;
    let table = items_table().authorize(&user);
    let query = TableQuery::read(&table, ITEMS_PER_PAGE, &query);
    let data = items_data(&table, &query);
    Ok(render(Page::table(table, data)))
}

/// Rows per page of the items table (it offers no `perPageOptions`).
const ITEMS_PER_PAGE: u64 = 25;

/// What a demo table applies from its query (spec §8.1, §8.14), read in query-string order:
///
/// - `page`: a page number, decimal digits from 1 to `MAX_SAFE_INTEGER` (anything else, a
///   sign, `0`, a page above 2^53 − 1 included, is page 1; a safe page past the last one is
///   empty);
/// - `sort`: the keys in `sort.allowed`, each once; any other key is dropped (`masked` for a
///   masked column, `not_allowed` for another column, `unknown` otherwise; core relabels a
///   hidden column `unknown` when it serializes the data). The last
///   `sort` wins, and one without a usable key leaves the default sort;
/// - `search`: the global term; `search[key]`: keys of the SearchSpec allowlist (otherwise
///   dropped as for `sort`); both `disabled` when the table has no search;
/// - `strict`: `disabled` (the demo tables have no `strictToggle`);
/// - `filter[..]` and the legacy `filter` string: `unknown` (the demo tables have no filters);
/// - `perPage`: only the table's own page size, written as a page number; anything else is
///   `disabled`.
///
/// Dropped parameters go to `meta.ignored`, with the value for unbracketed ones. Other query
/// keys are not table parameters and are left alone.
#[derive(Debug, Clone)]
struct TableQuery {
    page: u64,
    per_page: u64,
    sort: String,
    term: String,
    fields: BTreeMap<String, String>,
    ignored: Vec<IgnoredParam>,
}

impl TableQuery {
    /// The first page in the table's default sort.
    fn first_page(table: &Table, per_page: u64) -> Self {
        Self {
            page: 1,
            per_page,
            sort: table
                .sort
                .as_ref()
                .and_then(|sort| sort.default.clone())
                .unwrap_or_default(),
            term: String::new(),
            fields: BTreeMap::new(),
            ignored: Vec::new(),
        }
    }

    fn read(table: &Table, per_page: u64, query: &[(String, String)]) -> Self {
        let mut read = Self::first_page(table, per_page);
        let allowed: &[String] = table.sort.as_ref().map_or(&[], |sort| &sort.allowed);
        let search = table.search.as_ref().filter(|search| search.enabled);
        let allowlist: &[String] = search
            .and_then(|search| search.allowlist.as_deref())
            .unwrap_or_default();
        let dropped = |key: &str| match table.columns.iter().find(|column| column.name == key) {
            Some(column) if column.is_masked() => IgnoreReason::Masked,
            Some(_) => IgnoreReason::NotAllowed,
            None => IgnoreReason::Unknown,
        };
        for (param, value) in query {
            let bracketed = |name: &str| {
                param
                    .strip_prefix(name)
                    .and_then(|rest| rest.strip_prefix('['))
                    .and_then(|rest| rest.split_once(']'))
                    .map(|(key, _)| key)
            };
            match param.as_str() {
                "page" => read.page = page_number(value).unwrap_or(1),
                "perPage" if page_number(value) == Some(per_page) => {}
                "perPage" | "strict" => read
                    .ignored
                    .push(IgnoredParam::new(param, IgnoreReason::Disabled).value(value)),
                "sort" => {
                    let mut keys: Vec<&str> = Vec::new();
                    for part in value.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                        let key = part.strip_prefix('-').unwrap_or(part);
                        if !allowed.iter().any(|allowed| allowed == key) {
                            read.ignored
                                .push(IgnoredParam::new("sort", dropped(key)).value(part));
                        } else if !keys.iter().any(|k| k.trim_start_matches('-') == key) {
                            keys.push(part);
                        }
                    }
                    // A later `sort` replaces an earlier one; with no usable key, the default.
                    read.sort = if keys.is_empty() {
                        Self::first_page(table, per_page).sort
                    } else {
                        keys.join(",")
                    };
                }
                "search" if search.is_some() => value.trim().clone_into(&mut read.term),
                "search" => read
                    .ignored
                    .push(IgnoredParam::new(param, IgnoreReason::Disabled).value(value)),
                "filter" => read
                    .ignored
                    .push(IgnoredParam::new(param, IgnoreReason::Unknown).value(value)),
                _ => {
                    if let Some(key) = bracketed("search") {
                        if search.is_none() {
                            read.ignored
                                .push(IgnoredParam::new(param, IgnoreReason::Disabled));
                        } else if allowlist.iter().any(|allowed| allowed == key) {
                            read.fields.insert(key.to_owned(), value.trim().to_owned());
                        } else {
                            read.ignored.push(IgnoredParam::new(param, dropped(key)));
                        }
                    } else if bracketed("filter").is_some() {
                        read.ignored
                            .push(IgnoredParam::new(param, IgnoreReason::Unknown));
                    }
                }
            }
        }
        read
    }

    /// The table parameters of `query` (`page`, `perPage`, `sort`, `search`, `strict`,
    /// `search[..]`, `filter[..]`), each ignored with reason `disabled`: a table widget without
    /// `features` reads none of them. The legacy `filter` string is not a table parameter, so
    /// it is `unknown`, as on any table (decisions S9). Values are echoed for unbracketed ones.
    fn all_disabled(query: &[(String, String)]) -> Vec<IgnoredParam> {
        query
            .iter()
            .filter_map(|(param, value)| {
                let disabled = IgnoredParam::new(param, IgnoreReason::Disabled);
                if param == "filter" {
                    Some(IgnoredParam::new(param, IgnoreReason::Unknown).value(value))
                } else if ["page", "perPage", "sort", "search", "strict"].contains(&param.as_str())
                {
                    Some(disabled.value(value))
                } else if ["search[", "filter["]
                    .iter()
                    .any(|prefix| param.starts_with(prefix) && param.contains(']'))
                {
                    Some(disabled)
                } else {
                    None
                }
            })
            .collect()
    }

    /// Whether `name` matches the search: every word of the term, and of each `search[name]`
    /// value, occurs in it (hybrid mode, case-insensitive).
    fn matches(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        std::iter::once(&self.term)
            .chain(self.fields.values())
            .flat_map(|term| term.split_whitespace())
            .all(|word| name.contains(&word.to_lowercase()))
    }
}

/// A page number or page size from a query: decimal digits only, from 1 to
/// [`MAX_SAFE_INTEGER`](xitekit_core::number::MAX_SAFE_INTEGER), so it always fits the meta on
/// the wire. A sign, a blank, `0` or a larger number is `None`.
fn page_number(value: &str) -> Option<u64> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse::<u64>().ok().filter(|number| {
        (1..=xitekit_core::number::MAX_SAFE_INTEGER.unsigned_abs()).contains(number)
    })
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
        .search(
            SearchSpec::fields(["name"])
                .allowlist(["name"])
                .placeholder("Search"),
        )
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

fn items_data(table: &Table, query: &TableQuery) -> TableData {
    let buttons = table.row_button_keys();
    let mut items: Vec<&Item> = ITEMS
        .iter()
        .filter(|item| query.matches(item.name))
        .collect();
    // Stable sorts from the least significant key: `id` breaks ties, so pages are stable, then
    // the sort keys from last to first.
    for part in std::iter::once("id").chain(query.sort.split(',').rev()) {
        let key = part.strip_prefix('-').unwrap_or(part);
        let descending = part.starts_with('-');
        items.sort_by(|a, b| {
            let order = match key {
                "name" => a.name.cmp(b.name),
                "id" => a.id.cmp(&b.id),
                _ => std::cmp::Ordering::Equal,
            };
            if descending { order.reverse() } else { order }
        });
    }
    let total = items.len() as u64;
    let per_page = usize::try_from(query.per_page).unwrap_or(usize::MAX);
    let skip = usize::try_from(query.page - 1)
        .unwrap_or(usize::MAX)
        .saturating_mul(per_page);
    let rows: Vec<Row> = items
        .into_iter()
        .skip(skip)
        .take(per_page)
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
    let mut meta = TableMeta::paginate(query.page, query.per_page, total).sort(&query.sort);
    meta.search.term.clone_from(&query.term);
    meta.search.fields.clone_from(&query.fields);
    meta.ignored.clone_from(&query.ignored);
    TableData::new(rows, meta)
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

#[cfg(test)]
mod tests {
    use serde_json::json;
    use xitekit_core::Mask;

    use super::*;

    /// Round 3 N2: a dropped key of a masked column is `masked`; one of a hidden column leaves
    /// as `unknown`, exactly like a column that does not exist (Q13), once core serializes it.
    #[test]
    fn dropped_keys_of_masked_and_hidden_columns() {
        let none: &[&str] = &[];
        let table = Table::new("people")
            .column(Column::text("name").sortable())
            .column(Column::text("phone").masked(Mask::phone(4)))
            .column(Column::text("cost").can("people.cost"))
            .sort("name", ["name"])
            .search(SearchSpec::fields(["name"]).allowlist(["name"]))
            .authorize(none);
        let query: Vec<(String, String)> = [
            ("sort", "phone,-cost,nope,name"),
            ("search[phone]", "1"),
            ("search[cost]", "1"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let read = TableQuery::read(&table, 25, &query);
        assert_eq!(read.sort, "name");
        let reasons: Vec<IgnoreReason> = read.ignored.iter().map(|i| i.reason).collect();
        assert_eq!(
            reasons,
            [
                IgnoreReason::Masked,
                IgnoreReason::NotAllowed,
                IgnoreReason::Unknown,
                IgnoreReason::Masked,
                IgnoreReason::NotAllowed,
            ]
        );

        let mut meta = TableMeta::paginate(1, 25, 0).sort(&read.sort);
        meta.ignored = read.ignored;
        let sent = table
            .visible_data(&TableData::new(Vec::new(), meta))
            .unwrap();
        let sent = serde_json::to_value(&sent.meta.ignored).unwrap();
        assert_eq!(
            sent,
            json!([
                {"param": "sort", "value": "phone", "reason": "masked"},
                {"param": "sort", "value": "-cost", "reason": "unknown"},
                {"param": "sort", "value": "nope", "reason": "unknown"},
                {"param": "search[phone]", "reason": "masked"},
                {"param": "search[cost]", "reason": "unknown"},
            ])
        );
    }

    /// Round 4 S1: only digits from 1 to 2^53 − 1 are a page number.
    #[test]
    fn page_numbers_stay_in_the_safe_range() {
        assert_eq!(page_number("1"), Some(1));
        assert_eq!(page_number("02"), Some(2));
        assert_eq!(page_number("9007199254740991"), Some(9_007_199_254_740_991));
        for unusable in [
            "",
            "0",
            "-1",
            "+2",
            " 2",
            "2 ",
            "1e3",
            "2.0",
            "abc",
            "٣",
            "9007199254740992",
            "18446744073709551615",
            "18446744073709551616",
            "99999999999999999999999999999999",
        ] {
            assert_eq!(page_number(unusable), None, "{unusable:?}");
        }
    }
}

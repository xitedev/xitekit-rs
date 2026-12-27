//! Handlers. Pages are built with xitekit-core and rendered through laravel-rust's Inertia
//! middleware with `xitekit_laravel_rust::render`.

use std::sync::atomic::{AtomicU64, Ordering};

use laravel::auth::{Auth, Authenticated, policy};
use laravel::hash::Password;
use laravel::inertia;
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::validation::ValidRequest;
use xitekit_core::Decimal;
use xitekit_core::{
    ActivityBlock, ActivityEntry, Back, Badge, Breadcrumb, Breadcrumbs, Cell, ChartData, ChartKind,
    ChartWidgetResponse, Column, Command, CommandKind, CommandResponse, CommandScope, Currency,
    Dashboard, Detail, DetailItem, Field, FieldsBlock, Filter, FilterEnum, FilterInput, Form,
    FormPage, FormRef, Head, Key, Mask, Menu, MenuGroup, MenuItem, MenuMethod, Money, Page, Row,
    SaveResponse, SaveStatus, SavedModel, Scalar, SearchSpec, SortKey, StatContent, StatDelta,
    StatWidgetResponse, Table, TableData, TableQuery, TableWidgetResponse, TextFormat, TimeAxis,
    Toast, ToastType, Tone, ValidationError, ValueFormat, Widget, XType, XUnit, auth,
};
use xitekit_laravel_rust::two_factor::DeviceRevocation;
use xitekit_laravel_rust::two_factor::TwoFactorStore as _;
use xitekit_laravel_rust::{
    Answer, ResolvedFile, SignedMedia, Uploads, button_request, detail_button_request,
    media_not_found, render, save_answer, signed_media_answer,
};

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
        .activate_prefix(path)
}

/// The message of a throttled login, under `email` (`PageForm::on_throttle`).
pub fn login_throttle(seconds: u64) -> String {
    let unit = if seconds == 1 { "second" } else { "seconds" };
    format!("Too many login attempts. Please try again in {seconds} {unit}.")
}

/// The login page; with phone accounts only (D111), the phone one.
#[laravel::auth::page(login)]
pub async fn show_login() -> laravel::Result<Response> {
    if crate::DemoOptions::current().await?.phone_only {
        return crate::phone::show_login().await;
    }
    // No `register` link on the page: the demo's sign-up (D107) sends no mail and has no link
    // page, so it is for the conformance case only; an absent link is not rendered.
    let form = auth::login().links(auth::AuthLinks::new().forgot("/forgot-password"));
    // D215: the provider buttons, only for configured providers.
    let social = laravel::container::resolve::<crate::social::Social>().await?;
    let form = match social.providers() {
        Some(providers) => form.providers(providers),
        None => form,
    };
    // Without remember-me (`DEMO_REMEMBER_ME=false`), the checkbox is not on the form.
    let form = if crate::DemoOptions::current().await?.remember {
        form
    } else {
        form.without_remember()
    };
    Ok(render(Page::form(form)).into_response())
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

/// `POST /_xk/auth/login` (and `/login`). Attempts are limited per email and client network
/// with the framework rate limiter (`DemoOptions::login_limit`, 5 a minute by default). The
/// attempt is taken before the password, atomically, so a locked email refuses the correct one
/// too and parallel guesses cannot pass one check together; a sign-in clears it, a refused
/// attempt is not counted (D178). The password is checked by [`credentials`], not
/// `Auth::validate`, so this limit is the only one. Over the limit, `TooManyAttempts` goes to
/// `page_form_errors`: an Inertia visit is sent back to `/login` with the message under `email`
/// (see [`login_throttle`]), a JSON client gets `429` with `Retry-After`. A wrong password is a
/// 422 with the error on `email`; success redirects to the page the guest wanted, or
/// `/dashboard`.
pub async fn login(auth: Auth<User>, login: ValidRequest<Login>) -> laravel::Result<Response> {
    let options = crate::DemoOptions::current().await?;
    let (max, seconds) = options.login_limit;
    let limit = Limit::per(
        max,
        laravel::time::SignedDuration::from_secs(seconds.into()),
    );
    let key = format!("login:{}|{}", login.email, login.request().ip_network());
    #[cfg(test)]
    let checked_later = options.password_before_limit
        && credentials(&login.email, &login.password).await?.is_some();
    #[cfg(not(test))]
    let checked_later = false;
    if options.submit_limits && !checked_later {
        rate_limit::attempt(&key, limit).await??;
    }

    // Remember-me only where the demo offers it (`DemoOptions`), whatever the client posts.
    let remember = login.remember && options.remember;
    let Some(user) = credentials(&login.email, &login.password).await? else {
        return Err(xitekit_laravel_rust::invalid(
            &ValidationError::new().error("email", LOGIN_FAILED),
        ));
    };
    rate_limit::clear(&key).await?;
    let flows = laravel::container::resolve::<crate::two_factor::Flows>().await?;
    // No "signed in" toast on the way to the challenge.
    if flows.store().enrollment(&user).await?.is_none() {
        login
            .request()
            .session()?
            .flash(TOAST, toast(ToastType::Success, "Signed in."));
    }
    // The second step (D76): without two-factor, a new login session (tokens and child-form
    // handles of the old one end), a fresh browser history and a full page load to the page
    // the guest wanted (never `Redirect::intended`'s absolute URL); with two-factor, the
    // challenge. Remember-me is applied only after the challenge passed.
    flows
        .sign_in(login.request(), &auth, &user, remember, "/dashboard")
        .await
}

/// The account whose email and password match. Not `Auth::validate`: since laravel-rust 0.6 it
/// also counts five attempts a minute per login and client network, which would refuse logins
/// the demo's declared limit allows (a case's `auth.loginThrottle`, or a case that lifts the
/// limits). An application without such a limit calls `validate` instead (gap 25).
///
/// The timing padding and the rehash of `validate` are kept (not its `CredentialsValidated`
/// event): a missing account or a hash that is not bcrypt spends one hash
/// at the configured rounds, and a hash at other rounds is checked while one is made, so every
/// answer takes at least as long as a check at the configured rounds; a hash at other rounds is
/// replaced once the password matches.
async fn credentials(email: &str, password: &Password) -> laravel::Result<Option<User>> {
    let users = laravel::container::resolve::<crate::users::DemoUsers>().await?;
    let user = laravel::auth::UserProvider::find_for_login(&*users, email).await?;
    let Some(user) = user.filter(|user| is_bcrypt(user.password.as_ref())) else {
        laravel::hash::make(password.as_str()).await?;
        return Ok(None);
    };
    if !laravel::hash::needs_rehash(&user.password) {
        return Ok(laravel::hash::check(password.as_str(), &user.password)
            .await
            .then_some(user));
    }
    let (matches, fresh) = tokio::join!(
        laravel::hash::check(password.as_str(), &user.password),
        laravel::hash::make(password.as_str()),
    );
    if !matches {
        return Ok(None);
    }
    laravel::auth::UserProvider::update_password(&*users, &user, &fresh?).await?;
    laravel::auth::UserProvider::find(&*users, &user.id).await
}

fn is_bcrypt(hash: &str) -> bool {
    ["$2y$", "$2b$", "$2a$"]
        .iter()
        .any(|prefix| hash.starts_with(prefix))
}

/// `POST /_xk/auth/logout`: an action, not a preset form. An Inertia visit gets `303` to
/// `/login` (D162), whose page clears the history; behind `PageForm` (see `web`) a JSON
/// client gets `{"redirect": "/login"}` (D22). Both carry `Clear-Site-Data: "cache"`.
pub async fn logout(auth: Auth<User>) -> laravel::Result<inertia::HttpResponse> {
    auth.logout().await?;
    xitekit_laravel_rust::signed_out("/login")
}

/// The sign-up page (D107).
pub const REGISTER_PAGE: &str = "/register";

/// `auth.register.sent` (D107).
pub const REGISTER_SENT: &str = "Check your email to finish creating your account.";

pub async fn show_register() -> inertia::Page {
    render(Page::form(auth::register()))
}

#[laravel::input]
#[validate(anyone)]
pub struct Register {
    #[validate(required, max_length(255))]
    name: String,
    #[validate(required, email, max_length(255))]
    email: String,
    #[validate(required, password)]
    password: Password,
    #[validate(required)]
    password_confirmation: Password,
}

/// `POST /_xk/auth/register` (D107): a sign-up never signs in, and an email that has an
/// account answers exactly like a new one. A JSON client gets `{redirect: "/login", message}`
/// with nothing flashed, an Inertia visit `303` to the login page with the message as a toast.
/// A differing confirmation is the one refusal, the same for every email. A new email gets a
/// mail with the link that finishes the sign-up (D158); the password sent here is never used.
/// The same for an Inertia sign-up (D222): one path for both clients.
pub async fn register(form: ValidRequest<Register>) -> laravel::Result<Response> {
    // Per IP, never per email: the limit must not tell accounts apart (D26, D107).
    if crate::DemoOptions::current().await?.submit_limits {
        let limit = Limit::per_minute(5);
        let key = format!("register:{}", form.request().ip_network());
        rate_limit::check(&key, limit).await??;
        rate_limit::hit(&key, limit).await?;
    }
    if form.password.as_str() != form.password_confirmation.as_str() {
        return Err(xitekit_laravel_rust::invalid(
            &ValidationError::new().error("password", "New password confirmation does not match."),
        ));
    }
    let users = laravel::container::resolve::<crate::users::DemoUsers>().await?;
    #[cfg(test)]
    let fault = crate::DemoOptions::current().await?.mail_fault;
    #[cfg(test)]
    let token = if fault == Some(crate::mail::MailFault::EveryLinkLive) {
        users.sign_up_keeping_older(&form.name, &form.email).await?
    } else {
        users.sign_up(&form.name, &form.email).await?
    };
    #[cfg(not(test))]
    let token = users.sign_up(&form.name, &form.email).await?;
    #[cfg_attr(not(test), allow(unused_mut))]
    let mut message = REGISTER_SENT.to_owned();
    if let Some(token) = token {
        let local = crate::mail::link_page(&token, &form.email)?;
        #[cfg(test)]
        if fault == Some(crate::mail::MailFault::RequestHost) {
            let origin = form.request().origin();
            crate::mail::send_url(
                &form.email,
                crate::mail::LinkPurpose::SignUp,
                format!("{origin}{local}"),
            )
            .await?;
            return sent(form.request(), &message);
        }
        #[cfg(test)]
        if fault == Some(crate::mail::MailFault::EchoLink) {
            message = format!("{REGISTER_SENT} {local}");
        }
        #[cfg(test)]
        let skip = fault == Some(crate::mail::MailFault::InertiaNoMail)
            && xitekit_laravel_rust::Client::of(form.request())
                != xitekit_laravel_rust::Client::Json;
        #[cfg(not(test))]
        let skip = false;
        if !skip {
            crate::mail::send(&form.email, crate::mail::LinkPurpose::SignUp, &local).await?;
        }
    }
    #[cfg(test)]
    if fault == Some(crate::mail::MailFault::InertiaSentHome)
        && xitekit_laravel_rust::Client::of(form.request()) != xitekit_laravel_rust::Client::Json
    {
        return Ok(Redirect::to("/dashboard").into_response());
    }
    sent(form.request(), &message)
}

/// The answer of an accepted sign-up: `{redirect: "/login", message}` to a JSON client, `303`
/// to the login page with the message as a toast to an Inertia visit.
fn sent(request: &Request, message: &str) -> laravel::Result<Response> {
    if xitekit_laravel_rust::Client::of(request) == xitekit_laravel_rust::Client::Json {
        return Ok(Json(
            auth::AuthResponse::redirect(
                xitekit_core::LocalHref::parse("/login")
                    .map_err(|error| laravel::Error::new(500, error))?,
            )
            .message(message),
        )
        .into_response());
    }
    Ok(Redirect::to("/login")
        .with(TOAST, toast(ToastType::Success, message))
        .into_response())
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

/// `auth.forgot.sent` (D106).
pub const FORGOT_SENT: &str =
    "If an account exists for this email, we have sent a password reset link.";

/// Every well-formed request, for a known, a pending or an unknown email, answers the same
/// (D106): a JSON client `{redirect: "/forgot-password", message}` with nothing flashed, an
/// Inertia visit `303` back to the page with the message as a toast. Only an account gets a
/// mail, with a new single-use reset link (D158); a pending sign-up gets none.
pub async fn forgot(form: ValidRequest<Forgot>) -> laravel::Result<Response> {
    let users = laravel::container::resolve::<crate::users::DemoUsers>().await?;
    if let Some(user) = laravel::auth::UserProvider::find_for_login(&*users, &form.email).await? {
        let token = users.issue_reset_token(&user).await?;
        let local = crate::mail::link_page(&token, &user.email)?;
        #[cfg(test)]
        let url = if crate::DemoOptions::current().await?.mail_fault
            == Some(crate::mail::MailFault::RequestHost)
        {
            format!("{}{local}", form.request().origin())
        } else {
            xitekit_laravel_rust::mail_link(&local)?
        };
        #[cfg(not(test))]
        let url = xitekit_laravel_rust::mail_link(&local)?;
        crate::mail::send_url(&user.email, crate::mail::LinkPurpose::Reset, url).await?;
    }
    #[cfg(test)]
    if crate::DemoOptions::current().await?.mail_fault
        == Some(crate::mail::MailFault::ResetForPending)
        && users.is_pending(&form.email)
    {
        let local = crate::mail::link_page(&laravel::str::random(40), &form.email)?;
        crate::mail::send(&form.email, crate::mail::LinkPurpose::Reset, &local).await?;
    }
    if xitekit_laravel_rust::Client::of(form.request()) == xitekit_laravel_rust::Client::Json {
        return Ok(Json(
            auth::AuthResponse::redirect(
                xitekit_core::LocalHref::parse(FORGOT_PAGE)
                    .map_err(|error| laravel::Error::new(500, error))?,
            )
            .message(FORGOT_SENT),
        )
        .into_response());
    }
    Ok(Redirect::to(FORGOT_PAGE)
        .with(TOAST, toast(ToastType::Success, FORGOT_SENT))
        .into_response())
}

/// The forgot-password page.
pub const FORGOT_PAGE: &str = "/forgot-password";

#[laravel::query]
pub struct LinkEmail {
    email: Option<String>,
}

/// `GET /reset-password/{token}?email=`: the page a mailed link opens (D158), for a reset or
/// a sign-up alike, with the token and the email in its values. Opening it changes nothing; it
/// is exactly `no-store` and sends no referrer.
#[laravel::auth::page(reset_password)]
pub async fn show_reset(
    Params(token): Params<String>,
    Query(link): Query<LinkEmail>,
) -> laravel::Result<Response> {
    let email = link.email.unwrap_or_default();
    Ok(xitekit_laravel_rust::link_page_answer(render(Page::form(
        auth::reset(token, email),
    ))))
}

/// The page a reset with a wrong token goes back to (D106): one address for every account and
/// token, so the answer names neither.
pub const RESET_PAGE: &str = "/reset-password";

/// `auth.reset.invalid` (D106).
pub const RESET_INVALID: &str = "This password reset link is invalid or has expired.";

/// `auth.failed`.
pub const LOGIN_FAILED: &str = "These credentials do not match our records.";

#[laravel::input]
#[validate(anyone)]
pub struct ResetToken {
    token: String,
    email: Option<String>,
}

/// The page of a reset whose input is invalid (a weak password, a mismatched confirmation):
/// the link page (`/reset-password/{token}?email=`) with the submitted token and email, so the
/// user fixes the input without reopening the link; `None` (so `/forgot-password`) when there
/// is no usable token. A wrong token never gets here: [`reset`] sends it to [`RESET_PAGE`].
pub fn reset_page(request: &Request) -> Option<String> {
    let ResetToken { token, email } = request.parse().ok()?;
    crate::mail::link_page(&token, email.as_deref().unwrap_or_default()).ok()
}

/// `GET /reset-password`: the reset form without a token, the page of a wrong token.
pub async fn show_reset_failed() -> inertia::Page {
    render(Page::form(auth::reset("", "")))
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

/// The submit of the link page: a reset of an account with its live reset token, or (D158)
/// the end of a pending sign-up with the token of its latest link, younger than the link
/// lifetime: the account gets the password entered here and the latest sign-up's name. Any
/// other token, email or an expired link is one `422` on `email` and changes nothing. Wrong
/// tokens are limited to 5 a minute per email and IP. Both end at the login page, signed out:
/// the new hash ends every pending challenge and session (D76 item 2) and remembered devices
/// go with the old password. The second-factor throttle stays: a reset proves the mailbox,
/// not the second factor.
pub async fn reset(form: ValidRequest<Reset>) -> laravel::Result<Redirect> {
    let options = crate::DemoOptions::current().await?;
    let limit = Limit::per_minute(5);
    let key = format!(
        "reset:{}|{}",
        form.email.to_lowercase(),
        form.request().ip_network()
    );
    if options.submit_limits {
        rate_limit::check(&key, limit).await??;
    }
    let users = laravel::container::resolve::<crate::users::DemoUsers>().await?;
    let account = laravel::auth::UserProvider::find_for_login(&*users, &form.email).await?;
    let done = match account {
        Some(_) => match users.take_reset_token(&form.email, &form.token).await? {
            Some(user) => {
                let hash = laravel::hash::make(form.password.as_str()).await?;
                laravel::auth::UserProvider::update_password(&*users, &user, &hash).await?;
                crate::mcp::revoke_all(&user).await?;
                let flows = laravel::container::resolve::<crate::two_factor::Flows>().await?;
                flows
                    .revoke_devices(&user, DeviceRevocation::PasswordReplaced)
                    .await?;
                // D215 item 7: a reset removes the actor's provider links.
                laravel::container::resolve::<crate::social::Social>()
                    .await?
                    .forget_links(&user)
                    .await?;
                Some("Your password has been reset.")
            }
            None => None,
        },
        None => users
            .finish_sign_up(
                &form.email,
                &form.token,
                form.password.as_str(),
                link_lifetime(&options),
            )
            .await?
            .map(|_| "Your account is ready. Sign in."),
    };
    let Some(done) = done else {
        if options.submit_limits {
            rate_limit::hit(&key, limit).await?;
        }
        // One answer for every account and token (D106): an Inertia visit goes to the reset
        // page without the token, a JSON client gets the 422.
        if xitekit_laravel_rust::Client::of(form.request()) == xitekit_laravel_rust::Client::Inertia
        {
            let errors = laravel::validation::InvalidInput::new()
                .for_form("default")
                .with("email", RESET_INVALID);
            return Ok(Redirect::to(RESET_PAGE)
                .status(StatusCode::SEE_OTHER)
                .with_errors(errors));
        }
        #[cfg(test)]
        if options.mail_fault == Some(crate::mail::MailFault::PendingResetTold)
            && users.is_pending(&form.email)
        {
            return Err(xitekit_laravel_rust::invalid(
                &ValidationError::new().error("email", "Finish signing up first."),
            ));
        }
        return Err(xitekit_laravel_rust::invalid(
            &ValidationError::new().error("email", RESET_INVALID),
        ));
    };
    rate_limit::clear(&key).await?;
    Ok(Redirect::to("/login").with(TOAST, toast(ToastType::Success, done)))
}

/// How long a sign-up link lives, in seconds.
fn link_lifetime(options: &crate::DemoOptions) -> i64 {
    #[cfg(test)]
    if options.mail_fault == Some(crate::mail::MailFault::NoExpiry) {
        return i64::MAX;
    }
    i64::from(options.link_minutes) * 60
}

/// Dashboard id; lazy widget URLs live under `/_xk/dashboard/{id}/widgets/`.
pub const DASHBOARD: &str = "dashboard";
/// Lazy widget endpoint (admin only).
pub const TOP_ITEMS_URL: &str = "/_xk/dashboard/dashboard/widgets/top-items";

/// The lazy, live price chart of the dashboard (D78).
pub const PRICE_TREND_URL: &str = "/_xk/dashboard/dashboard/widgets/price-trend";

/// How often the price chart refreshes, and how long its answer is cached per actor.
const PRICE_TREND_REFRESH: std::time::Duration = std::time::Duration::from_secs(60);

/// Every plain-JSON call under this prefix carries `X-Xitekit: 1` (spec D24): widgets, the
/// row action, JSON clients of the preset endpoints. Inertia visits pass.
pub const XK_PREFIX: &str = "/_xk/";

/// `GET /dashboard`: stat cards, the latest items as an embedded table widget and, for admins,
/// a lazily loaded table widget. Widgets the user may not see are absent.
#[laravel::auth::page(home)]
pub async fn dashboard(Authenticated(user): Authenticated<User>) -> laravel::Result<inertia::Page> {
    let recent = recent_items_table().authorize(&user);
    let mut latest = TableQuery::first_page(&recent);
    latest.sort = vec![SortKey::new("id", true)];
    let recent_data = items_data(&recent, &latest);
    let revenue = ITEMS
        .iter()
        .map(|item| Decimal::new(item.cents, 2))
        .sum::<Decimal>();
    let active = ITEMS
        .iter()
        .filter(|item| item.status == ItemStatus::Active)
        .count();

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
        .widget(
            Widget::bar(
                "items-by-status",
                "Items by status",
                ChartData::categories(["Active", "Draft"]).values(
                    "items",
                    "Items",
                    [active, ITEMS.len() - active],
                ),
            )
            .span(6),
        )
        .widget(price_trend_widget().span(6).can(MANAGE_ITEMS))
        .authorize(&user);
    Ok(render(
        Page::dashboard(dashboard).head(
            Head::new()
                .title("Dashboard")
                .description("Key figures of the demo catalog."),
        ),
    ))
}

/// `GET /_xk/dashboard/dashboard/widgets/top-items`: the lazy widget's `{table, data}`. A URL on
/// the wire is not a grant, so the policy is checked again (403 `{message}` for the viewer).
///
/// The widget enables no `features`, so every table parameter on its URL is ignored with
/// reason `disabled` (`meta.ignored`, D17).
pub async fn top_items(
    Authenticated(user): Authenticated<User>,
    request: Request,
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
    // No `features`: every table parameter is `disabled` (the legacy `filter` string `unknown`).
    let query = xitekit_laravel_rust::table_widget_query_sorted(&request, &table, None, "-price")?;
    let meta = query.meta(3);
    Ok(Json(TableWidgetResponse::new(
        table,
        TableData::new(rows, meta),
    )))
}

/// The live price chart's declaration, shared by the page and its endpoint.
fn price_trend_widget() -> Widget {
    Widget::lazy_chart("price-trend", "Prices", ChartKind::Line, PRICE_TREND_URL)
        .time_axis(XType::Date, XUnit::Day)
        .refresh_every(PRICE_TREND_REFRESH)
}

/// `GET /_xk/dashboard/dashboard/widgets/price-trend`: the live price chart (D78), refreshed
/// every minute. Each refresh checks the policy again, so a lost grant stops the figures.
pub async fn price_trend(
    Authenticated(user): Authenticated<User>,
) -> laravel::Result<laravel::http::Response> {
    user.authorize(ItemPolicy::manage, ()).await?;
    let day = |d| xitekit_core::Date::new(2026, 11, d).expect("a November date");
    let prices = ITEMS
        .iter()
        .zip(1..)
        .map(|(item, d)| (day(d), Decimal::new(item.cents, 2)));
    let data = ChartData::over(TimeAxis::days(day(1), day(7))).series_at("price", "Price", prices);
    let answer = ChartWidgetResponse::for_widget(&price_trend_widget(), data);
    xitekit_laravel_rust::chart_answer(&answer, PRICE_TREND_REFRESH)
}

/// `GET /admin/items`: the items table page, behind the `manage` policy (403 for the viewer).
/// It applies the table query (`?page=2&perPage=10&sort=name&search=beta&search[name]=..&
/// filter[status][]=draft&filter[price][from]=10`) with the library's [`TableQuery`], lists what
/// it drops in `meta.ignored`, and answers an invalid filter value with 422 (`filter.price.from`;
/// `table_query_errors` renders it).
pub async fn admin_items(
    Authenticated(user): Authenticated<User>,
    request: Request,
) -> laravel::Result<inertia::Page> {
    // A denial is laravel-rust's 403 `{"message": "This action is unauthorized."}`, which is
    // the spec's 403 body.
    user.authorize(ItemPolicy::manage, ()).await?;
    let table = items_table().authorize(&user);
    let query = xitekit_laravel_rust::table_query(&request, &table)?;
    let data = items_data(&table, &query);
    // Breadcrumbs (from the registry, XIT-155) and a back link for a table page go to
    // `xk.page` (`Page::chrome`).
    let crumbs = laravel::container::resolve::<Breadcrumbs>().await?;
    let chrome = crumbs
        .chrome("admin.items", &())?
        .back(Back::new("/dashboard"));
    Ok(render(
        Page::table(table, data).chrome(chrome).query_errors(&query),
    ))
}

/// A demo item (synthetic).
pub struct Item {
    pub(crate) id: i64,
    pub(crate) name: &'static str,
    status: ItemStatus,
    cents: i64,
    /// Supplier phone (fictional 555-01xx numbers), masked in the table, revealable.
    pub(crate) supplier: &'static str,
}

/// An item's status: the options of the `status` filter and the value it is read back as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemStatus {
    /// On sale.
    Active,
    /// Not published yet.
    Draft,
}

impl FilterEnum for ItemStatus {
    const VARIANTS: &'static [Self] = &[Self::Active, Self::Draft];

    fn value(&self) -> Scalar {
        Scalar::from(self.key())
    }

    fn label(&self) -> String {
        match self {
            Self::Active => "Active",
            Self::Draft => "Draft",
        }
        .to_owned()
    }
}

impl ItemStatus {
    fn key(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Draft => "draft",
        }
    }
}

pub(crate) const ITEMS: &[Item] = &[
    Item {
        id: 4,
        name: "Delta Widget",
        status: ItemStatus::Active,
        cents: 4_200,
        supplier: "+12025550104",
    },
    Item {
        id: 3,
        name: "Gamma Widget",
        status: ItemStatus::Draft,
        cents: 990,
        supplier: "+12025550103",
    },
    Item {
        id: 2,
        name: "Beta Widget",
        status: ItemStatus::Active,
        cents: 2_500,
        supplier: "+12025550102",
    },
    Item {
        id: 1,
        name: "Alpha Widget",
        status: ItemStatus::Active,
        cents: 1_250,
        supplier: "+12025550101",
    },
];

/// The masked supplier phone: only its last four digits.
fn supplier_cell(phone: &str) -> Cell {
    Mask::phone(4).cell(&phone.into())
}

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

pub(crate) fn items_table() -> Table {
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
        .column(Column::badge("status").title("Status").filterable())
        .column(
            Column::formatted("price", TextFormat::Money)
                .title("Price")
                .filterable(),
        )
        .column(
            Column::text("supplier")
                .title("Supplier phone")
                .masked(Mask::phone(4))
                .revealable(),
        )
        .column(Column::actions("actions"))
        .filter(
            Filter::select_enum::<ItemStatus>("status")
                .title("Status")
                .multiple(),
        )
        .filter(Filter::number_range("price").title("Price"))
        .filter(
            Filter::async_select("item", ITEM_OPTIONS)
                .title("Item")
                .searchable(),
        )
        .search(
            SearchSpec::fields(["name"])
                .allowlist(["name"])
                .placeholder("Search"),
        )
        .sort("-id", ["id", "name"])
        .per_page(25)
        .per_page_options([10, 25, 50])
        .command(
            Command::link("create", "Create", "/admin/items/create")
                .icon("i-lucide-plus")
                .can(MANAGE_ITEMS),
        )
        .command(
            Command::row_modal("edit", "Edit", FormRef::new("admin.items.edit-form"))
                .icon("i-lucide-pencil")
                .can(MANAGE_ITEMS),
        )
        .command(
            Command::row_action("archive", "Archive")
                .icon("i-lucide-archive")
                .confirm("Archive this item?")
                .can(MANAGE_ITEMS),
        )
        // A global `action` posts to `buttons/{key}` without `rowKey` (D39).
        .command(
            Command::new("recount", CommandScope::Global, CommandKind::Action)
                .icon("i-lucide-refresh-cw")
                .title("Recount stock")
                .can(MANAGE_ITEMS),
        )
        .selectable()
        .command(
            Command::new("publish", CommandScope::Bulk, CommandKind::Action)
                .icon("i-lucide-send")
                .title("Publish")
                .fields([Field::textarea("note").label("Note")]),
        )
}

fn items_data(table: &Table, query: &TableQuery) -> TableData {
    let buttons = table.row_button_keys();
    let mut items: Vec<&Item> = ITEMS.iter().filter(|item| matches(query, item)).collect();
    // Stable sorts from the least significant key: `id` breaks ties, so pages are stable, then
    // the sort keys from last to first.
    let tie = SortKey::new("id", false);
    for sort in std::iter::once(&tie).chain(query.sort.iter().rev()) {
        items.sort_by(|a, b| {
            let order = match sort.key.as_str() {
                "name" => a.name.cmp(b.name),
                "id" => a.id.cmp(&b.id),
                _ => std::cmp::Ordering::Equal,
            };
            if sort.descending {
                order.reverse()
            } else {
                order
            }
        });
    }
    let total = items.len() as u64;
    let per_page = usize::try_from(query.per_page).unwrap_or(usize::MAX);
    let skip = usize::try_from(query.offset()).unwrap_or(usize::MAX);
    let rows: Vec<Row> = items
        .into_iter()
        .skip(skip)
        .take(per_page)
        .map(|item| {
            let color = match item.status {
                ItemStatus::Active => "success",
                ItemStatus::Draft => "gray",
            };
            let row = Row::new(item.id)
                .cell("id", Cell::new(item.id))
                .cell("name", Cell::new(item.name))
                .cell(
                    "status",
                    Cell::new(item.status.key())
                        .text(item.status.label())
                        .color(color),
                )
                .cell("price", price_cell(item.cents))
                .cell("supplier", supplier_cell(item.supplier));
            if buttons.is_empty() {
                row
            } else {
                row.buttons(buttons.clone())
            }
        })
        .collect();
    TableData::new(rows, query.meta(total))
}

/// Whether `item` matches the search (every word of the term and of each `search[name]` value
/// occurs in its name, case-insensitively: hybrid mode) and the filters (`status` one of the
/// chosen values, `price` within the range, in hryvnias).
fn matches(query: &TableQuery, item: &Item) -> bool {
    let name = item.name.to_lowercase();
    let words = std::iter::once(&query.search.term)
        .chain(query.search.fields.values())
        .flat_map(|term| term.split_whitespace())
        .all(|word| name.contains(&word.to_lowercase()));
    // A value that does not map back to a variant matches nothing, never everything.
    let status = query
        .choices::<ItemStatus>("status")
        .is_ok_and(|chosen| chosen.is_empty() || chosen.contains(&item.status));
    let price = Decimal::new(item.cents, 2);
    let in_range = match query.filter("price") {
        Some(FilterInput::NumberRange { from, to }) => {
            from.is_none_or(|from| price >= from) && to.is_none_or(|to| price <= to)
        }
        _ => true,
    };
    // An async choice arrives as sent; the demo compares it with the id's decimal form.
    let picked = match query.filter("item") {
        Some(FilterInput::Choice(Scalar::String(id))) => *id == item.id.to_string(),
        Some(_) => false,
        None => true,
    };
    words && status && in_range && picked
}

/// The options name of the items table's `item` filter.
pub const ITEM_OPTIONS: &str = "items";

/// `GET /_xk/table/admin.items/options/{name}?search=&limit=&cursor=`: the async options of the
/// `item` filter (§8.14). `filter_options` answers 400 without `X-Xitekit: 1` and 404 for a name
/// that is not a filter's options; then the policy (403), then one page of items whose name
/// contains the search term. The cursor is the offset of the next page (a real app would sign
/// or encode a keyset position).
pub async fn item_options(
    Authenticated(user): Authenticated<User>,
    Params(name): Params<String>,
    request: Request,
) -> laravel::Result<Json<xitekit_core::OptionsResponse>> {
    let table = items_table().authorize(&user);
    let (_filter, query) = xitekit_laravel_rust::filter_options(&request, &table, &name)?;
    user.authorize(ItemPolicy::manage, ()).await?;
    let term = query.search.as_deref().unwrap_or_default().to_lowercase();
    let matching: Vec<&Item> = ITEMS
        .iter()
        .filter(|item| item.name.to_lowercase().contains(&term))
        .collect();
    let offset = query
        .cursor
        .as_deref()
        .and_then(|cursor| cursor.parse::<usize>().ok())
        .unwrap_or(0)
        .min(matching.len());
    let limit = usize::try_from(query.limit()).unwrap_or(usize::MAX);
    let items = matching
        .iter()
        .skip(offset)
        .take(limit)
        .map(|item| xitekit_core::SelectOption::new(item.id, item.name));
    let next = offset.saturating_add(limit);
    Ok(Json(if next < matching.len() {
        xitekit_core::OptionsResponse::page(items, next.to_string())
    } else {
        xitekit_core::OptionsResponse::last(items)
    }))
}

/// The page of the new-item form (a page form without a preset).
pub const NEW_ITEM_PAGE: &str = "/admin/items/new";

/// The endpoint of the new-item form.
pub const NEW_ITEM_ENDPOINT: &str = "/_xk/form/admin.item";

/// The new-item form: a page form without a preset, with breadcrumbs and a back link to the
/// table (`page.back`).
pub fn new_item_form() -> Form {
    Form::new("admin.item", NEW_ITEM_ENDPOINT)
        .title("New item")
        .field(Field::text("name").label("Name").required())
        .field(Field::async_select("brand_id", "brand").label("Brand"))
        .field(
            Field::money("price", Currency::UAH)
                .label("Price")
                .min(Money::new(Decimal::new(0, 2), Currency::UAH).expect("zero kopiykas")),
        )
        .field(Field::date("listed_on").label("Listed on"))
        .field(
            Field::phone("supplier_phone")
                .label("Supplier phone")
                .country("UA"),
        )
        .field(
            Field::file("manual", ["application/pdf", ".csv"])
                .label("Manual or stock list")
                .max_size(MANUAL_MAX_BYTES),
        )
        .page(
            FormPage::new()
                .breadcrumbs([
                    Breadcrumb::link("Items", ITEMS_PAGE),
                    Breadcrumb::new("New item"),
                ])
                .back(Back::new(ITEMS_PAGE)),
        )
}

/// Largest manual upload of the new-item form.
pub const MANUAL_MAX_BYTES: u64 = 2 * 1024 * 1024;

/// The uploads of `user`: the actor is the user id, the files go to the default disk.
fn uploads(user: &User) -> Uploads {
    Uploads::new(user.id.to_string())
}

/// `POST /_xk/form/admin.item/upload/{name}`: one file for an upload field of the new-item
/// form (D69, D128): 404 for a name that is not an upload field, 403 without the policy or for
/// a readonly field, 422 under the name for a body that is not one file, a type outside
/// `accept` or a file over `maxSize`; `201` with the token and `no-store` otherwise.
pub async fn upload_item_file(
    Authenticated(user): Authenticated<User>,
    Params(name): Params<String>,
    request: Request,
) -> laravel::Result<laravel::http::Response> {
    // The save's own gate, through the same policy check as `authorize`.
    let may_save = request.can(ItemPolicy::manage, ()).await?;
    uploads(&user)
        .receive(&request, &new_item_form(), &name, may_save)
        .await
}

/// `GET /admin/items/new`: managers only (403 for the viewer).
pub async fn new_item(Authenticated(user): Authenticated<User>) -> laravel::Result<inertia::Page> {
    user.authorize(ItemPolicy::manage, ()).await?;
    Ok(render(Page::form(new_item_form())))
}

/// Synthetic brands for the `brand_id` options.
const BRANDS: &[(i64, &str)] = &[(1, "Acme"), (2, "Globex"), (3, "Initech")];

/// `GET /_xk/form/admin.item/options/{name}`: the options of the new-item form's
/// `async_select` fields. `field_options` answers 400 without `X-Xitekit: 1` and 404 for a name
/// that is not a field's options; then the policy (403). Values of dependent fields would come
/// as `values[name]=..` (`query.values`).
pub async fn new_item_options(
    Authenticated(user): Authenticated<User>,
    Params(name): Params<String>,
    request: Request,
) -> laravel::Result<Json<xitekit_core::OptionsResponse>> {
    let form = new_item_form();
    let (_field, query) = xitekit_laravel_rust::field_options(&request, &form, &name)?;
    user.authorize(ItemPolicy::manage, ()).await?;
    xitekit_laravel_rust::options_answer(&Brands, &query).await
}

/// The brands an actor may pick (XIT-158): one scope for the options endpoint and for the
/// labels of a stored value (`xitekit_laravel_rust::selected`). The demo's brands are shared;
/// an application filters by tenant in both queries.
pub struct Brands;

impl xitekit_core::OptionsScope for Brands {
    type Error = laravel::Error;

    async fn options(
        &self,
        query: &xitekit_core::OptionsRequest,
    ) -> laravel::Result<xitekit_core::OptionsResponse> {
        let term = query.search.as_deref().unwrap_or_default().to_lowercase();
        let limit = usize::try_from(query.limit()).unwrap_or(usize::MAX);
        let brands = BRANDS
            .iter()
            .filter(|(_, label)| label.to_lowercase().contains(&term))
            .take(limit)
            .map(|(id, label)| xitekit_core::SelectOption::new(*id, *label));
        Ok(xitekit_core::OptionsResponse::last(brands))
    }

    async fn labels(
        &self,
        values: &[serde_json::Value],
    ) -> laravel::Result<Vec<xitekit_core::SelectOption>> {
        Ok(BRANDS
            .iter()
            .filter(|(id, _)| values.contains(&serde_json::Value::from(*id)))
            .map(|(id, label)| xitekit_core::SelectOption::new(*id, *label))
            .collect())
    }
}

/// `GET /_xk/form/admin.item`: the modal load of the new-item form (D59). `form_load` answers
/// 400 without `X-Xitekit: 1` and 404 for a broken key; then the policy (403). The form only
/// creates, so any `key` is an unknown record (404). Allowed `fill[name]` values prefill it.
pub async fn load_new_item(
    Authenticated(user): Authenticated<User>,
    request: Request,
) -> laravel::Result<Answer> {
    user.authorize(ItemPolicy::manage, ()).await?;
    // The form only creates: no record is in its scope, so any `key` is 404.
    let load = xitekit_laravel_rust::form_load(&request, &xitekit_core::NoRecords).await?;
    let mut form = new_item_form();
    // Only the text field takes a fill here: other types would need their value converted.
    let text_fields: Vec<String> = form
        .fields
        .iter()
        .filter(|field| field.field_type == xitekit_core::FieldType::Text)
        .map(|field| field.name.clone())
        .collect();
    let fill: Vec<(String, String)> = load
        .fill_for(&form)
        .into_iter()
        .filter(|(name, _)| text_fields.iter().any(|text| text == name))
        .filter_map(|(name, value)| match value {
            xitekit_core::FillValue::One(text) => Some((name.to_owned(), text.clone())),
            _ => None,
        })
        .collect();
    for (name, text) in fill {
        form.values.insert(name, text.into());
    }
    // A filled brand id is client input: its label comes only through the brands scope, so an
    // id outside it shows no label (XIT-158).
    let brand = match load.fill_for(&form).get("brand_id") {
        Some(xitekit_core::FillValue::One(id)) => id.parse::<i64>().ok(),
        _ => None,
    };
    if let Some(brand) = brand {
        let labels = xitekit_laravel_rust::selected(&Brands, &brand.into()).await?;
        form.values.insert("brand_id".into(), brand.into());
        for field in &mut form.fields {
            if field.name == "brand_id" {
                *field = field.clone().selected(labels.clone());
            }
        }
    }
    Ok(xitekit_laravel_rust::form_answer(&form))
}

/// The new-item input; the policy runs before the input is validated (403 before 422).
#[laravel::input]
#[validate(authorize(ItemPolicy::manage))]
pub struct StoreItem {
    #[validate(required, max_length(255))]
    name: String,
    /// The `manual` file value (D69). Typed input cannot tell `null` (detach) from an absent
    /// key (untouched), so [`store_item`] reads it from the raw values.
    manual: Option<serde_json::Value>,
}

/// `POST /_xk/form/admin.item`: the policy first (403), then the input (422, or 303 back for an
/// Inertia visit). A JSON client gets the whole `saveResponse` (`status`, `message`, `model`,
/// `redirect`); an Inertia visit gets `303` to the table with a toast. Demo only: nothing is
/// stored.
///
/// A `manual` token is resolved with the other checks (422 under `manual` when it does not
/// resolve) and consumed right before the write; the demo then deletes the temporary file
/// instead of moving it to a media library.
pub async fn store_item(
    Authenticated(user): Authenticated<User>,
    body: ValidRequest<StoreItem>,
) -> laravel::Result<Answer> {
    let request = body.request();
    let raw: serde_json::Value = request.json()?;
    let values = raw
        .get("values")
        .and_then(serde_json::Value::as_object)
        .or_else(|| raw.as_object())
        .cloned()
        .unwrap_or_default();
    let uploads = uploads(&user);
    let files = uploads
        .sent(request, &new_item_form(), "manual", &values)
        .await
        .map_err(|error| xitekit_laravel_rust::invalid(&error))?;
    let mut attached = 0;
    if let Some(files) = &files {
        uploads.consume(request, files).await?;
        for file in files {
            if let ResolvedFile::New(upload) = file {
                let disk = match upload.disk() {
                    Some(name) => laravel::storage::disk(name)?,
                    None => laravel::storage::default_disk()?,
                };
                disk.delete(upload.path()).await?;
                attached += 1;
            }
        }
    }
    let message = match attached {
        0 => format!("Demo only: “{}” was not stored.", body.name.trim()),
        _ => format!(
            "Demo only: “{}” and its manual were not stored.",
            body.name.trim()
        ),
    };
    let next = u32::try_from(ITEMS.len())
        .unwrap_or(u32::MAX)
        .saturating_add(1);
    let answer = SaveResponse::new(SaveStatus::Created)
        .message(message.clone())
        .model(SavedModel::new(next, body.name.trim()))
        .redirect(ITEMS_PAGE);
    Ok(save_answer(request, answer).flash(TOAST, toast(ToastType::Info, &message)))
}

/// `POST {endpoint}/buttons/{key}`, the row and global actions of the items table (D39, D40).
///
/// The policy is checked on every call (403 for the viewer, whatever the body says), then
/// `button_request` resolves the command (404 for a key without an action, 422 under `rowKey`
/// when the row action is posted without a row; a body that is not an object is 400), then the
/// row is looked up (404 for a key that is not a row). Archiving a draft is refused (a domain
/// rule): a JSON client gets 422 under the command key, an Inertia visit `303` back to the page
/// it came from (`return`) with the message in `props.errors`. Success: `buttonResponse` for a
/// JSON client (it sends `X-Xitekit: 1`), `303` with a toast for an Inertia visit. Demo only:
/// nothing changes.
pub async fn table_button(
    Authenticated(user): Authenticated<User>,
    Params(key): Params<String>,
    mut request: Request,
) -> Result<Answer, Answer> {
    // A denial is laravel-rust's 403, answered `{"message": ..}` to every client (D40).
    user.authorize(ItemPolicy::manage, ()).await?;
    let table = items_table().authorize(&user);
    let button = button_request(&mut request, &table, &key, ITEMS_PAGE, &Items).await?;
    let message = match button.row() {
        None => "Demo only: the stock was not recounted.".to_owned(),
        Some(item) => {
            if item.status == ItemStatus::Draft {
                return Err(button.refuse(format!("“{}” is a draft: publish it first.", item.name)));
            }
            format!("Demo only: “{}” was not archived.", item.name)
        }
    };
    let toast = toast(ToastType::Info, &message);
    let answer = CommandResponse::new().toast(toast.clone());
    Ok(button.answer(answer).flash(TOAST, toast))
}

/// The detail page path of an item (`/admin/items/{id}`).
#[must_use]
pub fn item_page(id: i64) -> String {
    format!("{ITEMS_PAGE}/{id}")
}

/// The demo's breadcrumbs (XIT-155), registered once in the container (`main.rs`), like
/// `tabuna/breadcrumbs` definitions in a service provider. Each definition pushes a linked
/// crumb so it can be a parent; `trail` / `chrome` unlink the current page.
#[must_use]
pub fn breadcrumbs() -> Breadcrumbs {
    let mut crumbs = Breadcrumbs::new();
    crumbs
        .define("dashboard", |trail, _: &()| {
            trail.push("Dashboard", "/dashboard");
        })
        .define("admin.items", |trail, _: &()| {
            trail.parent("dashboard", &()).push("Items", ITEMS_PAGE);
        })
        .define("admin.items.show", |trail, item: &Item| {
            trail
                .parent("admin.items", &())
                .push(item.name, item_page(item.id));
        });
    crumbs
}

/// The protocol endpoint of an item's detail page (`/_xk/items/{id}`).
#[must_use]
pub fn item_endpoint(id: i64) -> String {
    format!("/_xk/items/{id}")
}

/// The items an actor may reach by key (XIT-158). The demo's items belong to everyone who may
/// manage items, so the scope is every item; an application scopes by tenant or owner in the
/// query itself. Every handler that takes an item key from the client (route, row button,
/// reveal, selection, modal load) reaches it through this scope, so an unknown key and a key
/// outside the scope get the same 404.
#[derive(Debug, Clone, Copy)]
pub struct Items;

impl xitekit_core::Scope for Items {
    type Record = &'static Item;
    type Error = laravel::Error;

    async fn reach(&self, key: &Key) -> laravel::Result<Option<&'static Item>> {
        let Key::Int(id) = key else { return Ok(None) };
        Ok(ITEMS.iter().find(|item| item.id == id.get()))
    }
}

/// One item's detail page, built from blocks (D77): a status badge and key facts in the
/// header, the values, two stats (one loaded lazily, D56), a price chart (D78) and the history.
/// The cost history is behind a permission the demo grants nobody, so it is absent. Built per
/// request, so the action handler sees the same commands.
///
/// `manual` is the signed URL of the item's manual (D134), given only by the page answer that
/// goes out exactly `no-store`; the button endpoint builds the page without it.
fn item_detail(item: &Item, user: &User, manual: Option<String>) -> Detail {
    let color = match item.status {
        ItemStatus::Active => "success",
        ItemStatus::Draft => "gray",
    };
    let prices =
        [item.cents * 9 / 10, item.cents * 19 / 20, item.cents].map(|cents| Decimal::new(cents, 2));
    let mut main = FieldsBlock::new("main")
        .title("Item")
        .columns(2)
        .span(8)
        .item(DetailItem::new("name", "Name", Cell::new(item.name)))
        .item(DetailItem::new(
            "status",
            "Status",
            Cell::new(item.status.key())
                .text(item.status.label())
                .color(color),
        ))
        .item(DetailItem::new(
            "supplier",
            "Supplier phone",
            supplier_cell(item.supplier),
        ));
    if let Some(url) = manual {
        main = main.item(DetailItem::new(
            "manual",
            "Manual",
            Cell::new("Download").href(url),
        ));
    }
    Detail::new(
        "admin.items.show",
        item.name,
        item_endpoint(item.id),
        item.id,
    )
    .back(Back::new(ITEMS_PAGE))
    .status(Badge::new(item.status.label()).color(color))
    .meta(DetailItem::new("id", "ID", Cell::new(item.id)))
    .meta(DetailItem::new("price", "Price", price_cell(item.cents)))
    .button(
        Command::new("archive", CommandScope::Global, CommandKind::Action)
            .icon("i-lucide-archive")
            .title("Archive"),
    )
    .grid(12)
    .block(main)
    .block(
        Widget::stat_content(
            "listed",
            "Listed on",
            StatContent::date(xitekit_core::Date::parse("2026-11-02")),
        )
        .span(4),
    )
    .block(
        Widget::lazy_stat(
            "views",
            "Views (7 days)",
            format!("{}/widgets/views", item_endpoint(item.id)),
        )
        .span(4),
    )
    .block(
        Widget::line(
            "price-history",
            "Price history",
            ChartData::categories(["September", "October", "November"])
                .values("price", "Price", prices),
        )
        .value_format(ValueFormat::money(Currency::UAH))
        .span(8),
    )
    .block(
        ActivityBlock::new("history")
            .title("History")
            .entry(
                ActivityEntry::new("2026-11-20T10:15:00Z", "Changed the cost")
                    .icon("i-heroicons-banknotes")
                    .can("admin.items.cost"),
            )
            .entry(
                ActivityEntry::new("2026-11-02T09:00:00Z", "Listed")
                    .actor("Admin")
                    .icon("i-heroicons-pencil")
                    .color("primary"),
            ),
    )
    .authorize(user)
}

/// `GET /admin/items/{id}`: an item's detail page, behind the `manage` policy. An item that
/// does not exist is a 404 (an item outside the actor's scope would be one too).
pub async fn show_item(
    Authenticated(user): Authenticated<User>,
    request: Request,
) -> laravel::Result<Response> {
    user.authorize(ItemPolicy::manage, ()).await?;
    let item = *xitekit_laravel_rust::reach_param(&request, "id", &Items).await?;
    let crumbs = laravel::container::resolve::<Breadcrumbs>().await?;
    let manual = manual_signer().url(&request, &user.id.to_string(), &manual_path(item.id))?;
    let detail =
        item_detail(item, &user, Some(manual)).breadcrumbs(crumbs.trail("admin.items.show", item)?);
    // The page carries a signed URL: exactly `no-store` (D134 item 4).
    Ok(SignedMedia::answer(render(Page::detail(detail))))
}

/// The item manuals' media route (D130, D134), outside `/_xk/` and outside every CORS layer.
pub const MANUALS: &str = "/media/item-manuals";

fn manual_path(id: i64) -> String {
    format!("{MANUALS}/{id}")
}

/// Signed manual URLs live five minutes. The key is derived from `APP_KEY`, the actor and the
/// login session's secret. Every sign-in must renew that secret: the demo's logins go through
/// the two-factor flows, which call `signed_in`; a login of your own calls `signed_in` (or
/// `revoke_locked_states`) itself.
fn manual_signer() -> SignedMedia {
    SignedMedia::minutes(5)
}

/// `GET /media/item-manuals/{id}` (and `HEAD`): the item's manual, a synthetic text file.
/// The signature first (same actor, same login session, still live), then the same policy and
/// scope as the detail page, on every request: a URL is never the only grant. Every refusal
/// this handler makes, a guest's included, is the same bare `404` (`media_not_found`); the
/// two-factor guard of the `web` group answers a session it confines or signs out before
/// that. Never log this route's query (it holds the signature), in proxies and traces too.
pub async fn item_manual(auth: Auth<User>, request: Request) -> laravel::Result<Response> {
    let Some(user) = auth.user().await? else {
        return Ok(media_not_found());
    };
    if !manual_signer().verify(&request, &user.id.to_string()) || !ItemPolicy::manage(&user) {
        return Ok(media_not_found());
    }
    let Ok(item) = xitekit_laravel_rust::reach_param(&request, "id", &Items).await else {
        return Ok(media_not_found());
    };
    let text = format!("Manual of {} (synthetic demo file).\n", item.name);
    signed_media_answer(
        text.into_bytes(),
        "text/plain",
        &format!("item-{}-manual.txt", item.id),
    )
}

/// `POST /_xk/items/{id}/buttons/{key}`: the detail page's actions (D54), answered as the
/// table's (D40) with the detail page in place of the table page. Archiving a draft is
/// refused. Demo only: nothing changes.
pub async fn item_button(
    Authenticated(user): Authenticated<User>,
    Params((_, key)): Params<(String, String)>,
    mut request: Request,
) -> Result<Answer, Answer> {
    user.authorize(ItemPolicy::manage, ()).await?;
    let item = *xitekit_laravel_rust::reach_param(&request, "id", &Items).await?;
    let detail = item_detail(item, &user, None);
    let button = detail_button_request(&mut request, &detail, &key, &item_page(item.id)).await?;
    if item.status == ItemStatus::Draft {
        return Err(button.refuse(format!("“{}” is a draft: publish it first.", item.name)));
    }
    let toast = toast(
        ToastType::Info,
        &format!("Demo only: “{}” was not archived.", item.name),
    );
    let answer = CommandResponse::new().toast(toast.clone());
    Ok(button.answer(answer).flash(TOAST, toast))
}

/// `GET /_xk/items/{id}/widgets/views`: the lazy stat's value (D56), a number. The policy and
/// scope are checked again on every request: a URL on the wire is not a grant. Not live yet
/// (`refresh_every`, D110) until the demo's renderer supports spec 0.6.0-alpha.31, so the
/// answer is `no-store`.
pub async fn item_views(
    Authenticated(user): Authenticated<User>,
    request: Request,
) -> laravel::Result<laravel::http::Response> {
    user.authorize(ItemPolicy::manage, ()).await?;
    let item = *xitekit_laravel_rust::reach_param(&request, "id", &Items).await?;
    let views = item.cents / 10;
    let answer: StatWidgetResponse =
        StatContent::number(views).delta(StatDelta::change(Decimal::new(item.id, 0)));
    xitekit_laravel_rust::stat_answer(&answer, std::time::Duration::ZERO)
}

pub async fn show_profile(Authenticated(user): Authenticated<User>) -> inertia::Page {
    render(Page::form(auth::profile_edit(
        user.name.clone(),
        user.email,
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
    form: ValidRequest<UpdatePassword>,
) -> laravel::Result<Redirect> {
    auth.update_password(&form.password).await?;
    if let Some(user) = auth.user().await? {
        password_changed(&user).await?;
    }
    // D236: a password change is an actor change.
    #[cfg(test)]
    let keeps = crate::DemoOptions::current().await?.password_keeps_history;
    #[cfg(not(test))]
    let keeps = false;
    if !keeps {
        xitekit_laravel_rust::password_changed(form.request())?;
    }
    Ok(Redirect::to("/profile/password")
        .with(TOAST, toast(ToastType::Success, "Password updated.")))
}

/// D76 item 5: a password change also revokes remembered devices, and lifts a lockout
/// someone with the old password may have caused. The conformance cases call it too (D172).
pub async fn password_changed(user: &User) -> laravel::Result<()> {
    // D243 item 8: a password change ends every MCP token of the actor.
    crate::mcp::revoke_all(user).await?;
    let flows = laravel::container::resolve::<crate::two_factor::Flows>().await?;
    flows
        .revoke_devices(user, DeviceRevocation::PasswordChanged)
        .await
}

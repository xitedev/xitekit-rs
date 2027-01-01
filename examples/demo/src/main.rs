//! xitekit demo on laravel-rust 0.7: login -> protected page with the session guard.
//!
//! Synthetic data only. Demo users (password `password`, see `users.rs`):
//! `admin@example.test` (holds `admin.items.manage`) and `viewer@example.test` (holds nothing).
//!
//! ```text
//! cp examples/demo/.env.example .env   # then set APP_KEY
//! cargo run -p xitekit-demo
//! ```

mod catalog;
mod dev_mcp;
mod mail;
mod mcp;
mod pages;
mod phone;
mod protocol;
mod sign_ins;
mod social;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_access;
#[cfg(test)]
mod tests_cases;
#[cfg(test)]
mod tests_dev_mcp;
#[cfg(test)]
mod tests_mcp;
#[cfg(test)]
mod tests_oauth;
#[cfg(test)]
mod tests_phone;
#[cfg(test)]
mod tests_sign_ins;
#[cfg(test)]
mod tests_social;
#[cfg(test)]
mod tests_telegram;
#[cfg(test)]
mod tests_two_factor;
mod two_factor;
mod users;

use std::process::ExitCode;

use laravel::auth::{Authenticate, RedirectIfAuthenticated};
use laravel::inertia::{self, Props};
use laravel::prelude::*;
use xitekit_core::{Head, Layout, SaveStatus, SharedProps, Toast};
use xitekit_laravel_rust::SessionBeforeCsrf;
use xitekit_laravel_rust::phone::NoStore;
use xitekit_laravel_rust::{
    ChannelAuthNoStore, CheckPageUrl, DocumentHead, DropHeadProp, FormValues, IgnoreErrorBag,
    PageForm, RequireXitekitHeader, SecurityHeaders,
};

use crate::users::{DemoUsers, User};

/// Demo switches, read from the environment (or `.env`) when the application starts.
#[derive(Debug, Clone, Copy)]
pub struct DemoOptions {
    /// Offer "remember me" on the login page (`DEMO_REMEMBER_ME`, default `true`). With
    /// `false` (or `0`, `no`, `off`), the checkbox is left out (`auth::login().without_remember()`) and a posted
    /// `remember` is ignored, as for a user table without remember tokens
    /// (`xitekit_laravel_rust::WithoutRememberTokens`).
    pub remember: bool,
    /// Every demo user must use two-factor (`DEMO_REQUIRE_2FA`, default `false`): the guard
    /// confines a session without it to the two-factor settings.
    pub require_two_factor: bool,
    /// Offer "remember this device" for 30 days on the two-factor challenge
    /// (`DEMO_REMEMBER_DEVICE`, default `true`).
    pub remember_device: bool,
    /// How many days a remembered device skips the challenge (default 30).
    pub remember_device_days: u16,
    /// Another remember-device cookie name (the spec's case names its own, D138).
    pub device_cookie: Option<&'static str>,
    /// The global `SecurityHeaders` (always on; tests turn it off to see the headers the
    /// library sets itself).
    pub security_headers: bool,
    /// Stricter two-factor limits (the spec's sign-in cases set them from `input.json`).
    pub two_factor_limits: Option<xitekit_laravel_rust::two_factor::TwoFactorLimits>,
    /// The per-email login and reset limits (D26). Only the test adapter of an enumeration case
    /// turns them off (D106), so a throttled answer never stands in for a refused one.
    pub submit_limits: bool,
    /// The phone forms in place of the email ones (login, sign-up, forgot, reset), as an
    /// application with phone accounts only (the spec's phone case, D111).
    pub phone_only: bool,
    /// Other phone limits (the spec's phone case sets them from `input.json`).
    pub otp_limits: Option<xitekit_laravel_rust::phone::OtpLimits>,
    /// How long a sign-up link lives, in minutes (D158; the spec's case sets 45).
    pub link_minutes: u16,
    /// Failed logins per email (and IP) and the window in seconds (D26; default 5 a minute;
    /// the spec's login-limit case sets its own, D178).
    pub login_limit: (u32, u32),
    /// Broken link handling, for the controls of the spec's sign-up-link case.
    #[cfg(test)]
    pub mail_fault: Option<mail::MailFault>,
    /// A title of its own on the two-factor challenge page, for the control of D177.
    #[cfg(test)]
    pub challenge_title: Option<&'static str>,
    /// A description of its own on the two-factor challenge page, for the control of D196.
    #[cfg(test)]
    pub challenge_description: Option<&'static str>,
    /// The guest pages refuse a signed-in visit, for the control of D199.
    #[cfg(test)]
    pub refuse_signed_in_guest_pages: bool,
    /// The login checks the password before the limit, for the control of D178.
    #[cfg(test)]
    pub password_before_limit: bool,
    /// A second lock in front of the library's that counts every wrong second-factor code and
    /// is never cleared by a success, for the control of D191.
    #[cfg(test)]
    pub keeps_two_factor_failures: bool,
    /// Paths that skip the CSRF check (as `PreventRequestForgery::except`), for the controls
    /// of D225 and D226.
    #[cfg(test)]
    pub csrf_except: Option<&'static str>,
    /// Ask for a mailed code in a new browser (D256); the codes are read by the test.
    #[cfg(test)]
    pub new_browser: bool,
    /// A control of D227: a cross-site code request sends a code before CSRF refuses it.
    #[cfg(test)]
    pub sends_before_csrf: bool,
    /// A control of D233: the code page is served without a pending request.
    #[cfg(test)]
    pub code_page_unrequested: bool,
    /// A control of D234: a code submit after a sign-up for a taken number says so.
    #[cfg(test)]
    pub sign_up_code_tells: bool,
    /// A control of D235: a repeated sign-up for a pending number says a code was sent.
    #[cfg(test)]
    pub repeat_sign_up_tells: bool,
    /// A control of D236: a password change keeps the browser history.
    #[cfg(test)]
    pub password_keeps_history: bool,
    /// The MCP server and the profile's MCP tokens (`DEMO_MCP`, default `true`; needs
    /// `laravel migrate`). Off in tests without a database.
    pub mcp: bool,
}

impl Default for DemoOptions {
    fn default() -> Self {
        Self {
            remember: true,
            require_two_factor: false,
            remember_device: true,
            remember_device_days: 30,
            device_cookie: None,
            security_headers: true,
            two_factor_limits: None,
            submit_limits: true,
            phone_only: false,
            otp_limits: None,
            link_minutes: 60,
            login_limit: (5, 60),
            #[cfg(test)]
            mail_fault: None,
            #[cfg(test)]
            challenge_title: None,
            #[cfg(test)]
            challenge_description: None,
            #[cfg(test)]
            refuse_signed_in_guest_pages: false,
            #[cfg(test)]
            password_before_limit: false,
            #[cfg(test)]
            keeps_two_factor_failures: false,
            #[cfg(test)]
            csrf_except: None,
            #[cfg(test)]
            new_browser: false,
            #[cfg(test)]
            sends_before_csrf: false,
            #[cfg(test)]
            code_page_unrequested: false,
            #[cfg(test)]
            sign_up_code_tells: false,
            #[cfg(test)]
            repeat_sign_up_tells: false,
            #[cfg(test)]
            password_keeps_history: false,
            mcp: false,
        }
    }
}

impl DemoOptions {
    /// The options in the environment; `.env` is exported to it before the application starts.
    fn from_env() -> Self {
        Self {
            remember: Self::switch(std::env::var("DEMO_REMEMBER_ME").ok().as_deref()),
            require_two_factor: std::env::var("DEMO_REQUIRE_2FA")
                .is_ok_and(|value| Self::switch(Some(&value))),
            remember_device: Self::switch(std::env::var("DEMO_REMEMBER_DEVICE").ok().as_deref()),
            remember_device_days: 30,
            device_cookie: None,
            security_headers: true,
            two_factor_limits: None,
            submit_limits: true,
            phone_only: false,
            otp_limits: None,
            link_minutes: 60,
            login_limit: (5, 60),
            #[cfg(test)]
            mail_fault: None,
            #[cfg(test)]
            challenge_title: None,
            #[cfg(test)]
            challenge_description: None,
            #[cfg(test)]
            refuse_signed_in_guest_pages: false,
            #[cfg(test)]
            password_before_limit: false,
            #[cfg(test)]
            keeps_two_factor_failures: false,
            #[cfg(test)]
            csrf_except: None,
            #[cfg(test)]
            new_browser: false,
            #[cfg(test)]
            sends_before_csrf: false,
            #[cfg(test)]
            code_page_unrequested: false,
            #[cfg(test)]
            sign_up_code_tells: false,
            #[cfg(test)]
            repeat_sign_up_tells: false,
            #[cfg(test)]
            password_keeps_history: false,
            mcp: Self::switch(std::env::var("DEMO_MCP").ok().as_deref()),
        }
    }

    /// A switch that is on unless set to `false`, `0`, `no` or `off`.
    fn switch(value: Option<&str>) -> bool {
        value.is_none_or(|value| {
            !["false", "0", "no", "off"]
                .iter()
                .any(|off| value.trim().eq_ignore_ascii_case(off))
        })
    }

    /// The options of the running application.
    pub async fn current() -> laravel::Result<laravel::container::Inject<Self>> {
        laravel::container::resolve::<Self>().await
    }
}

/// The application's Inertia middleware: shares `xk` with every page.
pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        let user: Option<User> = request.user().await?;
        let mut shared = match user {
            Some(user) => SharedProps::app(
                "en",
                user.shared(),
                pages::menu(request.path()).authorize(&user),
            )
            .layout(Layout::app().brand("xitekit demo", "/dashboard")),
            None => SharedProps::guest("en"),
        }
        // D125: the application name and theme colour once; pages add their title.
        .head(
            Head::new()
                .app_name("xitekit demo")
                .theme_colors("#ffffff", "#0b0b10"),
        );
        // A toast flashed by the previous request (`Redirect::with(pages::TOAST, ..)`).
        if let Some(toast) = request.session()?.get::<Toast>(pages::TOAST) {
            shared = shared.toast(toast);
        }
        Ok(xitekit_laravel_rust::share(&shared))
    }

    /// The page `url` is a `localHref` (`page.schema.json`): encode the request's path and
    /// query where that makes one (a raw `\` in a query, `[ ]` in a path); `CheckPageUrl`
    /// refuses the rest.
    fn configure(&self, config: inertia::Config) -> inertia::Config {
        xitekit_laravel_rust::local_page_urls(config)
    }

    // No `version`: the asset version is the framework's default, a hash of Vite's
    // `public/build/manifest.json` (`""` without a build), so a deploy with new assets reloads
    // stale clients (an Inertia `GET` with another version gets 409; gaps doc, gap 15).
    //
    // No `root_view` either: the default renders `resources/views/app.html`, which loads
    // only `resources/js/app.ts` (docs/guide/first-app.md, "Root view").
}

fn web(route: &mut Router, phone_only: bool) {
    let paths = if phone_only {
        phone::Paths::ONLY
    } else {
        phone::Paths::BESIDE_EMAIL
    };
    route.get("/", async || Redirect::to("/dashboard"));

    // D76 item 8: every two-factor answer is `no-store`, the guest redirect included.
    route
        .middleware(NoStore)
        .middleware(RedirectIfAuthenticated)
        .group(|route| {
            route.get(two_factor::CHALLENGE_PAGE, two_factor::show_challenge);
        });
    route
        .middleware(guest_page_controls)
        .middleware(RedirectIfAuthenticated)
        .group(|route| {
            // The reset-link page stays in every mode: authentication knows it as the reset page.
            // With phone accounts only, `/login` (authentication's login page) is the phone login,
            // a number form, so it is not stored (below).
            route.get("/reset-password/{token}", pages::show_reset);
            if !phone_only {
                route.get("/login", pages::show_login);
                route.get("/forgot-password", pages::show_forgot);
                route.get(pages::REGISTER_PAGE, pages::show_register);
                route.get(pages::RESET_PAGE, pages::show_reset_failed);
            }
            route.middleware(NoStore).group(|route| {
                if phone_only {
                    route.get("/login", pages::show_login);
                } else {
                    route.get(paths.login.0, phone::show_login);
                }
                route.get(phone::SIGN_IN_PAGE, phone::show_sign_in);
                route.get(phone::CODE_PAGE, phone::show_code);
                route.get(paths.register.0, phone::show_register);
                route.get(paths.forgot.0, phone::show_forgot);
                route.get(paths.reset.0, phone::show_reset);
            });
        });

    // Page forms (D20, D22). `PageForm` (with `FormValues`) is the outermost middleware that
    // can redirect: `RedirectIfAuthenticated` and `Authenticate` run inside it, so their
    // redirects (a signed-in user submitting a stale login form, a guest whose session ended)
    // are answered like the handler's: `303` to a `localHref` for an Inertia visit,
    // `{"redirect"}` for a JSON client.
    // A throttled login (`TooManyAttempts`) answers like a failed one: 303 back with the message
    // under `email` for an Inertia visit, 429 with `Retry-After` for a JSON client.
    if !phone_only {
        route
            .middleware(FormValues)
            .middleware(PageForm::new("/login").on_throttle("email", pages::login_throttle))
            .middleware(RedirectIfAuthenticated)
            .group(|route| {
                route.post("/login", pages::login);
                route.post(xitekit_core::auth::LOGIN, pages::login);
            });
    }
    // The two-factor challenge (D76): a guest route behind `PageForm`, so a wrong code goes back
    // to the challenge page for an Inertia visit and is a 422 for a JSON client.
    route
        .middleware(NoStore)
        .middleware(
            PageForm::new(two_factor::CHALLENGE_PAGE).on_throttle("email", pages::login_throttle),
        )
        .middleware(RedirectIfAuthenticated)
        .group(|route| {
            route.post(xitekit_core::auth::TWO_FACTOR, two_factor::challenge);
        });
    // Phone accounts (D109): each code endpoint behind `PageForm` on its page.
    route
        .middleware(NoStore)
        .middleware(PageForm::new(paths.login.0))
        .middleware(RedirectIfAuthenticated)
        .group(|route| {
            route.post(paths.login.1, phone::login);
        });
    route
        .middleware(NoStore)
        .middleware(FormValues)
        .middleware(PageForm::new(phone::SIGN_IN_PAGE))
        .middleware(RedirectIfAuthenticated)
        .group(|route| {
            route.post(xitekit_core::auth::LOGIN_CODE, phone::sign_in);
        });
    route
        .middleware(NoStore)
        .middleware(FormValues)
        .middleware(PageForm::new(paths.register.0))
        .middleware(RedirectIfAuthenticated)
        .group(|route| {
            route.post(paths.register.1, phone::register);
        });
    route
        .middleware(NoStore)
        .middleware(FormValues)
        .middleware(PageForm::new(paths.forgot.0))
        .middleware(RedirectIfAuthenticated)
        .group(|route| {
            route.post(paths.forgot.1, phone::forgot);
        });
    route
        .middleware(NoStore)
        .middleware(FormValues)
        .middleware(PageForm::new(paths.reset.0))
        .middleware(RedirectIfAuthenticated)
        .group(|route| {
            route.post(paths.reset.1, phone::reset);
        });
    route
        .middleware(NoStore)
        .middleware(PageForm::new(phone::CODE_PAGE))
        .middleware(RedirectIfAuthenticated)
        .group(|route| {
            route.post(xitekit_core::auth::OTP, phone::verify);
        });
    route
        .middleware(NoStore)
        .middleware(PageForm::new("/profile"))
        .middleware(Authenticate)
        .group(|route| {
            route.post(phone::CHANGE_ENDPOINT, phone::change);
            route.post(phone::CONFIRM_ENDPOINT, phone::confirm);
        });
    if !phone_only {
        route
            .middleware(FormValues)
            .middleware(PageForm::new(pages::REGISTER_PAGE))
            .middleware(RedirectIfAuthenticated)
            .group(|route| {
                route.post(xitekit_core::auth::REGISTER, pages::register);
            });
        route
            .middleware(FormValues)
            .middleware(PageForm::new("/forgot-password"))
            .middleware(RedirectIfAuthenticated)
            .group(|route| {
                route.post(xitekit_core::auth::FORGOT, pages::forgot);
            });
        route
            .middleware(FormValues)
            .middleware(PageForm::resolve("/forgot-password", pages::reset_page))
            .middleware(RedirectIfAuthenticated)
            .group(|route| {
                route.post(xitekit_core::auth::RESET, pages::reset);
            });
    }
    route
        .middleware(FormValues)
        .middleware(PageForm::new("/profile"))
        .middleware(Authenticate)
        .group(|route| {
            route.post(xitekit_core::auth::PROFILE, pages::update_profile);
        });
    route
        .middleware(FormValues)
        .middleware(PageForm::new("/profile/password"))
        .middleware(Authenticate)
        .group(|route| {
            route.post(xitekit_core::auth::PROFILE_PASSWORD, pages::update_password);
        });
    // Two-factor settings (D76): plain-JSON actions with `X-Xitekit: 1` only; `NoStore` outside
    // `Authenticate`, so a guest's redirect is `no-store` too (D76 item 8).
    route
        .middleware(NoStore)
        .middleware(Authenticate)
        .group(|route| {
            route.get(two_factor::SETTINGS_PAGE, two_factor::show_settings);
            route.post("/_xk/profile/two-factor/{action}", two_factor::action);
        });
    // Sign-in through a provider (D215): the start and callback answer `no-store` and
    // `no-referrer` themselves; the settings actions are plain JSON like two-factor's.
    route.get("/auth/{provider}/redirect", social::start);
    route.get("/auth/{provider}/callback", social::callback);
    route
        .middleware(NoStore)
        .middleware(Authenticate)
        .group(|route| {
            route.get(social::SETTINGS_PAGE, social::show_settings);
            route.post("/_xk/profile/social/{action}", social::action);
        });
    // Active sign-ins (D254): plain-JSON actions like two-factor's.
    route
        .middleware(NoStore)
        .middleware(Authenticate)
        .group(|route| {
            route.get(sign_ins::SETTINGS_PAGE, sign_ins::show_settings);
            route.post("/_xk/profile/sessions/{*path}", sign_ins::action);
        });
    // MCP tokens in the profile (D242): plain-JSON actions like two-factor's.
    route
        .middleware(NoStore)
        .middleware(Authenticate)
        .group(|route| {
            route.get(mcp::SETTINGS_PAGE, mcp::show_settings);
            route.post("/_xk/profile/mcp/tokens", mcp::create);
            route.post("/_xk/profile/mcp/tokens/{id}/{action}", mcp::token_action);
            route.post(
                "/_xk/profile/mcp/connections/{id}/{action}",
                mcp::connection_action,
            );
            // OAuth consent (D241): the pages set their own private headers.
            route.get("/oauth/authorize", mcp::authorize);
            route.get(mcp::CONSENT_PAGE, mcp::consent_page);
            route.post(xitekit_core::auth::AUTH_CONSENT, mcp::consent_decision);
        });
    // Logout is an action, not a form, but it lives under `/_xk/auth/`, where a JSON client
    // never gets a redirect (D22): `PageForm` answers it `{"redirect": "/login"}` and keeps
    // the `303` for Inertia visits.
    route
        .middleware(PageForm::new("/login"))
        .middleware(Authenticate)
        .group(|route| {
            route.post("/logout", pages::logout);
            route.post(xitekit_core::auth::LOGOUT, pages::logout);
        });

    // A page form without a preset: a JSON client gets the whole `saveResponse` (`store_item`
    // answers with `save_answer`; a plain redirect would be `{"status": "created", "redirect"}`).
    route
        .middleware(FormValues)
        .middleware(PageForm::new(pages::NEW_ITEM_PAGE).saves(SaveStatus::Created))
        .middleware(Authenticate)
        .group(|route| {
            route.post(pages::NEW_ITEM_ENDPOINT, pages::store_item);
        });

    route.middleware(Authenticate).group(|route| {
        // Under `/_xk/`, `RequireXitekitHeader` (global, see `app`) answers 400 to a plain
        // request without `X-Xitekit: 1` before routing, authentication and access checks.
        route.get(pages::TOP_ITEMS_URL, pages::top_items);
        route.get(pages::PRICE_TREND_URL, pages::price_trend);
        route.get("/dashboard", pages::dashboard);
        // A GET that writes, for the rollback test of the development MCP server (D248).
        #[cfg(test)]
        route.get("/_xk/dev-mcp-probe", crate::tests_dev_mcp::probe);
        route.get(pages::ITEMS_PAGE, pages::admin_items);
        route.get(pages::NEW_ITEM_PAGE, pages::new_item);
        route.get("/admin/items/{id}", pages::show_item);
        // `ModelOptions` sources over the catalog tables (XIT-162).
        route.get(catalog::CATALOG_PAGE, catalog::catalog);
        route.get(
            "/_xk/form/admin.catalog/options/{name}",
            catalog::catalog_options,
        );
        route.get("/admin/categories/{id}/edit", catalog::edit_category);
        route.get(catalog::MODELS_ENDPOINT, catalog::models_data);
        route.get(
            "/_xk/form/admin.category/{id}/options/{name}",
            catalog::category_options,
        );
        route.get(pages::NEW_ITEM_ENDPOINT, pages::load_new_item);
        route.get(
            "/_xk/form/admin.item/options/{name}",
            pages::new_item_options,
        );
        // One file per call for the new-item form's upload fields (D69).
        route.post(
            "/_xk/form/admin.item/upload/{name}",
            pages::upload_item_file,
        );
        route.post("/_xk/items/{id}/buttons/{key}", pages::item_button);
        route.get("/_xk/items/{id}/widgets/views", pages::item_views);
        route.get("/profile", pages::show_profile);
        route.get("/profile/password", pages::show_profile_password);
        // Async options of the items table's filters (`GET {endpoint}/options/{name}`).
        route.get("/_xk/table/admin.items/options/{name}", pages::item_options);
        // Row and global actions post `{rowKey?, return?}` (`buttonRequest`, D39), not a save
        // body.
        route.post("/_xk/table/admin.items/buttons/{key}", pages::table_button);
        // Selection, bulk runs and reveal; the library checks targets and bodies.
        route.post("/_xk/table/admin.items/selection", protocol::selection);
        route.post("/_xk/table/admin.items/actions/{key}", protocol::run_action);
        route.get(
            "/_xk/table/admin.items/actions/runs/{run}",
            protocol::run_progress,
        );
        route.post("/_xk/table/admin.items/reveal", protocol::reveal);
    });

    // Media (D130, D134): outside `/_xk/`, outside `Authenticate` (a guest gets the same bare
    // 404 as any refusal, never a redirect) and outside every CORS layer. The handler checks
    // the signature, the policy and the scope on every request; the two-factor guard still
    // runs first, as for every web route.
    route.get("/media/item-manuals/{id}", pages::item_manual);

    route.fallback(async || -> laravel::Result<()> { Err(xitekit_laravel_rust::not_found()) });
}

fn main() -> ExitCode {
    app().run()
}

/// The demo application; `main` runs it, the tests create it with `for_testing`.
fn app() -> laravel::foundation::ApplicationBuilder {
    app_with(None)
}

/// The demo application with `options`, or the options in the environment.
fn app_with(options: Option<DemoOptions>) -> laravel::foundation::ApplicationBuilder {
    let security_headers = options.is_none_or(|options| options.security_headers);
    let phone_only = options.is_some_and(|options| options.phone_only);
    #[cfg(test)]
    let mail_fault = options.and_then(|options| options.mail_fault);
    #[cfg(test)]
    let csrf_except = options.and_then(|options| options.csrf_except);
    #[cfg(test)]
    let code_before_csrf = options.is_some_and(|options| options.sends_before_csrf);
    Application::configure()
        .with_services(move |app| {
            app.instance(DemoUsers::default());
            app.instance(pages::breadcrumbs());
            let options = options.unwrap_or_else(DemoOptions::from_env);
            app.instance(options);
            let flows = two_factor::flows(two_factor::DemoTwoFactor {
                required: if options.require_two_factor {
                    vec![1, 2]
                } else {
                    Vec::new()
                },
                remember_device: options.remember_device.then(|| {
                    std::time::Duration::from_secs(u64::from(options.remember_device_days) * 86_400)
                }),
                ..Default::default()
            });
            let sign_ins = sign_ins::registry();
            app.instance(sign_ins.clone());
            // Turning two-factor on or linking a provider ends the other sign-ins in the list too.
            #[cfg(test)]
            let step = options
                .new_browser
                .then(|| tests_social::new_browser(sign_ins.clone()));
            let flows = flows.sign_ins(sign_ins);
            #[cfg(test)]
            let flows = match step {
                Some(step) => flows.new_browser(step),
                None => flows,
            };
            let flows = match options.device_cookie {
                Some(name) => flows.device_cookie(name),
                None => flows,
            };
            let paths = if options.phone_only {
                phone::Paths::ONLY
            } else {
                phone::Paths::BESIDE_EMAIL
            };
            let phone_flows = phone::flows(phone::DemoSender::default(), paths);
            app.instance(match options.otp_limits {
                Some(limits) => phone_flows.limits(limits),
                None => phone_flows,
            });
            app.instance(social::flows());
            app.instance(mcp::server());
            // D248: the development MCP server's view of the demo (`xitekit:mcp`).
            app.instance_as::<dyn xitekit_laravel_rust::dev_mcp::DevMcpApp>(std::sync::Arc::new(
                dev_mcp::DemoDevMcp,
            ));
            app.instance(match options.two_factor_limits {
                Some(limits) => flows.limits(limits),
                None => flows,
            });
        })
        .with_auth(|auth, _| {
            auth.session::<DemoUsers>();
            auth.discover(env!("CARGO_CRATE_NAME"));
        })
        .with_errors(|errors, _| {
            // Failed submits of page forms: 303 back to the page, no input flashed (D20).
            xitekit_laravel_rust::page_form_errors(errors);
            // Invalid filter values of a table query: 422 with the validation-error body for a
            // plain-JSON client (S9); Inertia visits get the page with `props.errors` (D48).
            xitekit_laravel_rust::table_query_errors(errors);
            xitekit_laravel_rust::json_call_errors(errors);
            // A missing or stale CSRF token is `419` (session expiry), not laravel-rust 0.7's `403`.
            xitekit_laravel_rust::csrf_errors(errors);
            // D127: HTTP errors of page GETs are the `XitekitError` page; last, so it adapts
            // the answers of the renderers above.
            xitekit_laravel_rust::ErrorPages::new()
                .reference(|request| request.header("x-request-id").map(str::to_owned))
                .register(errors);
        })
        .with_middleware(move |middleware, _| {
            // A control of the sign-up-link case (D158) trusts every proxy, so a forwarded
            // host reaches the request; the demo itself trusts none.
            #[cfg(test)]
            if mail_fault == Some(mail::MailFault::RequestHost) {
                middleware.trust_proxies(["*"]);
            }
            // CSP with a per-request nonce, no-store, no framing, HSTS (XIT-154). Global and
            // first, so answers of the middleware after it (the D24 400) carry them too (D133).
            // `strengthen` replaces a weaker header a handler set instead of keeping it.
            if security_headers {
                middleware.append(SecurityHeaders::new().strengthen());
            }
            // Keep passwords posted as `{values: {password}}` untrimmed (the default global
            // `TrimStrings` only spares top-level password inputs).
            middleware.replace(xitekit_laravel_rust::trim_strings());
            // D132: every answer of the channel auth endpoint, refusals included, is exactly
            // `no-store`, so no cache keeps a channel grant.
            middleware.append(ChannelAuthNoStore::at("/broadcasting/auth"));
            // Plain-JSON calls under `/_xk/` need `X-Xitekit: 1` (D24); checked before routing,
            // so a URL that does not exist gets the same 400 as one that does. Inertia visits
            // (the preset forms' submits) pass.
            // D125: the head in the first visit's HTML and `X-Robots-Tag` on every app and auth
            // page and every `/_xk/` answer, the D24 400 included, so global and in front.
            middleware.append(DocumentHead::under(pages::XK_PREFIX));
            middleware.append(RequireXitekitHeader::under(pages::XK_PREFIX));
            #[cfg(test)]
            if code_before_csrf {
                middleware.append(sends_before_csrf);
            }
            middleware.web(|web| {
                // D169: a plain-JSON call under `/_xk/` that needs a signed-in user checks the
                // session before CSRF (no cookie: `401`); guest endpoints under `/_xk/auth/`
                // and `/broadcasting/auth` keep CSRF first (`419`). First in the group.
                let ordered = SessionBeforeCsrf::under(pages::XK_PREFIX);
                #[cfg(test)]
                let ordered = match csrf_except {
                    Some(path) => ordered.forgery(
                        laravel::http::middleware::PreventRequestForgery::new().except([path]),
                    ),
                    None => ordered,
                };
                ordered.install(web);
                // laravel-rust shares its document head as the prop `head`, which
                // `page.schema.json` does not allow; this keeps it off xitekit pages. It goes in
                // front of the Inertia middleware, so it sees the rendered page.
                web.append(DropHeadProp::default());
                // A xitekit page whose `url` cannot be a `localHref` even encoded (`/reset-password/..`,
                // `%2f`, a backslash in the path) answers 404 instead of breaking the page schema.
                web.append(CheckPageUrl);
                // Errors are never nested under a client's `X-Inertia-Error-Bag` (D51).
                web.append(IgnoreErrorBag);
                web.append(inertia::middleware(HandleInertiaRequests));
                // Active sign-ins (D254): an ended one is refused; outside everything that ends
                // sessions.
                web.append(sign_ins::registered);
                // Two-factor (D76): signs out sessions that skipped the second factor and
                // confines a session that must enroll.
                web.append(two_factor::guard);
            });
        })
        .with_migrations(migrations())
        .with_commands(|commands, _| {
            xitekit_laravel_rust::mcp::console::register(commands);
            // D248: `xitekit:mcp`, the development server over stdio (locked unless
            // XITEKIT_DEV_MCP=true and APP_ENV is local or testing).
            xitekit_laravel_rust::dev_mcp::register(commands);
        })
        // The MCP authorization server's housekeeping (expired tokens, codes, requests).
        .with_schedule(|schedule, _| {
            schedule.command("mcp:prune").hourly();
        })
        .with_routing(move |routing, _| {
            routing.web(move |route| web(route, phone_only));
            // D243 item 11: the MCP endpoint is outside the session and CSRF stack.
            routing.routes(mcp::routes);
            // The items table's run channel (D82, D132), served at `POST /broadcasting/auth`
            // when `BROADCAST_CONNECTION=reverb`.
            routing.channels(|channel| {
                channel.private("xk.run.{run}", protocol::run_channel);
            });
        })
}

laravel::db::migrations!(fn migrations = "database/migrations");

/// A control of D227: records a sign-in code for every cross-site code request, before the
/// `web` group's CSRF check refuses it.
#[cfg(test)]
#[laravel::http::middleware]
async fn sends_before_csrf(
    request: laravel::http::Request,
    next: laravel::http::Next,
) -> laravel::Result<laravel::http::Response> {
    if request.method() == laravel::http::Method::POST
        && request.path() == "/_xk/auth/login-code"
        && request.header("sec-fetch-site") == Some("cross-site")
    {
        laravel::container::resolve::<phone::Flows>()
            .await?
            .sender()
            .fake
            .record_code(
                "+380501234567",
                xitekit_laravel_rust::phone::Purpose::SignIn,
            );
    }
    Ok(next.run(request).await)
}

/// Test controls on the guest pages; outside tests it only passes the request on. D199: a
/// signed-in visit of a sign-in page refused instead of shown or sent home.
#[laravel::http::middleware]
async fn guest_page_controls(
    request: laravel::http::Request,
    next: laravel::http::Next,
) -> laravel::Result<laravel::http::Response> {
    #[cfg(test)]
    if DemoOptions::current().await?.refuse_signed_in_guest_pages
        && request.user::<crate::users::User>().await?.is_some()
    {
        return Ok(xitekit_laravel_rust::bare_refusal(
            laravel::http::StatusCode::FORBIDDEN,
        ));
    }
    Ok(next.run(request).await)
}

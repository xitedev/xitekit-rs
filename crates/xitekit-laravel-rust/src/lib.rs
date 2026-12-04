//! [xitekit](https://github.com/xitedev/xitekit-spec) pages on
//! [laravel-rust](https://github.com/laravel/rust-framework) 0.2.
//!
//! Everything goes through laravel-rust's own Inertia middleware
//! (`inertia::middleware(HandleInertiaRequests)` in the `web` group): pages render with
//! [`laravel::inertia::render`], so shared props, flash data, the `errors` bag, asset versioning
//! and history encryption work as for any other page.
//!
//! - [`render`] turns a [`xitekit_core::Page`] (form, table or dashboard) into an Inertia page
//!   for the `Xitekit` component, props `schema` (+ `data` rows for table pages), and sets
//!   `xk.layout.kind` to `auth` for `auth.*` preset forms (`app` for `profile.*`).
//! - [`share`] builds the `xk` shared prop for `HandleInertiaRequests::share`.
//! - [`forbidden`], [`not_found`] and [`invalid`] return `laravel::Error`s that the framework's
//!   error handler renders. For JSON requests these are the spec bodies: 403 / 404 `{message}`
//!   and 422 `{message, errors}`. An Inertia visit gets a redirect back with the `errors` bag
//!   for a 422, and the framework's HTML error page for a 403 / 404 (`docs/laravel-rust-gaps.md`,
//!   gaps 1 and 2).
//! - [`FormValues`] is a route middleware that accepts the xitekit save body `{values: {..}}`, so
//!   `Valid<T>` reads the field names directly and reports errors under them.
//! - [`trim_strings`] replaces the global `TrimStrings` so passwords posted inside `values` keep
//!   their whitespace.
//!
//! `Auth::attempt(login, &password)` does not read the request: the handler passes the values
//! it validated, and a failed attempt is a 422 on the user type's `LOGIN_FIELD` (`email` by
//! default), which matches the `auth.login` preset.
//!
//! ```no_run
//! use laravel::inertia::{self, Props};
//! use laravel::prelude::*;
//! use xitekit_core::{auth, Page, SharedProps};
//!
//! #[laravel::auth::page(login)]
//! pub async fn show_login() -> inertia::Page {
//!     xitekit_laravel_rust::render(Page::form(auth::login()))
//! }
//!
//! pub struct HandleInertiaRequests;
//!
//! impl inertia::Middleware for HandleInertiaRequests {
//!     async fn share(&self, _request: &Request) -> laravel::Result<Props> {
//!         Ok(xitekit_laravel_rust::share(&SharedProps::guest("en")))
//!     }
//! }
//! ```

use laravel::http::middleware::TrimStrings;
use laravel::http::{Middleware, Next, Request, Response};
use laravel::inertia::{self, Props};
use laravel::validation::InvalidInput;
use serde_json::Value;

pub use xitekit_core;
use xitekit_core::{Page, SharedProps, ValidationError};

/// Name of the shared prop that carries [`SharedProps`].
pub const SHARED_PROP: &str = "xk";

/// Render a xitekit page with the `Xitekit` Inertia component (D16).
///
/// The page props are `schema` and, for table pages, `data` (the rows); the middleware adds
/// the shared props (`xk`) and `errors`.
///
/// Pages with a required layout ([`Page::layout_kind`]: `auth` for `auth.*` presets (D18),
/// `app` for `profile.*` presets) also get the page prop `xk.layout.kind`. Inertia merges a
/// dotted page prop into the shared prop, so only `kind` changes: `brand`,
/// `showLocaleSwitcher`, `showThemeToggle` and the rest of `xk` (locale, i18n, user) stay as
/// shared. This needs `xk` to be shared as a plain prop ([`share`]); a lazy, deferred, merge
/// or once prop is replaced instead of merged.
///
/// The merge cannot remove keys. The `auth` layout forbids `topbar`, `showNotifications` and
/// `collapsibleSidebar`, so a shared layout with any of them makes an `auth.*` page invalid.
/// Share a layout without them on auth pages, or pass the whole shared props with
/// [`Page::shared`] (which applies [`SharedProps::for_page`]): a page with `xk` sends it as a
/// page prop, which replaces the shared `xk`.
///
/// Serializing an entry gated with `.can(..)` that was not resolved with `authorize`, an unsafe
/// link or number, or a page that breaks a spec rule fails the render with a server error
/// instead of sending it.
#[track_caller]
pub fn render(page: Page) -> inertia::Page {
    let kind = page.layout_kind().filter(|_| page.xk.is_none());
    let rendered = inertia::render(page.component(), page);
    match kind {
        Some(kind) => rendered.with(LAYOUT_KIND_PROP, kind),
        None => rendered,
    }
}

/// The page prop that sets the kind of the shared layout: `xk.layout.kind`.
pub const LAYOUT_KIND_PROP: &str = "xk.layout.kind";

/// Shared props for `HandleInertiaRequests::share`: `{xk: shared}`.
#[must_use]
pub fn share(shared: &SharedProps) -> Props {
    let mut props = Props::new();
    props.insert(SHARED_PROP, shared.clone());
    props
}

/// A 403 error. Rendered as `{"message": ".."}` for JSON requests, as the Inertia error page
/// when the middleware names one, and as the framework's error view otherwise.
pub fn forbidden() -> laravel::Error {
    laravel::abort_with(403, xitekit_core::forbidden().message)
}

/// A 404 error; see [`forbidden`].
pub fn not_found() -> laravel::Error {
    laravel::abort_with(404, xitekit_core::not_found().message)
}

/// A 422 error from a [`ValidationError`].
///
/// The framework renders it: JSON requests get `{message, errors}` with the same dotted keys;
/// Inertia visits are redirected back with the keys in the `errors` prop. laravel-rust writes
/// the first error as `message`, so [`ValidationError::message`] is not sent (see
/// `docs/laravel-rust-gaps.md`).
///
/// `error` must be a valid 422 body ([`ValidationError::problem`]): at least one error, dotted
/// keys. Debug builds panic otherwise.
pub fn invalid(error: &ValidationError) -> laravel::Error {
    debug_assert!(
        error.problem().is_none(),
        "invalid 422 body: {}",
        error.problem().unwrap_or_default()
    );
    let mut input = InvalidInput::new();
    for (key, messages) in &error.errors {
        for message in messages {
            input.add(key.clone(), message.clone());
        }
    }
    input.into()
}

/// Input paths of the password inputs in a xitekit save body, never trimmed by [`trim_strings`].
///
/// The spec presets name their password inputs `password`, `password_confirmation` (the
/// confirmation of a `confirmation: true` input) and `current_password`; `currentPassword` is
/// the other spelling the spec's label rules accept. The renderer posts them under `values`.
pub const PASSWORD_VALUES: [&str; 5] = [
    "values.password",
    "values.password_confirmation",
    "values.current_password",
    "values.currentPassword",
    "values.currentPassword_confirmation",
];

/// laravel-rust's `TrimStrings`, configured for xitekit forms: passwords posted inside `values`
/// are never trimmed ([`PASSWORD_VALUES`]).
///
/// The global `TrimStrings` runs before route middleware and only spares the top-level
/// `password`, `password_confirmation` and `current_password`. A xitekit form posts
/// `{values: {password}}`, so with the default middleware `values.password` is trimmed before
/// [`FormValues`] moves it to the top level, and a password with leading or trailing spaces
/// silently changes. Replace the global middleware with this one:
///
/// ```no_run
/// use laravel::prelude::*;
///
/// Application::configure().with_middleware(|middleware, _| {
///     middleware.replace(xitekit_laravel_rust::trim_strings());
/// });
/// ```
///
/// For password inputs with other names, use [`trim_strings_except`].
#[must_use]
pub fn trim_strings() -> TrimStrings {
    trim_strings_except(std::iter::empty::<String>())
}

/// [`trim_strings`] that also leaves `fields` (dot-notation input paths, such as
/// `values.pin`) untrimmed.
pub fn trim_strings_except<I, S>(fields: I) -> TrimStrings
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    TrimStrings::except(
        PASSWORD_VALUES
            .into_iter()
            .map(str::to_owned)
            .chain(fields.into_iter().map(Into::into)),
    )
}

/// Route middleware that accepts the xitekit save body (`form.schema.json#/$defs/saveRequest`).
///
/// The renderer posts `{values: {email, password, ..}, updatedAt?, locked?}`. This middleware
/// moves the keys of `values` to the top level before the handler and its extractors read the
/// input, so `Valid<Login>` sees `email` and `password` and its errors use the field names the
/// form declared (spec 422 keys, §5, Q7). A key in `values` replaces a
/// top-level key with the same name. Bodies without a `values` object pass through unchanged.
///
/// Input transforms run in the order their middleware ran, so the global `TrimStrings` has
/// already trimmed `values.*` by the time this one moves the keys: install [`trim_strings`]
/// instead of the default, or passwords lose their leading and trailing whitespace.
#[derive(Debug, Clone, Copy, Default)]
pub struct FormValues;

impl Middleware for FormValues {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        request.transform_input(flatten_values);
        Ok(next.run(request).await)
    }
}

fn flatten_values(input: &mut serde_json::Map<String, Value>) {
    if !matches!(input.get("values"), Some(Value::Object(_))) {
        return;
    }
    if let Some(Value::Object(values)) = input.remove("values") {
        input.extend(values);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn values_move_to_the_top_level() {
        let mut input = json!({"values": {"email": "a@example.test", "remember": true}, "locked": {"token": "x"}});
        flatten_values(input.as_object_mut().unwrap());
        assert_eq!(
            input,
            json!({"email": "a@example.test", "remember": true, "locked": {"token": "x"}})
        );

        let mut plain = json!({"email": "a@example.test", "values": "x"});
        flatten_values(plain.as_object_mut().unwrap());
        assert_eq!(plain, json!({"email": "a@example.test", "values": "x"}));
    }

    #[test]
    fn shared_props_use_the_xk_key() {
        let props = share(&SharedProps::guest("en"));
        assert_eq!(props.keys().collect::<Vec<_>>(), ["xk"]);
    }
}

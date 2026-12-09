//! [`WithoutRememberTokens`]: a user provider for users that have no remember token
//! (`docs/laravel-rust-gaps.md`, gap 14).

use std::sync::Arc;

use laravel::auth::{Authenticatable, UserProvider};
use laravel::container::Container;
use laravel::hash::PasswordHash;

/// A [`UserProvider`] adaptor for users that cannot be remembered: the user table has no
/// remember-token column, or the provider cannot store one.
///
/// laravel-rust 0.3's `Auth::logout` always gives the user a new remember token through
/// `UserProvider::update_remember_token`, to invalidate their remember cookies on other
/// devices, and fails when the provider cannot store it. So with such a provider, logging out
/// answers `500`. This adaptor forwards every call to the provider `P`, except
/// `update_remember_token` **for a user without a remember token**
/// (`Authenticatable::remember_token()` is `None` or empty), which it skips: such a user has no
/// remember cookie that could still work, so there is nothing to invalidate.
///
/// For a user who *has* a remember token, the call still goes to `P`, and when `P` cannot store
/// the new token the logout still fails (`500`, with a message naming the adaptor): skipping
/// it would leave the old token, and the user's remember cookies, valid after logging out. So
/// wrap only providers whose users never carry one.
///
/// Register the session guard with the wrapped type; the provider itself is resolved as before
/// (from the container, or the way `P` builds itself, as `model::Users` does):
///
/// ```no_run
/// # mod app {
/// # use laravel::auth::{Authenticatable, UserProvider};
/// # use laravel::hash::PasswordHash;
/// # #[derive(Clone)] pub struct User { pub id: i64, pub password: PasswordHash }
/// # impl Authenticatable for User {
/// #     type Id = i64;
/// #     fn auth_id(&self) -> i64 { self.id }
/// #     fn auth_password(&self) -> Option<&PasswordHash> { Some(&self.password) }
/// #     fn remember_token(&self) -> Option<&str> { None }
/// # }
/// # pub struct Users;
/// # impl UserProvider for Users {
/// #     type User = User;
/// #     async fn find(&self, _: &i64) -> laravel::Result<Option<User>> { Ok(None) }
/// #     async fn find_for_login(&self, _: &str) -> laravel::Result<Option<User>> { Ok(None) }
/// #     async fn update_password(&self, _: &User, _: &PasswordHash) -> laravel::Result<()> { Ok(()) }
/// #     async fn update_remember_token(&self, _: &User, _: &str) -> laravel::Result<()> {
/// #         Err(laravel::Error::msg("no remember_token column"))
/// #     }
/// # }
/// # }
/// # use app::Users;
/// use laravel::prelude::*;
/// use xitekit_laravel_rust::WithoutRememberTokens;
///
/// Application::configure()
///     .with_services(|app| {
///         app.instance(Users);
///     })
///     .with_auth(|auth, _| {
///         auth.session::<WithoutRememberTokens<Users>>();
///     });
/// ```
///
/// The provider contract this expects: `remember_token()` of every user is `None`, and
/// `update_remember_token` may fail (it is never called for those users). Remember-me then
/// cannot work: a login with `remember(true)` still sets a remember cookie, but its token is
/// stored nowhere, so the cookie never logs anyone in. Leave the checkbox out of the login form
/// (`auth::login().without_remember()`) and log in with `remember(false)`.
pub struct WithoutRememberTokens<P> {
    inner: Arc<P>,
}

impl<P> WithoutRememberTokens<P> {
    /// Wrap `provider`.
    pub fn new(provider: P) -> Self {
        Self {
            inner: Arc::new(provider),
        }
    }

    /// The wrapped provider.
    #[must_use]
    pub fn inner(&self) -> &P {
        &self.inner
    }
}

impl<P> std::fmt::Debug for WithoutRememberTokens<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WithoutRememberTokens")
            .field("provider", &std::any::type_name::<P>())
            .finish()
    }
}

impl<P: UserProvider> UserProvider for WithoutRememberTokens<P> {
    type User = P::User;

    async fn find(
        &self,
        id: &<Self::User as Authenticatable>::Id,
    ) -> laravel::Result<Option<Self::User>> {
        self.inner.find(id).await
    }

    async fn find_for_login(&self, login: &str) -> laravel::Result<Option<Self::User>> {
        self.inner.find_for_login(login).await
    }

    async fn update_password(
        &self,
        user: &Self::User,
        password: &PasswordHash,
    ) -> laravel::Result<()> {
        self.inner.update_password(user, password).await
    }

    async fn update_remember_token(&self, user: &Self::User, token: &str) -> laravel::Result<()> {
        if user.remember_token().is_some_and(|token| !token.is_empty()) {
            // The user can be remembered: skipping the new token would keep their remember
            // cookies valid after logging out, so leave it to the provider.
            return self
                .inner
                .update_remember_token(user, token)
                .await
                .map_err(|error| {
                    laravel::Error::msg(format!(
                        "WithoutRememberTokens<{}>: a user with a remember token cannot have it \
                     replaced ({error}); wrap only providers whose users have no remember token",
                        std::any::type_name::<P>()
                    ))
                });
        }
        Ok(())
    }

    async fn mark_email_as_verified(&self, user: &Self::User) -> laravel::Result<()> {
        self.inner.mark_email_as_verified(user).await
    }

    // The provider's own column and construction, so wrapping changes nothing else (these are
    // laravel-rust's hidden hooks; gap 14 in `docs/laravel-rust-gaps.md`).
    fn __id_column() -> &'static str {
        P::__id_column()
    }

    async fn __resolve(container: Container) -> laravel::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            inner: P::__resolve(container).await?,
        }))
    }
}

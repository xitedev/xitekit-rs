//! Active sign-ins (D254) in the demo: the registry in memory and the page's handlers. Demo only:
//! an application with more than one process keeps it in Redis (`RedisSignIns`).

use laravel::auth::{Auth, UserProvider};
use laravel::http::{IntoResponse, Next, Response, middleware};
use laravel::prelude::*;
use xitekit_core::Page;
use xitekit_laravel_rust::render;
use xitekit_laravel_rust::sign_ins::{MemorySignIns, RememberMe, SignIns};

use crate::two_factor::Flows;
use crate::users::{DemoUsers, User};

/// The settings page.
pub const SETTINGS_PAGE: &str = "/profile/sessions";

/// The demo's registry. The demo never impersonates.
pub fn registry() -> SignIns<User> {
    SignIns::new(
        MemorySignIns::default(),
        RememberMe::rotated_by(|user: User, token: String| async move {
            let users = laravel::container::resolve::<DemoUsers>().await?;
            users.update_remember_token(&user, &token).await?;
            users
                .find(&user.id)
                .await?
                .ok_or_else(|| laravel::Error::msg("the user is gone"))
        }),
        |_session| None,
    )
    .access_href(crate::mcp::SETTINGS_PAGE)
}

/// The registry's middleware on every web route.
#[middleware]
pub async fn registered(
    auth: Auth<User>,
    sign_ins: Inject<SignIns<User>>,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    sign_ins.handle(&auth, request, next).await
}

/// `GET /profile/sessions`.
pub async fn show_settings(
    Authenticated(user): Authenticated<User>,
    auth: Auth<User>,
    sign_ins: Inject<SignIns<User>>,
    flows: Inject<Flows>,
    request: Request,
) -> laravel::Result<Response> {
    match sign_ins.form(&request, &auth, &user, &*flows).await? {
        Some(form) => Ok(render(Page::form(form)).into_response()),
        None => Err(xitekit_laravel_rust::forbidden()),
    }
}

/// `POST /_xk/profile/sessions/{id}/end` and `/end-others`.
pub async fn action(
    Params(path): Params<String>,
    auth: Auth<User>,
    sign_ins: Inject<SignIns<User>>,
    flows: Inject<Flows>,
    mut request: Request,
) -> laravel::Result<Response> {
    sign_ins.action(&mut request, &auth, &*flows, &path).await
}

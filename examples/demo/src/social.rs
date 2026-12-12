//! Sign-in through an external provider (D215) in the demo: Google through laravel-rust's
//! built-in driver, links in memory. Offered only when `GOOGLE_CLIENT_ID` and
//! `GOOGLE_CLIENT_SECRET` are set (the tests set them and fake the provider). Demo only: an
//! application keeps the links in a table with unique `(provider, subject)` and
//! `(actor, provider)`, and unlinks in one transaction that locks the actor's row.

use std::sync::{PoisonError, RwLock};

use laravel::auth::{Auth, UserProvider};
use laravel::http::{IntoResponse, Response};
use laravel::prelude::*;
use xitekit_core::Page;
use xitekit_laravel_rust::render;
use xitekit_laravel_rust::social::{
    LinkOutcome, LinkedIdentity, SocialAccounts, SocialAuth, SocialEvent, SocialIdentity,
    SocialProviderConfig, UnlinkOutcome,
};

use crate::two_factor::Flows;
use crate::users::{DemoUsers, User};

/// The settings page of `profile.social`.
pub const SETTINGS_PAGE: &str = "/profile/social";

/// The demo's flows.
pub type Social = SocialAuth<User, DemoSocial>;

struct Link {
    user: i64,
    provider: String,
    subject: String,
    display: String,
}

/// In-memory links and the demo's audit trail.
#[derive(Default)]
pub struct DemoSocial {
    links: RwLock<Vec<Link>>,
    /// Users the demo treats as blocked.
    pub blocked: RwLock<Vec<i64>>,
    /// Events, for the tests.
    pub events: RwLock<Vec<(Option<i64>, SocialEvent)>>,
}

impl DemoSocial {
    /// Link `subject` of `provider` to `user` directly (test setup).
    #[cfg(test)]
    pub fn seed(&self, user: i64, provider: &str, subject: &str) {
        self.links
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Link {
                user,
                provider: provider.to_owned(),
                subject: subject.to_owned(),
                display: "d\u{2022}\u{2022}\u{2022}@example.test".to_owned(),
            });
    }

    /// Whether `user` has a link of `provider`.
    #[cfg(test)]
    pub fn linked(&self, user: i64, provider: &str) -> bool {
        self.links
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|link| link.user == user && link.provider == provider)
    }
}

impl SocialAccounts<User> for DemoSocial {
    async fn find(&self, provider: &str, subject: &str) -> laravel::Result<Option<User>> {
        let user = self
            .links
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|link| link.provider == provider && link.subject == subject)
            .map(|link| link.user);
        match user {
            Some(id) => {
                laravel::container::resolve::<DemoUsers>()
                    .await?
                    .find(&id)
                    .await
            }
            None => Ok(None),
        }
    }

    async fn identities(&self, user: &User) -> laravel::Result<Vec<LinkedIdentity>> {
        Ok(self
            .links
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|link| link.user == user.id)
            .map(|link| LinkedIdentity {
                provider: link.provider.clone(),
                account: link.display.clone(),
                linked_at: Some("2026-12-12T08:00:00Z".to_owned()),
            })
            .collect())
    }

    async fn link(&self, user: &User, identity: &SocialIdentity) -> laravel::Result<LinkOutcome> {
        let mut links = self.links.write().unwrap_or_else(PoisonError::into_inner);
        if links
            .iter()
            .any(|link| link.provider == identity.provider && link.subject == identity.subject)
        {
            return Ok(LinkOutcome::Taken);
        }
        if links
            .iter()
            .any(|link| link.user == user.id && link.provider == identity.provider)
        {
            return Ok(LinkOutcome::AlreadyLinked);
        }
        links.push(Link {
            user: user.id,
            provider: identity.provider.clone(),
            subject: identity.subject.clone(),
            display: identity.display.clone(),
        });
        Ok(LinkOutcome::Linked)
    }

    async fn unlink(&self, user: &User, provider: &str) -> laravel::Result<UnlinkOutcome> {
        // Every demo user has a password, so a link is never the last way to sign in.
        let mut links = self.links.write().unwrap_or_else(PoisonError::into_inner);
        let before = links.len();
        links.retain(|link| !(link.user == user.id && link.provider == provider));
        Ok(if links.len() < before {
            UnlinkOutcome::Unlinked
        } else {
            UnlinkOutcome::NotLinked
        })
    }

    async fn unlink_all(&self, user: &User) -> laravel::Result<()> {
        self.links
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|link| link.user != user.id);
        Ok(())
    }

    async fn active(&self, user: &User) -> laravel::Result<bool> {
        Ok(!self
            .blocked
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&user.id))
    }

    async fn on_event(&self, user: Option<&User>, event: SocialEvent) -> laravel::Result<()> {
        self.events
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .push((user.map(|user| user.id), event));
        Ok(())
    }
}

/// The demo's flows.
pub fn flows() -> Social {
    SocialAuth::new(DemoSocial::default(), "/login", SETTINGS_PAGE, "/dashboard")
        .provider(SocialProviderConfig::google("/auth/google/redirect"))
        .provider(SocialProviderConfig::telegram("/auth/telegram/redirect"))
        .toast_key(crate::pages::TOAST)
}

async fn current() -> laravel::Result<laravel::container::Inject<Social>> {
    laravel::container::resolve::<Social>().await
}

async fn two_factor() -> laravel::Result<laravel::container::Inject<Flows>> {
    laravel::container::resolve::<Flows>().await
}

/// `GET /auth/{provider}/redirect`.
pub async fn start(
    Params(provider): Params<String>,
    auth: Auth<User>,
    request: Request,
) -> laravel::Result<Response> {
    current().await?.start(&request, &auth, &provider).await
}

/// `GET /auth/{provider}/callback`.
pub async fn callback(
    Params(provider): Params<String>,
    auth: Auth<User>,
    request: Request,
) -> laravel::Result<Response> {
    let flows = two_factor().await?;
    current()
        .await?
        .callback(&request, &auth, &flows, &provider)
        .await
}

/// `GET /profile/social`.
pub async fn show_settings(Authenticated(user): Authenticated<User>) -> laravel::Result<Response> {
    let flows = two_factor().await?;
    match current().await?.settings_form(&flows, &user).await? {
        Some(form) => Ok(render(Page::form(form)).into_response()),
        None => Err(xitekit_laravel_rust::not_found()),
    }
}

/// `POST /_xk/profile/social/{action}`.
pub async fn action(
    Params(action): Params<String>,
    auth: Auth<User>,
    mut request: Request,
) -> laravel::Result<Response> {
    let flows = two_factor().await?;
    current()
        .await?
        .action(&mut request, &auth, &flows, &action)
        .await
}

//! Two-factor authentication (D76) in the demo: an in-memory store and the routes' handlers.
//! Demo only: an application keeps the secret encrypted in its database, with one conditional
//! update for the accepted step and one conditional delete per recovery code.

use std::collections::HashMap;
use std::sync::{PoisonError, RwLock};

use laravel::auth::{Auth, UserProvider};
use laravel::http::{IntoResponse, Next, Response, middleware};
use laravel::prelude::*;
use xitekit_core::Page;
use xitekit_laravel_rust::render;
use xitekit_laravel_rust::two_factor::{
    DeviceTokenHash, Enrollment, NewEnrollment, RecoveryHash, TotpSecret, TwoFactor,
    TwoFactorEvent, TwoFactorStore,
};

use crate::users::{DemoUsers, User};

/// The challenge page.
pub const CHALLENGE_PAGE: &str = "/two-factor-challenge";
/// The settings page.
pub const SETTINGS_PAGE: &str = "/profile/two-factor";

/// The demo's flows.
pub type Flows = TwoFactor<User, DemoTwoFactor>;

#[derive(Default)]
pub(crate) struct Entry {
    /// The base32 secret, encrypted with the application key as a real store would keep it.
    secret: String,
    last_step: u64,
    codes: Vec<RecoveryHash>,
    devices: Vec<(DeviceTokenHash, i64)>,
}

/// In-memory two-factor storage and the demo's policy.
#[derive(Default)]
pub struct DemoTwoFactor {
    pub(crate) entries: RwLock<HashMap<i64, Entry>>,
    /// Users the policy requires to use two-factor.
    pub required: Vec<i64>,
    /// Users provisioned later with the policy flag (the spec's sign-in cases).
    pub(crate) also_required: RwLock<Vec<i64>>,
    /// Remember devices for this long, or not at all.
    pub remember_device: Option<std::time::Duration>,
    /// Events, for the tests.
    pub events: RwLock<Vec<(i64, TwoFactorEvent)>>,
}

impl DemoTwoFactor {
    fn read(&self) -> std::sync::RwLockReadGuard<'_, HashMap<i64, Entry>> {
        self.entries.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, HashMap<i64, Entry>> {
        self.entries.write().unwrap_or_else(PoisonError::into_inner)
    }
}

impl DemoTwoFactor {
    /// Require two-factor of `user` from now on.
    #[cfg(test)]
    pub fn require(&self, user: i64) {
        self.also_required
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .push(user);
    }
}

impl TwoFactorStore<User> for DemoTwoFactor {
    async fn user(&self, id: &i64) -> laravel::Result<Option<User>> {
        laravel::container::resolve::<DemoUsers>()
            .await?
            .find(id)
            .await
    }

    async fn enrollment(&self, user: &User) -> laravel::Result<Option<Enrollment>> {
        let Some((secret, left)) = self
            .read()
            .get(&user.id)
            .map(|entry| (entry.secret.clone(), entry.codes.len()))
        else {
            return Ok(None);
        };
        let secret = TotpSecret::from_base32(&laravel::crypt::decrypt_string(&secret)?)
            .ok_or_else(|| laravel::Error::msg("a stored two-factor secret is broken"))?;
        Ok(Some(Enrollment::new(
            secret,
            u8::try_from(left).unwrap_or(u8::MAX),
        )))
    }

    async fn enable(&self, user: &User, enrollment: NewEnrollment) -> laravel::Result<()> {
        let secret = laravel::crypt::encrypt_string(&enrollment.secret.to_base32())?;
        self.write().insert(
            user.id,
            Entry {
                secret,
                last_step: enrollment.accepted_step,
                codes: enrollment.recovery_codes,
                devices: Vec::new(),
            },
        );
        Ok(())
    }

    async fn disable(&self, user: &User) -> laravel::Result<()> {
        // Turning the second factor off ends every MCP token, as a password change does; the
        // tokens go first, so a failure leaves the second factor on.
        crate::mcp::revoke_all(user).await?;
        self.write().remove(&user.id);
        Ok(())
    }

    async fn accept_step(&self, user: &User, step: u64) -> laravel::Result<bool> {
        let mut entries = self.write();
        let Some(entry) = entries.get_mut(&user.id) else {
            return Ok(false);
        };
        if step <= entry.last_step {
            return Ok(false);
        }
        entry.last_step = step;
        Ok(true)
    }

    async fn consume_recovery_code(
        &self,
        user: &User,
        candidates: &[RecoveryHash],
    ) -> laravel::Result<bool> {
        let mut entries = self.write();
        let Some(entry) = entries.get_mut(&user.id) else {
            return Ok(false);
        };
        let before = entry.codes.len();
        entry.codes.retain(|hash| !candidates.contains(hash));
        Ok(entry.codes.len() < before)
    }

    async fn replace_recovery_codes(
        &self,
        user: &User,
        hashes: Vec<RecoveryHash>,
    ) -> laravel::Result<()> {
        if let Some(entry) = self.write().get_mut(&user.id) {
            entry.codes = hashes;
        }
        Ok(())
    }

    fn issuer(&self) -> String {
        "xitekit demo".to_owned()
    }

    fn account_name(&self, user: &User) -> String {
        user.email.clone()
    }

    async fn required(&self, user: &User) -> laravel::Result<bool> {
        Ok(self.required.contains(&user.id)
            || self
                .also_required
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .contains(&user.id))
    }

    fn remember_device_for(&self) -> Option<std::time::Duration> {
        self.remember_device
    }

    async fn remember_device(
        &self,
        user: &User,
        token: &DeviceTokenHash,
        expires_at: i64,
    ) -> laravel::Result<()> {
        if let Some(entry) = self.write().get_mut(&user.id) {
            entry.devices.push((token.clone(), expires_at));
        }
        Ok(())
    }

    async fn device_remembered(
        &self,
        user: &User,
        token: &DeviceTokenHash,
    ) -> laravel::Result<bool> {
        let now = laravel::now().timestamp().as_second();
        Ok(self.read().get(&user.id).is_some_and(|entry| {
            entry
                .devices
                .iter()
                .any(|(hash, expires)| hash == token && *expires > now)
        }))
    }

    async fn forget_devices(&self, user: &User) -> laravel::Result<()> {
        if let Some(entry) = self.write().get_mut(&user.id) {
            entry.devices.clear();
        }
        Ok(())
    }

    async fn on_event(&self, user: &User, event: TwoFactorEvent) -> laravel::Result<()> {
        self.events
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .push((user.id, event));
        Ok(())
    }
}

/// The demo's flows over `store`.
pub fn flows(store: DemoTwoFactor) -> Flows {
    TwoFactor::new(store, "/login", CHALLENGE_PAGE, SETTINGS_PAGE)
        .allow(["/logout", xitekit_core::auth::LOGOUT])
}

async fn current() -> laravel::Result<laravel::container::Inject<Flows>> {
    laravel::container::resolve::<Flows>().await
}

/// The guard on every web route (D76 items 2 and 7).
#[middleware]
pub async fn guard(auth: Auth<User>, request: Request, next: Next) -> laravel::Result<Response> {
    current().await?.guard(&auth, request, next).await
}

/// `GET /two-factor`: the challenge of this session, or back to the login page.
pub async fn show_challenge(request: Request) -> laravel::Result<Response> {
    Ok(match current().await?.challenge_page(&request).await? {
        #[cfg(test)]
        Ok(form)
            if crate::DemoOptions::current()
                .await?
                .challenge_title
                .is_some() =>
        {
            let title = crate::DemoOptions::current().await?.challenge_title;
            render(Page::form(form.title(title.unwrap_or_default()))).into_response()
        }
        #[cfg(test)]
        Ok(form)
            if crate::DemoOptions::current()
                .await?
                .challenge_description
                .is_some() =>
        {
            let description = crate::DemoOptions::current().await?.challenge_description;
            let head = xitekit_core::Head::new().description(description.unwrap_or_default());
            render(Page::form(form).head(head)).into_response()
        }
        Ok(form) => render(Page::form(form)).into_response(),
        Err(back) => back,
    })
}

/// `POST /_xk/auth/two-factor`.
pub async fn challenge(auth: Auth<User>, mut request: Request) -> laravel::Result<Response> {
    #[cfg(test)]
    if let Some(locked) = kept_failures::locked().await? {
        return Ok(locked);
    }
    let response = current().await?.challenge(&mut request, &auth).await?;
    #[cfg(test)]
    kept_failures::count(response.status()).await?;
    Ok(response)
}

/// `GET /profile/two-factor`.
pub async fn show_settings(Authenticated(user): Authenticated<User>) -> laravel::Result<Response> {
    let form = current().await?.settings_form(&user).await?;
    Ok(render(Page::form(form)).into_response())
}

/// `POST /_xk/profile/two-factor/{action}`.
pub async fn action(
    Params(action): Params<String>,
    auth: Auth<User>,
    mut request: Request,
) -> laravel::Result<Response> {
    #[cfg(test)]
    if action == "confirm"
        && let Some(locked) = kept_failures::locked().await?
    {
        return Ok(locked);
    }
    let response = current()
        .await?
        .action(&mut request, &auth, &action)
        .await?;
    #[cfg(test)]
    if action == "confirm" {
        kept_failures::count(response.status()).await?;
    }
    Ok(response)
}

/// The control of D191: a backend whose failure count a successful check never clears. It
/// counts every `422` of the challenge and of confirm (one actor per case run) and answers
/// `429` once the limit is reached, whatever succeeded in between.
#[cfg(test)]
mod kept_failures {
    use std::sync::atomic::{AtomicI64, Ordering};

    use laravel::http::{IntoResponse, Response, StatusCode};

    static FAILURES: AtomicI64 = AtomicI64::new(0);

    async fn on() -> laravel::Result<bool> {
        Ok(crate::DemoOptions::current()
            .await?
            .keeps_two_factor_failures)
    }

    pub async fn locked() -> laravel::Result<Option<Response>> {
        if !on().await? || FAILURES.load(Ordering::SeqCst) < 10 {
            return Ok(None);
        }
        let mut response = (
            StatusCode::TOO_MANY_REQUESTS,
            laravel::http::Json(serde_json::json!({"message": "Too Many Attempts."})),
        )
            .into_response();
        response.headers_mut().insert(
            "retry-after",
            laravel::http::HeaderValue::from_static("900"),
        );
        Ok(Some(response))
    }

    pub async fn count(status: StatusCode) -> laravel::Result<()> {
        if on().await? && status == StatusCode::UNPROCESSABLE_ENTITY {
            FAILURES.fetch_add(1, Ordering::SeqCst);
        }
        Ok(())
    }
}

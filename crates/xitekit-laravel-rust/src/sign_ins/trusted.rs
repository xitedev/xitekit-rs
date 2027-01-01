//! Browsers an actor confirmed with a mailed code (D256 items 2 and 6): their tokens, in the
//! store of the registry. A token says "no code here"; it signs nobody in.

use std::sync::Arc;
use std::time::Duration;

use laravel::auth::{Auth, Authenticatable};
use laravel::cookie::{Cookie, SameSite};
use laravel::http::{Request, Response};
use laravel::session::Session;
use laravel::time::ToSpan;
use serde::{Deserialize, Serialize};

use super::{DIGEST_KEY, SignIns, now, open, password_digest, remembered::ttl, seal};
use crate::two_factor::{constant_time_eq, keyed_hex, random_token};

/// The trusted record that the sign-in of this request used or made, until the registry knows
/// which item of the list it is.
const TRUSTED_KEY: &str = "_xk_browser.trusted";
/// More trusted browsers of one actor push out the oldest.
const MAX_TRUSTED: usize = 20;
/// The latest items of the list that were signed in from one trusted browser.
const MAX_ITEMS: usize = 10;
const TRIES: usize = 10;

/// A trusted browser in the store, encrypted there under the hash of its token.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Trusted {
    owner: String,
    password: String,
    since: i64,
    until: i64,
    /// Ids of the list (D254) that this browser signed in as: ending one ends the trust.
    items: Vec<String>,
}

impl<U: Authenticatable> SignIns<U> {
    /// The actor of `user` in this registry, for a key of theirs elsewhere.
    pub(crate) fn owner_key(&self, user: &U) -> laravel::Result<String> {
        self.owner_of(&serde_json::to_value(user.auth_id())?)
    }

    /// The records lie beside the remembered browsers, under an owner of their own.
    fn trusting(owner: &str) -> String {
        keyed_hex(DIGEST_KEY, &[b"trusted-owner", owner.as_bytes()])
    }

    /// One cookie per actor, so that two people who share a browser do not ask each other for
    /// codes. The name says nothing about the actor to somebody without the store.
    fn trusted_cookie(owner: &str) -> laravel::Result<String> {
        let key = crate::two_factor::app_key()?;
        let name = keyed_hex(&key, &[b"xitekit.trusted-cookie", owner.as_bytes()]);
        Ok(format!("__Host-xk_trusted_{}", &name[..16]))
    }

    async fn trusted(&self, owner: &str, name: &str) -> laravel::Result<Option<(String, Trusted)>> {
        let Some(sealed) = self.0.store.browser(name).await? else {
            return Ok(None);
        };
        Ok(open::<Trusted>(&sealed)
            .filter(|trusted| constant_time_eq(trusted.owner.as_bytes(), owner.as_bytes()))
            .map(|trusted| (sealed, trusted)))
    }

    /// Whether `user` confirmed the browser of `request` before: a trusted browser, or a
    /// remembered one (D255). Ask only after the first factor was right.
    pub(crate) async fn knows(&self, request: &Request, user: &U) -> laravel::Result<bool> {
        Ok(self.presents_trust(request, user).await?
            || self
                .knows_remembered(request, user, &self.owner_key(user)?)
                .await?)
    }

    /// Whether the browser of `request` shows a live token of `user`. The sign-in that follows is
    /// then one of that browser's in the list, so ending it ends the trust.
    pub(crate) async fn presents_trust(
        &self,
        request: &Request,
        user: &U,
    ) -> laravel::Result<bool> {
        let owner = self.owner_key(user)?;
        let Some(token) = request.cookie(&Self::trusted_cookie(&owner)?) else {
            return Ok(false);
        };
        let name = token_name(&token);
        let Some((_, trusted)) = self.trusted(&owner, &name).await? else {
            return Ok(false);
        };
        let live = trusted.until > now() && trusted.password == password_digest(user)?;
        if live {
            request.session()?.put(TRUSTED_KEY, &name);
        }
        Ok(live)
    }

    /// `response` without the token that this request showed and that is not good any more.
    pub(crate) fn drop_stale_trust(
        &self,
        request: &Request,
        user: &U,
        response: Response,
    ) -> laravel::Result<Response> {
        let name = Self::trusted_cookie(&self.owner_key(user)?)?;
        Ok(if request.cookie(&name).is_some() {
            response.with_cookie(
                Cookie::new(name, "")
                    .max_age(0.seconds())
                    .path("/")
                    .secure(true)
                    .http_only(true)
                    .same_site(SameSite::Lax),
            )
        } else {
            response
        })
    }

    /// Whether `other` is this registry.
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Trust the browser of this request for `lifetime`.
    pub(crate) async fn trust(
        &self,
        request: &Request,
        user: &U,
        lifetime: Duration,
        response: Response,
    ) -> laravel::Result<Response> {
        let owner = self.owner_key(user)?;
        let trusting = Self::trusting(&owner);
        let mut known = Vec::new();
        for name in self.0.store.browsers(&trusting).await? {
            let since = self
                .trusted(&owner, &name)
                .await?
                .map_or(0, |(_, t)| t.since);
            known.push((since, name));
        }
        known.sort();
        let over = (known.len() + 1).saturating_sub(MAX_TRUSTED);
        for (_, name) in known.into_iter().take(over) {
            self.0.store.remove_browser(&trusting, &name).await?;
        }
        let token = random_token()?;
        let name = token_name(&token);
        let seconds = i64::try_from(lifetime.as_secs()).unwrap_or(0);
        let trusted = Trusted {
            owner: owner.clone(),
            password: password_digest(user)?,
            since: now(),
            until: now().saturating_add(seconds),
            items: Vec::new(),
        };
        self.0
            .store
            .create_browser(&trusting, &name, seal(&trusted)?, lifetime)
            .await?;
        request.session()?.put(TRUSTED_KEY, &name);
        Ok(response.with_cookie(
            Cookie::new(Self::trusted_cookie(&owner)?, token)
                .max_age(seconds.seconds())
                .path("/")
                .secure(true)
                .http_only(true)
                .same_site(SameSite::Lax),
        ))
    }

    /// The sign-in that this request completed is under `handle`: ending its item of the list ends
    /// the trust.
    pub(super) async fn link_trusted(
        &self,
        session: &Session,
        owner: &str,
        handle: &str,
    ) -> laravel::Result<()> {
        let Some(name) = session.pull::<String>(TRUSTED_KEY) else {
            return Ok(());
        };
        let Some(item) = self.entry(handle).await?.map(|entry| entry.id) else {
            // Ended meanwhile, and the trust with it.
            return self
                .0
                .store
                .remove_browser(&Self::trusting(owner), &name)
                .await;
        };
        for _ in 0..TRIES {
            let Some((sealed, mut trusted)) = self.trusted(owner, &name).await? else {
                return Ok(());
            };
            trusted.items.retain(|known| *known != item);
            trusted.items.push(item.clone());
            let over = trusted.items.len().saturating_sub(MAX_ITEMS);
            trusted.items.drain(..over);
            let ttl = ttl(trusted.until, now());
            if self
                .0
                .store
                .swap_browser(&name, &sealed, seal(&trusted)?, ttl)
                .await?
            {
                return Ok(());
            }
        }
        // Not in the list means that `end` could not end it: no trust then.
        self.0
            .store
            .remove_browser(&Self::trusting(owner), &name)
            .await
    }

    /// Forget the trusted browser that signed in as `item`.
    pub(super) async fn forget_trusted_item(&self, owner: &str, item: &str) -> laravel::Result<()> {
        self.forget_trusted_where(owner, |items| items.iter().any(|known| known == item))
            .await
    }

    /// Forget the trusted browsers of `owner` but the one that signed in as `keep`.
    pub(super) async fn forget_trusted(
        &self,
        owner: &str,
        keep: Option<&str>,
    ) -> laravel::Result<()> {
        self.forget_trusted_where(owner, |items| {
            !keep.is_some_and(|keep| items.iter().any(|known| known == keep))
        })
        .await
    }

    /// For an actor whose two-factor is on: what a mailed code earned is over (D256 item 6).
    pub(crate) async fn forget_mailed_trust(&self, user: &U) -> laravel::Result<()> {
        let owner = self.owner_key(user)?;
        self.forget_trusted(&owner, None).await
    }

    async fn forget_trusted_where(
        &self,
        owner: &str,
        over: impl Fn(&[String]) -> bool + Send,
    ) -> laravel::Result<()> {
        let trusting = Self::trusting(owner);
        for name in self.0.store.browsers(&trusting).await? {
            let items = self
                .trusted(owner, &name)
                .await?
                .map_or_else(Vec::new, |(_, trusted)| trusted.items);
            if over(&items) {
                self.0.store.remove_browser(&trusting, &name).await?;
            }
        }
        Ok(())
    }

    /// Sign `user` in as the last step of a flow without [`TwoFactor`](crate::two_factor::TwoFactor),
    /// with the tick of the form.
    pub(crate) async fn log_in(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
        remember: bool,
    ) -> laravel::Result<()> {
        if self.remembers() {
            auth.login(user).await?;
            self.remember(request, remember)
        } else {
            auth.login(user).remember(remember).await
        }
    }
}

/// The name of a token in the store: a hash, so the store opens no browser.
fn token_name(token: &str) -> String {
    keyed_hex(DIGEST_KEY, &[b"trusted-token", token.as_bytes()])
}

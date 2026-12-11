//! In-memory users for the demo. Synthetic credentials, demo only: never use this provider in
//! an application.

use std::sync::RwLock;

use laravel::auth::{Authenticatable, UserProvider};
use laravel::hash::{self, PasswordHash};
use tokio::sync::OnceCell;
use xitekit_core::{Permissions, SharedUser};

/// Password of both demo users.
pub const DEMO_PASSWORD: &str = "password";

/// A demo user with permission codes, checked by the policies and by xitekit gating.
#[derive(Clone)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub email: String,
    /// The account's number in E.164 (D109), if it has one.
    pub phone: Option<String>,
    pub permissions: Vec<String>,
    pub password: PasswordHash,
    /// The "remember me" token, kept in memory by [`DemoUsers`].
    pub remember_token: Option<String>,
}

impl Authenticatable for User {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        self.id
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        Some(&self.password)
    }

    fn remember_token(&self) -> Option<&str> {
        self.remember_token.as_deref()
    }
}

impl Permissions for User {
    fn allows(&self, permission: &str) -> bool {
        self.permissions.iter().any(|held| held == permission)
    }
}

impl User {
    pub fn shared(&self) -> SharedUser {
        SharedUser::new(self.id, self.name.clone()).email(self.email.clone())
    }
}

struct Record {
    id: i64,
    name: &'static str,
    email: &'static str,
    phone: &'static str,
    permissions: &'static [&'static str],
}

const RECORDS: &[Record] = &[
    Record {
        id: 1,
        name: "Demo Admin",
        email: "admin@example.test",
        phone: "+380501110001",
        permissions: &["admin.items.manage"],
    },
    Record {
        id: 2,
        name: "Demo Viewer",
        email: "viewer@example.test",
        phone: "+380501110002",
        permissions: &[],
    },
];

/// The most pending sign-ups kept at once.
const MAX_PENDING: usize = 1_000;

/// The user provider for the session guard: two fixed users, password hashes and remember
/// tokens in memory (lost on restart, which also logs every remembered browser out).
#[derive(Default)]
pub struct DemoUsers {
    initial: OnceCell<PasswordHash>,
    changed: RwLock<Vec<(i64, PasswordHash)>>,
    remember_tokens: RwLock<Vec<(i64, String)>>,
    /// Users the spec's sign-in cases provision (D91), with their password hash.
    provisioned: RwLock<Vec<(User, PasswordHash)>>,
    /// Password reset tokens (hashed) of provisioned users, with their expiry (Unix seconds).
    reset_tokens: RwLock<Vec<(i64, PasswordHash, i64)>>,
    /// Pending sign-ups (D107): no password until the link page sets one (D158).
    pending: RwLock<Vec<Pending>>,
    /// Numbers changed since start (D109): user id and number.
    phones: RwLock<Vec<(i64, String)>>,
    /// The next id of an account a phone sign-up creates.
    next_id: std::sync::atomic::AtomicI64,
    /// Held while a number is taken (sign-up, change), so two requests never both get one.
    phone_lock: tokio::sync::Mutex<()>,
}

/// A pending sign-up (D107, D158): the latest name and the hash of the one live link token,
/// issued at `issued` (Unix seconds).
struct Pending {
    email: String,
    name: String,
    token: PasswordHash,
    issued: i64,
}

/// How long a reset link lives (D158 leaves it to the application).
pub const RESET_LINK_SECONDS: i64 = 60 * 60;

/// Ids of accounts that phone and email sign-ups create start here.
const FIRST_PHONE_ID: i64 = 10_000;
/// The most accounts phone sign-ups create in the demo.
const MAX_PHONE_ACCOUNTS: i64 = 1_000;

impl DemoUsers {
    /// Add a user with `password` and an optional reset token (D91 case actors).
    #[cfg(test)]
    pub async fn provision(
        &self,
        id: i64,
        name: &str,
        email: &str,
        phone: Option<&str>,
        password: &str,
        reset_token: Option<&str>,
    ) -> laravel::Result<()> {
        assert!(
            RECORDS.iter().all(|record| record.id != id),
            "a provisioned user would be shadowed by demo user {id}"
        );
        let hash = hash::make(password).await?;
        let token = match reset_token {
            Some(token) => Some(hash::make(token).await?),
            None => None,
        };
        let user = User {
            id,
            name: name.to_owned(),
            email: email.to_owned(),
            phone: phone.map(str::to_owned),
            permissions: Vec::new(),
            password: hash.clone(),
            remember_token: None,
        };
        let mut provisioned = self
            .provisioned
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        provisioned.retain(|(user, _)| user.id != id);
        provisioned.push((user, hash));
        if let Some(token) = token {
            let mut tokens = self
                .reset_tokens
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            tokens.retain(|(user, ..)| *user != id);
            // A case actor's token lives as long as the case (D91).
            tokens.push((id, token, i64::MAX));
        }
        Ok(())
    }

    /// The user `token` resets the password of, for `email`, before its expiry; the token is
    /// spent, once even under concurrent requests. A miss costs one hash check as well.
    pub async fn take_reset_token(
        &self,
        email: &str,
        token: &str,
    ) -> laravel::Result<Option<User>> {
        let Some(user) = self.find_for_login(email).await? else {
            let _ = hash::check(token, self.dummy_hash().await?).await;
            return Ok(None);
        };
        let now = laravel::now().timestamp().as_second();
        let stored = self
            .reset_tokens
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .find(|(id, _, expires)| *id == user.id && now < *expires)
            .map(|(_, hash, _)| hash.clone());
        let Some(stored) = stored else {
            let _ = hash::check(token, self.dummy_hash().await?).await;
            return Ok(None);
        };
        if !hash::check(token, &stored).await {
            return Ok(None);
        }
        let mut tokens = self
            .reset_tokens
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = tokens.len();
        tokens.retain(|(id, hash, _)| !(*id == user.id && hash == &stored));
        Ok((tokens.len() < before).then_some(user))
    }

    /// A new reset token of `user`, replacing the one it had; the mail carries it (D158).
    pub async fn issue_reset_token(&self, user: &User) -> laravel::Result<String> {
        let token = laravel::str::random(40);
        let hash = hash::make(&token).await?;
        let expires = laravel::now().timestamp().as_second() + RESET_LINK_SECONDS;
        let mut tokens = self
            .reset_tokens
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        tokens.retain(|(id, ..)| *id != user.id);
        tokens.push((user.id, hash, expires));
        Ok(token)
    }

    /// A sign-up (D107): an email that has an account changes nothing (its owner would get a
    /// notice); a new one becomes, or replaces, a pending sign-up that cannot sign in. The
    /// token of its link, for a new email: a later sign-up of the same email replaces it, so
    /// only the latest link works (D158).
    pub async fn sign_up(&self, name: &str, email: &str) -> laravel::Result<Option<String>> {
        self.sign_up_keeping(name, email, false).await
    }

    /// A sign-up that leaves the earlier links of `email` working (a control, D158).
    #[cfg(test)]
    pub async fn sign_up_keeping_older(
        &self,
        name: &str,
        email: &str,
    ) -> laravel::Result<Option<String>> {
        self.sign_up_keeping(name, email, true).await
    }

    async fn sign_up_keeping(
        &self,
        name: &str,
        email: &str,
        keep_older: bool,
    ) -> laravel::Result<Option<String>> {
        // A fixed demo user's first lookup hashes the demo password once per process; the
        // timing of sign-ups stays review-only (D107).
        if self.find_for_login(email).await?.is_some() {
            return Ok(None);
        }
        let token = laravel::str::random(40);
        let hash = hash::make(&token).await?;
        let mut pending = self
            .pending
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !keep_older {
            pending.retain(|pending| !pending.email.eq_ignore_ascii_case(email));
        }
        // Bounded: the oldest pending sign-up goes first (its link would have expired).
        if pending.len() >= MAX_PENDING {
            pending.remove(0);
        }
        pending.push(Pending {
            email: email.to_owned(),
            name: name.to_owned(),
            token: hash,
            issued: laravel::now().timestamp().as_second(),
        });
        Ok(Some(token))
    }

    /// Whether `email` has a pending sign-up and no account (a control mails it, D158).
    #[cfg(test)]
    pub fn is_pending(&self, email: &str) -> bool {
        self.pending
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .any(|pending| pending.email.eq_ignore_ascii_case(email))
    }

    /// Finish the pending sign-up of `email` with the token of its latest link, issued less
    /// than `lifetime` seconds ago (D158): the account gets `password` and the latest name, and
    /// the link is spent. `None` for any other token, email or a link past its lifetime, which
    /// changes nothing. A miss costs one hash check as well (one live link per email: keeping
    /// several would make a pending email slower to refuse, a timing tell, D187).
    pub async fn finish_sign_up(
        &self,
        email: &str,
        token: &str,
        password: &str,
        lifetime: i64,
    ) -> laravel::Result<Option<User>> {
        let now = laravel::now().timestamp().as_second();
        let live: Vec<PasswordHash> = self
            .pending
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|pending| {
                pending.email.eq_ignore_ascii_case(email)
                    && now < pending.issued.saturating_add(lifetime)
            })
            .map(|pending| pending.token.clone())
            .collect();
        if live.is_empty() {
            let _ = hash::check(token, self.dummy_hash().await?).await;
            return Ok(None);
        }
        let mut matched = None;
        for stored in live {
            if hash::check(token, &stored).await {
                matched = Some(stored);
                break;
            }
        }
        let Some(stored) = matched else {
            return Ok(None);
        };
        let hash = hash::make(password).await?;
        let _taking = self.phone_lock.lock().await;
        // Full: the link stays, as it would once accounts can be added again.
        if self.next_id.load(std::sync::atomic::Ordering::Relaxed) >= MAX_PHONE_ACCOUNTS {
            return Ok(None);
        }
        let finished = {
            let mut pending = self
                .pending
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // Spent once, even under concurrent requests.
            let Some(index) = pending.iter().position(|pending| pending.token == stored) else {
                return Ok(None);
            };
            pending.remove(index)
        };
        if self.find_for_login(&finished.email).await?.is_some() {
            return Ok(None);
        }
        let id = FIRST_PHONE_ID
            + self
                .next_id
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let user = User {
            id,
            name: finished.name,
            email: finished.email,
            phone: None,
            permissions: Vec::new(),
            password: hash.clone(),
            remember_token: None,
        };
        self.provisioned
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((user.clone(), hash));
        Ok(Some(user))
    }

    /// The pending sign-ups, email and name.
    #[cfg(test)]
    pub fn pending(&self) -> Vec<(String, String)> {
        self.pending
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .map(|pending| (pending.email.clone(), pending.name.clone()))
            .collect()
    }

    /// The users the spec's sign-in cases provisioned, as they stand now.
    #[cfg(test)]
    pub fn provisioned_users(&self) -> Vec<User> {
        let ids: Vec<i64> = self
            .provisioned
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .map(|(user, _)| user.id)
            .collect();
        ids.into_iter()
            .filter_map(|id| self.provisioned(|user| user.id == id))
            .collect()
    }

    async fn dummy_hash(&self) -> laravel::Result<&PasswordHash> {
        self.initial
            .get_or_try_init(|| hash::make(DEMO_PASSWORD))
            .await
    }

    fn provisioned(&self, matches: impl Fn(&User) -> bool) -> Option<User> {
        let provisioned = self
            .provisioned
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (user, initial) = provisioned.iter().find(|(user, _)| matches(user))?;
        let mut user = user.clone();
        if let Some(phone) = self.changed_phone(user.id) {
            user.phone = Some(phone);
        }
        user.password = self
            .changed_password(user.id)
            .unwrap_or_else(|| initial.clone());
        user.remember_token = self.remember_token(user.id);
        Some(user)
    }

    fn changed_phone(&self, id: i64) -> Option<String> {
        self.phones
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .find(|(user, _)| *user == id)
            .map(|(_, phone)| phone.clone())
    }

    /// The account with `phone` (E.164), demo and provisioned users alike.
    pub async fn find_by_phone(&self, phone: &str) -> laravel::Result<Option<User>> {
        for record in RECORDS {
            let user = self.user(record).await?;
            if user.phone.as_deref() == Some(phone) {
                return Ok(Some(user));
            }
        }
        Ok(self.provisioned(|user| {
            self.changed_phone(user.id)
                .or_else(|| user.phone.clone())
                .as_deref()
                == Some(phone)
        }))
    }

    /// Create the account of a phone sign-up, unless `phone` is taken meanwhile (D109). Bounded:
    /// the demo keeps at most [`MAX_PHONE_ACCOUNTS`] accounts from sign-ups.
    pub async fn create_phone_user(
        &self,
        phone: &str,
        name: &str,
        password: &str,
    ) -> laravel::Result<Option<User>> {
        let hash = hash::make(password).await?;
        let _taking = self.phone_lock.lock().await;
        let taken = self.find_by_phone(phone).await?.is_some();
        let mut provisioned = self
            .provisioned
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let offset = self.next_id.load(std::sync::atomic::Ordering::Relaxed);
        if taken || offset >= MAX_PHONE_ACCOUNTS {
            return Ok(None);
        }
        let id = FIRST_PHONE_ID
            + self
                .next_id
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let user = User {
            id,
            name: name.to_owned(),
            email: format!("phone-{id}@example.test"),
            phone: Some(phone.to_owned()),
            permissions: Vec::new(),
            password: hash.clone(),
            remember_token: None,
        };
        provisioned.push((user.clone(), hash));
        Ok(Some(user))
    }

    /// Give `user` the number `phone`, unless another account has it.
    pub async fn change_phone(&self, user: &User, phone: &str) -> laravel::Result<bool> {
        let _taking = self.phone_lock.lock().await;
        if self
            .find_by_phone(phone)
            .await?
            .is_some_and(|other| other.id != user.id)
        {
            return Ok(false);
        }
        let mut phones = self
            .phones
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        phones.retain(|(id, _)| *id != user.id);
        phones.push((user.id, phone.to_owned()));
        Ok(true)
    }

    /// The account with `phone` when `password` is its password; a miss costs one hash check
    /// as well, so a known and an unknown number take comparable time.
    pub async fn check_by_phone(
        &self,
        phone: &str,
        password: &str,
    ) -> laravel::Result<Option<User>> {
        match self.find_by_phone(phone).await? {
            Some(user) if hash::check(password, &user.password).await => Ok(Some(user)),
            Some(_) => Ok(None),
            None => {
                let _ = hash::check(password, self.dummy_hash().await?).await;
                Ok(None)
            }
        }
    }

    fn changed_password(&self, id: i64) -> Option<PasswordHash> {
        self.changed
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .find(|(user, _)| *user == id)
            .map(|(_, hash)| hash.clone())
    }

    fn remember_token(&self, id: i64) -> Option<String> {
        self.remember_tokens
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .find(|(user, _)| *user == id)
            .map(|(_, token)| token.clone())
    }

    async fn user(&self, record: &Record) -> laravel::Result<User> {
        let changed = self
            .changed
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .find(|(id, _)| *id == record.id)
            .map(|(_, hash)| hash.clone());
        let password = match changed {
            Some(hash) => hash,
            None => self
                .initial
                .get_or_try_init(|| hash::make(DEMO_PASSWORD))
                .await?
                .clone(),
        };
        let remember_token = self
            .remember_tokens
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .find(|(id, _)| *id == record.id)
            .map(|(_, token)| token.clone());
        Ok(User {
            remember_token,
            phone: Some(
                self.changed_phone(record.id)
                    .unwrap_or_else(|| record.phone.to_owned()),
            ),
            id: record.id,
            name: record.name.to_owned(),
            email: record.email.to_owned(),
            permissions: record.permissions.iter().map(|p| (*p).to_owned()).collect(),
            password,
        })
    }
}

impl UserProvider for DemoUsers {
    type User = User;

    async fn find(&self, id: &i64) -> laravel::Result<Option<User>> {
        match RECORDS.iter().find(|record| record.id == *id) {
            Some(record) => Ok(Some(self.user(record).await?)),
            None => Ok(self.provisioned(|user| user.id == *id)),
        }
    }

    async fn find_for_login(&self, login: &str) -> laravel::Result<Option<User>> {
        match RECORDS
            .iter()
            .find(|record| record.email.eq_ignore_ascii_case(login))
        {
            Some(record) => Ok(Some(self.user(record).await?)),
            None => Ok(self.provisioned(|user| user.email.eq_ignore_ascii_case(login))),
        }
    }

    async fn update_password(&self, user: &User, password: &PasswordHash) -> laravel::Result<()> {
        let mut changed = self
            .changed
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        changed.retain(|(id, _)| *id != user.id);
        changed.push((user.id, password.clone()));
        Ok(())
    }

    async fn update_remember_token(&self, user: &User, token: &str) -> laravel::Result<()> {
        let mut tokens = self
            .remember_tokens
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        tokens.retain(|(id, _)| *id != user.id);
        tokens.push((user.id, token.to_owned()));
        Ok(())
    }
}

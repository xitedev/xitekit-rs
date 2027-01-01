//! The application of the sign-in registry's tests: four synthetic users, a store that can
//! fail, and browsers with a cookie jar.
#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use laravel::Application;
use laravel::auth::{Auth, Authenticatable, UserProvider};
use laravel::container::Inject;
use laravel::hash::{Password, PasswordHash};
use laravel::http::{IntoResponse, Json, Next, Request, Response};
use laravel::inertia::{self, Props, RootPage};
use laravel::routing::{Params, Router};
use laravel::testing::{MakesHttpRequests, TestRequest, TestResponse};
use laravel::view::Html;
use serde_json::{Value, json};
use tokio::sync::{Barrier, Notify};
use xitekit_core::SharedProps;
use xitekit_laravel_rust::IdleTimeout;
use xitekit_laravel_rust::confirm;
use xitekit_laravel_rust::new_browser::{
    BrowserCode, NewBrowser, NewBrowserAccounts, NewBrowserEvent,
};
use xitekit_laravel_rust::sign_ins::{
    MemorySignIns, RememberMe, Remembered, SignInStore, SignIns, StoreFuture,
};
use xitekit_laravel_rust::two_factor::{
    DeviceTokenHash, Enrollment, NewEnrollment, RecoveryHash, Totp, TotpSecret, TwoFactor,
    TwoFactorStore,
};

pub const RIGHT: &str = "right-password";
pub const NEW: &str = "another-password";
pub const CHROME: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";
pub const FIREFOX: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0";
const SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
const OTHER_SECRET: &str = "MFRGGZDFMZTWQ2LKMFRGGZDFMZTWQ2LK";

pub fn minutes(minutes: u64) -> Duration {
    Duration::from_secs(minutes * 60)
}

#[derive(Clone)]
pub struct User {
    pub id: i64,
    hash: Option<PasswordHash>,
    token: Option<String>,
}

impl Authenticatable for User {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        self.id
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        self.hash.as_ref()
    }

    fn remember_token(&self) -> Option<&str> {
        self.token.as_deref()
    }
}

/// Everything behind the application, shared by every application of one test.
#[derive(Default)]
pub struct World {
    users: Mutex<BTreeMap<i64, User>>,
    /// The registry's middleware is off: an older version of the application.
    off: AtomicBool,
    /// Without `two_factor::guard`, as an application without these flows.
    unguarded: AtomicBool,
    /// Browsers are remembered (D255), for how many days.
    remembering: AtomicUsize,
    /// The idle end forgets a remembered browser.
    idle_forgets: AtomicBool,
    blocked: AtomicBool,
    /// Another kind of account than `user`.
    other_kind: AtomicBool,
    /// User 1 and 3 have another second factor than before.
    factor: Mutex<Option<bool>>,
    /// The second factor was set up again, with another secret.
    other_secret: AtomicBool,
    reused: AtomicUsize,
    /// The wait of the next return, between the new secret and the sign-in.
    pausing: AtomicBool,
    generations: Mutex<HashMap<i64, String>>,
    devices: Mutex<Vec<(i64, String)>>,
    handled: AtomicUsize,
    ended: Mutex<Vec<(i64, bool, usize)>>,
    pub started: Notify,
    pub release: Notify,
    memory: MemorySignIns,
    failing: Mutex<String>,
    writes: AtomicUsize,
    written: Mutex<HashMap<String, String>>,
    instead: Mutex<HashMap<String, String>>,
    meeting: Mutex<Option<(Arc<Barrier>, usize)>>,
    no_idle: AtomicBool,
    /// The step of D256 is on.
    asks: AtomicBool,
    pub refuses: AtomicBool,
    pub unverified: AtomicBool,
    pub mail_fails: AtomicBool,
    mails: Mutex<Vec<Mail>>,
    told: Mutex<Vec<NewBrowserEvent>>,
}

/// A mail with the code of a new browser.
#[derive(Clone)]
pub struct Mail {
    pub to: String,
    pub code: String,
    pub browser: Option<String>,
}

impl World {
    pub fn registry(&self, on: bool) {
        self.off.store(!on, Ordering::SeqCst);
    }

    pub fn guard(&self, on: bool) {
        self.unguarded.store(!on, Ordering::SeqCst);
    }

    /// How often a handler ran.
    pub fn handled(&self) -> usize {
        self.handled.load(Ordering::SeqCst)
    }

    /// The `on_ended` calls so far: user, everywhere else, how many.
    pub fn ended(&self) -> Vec<(i64, bool, usize)> {
        self.ended.lock().unwrap().clone()
    }

    /// The store's operation `op` fails from now on; `""` for none.
    pub fn fail(&self, op: &str) {
        op.clone_into(&mut self.failing.lock().unwrap());
    }

    pub fn without_an_idle_window(&self) {
        self.no_idle.store(true, Ordering::SeqCst);
    }

    pub fn idle_forgets(&self, on: bool) {
        self.idle_forgets.store(on, Ordering::SeqCst);
    }

    /// The mails so far.
    pub fn mails(&self) -> Vec<Mail> {
        self.mails.lock().unwrap().clone()
    }

    /// What the step of a new browser told so far.
    pub fn told(&self) -> Vec<NewBrowserEvent> {
        self.told.lock().unwrap().clone()
    }

    /// Another kind of account, whose ids are the same.
    pub fn another_kind(&self) {
        self.other_kind.store(true, Ordering::SeqCst);
    }

    /// User 1 is blocked.
    pub fn block(&self) {
        self.blocked.store(true, Ordering::SeqCst);
    }

    /// From now on every user has a second factor, or none has.
    pub fn second_factor(&self, on: bool) {
        *self.factor.lock().unwrap() = Some(on);
    }

    /// Everybody's second factor was reset and set up again.
    pub fn reset_the_factor(&self) {
        self.other_secret.store(true, Ordering::SeqCst);
    }

    /// The record of the browser in the store, as it lies there.
    pub fn record(&self, name: &str) -> String {
        self.written.lock().unwrap()[name].clone()
    }

    /// How often the reuse of a secret was told.
    pub fn reused(&self) -> usize {
        self.reused.load(Ordering::SeqCst)
    }

    /// The next return waits for `release` after it replaced the secret; `started` tells.
    pub fn pause_the_return(&self) {
        self.pausing.store(true, Ordering::SeqCst);
    }

    pub fn writes(&self) -> usize {
        self.writes.load(Ordering::SeqCst)
    }

    /// The next `n` requests that create or end an entry wait for each other there.
    pub fn meet_in_the_store(&self, n: usize) {
        *self.meeting.lock().unwrap() = Some((Arc::new(Barrier::new(n)), n));
    }

    /// Every entry is found under another handle.
    pub fn swap_entries(&self) {
        let written = self.written.lock().unwrap();
        let handles: Vec<_> = written.keys().collect();
        for (i, handle) in handles.iter().enumerate() {
            let other = handles[(i + 1) % handles.len()];
            self.instead
                .lock()
                .unwrap()
                .insert((*handle).clone(), written[other].clone());
        }
    }

    pub fn spoil_entries(&self) {
        for handle in self.written.lock().unwrap().keys() {
            self.instead
                .lock()
                .unwrap()
                .insert(handle.clone(), "not an entry".to_owned());
        }
    }

    /// Everything the store was given to keep.
    pub fn dump(&self) -> String {
        format!("{:?}", self.written.lock().unwrap())
    }

    fn check(&self, op: &str) -> laravel::Result<()> {
        let mut failing = self.failing.lock().unwrap();
        if let Some(next) = failing.strip_prefix("second ").filter(|next| *next == op) {
            *failing = next.to_owned();
            return Ok(());
        }
        if *failing == op {
            return Err(laravel::Error::msg(format!("the store fails at {op}")));
        }
        Ok(())
    }

    async fn meet(&self) {
        let barrier = {
            let mut meeting = self.meeting.lock().unwrap();
            match meeting.take() {
                Some((barrier, left)) => {
                    if left > 1 {
                        *meeting = Some((Arc::clone(&barrier), left - 1));
                    }
                    Some(barrier)
                }
                None => None,
            }
        };
        if let Some(barrier) = barrier {
            barrier.wait().await;
        }
    }

    fn note(&self, handle: &str, entry: &str) {
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.written
            .lock()
            .unwrap()
            .insert(handle.to_owned(), entry.to_owned());
    }
}

/// The memory store with the test's faults.
pub struct TestStore(pub Arc<World>);

impl SignInStore for TestStore {
    fn entry<'a>(&'a self, handle: &'a str) -> StoreFuture<'a, Option<String>> {
        Box::pin(async move {
            self.0.check("entry")?;
            if let Some(entry) = self.0.instead.lock().unwrap().get(handle).cloned() {
                return Ok(Some(entry));
            }
            self.0.memory.entry(handle).await
        })
    }

    fn create<'a>(
        &'a self,
        owner: &'a str,
        handle: &'a str,
        entry: String,
        ttl: Duration,
    ) -> StoreFuture<'a, bool> {
        Box::pin(async move {
            self.0.check("create")?;
            self.0.meet().await;
            self.0.note(handle, &entry);
            self.0.memory.create(owner, handle, entry, ttl).await
        })
    }

    fn update<'a>(
        &'a self,
        owner: &'a str,
        handle: &'a str,
        entry: String,
        ttl: Duration,
    ) -> StoreFuture<'a, bool> {
        Box::pin(async move {
            self.0.check("update")?;
            self.0.note(handle, &entry);
            self.0.memory.update(owner, handle, entry, ttl).await
        })
    }

    fn remove<'a>(&'a self, owner: &'a str, handle: &'a str) -> StoreFuture<'a, ()> {
        self.0.memory.remove(owner, handle)
    }

    fn handles<'a>(&'a self, owner: &'a str) -> StoreFuture<'a, Vec<String>> {
        self.0.memory.handles(owner)
    }

    fn close<'a>(&'a self, handle: &'a str, ttl: Duration) -> StoreFuture<'a, ()> {
        Box::pin(async move {
            self.0.meet().await;
            self.0.memory.close(handle, ttl).await
        })
    }

    fn closed<'a>(&'a self, handle: &'a str) -> StoreFuture<'a, bool> {
        self.0.memory.closed(handle)
    }

    fn close_unlisted<'a>(&'a self, owner: &'a str, ttl: Duration) -> StoreFuture<'a, ()> {
        self.0.memory.close_unlisted(owner, ttl)
    }

    fn unlisted_closed<'a>(&'a self, owner: &'a str) -> StoreFuture<'a, bool> {
        self.0.memory.unlisted_closed(owner)
    }

    fn browser<'a>(&'a self, name: &'a str) -> StoreFuture<'a, Option<String>> {
        Box::pin(async move {
            self.0.check("browser")?;
            self.0.memory.browser(name).await
        })
    }

    fn create_browser<'a>(
        &'a self,
        owner: &'a str,
        name: &'a str,
        browser: String,
        ttl: Duration,
    ) -> StoreFuture<'a, ()> {
        self.0.note(name, &browser);
        self.0.memory.create_browser(owner, name, browser, ttl)
    }

    fn swap_browser<'a>(
        &'a self,
        name: &'a str,
        old: &'a str,
        browser: String,
        ttl: Duration,
    ) -> StoreFuture<'a, bool> {
        Box::pin(async move {
            self.0.check("swap")?;
            self.0.meet().await;
            self.0.note(name, &browser);
            let swapped = self.0.memory.swap_browser(name, old, browser, ttl).await;
            if self.0.pausing.swap(false, Ordering::SeqCst) {
                self.0.started.notify_one();
                self.0.release.notified().await;
            }
            swapped
        })
    }

    fn remove_browser<'a>(&'a self, owner: &'a str, name: &'a str) -> StoreFuture<'a, ()> {
        self.0.memory.remove_browser(owner, name)
    }

    fn browsers<'a>(&'a self, owner: &'a str) -> StoreFuture<'a, Vec<String>> {
        self.0.memory.browsers(owner)
    }
}

pub struct Users(pub Arc<World>);

impl Users {
    fn get(&self, id: i64) -> Option<User> {
        self.0.users.lock().unwrap().get(&id).cloned()
    }
}

impl UserProvider for Users {
    type User = User;

    async fn find(&self, id: &i64) -> laravel::Result<Option<User>> {
        Ok(self.get(*id))
    }

    async fn find_for_login(&self, _login: &str) -> laravel::Result<Option<User>> {
        Ok(None)
    }

    async fn update_password(&self, user: &User, password: &PasswordHash) -> laravel::Result<()> {
        let mut users = self.0.users.lock().unwrap();
        users.get_mut(&user.id).unwrap().hash = Some(password.clone());
        Ok(())
    }

    async fn update_remember_token(&self, user: &User, token: &str) -> laravel::Result<()> {
        let mut users = self.0.users.lock().unwrap();
        users.get_mut(&user.id).unwrap().token = Some(token.to_owned());
        Ok(())
    }
}

/// User 3 has two-factor.
struct Factors(Arc<World>);

impl TwoFactorStore<User> for Factors {
    async fn user(&self, id: &i64) -> laravel::Result<Option<User>> {
        Ok(Users(Arc::clone(&self.0)).get(*id))
    }

    async fn enrollment(&self, user: &User) -> laravel::Result<Option<Enrollment>> {
        let enrolled = self.0.factor.lock().unwrap().unwrap_or(user.id == 3);
        let secret = if self.0.other_secret.load(Ordering::SeqCst) {
            OTHER_SECRET
        } else {
            SECRET
        };
        Ok(enrolled.then(|| Enrollment::new(TotpSecret::from_base32(secret).unwrap(), 0)))
    }

    async fn enable(&self, _: &User, _: NewEnrollment) -> laravel::Result<()> {
        Ok(())
    }

    async fn disable(&self, _: &User) -> laravel::Result<()> {
        *self.0.factor.lock().unwrap() = Some(false);
        Ok(())
    }

    async fn accept_step(&self, _: &User, _: u64) -> laravel::Result<bool> {
        Ok(true)
    }

    async fn consume_recovery_code(&self, _: &User, _: &[RecoveryHash]) -> laravel::Result<bool> {
        Ok(false)
    }

    async fn replace_recovery_codes(&self, _: &User, _: Vec<RecoveryHash>) -> laravel::Result<()> {
        Ok(())
    }

    fn issuer(&self) -> String {
        "Acme".to_owned()
    }

    fn account_name(&self, _: &User) -> String {
        "user@example.test".to_owned()
    }

    fn remember_device_for(&self) -> Option<Duration> {
        Some(minutes(60 * 24 * 30))
    }

    async fn remember_device(
        &self,
        user: &User,
        token: &DeviceTokenHash,
        _: i64,
    ) -> laravel::Result<()> {
        let mut devices = self.0.devices.lock().unwrap();
        devices.push((user.id, token.as_str().to_owned()));
        Ok(())
    }

    async fn device_remembered(
        &self,
        user: &User,
        token: &DeviceTokenHash,
    ) -> laravel::Result<bool> {
        let devices = self.0.devices.lock().unwrap();
        Ok(devices
            .iter()
            .any(|(id, known)| *id == user.id && known == token.as_str()))
    }

    async fn forget_devices(&self, user: &User) -> laravel::Result<()> {
        self.0
            .devices
            .lock()
            .unwrap()
            .retain(|(id, _)| *id != user.id);
        Ok(())
    }

    async fn session_generation(&self, user: &User) -> laravel::Result<Option<String>> {
        Ok(self.0.generations.lock().unwrap().get(&user.id).cloned())
    }

    async fn set_session_generation(&self, user: &User, value: &str) -> laravel::Result<()> {
        let mut generations = self.0.generations.lock().unwrap();
        generations.insert(user.id, value.to_owned());
        Ok(())
    }
}

type Flows = TwoFactor<User, Factors>;

impl NewBrowserAccounts<User> for Factors {
    async fn user(&self, id: &i64) -> laravel::Result<Option<User>> {
        let blocked = *id == 1 && self.0.blocked.load(Ordering::SeqCst);
        Ok(Users(Arc::clone(&self.0)).get(*id).filter(|_| !blocked))
    }

    async fn enrolled(&self, user: &User) -> laravel::Result<bool> {
        Ok(self.enrollment(user).await?.is_some())
    }

    async fn verified_address(&self, user: &User) -> laravel::Result<Option<String>> {
        let verified = !self.0.unverified.load(Ordering::SeqCst);
        Ok(verified.then(|| format!("user{}@example.test", user.id)))
    }

    async fn send(&self, mail: BrowserCode<User>) -> laravel::Result<()> {
        if self.0.mail_fails.load(Ordering::SeqCst) {
            return Err(laravel::Error::msg(format!(
                "no mail to {} with {}",
                mail.address, mail.code
            )));
        }
        tracing::info!(?mail, "sent");
        self.0.mails.lock().unwrap().push(Mail {
            to: mail.address,
            code: mail.code,
            browser: mail.client.browser,
        });
        Ok(())
    }

    async fn on_event(&self, _: &User, event: NewBrowserEvent) -> laravel::Result<()> {
        self.0.told.lock().unwrap().push(event);
        Ok(())
    }
}

struct Shares;

impl inertia::Middleware for Shares {
    async fn share(&self, _request: &Request) -> laravel::Result<Props> {
        Ok(xitekit_laravel_rust::share(&SharedProps::guest("en")))
    }

    fn root_view(&self, page: &RootPage<'_>) -> laravel::Result<Html> {
        Ok(Html::raw(page.body().into_string()))
    }
}

fn idle() -> IdleTimeout {
    IdleTimeout::new(minutes(30))
        .login_page("/login")
        .passive_paths(["/_xk/charts/"])
}

#[laravel::http::middleware]
async fn registry(
    auth: Auth<User>,
    sign_ins: Inject<SignIns<User>>,
    users: Inject<Users>,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    if users.0.off.load(Ordering::SeqCst) {
        return Ok(next.run(request).await);
    }
    sign_ins.handle(&auth, request, next).await
}

/// `IdleTimeout` on every route but for requests that ask to go without it.
#[laravel::http::middleware]
async fn idle_end(request: Request, next: Next) -> laravel::Result<Response> {
    if request.header("x-test-no-idle").is_some() {
        return Ok(next.run(request).await);
    }
    laravel::http::Middleware::handle(&idle(), request, next).await
}

#[laravel::http::middleware]
async fn guard(
    auth: Auth<User>,
    flows: Inject<Flows>,
    users: Inject<Users>,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    if users.0.unguarded.load(Ordering::SeqCst) {
        return Ok(next.run(request).await);
    }
    flows.guard(&auth, request, next).await
}

/// First in the group: a sign-out without a session.
#[laravel::http::middleware]
async fn sign_out(
    sign_ins: Inject<SignIns<User>>,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    sign_ins.forget_on_sign_out(request, next).await
}

fn ok() -> Json<Value> {
    Json(json!({"ok": true}))
}

async fn log_in(
    auth: Auth<User>,
    users: Inject<Users>,
    flows: Inject<Flows>,
    request: Request,
) -> laravel::Result<Response> {
    let query = request.uri().query().unwrap_or("").to_owned();
    let id = query
        .split('&')
        .find_map(|part| part.strip_prefix("as="))
        .and_then(|id| id.parse().ok())
        .unwrap_or(1);
    let user = users.get(id).expect("a user");
    let remember = query.contains("remember=1");
    flows
        .sign_in(&request, &auth, &user, remember, "/home")
        .await
}

/// A sign-in that checks the password, as an application's does.
async fn password_login(
    auth: Auth<User>,
    users: Inject<Users>,
    flows: Inject<Flows>,
    request: Request,
) -> laravel::Result<Response> {
    let query = request.uri().query().unwrap_or("").to_owned();
    let (id, password) = query.split_once('.').expect("an id and a password");
    let user = users.get(id.parse().unwrap_or(0));
    let right = match user.as_ref().and_then(|user| user.hash.as_ref()) {
        Some(hash) => laravel::hash::check(password, hash).await,
        None => false,
    };
    match user.filter(|_| right) {
        Some(user) => flows.sign_in(&request, &auth, &user, false, "/home").await,
        None => Err(laravel::abort_with(422, "These credentials do not match.")),
    }
}

/// Who the request is signed in as; counts that it ran.
async fn home(auth: Auth<User>, users: Inject<Users>) -> laravel::Result<Response> {
    let Some(user) = auth.user().await? else {
        return Err(laravel::abort_with(401, "Unauthenticated."));
    };
    users.0.handled.fetch_add(1, Ordering::SeqCst);
    Ok(Json(json!({"id": user.id})).into_response())
}

async fn slow(auth: Auth<User>, users: Inject<Users>) -> laravel::Result<Json<Value>> {
    auth.user().await?;
    users.0.started.notify_one();
    users.0.release.notified().await;
    Ok(ok())
}

async fn page(
    auth: Auth<User>,
    sign_ins: Inject<SignIns<User>>,
    flows: Inject<Flows>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(user) = auth.user().await? else {
        return Err(laravel::abort_with(401, "Unauthenticated."));
    };
    match sign_ins.form(&request, &auth, &user, &*flows).await? {
        Some(form) => Ok(Json(serde_json::to_value(form)?).into_response()),
        None => Err(xitekit_laravel_rust::forbidden()),
    }
}

async fn action(
    Params(path): Params<String>,
    auth: Auth<User>,
    sign_ins: Inject<SignIns<User>>,
    flows: Inject<Flows>,
    mut request: Request,
) -> laravel::Result<Response> {
    sign_ins.action(&mut request, &auth, &*flows, &path).await
}

#[laravel::input]
#[validate(authenticated)]
struct NewPassword {
    new: Password,
}

#[laravel::input]
#[validate(authenticated)]
struct ConfirmInput {
    password: Password,
}

fn new_browser_routes(route: &mut Router) {
    route.get(
        "/login/browser",
        async |step: Inject<NewBrowser<User>>, request: Request| -> laravel::Result<Response> {
            Ok(match step.page(&request).await? {
                Ok(form) => Json(serde_json::to_value(form)?).into_response(),
                Err(answer) => answer,
            })
        },
    );
    route
        .post(
            "/_xk/auth/browser",
            async |auth: Auth<User>,
                   flows: Inject<Flows>,
                   mut request: Request|
                   -> laravel::Result<Response> {
                flows.confirm_browser(&mut request, &auth).await
            },
        )
        .middleware(xitekit_laravel_rust::PageForm::new("/login/browser"));
    route.post(
        "/_xk/auth/browser/resend",
        async |step: Inject<NewBrowser<User>>, request: Request| -> laravel::Result<Response> {
            step.resend(&request).await
        },
    );
    // The step without two-factor.
    route.post(
        "/plain/login",
        async |auth: Auth<User>,
               users: Inject<Users>,
               step: Inject<NewBrowser<User>>,
               request: Request|
               -> laravel::Result<Response> {
            let user = users.get(1).expect("a user");
            step.sign_in(&request, &auth, &user, true, "/home").await
        },
    );
    route.post(
        "/plain/phone-login",
        async |auth: Auth<User>,
               users: Inject<Users>,
               step: Inject<NewBrowser<User>>,
               request: Request|
               -> laravel::Result<Response> {
            let user = users.get(1).expect("a user");
            step.sign_in_after_code(&request, &auth, &user, false, "/home")
                .await
        },
    );
    route.post(
        "/plain/browser",
        async |auth: Auth<User>,
               step: Inject<NewBrowser<User>>,
               mut request: Request|
               -> laravel::Result<Response> { step.submit(&mut request, &auth).await },
    );
    route.get(
        "/session-id",
        async |request: Request| -> laravel::Result<String> {
            Ok(request.session()?.id().to_string())
        },
    );
    route.post(
        "/want",
        async |request: Request| -> laravel::Result<Json<Value>> {
            let page = format!("{}/wanted", request.origin());
            request.session()?.put("url.intended", page);
            Ok(ok())
        },
    );
    route.post("/password-login", password_login);
    route.post(
        "/phone-login",
        async |auth: Auth<User>,
               users: Inject<Users>,
               flows: Inject<Flows>,
               request: Request|
               -> laravel::Result<Response> {
            let user = users.get(1).expect("a user");
            flows
                .sign_in_after_code(&request, &auth, &user, false, "/home")
                .await
        },
    );
}

fn routes(route: &mut Router) {
    new_browser_routes(route);
    route.post("/login", log_in);
    for page in ["/login", "/reset-password/abc", "/two-factor"] {
        route.get(page, async || ok());
    }
    route.post("/confirmed", async || ok()).middleware(
        confirm::RequirePassword::within(minutes(15), |_| false).page("/confirm-password"),
    );
    route.get(
        "/session-settings",
        async |sign_ins: Inject<SignIns<User>>, request: Request| -> laravel::Result<Json<Value>> {
            Ok(Json(json!(sign_ins.session_settings(&request)?.is_some())))
        },
    );
    route.post(
        "/framework-login",
        async |auth: Auth<User>, users: Inject<Users>| -> laravel::Result<Json<Value>> {
            auth.login(&users.get(1).expect("a user"))
                .remember(true)
                .await?;
            Ok(ok())
        },
    );
    route.post(
        "/note",
        async |request: Request| -> laravel::Result<Json<Value>> {
            request.session()?.put("note", "a stranger's");
            request.session()?.put("locale", "uk");
            Ok(ok())
        },
    );
    route.get(
        "/note",
        async |request: Request| -> laravel::Result<Json<Value>> {
            let session = request.session()?;
            Ok(Json(json!([
                session.get::<String>("note"),
                session.get::<String>("locale")
            ])))
        },
    );
    route.post(
        "/end-every",
        async |users: Inject<Users>,
               sign_ins: Inject<SignIns<User>>|
               -> laravel::Result<Json<Value>> {
            sign_ins
                .end_every_sign_in(&users.get(1).expect("a user"))
                .await?;
            Ok(ok())
        },
    );
    route.post(
        "/two-factor/disable",
        async |auth: Auth<User>,
               flows: Inject<Flows>,
               mut request: Request|
               -> laravel::Result<Response> {
            flows.action(&mut request, &auth, "disable").await
        },
    );
    route.post(
        "/challenge",
        async |auth: Auth<User>,
               flows: Inject<Flows>,
               mut request: Request|
               -> laravel::Result<Response> { flows.challenge(&mut request, &auth).await },
    );
    // Signs the same user in again, as a handler may do that changed the account.
    route.post(
        "/login-again",
        async |auth: Auth<User>| -> laravel::Result<Json<Value>> {
            let user = auth.user().await?.expect("signed in");
            auth.login(&user).await?;
            Ok(ok())
        },
    );
    route.get("/home", home);
    route.get("/_xk/charts/{name}", home);
    route.get("/slow", slow);
    route.post("/echo", async || ok());
    route.get("/_xk/profile/sessions", page);
    route.post("/_xk/profile/sessions/{*path}", action);
    route.post(
        "/logout",
        async |auth: Auth<User>| -> laravel::Result<Json<Value>> {
            auth.logout_current_device().await?;
            Ok(ok())
        },
    );
    route.post(
        "/password",
        async |auth: Auth<User>,
               input: laravel::validation::Valid<NewPassword>|
               -> laravel::Result<Json<Value>> {
            auth.update_password(&input.new).await?;
            Ok(ok())
        },
    );
    route.post(
        "/_xk/auth/confirm-password",
        async |auth: Auth<User>,
               form: laravel::validation::ValidRequest<ConfirmInput>|
               -> laravel::Result<Response> {
            confirm::confirm_password(form.request(), &auth, &form.password, false, "/home").await
        },
    );
    route.post(
        "/impersonate",
        async |auth: Auth<User>,
               users: Inject<Users>,
               request: Request|
               -> laravel::Result<Json<Value>> {
            let user = auth.user().await?.expect("signed in");
            if request.uri().query() == Some("flush") {
                request.session()?.invalidate()?;
            }
            if request.uri().query() == Some("as=text") {
                request.session()?.put("impersonator", user.id.to_string());
            } else {
                request.session()?.put("impersonator", user.id);
            }
            auth.login(&users.get(2).expect("a user")).await?;
            Ok(ok())
        },
    );
    route.post(
        "/leave",
        async |auth: Auth<User>,
               users: Inject<Users>,
               request: Request|
               -> laravel::Result<Json<Value>> {
            let id: i64 = request
                .session()?
                .pull("impersonator")
                .expect("impersonates");
            if request.uri().query() == Some("flush") {
                request.session()?.invalidate()?;
            }
            auth.login(&users.get(id).expect("a user")).await?;
            Ok(ok())
        },
    );
    route.post(
        "/regenerate",
        async |request: Request| -> laravel::Result<Json<Value>> {
            request.session()?.regenerate()?;
            Ok(ok())
        },
    );
    // What an older version of the application leaves behind: a session without the handle.
    route.post(
        "/forget-handle",
        async |users: Inject<Users>, request: Request| -> laravel::Result<Json<Value>> {
            assert!(users.0.off.load(Ordering::SeqCst), "turn the registry off");
            request.session()?.forget("_xk_sign_in");
            Ok(ok())
        },
    );
    route.get(
        "/session-secrets",
        async |request: Request| -> laravel::Result<Json<Value>> {
            let session = request.session()?;
            Ok(Json(json!([
                session.id(),
                session.get::<String>("_xk_sign_in").expect("a handle"),
            ])))
        },
    );
    route.post(
        "/end-other-sessions",
        async |auth: Auth<User>,
               flows: Inject<Flows>,
               request: Request|
               -> laravel::Result<Response> {
            let user = auth.user().await?.expect("signed in");
            let finish = flows.end_other_sessions(&request, &user).await?;
            Ok(finish(ok().into_response()))
        },
    );
}

pub struct App {
    pub http: Application,
    pub world: Arc<World>,
}

impl App {
    pub async fn new() -> Self {
        Self::with("memory").await
    }

    pub async fn with(driver: &str) -> Self {
        let world = Arc::new(World::default());
        let store = TestStore(Arc::clone(&world));
        Self::on(&world, store, &[("SESSION_DRIVER", driver)]).await
    }

    /// The application with remembered browsers, for 30 days.
    pub async fn remembering() -> Self {
        Self::remembering_with(30, false).await
    }

    /// With remembered browsers and the confirmation of a new one.
    pub async fn asking() -> Self {
        let world = Arc::new(World::default());
        world.remember_for(30);
        Self::asking_in(&world).await
    }

    pub async fn asking_in(world: &Arc<World>) -> Self {
        world.asks.store(true, Ordering::SeqCst);
        let store = TestStore(Arc::clone(world));
        Self::on(world, store, &[("SESSION_DRIVER", "memory")]).await
    }

    pub async fn remembering_with(days: usize, idle_forgets: bool) -> Self {
        let world = Arc::new(World::default());
        world.remember_for(days);
        world.idle_forgets.store(idle_forgets, Ordering::SeqCst);
        let store = TestStore(Arc::clone(&world));
        Self::on(&world, store, &[("SESSION_DRIVER", "memory")]).await
    }

    /// The application over `store`; two over the same store are two servers.
    pub async fn on(world: &Arc<World>, store: impl SignInStore, envs: &[(&str, &str)]) -> Self {
        let http = application(world, store, envs);
        let hash = HASH
            .get_or_init(|| http.scope(async || laravel::hash::make(RIGHT).await.unwrap()))
            .await;
        world.seed(hash);
        Self {
            http,
            world: Arc::clone(world),
        }
    }

    /// Another application changes the password of user `id`.
    pub fn user(&self, id: i64) -> User {
        Users(Arc::clone(&self.world)).get(id).expect("a user")
    }

    pub async fn set_password(&self, id: i64, password: &str) {
        let hash = self
            .http
            .scope(async || laravel::hash::make(password).await.unwrap())
            .await;
        self.world.users.lock().unwrap().get_mut(&id).unwrap().hash = Some(hash);
    }

    pub async fn sign_in(&self, id: i64, agent: &'static str) -> Browser {
        self.sign_in_with(id, agent, "").await
    }

    pub async fn sign_in_with(&self, id: i64, agent: &'static str, more: &str) -> Browser {
        let mut browser = Browser::new(agent);
        let answer = browser
            .send(call(self.http.post(format!("/login?as={id}{more}"))))
            .await;
        let page = if id == 3 { "/two-factor" } else { "/home" };
        answer.assert_header("location", page);
        if id == 3 {
            self.challenge(&mut browser).await;
        }
        browser
    }

    /// Pass the second factor and remember the device.
    pub async fn challenge(&self, browser: &mut Browser) {
        let values = json!({"code": self.totp_code().await, "remember_device": true});
        browser
            .send(call(self.http.post("/challenge")).json(json!({"values": values})))
            .await
            .assert_header("location", "/home");
    }

    /// The `profile.sessions` form.
    pub async fn page(&self, browser: &mut Browser) -> Value {
        let response = browser
            .send(call(self.http.get("/_xk/profile/sessions")))
            .await;
        response.assert_ok();
        response.json()
    }

    pub async fn assert_signed_in(&self, browser: &mut Browser) {
        browser.send(call(self.http.get("/home"))).await.assert_ok();
    }

    pub async fn assert_signed_in_as(&self, browser: &mut Browser, id: i64) {
        browser
            .send(call(self.http.get("/home")))
            .await
            .assert_ok()
            .assert_exact_json(json!({"id": id}));
    }

    pub async fn assert_signed_out(&self, browser: &mut Browser) {
        browser
            .send(call(self.http.get("/home")))
            .await
            .assert_status(401)
            .assert_exact_json(json!({"message": "Unauthenticated."}));
    }

    /// The code of user 3 now.
    pub async fn totp_code(&self) -> String {
        let now = self
            .http
            .scope(async || laravel::now().timestamp().as_second())
            .await;
        Totp::default().code(
            &TotpSecret::from_base32(SECRET).unwrap(),
            Totp::step_at(now),
        )
    }
}

impl World {
    pub fn remember_for(&self, days: usize) {
        self.remembering.store(days, Ordering::SeqCst);
    }

    /// Users 1 to 3 have a password, 4 has none.
    fn seed(&self, hash: &PasswordHash) {
        let mut users = self.users.lock().unwrap();
        for id in 1..=4 {
            users.insert(
                id,
                User {
                    id,
                    hash: (id != 4).then(|| hash.clone()),
                    token: None,
                },
            );
        }
    }
}

static HASH: tokio::sync::OnceCell<PasswordHash> = tokio::sync::OnceCell::const_new();

fn application(world: &Arc<World>, store: impl SignInStore, envs: &[(&str, &str)]) -> Application {
    let (tokens, events) = (Arc::clone(world), Arc::clone(world));
    let days = world.remembering.load(Ordering::SeqCst);
    let rotated = RememberMe::rotated_by(move |user: User, token: String| {
        let users = Users(Arc::clone(&tokens));
        async move {
            users.update_remember_token(&user, &token).await?;
            Ok(users.get(user.id).expect("the user"))
        }
    });
    let mut sign_ins = SignIns::new(
        store,
        if days > 0 {
            RememberMe::never()
        } else {
            rotated
        },
        |session| session.get("impersonator"),
    );
    if !world.no_idle.load(Ordering::SeqCst) {
        sign_ins = sign_ins.idle(idle());
    }
    sign_ins = sign_ins
        .max_age(minutes(60 * 24 * 8))
        .access_href("/profile/access")
        .place(|_| Some("Testville".to_owned()))
        .on_ended(move |user: User, ended| {
            let mut list = events.ended.lock().unwrap();
            list.push((user.id, ended.others, ended.sign_ins.len()));
            std::future::ready(Ok(()))
        });
    if world.other_kind.load(Ordering::SeqCst) {
        sign_ins = sign_ins.user_type("client");
    }
    if days > 0 {
        let (finds, tells) = (Arc::clone(world), Arc::clone(world));
        let days = Duration::from_secs(days as u64 * 24 * 60 * 60);
        let mut remembered = Remembered::new(days, move |id: i64| {
            let world = Arc::clone(&finds);
            async move {
                let blocked = id == 1 && world.blocked.load(Ordering::SeqCst);
                Ok(Users(world).get(id).filter(|_| !blocked))
            }
        })
        .except(["/reset-password/"])
        .home("/home")
        .sign_out_path("/logout")
        .on_reused(move |_, _| {
            tells.reused.fetch_add(1, Ordering::SeqCst);
            std::future::ready(Ok(()))
        });
        if world.idle_forgets.load(Ordering::SeqCst) {
            remembered = remembered.idle_forgets();
        }
        sign_ins = sign_ins.remembered(remembered);
    }
    let (users, factors) = (Arc::clone(world), Arc::clone(world));
    let envs: Vec<(String, String)> = [("APP_DEBUG", "false")]
        .iter()
        .chain(envs)
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    let mut step = NewBrowser::new(
        Factors(Arc::clone(world)),
        sign_ins.clone(),
        "/login",
        "/login/browser",
    );
    if world.refuses.load(Ordering::SeqCst) {
        step = step.refuse_unverified();
    }
    let asks = world.asks.load(Ordering::SeqCst);
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs(envs)
        .with_services(move |app| {
            app.instance(Users(Arc::clone(&users)));
            let mut flows = Flows::new(
                Factors(Arc::clone(&factors)),
                "/login",
                "/two-factor",
                "/profile/two-factor",
            );
            flows = if asks {
                // It brings the registry along.
                flows.new_browser(step.clone())
            } else {
                flows.sign_ins(sign_ins.clone())
            };
            app.instance(flows);
            app.instance(step.clone());
            app.instance(sign_ins.clone());
        })
        .with_auth(|auth, _| {
            auth.session::<Users>();
        })
        .with_errors(|errors, _| {
            xitekit_laravel_rust::csrf_errors(errors);
            xitekit_laravel_rust::page_form_errors(errors);
            xitekit_laravel_rust::json_call_errors(errors);
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                xitekit_laravel_rust::SessionBeforeCsrf::under("/_xk/").install(web);
                web.append(inertia::middleware(Shares));
                web.append(registry);
                web.append(idle_end);
                web.append(guard);
                web.prepend(sign_out);
            });
        })
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create()
}

pub fn call(request: TestRequest) -> TestRequest {
    request
        .header("Accept", "application/json")
        .header("X-Xitekit", "1")
}

/// A browser: its cookies, its address and its name.
pub struct Browser {
    jar: BTreeMap<String, String>,
    agent: &'static str,
    pub ip: IpAddr,
    last: Option<TestResponse>,
}

impl Browser {
    pub fn new(agent: &'static str) -> Self {
        Self {
            jar: BTreeMap::new(),
            agent,
            ip: "203.0.113.24".parse().unwrap(),
            last: None,
        }
    }

    /// Another browser with the same cookies.
    pub fn copy(&self) -> Self {
        Self {
            jar: self.jar.clone(),
            last: None,
            ..*self
        }
    }

    /// Only the remember-me cookies are left.
    pub fn forget_session(&mut self) {
        self.jar.retain(|name, _| name.contains("remember"));
    }

    /// Only the cookie of a trusted browser is left.
    pub fn only_trusted(&mut self) {
        self.jar.retain(|name, _| name.contains("xk_trusted"));
    }

    pub fn is_trusted(&self) -> bool {
        self.jar.keys().any(|name| name.contains("xk_trusted"))
    }

    /// Only the cookie of a remembered browser is left.
    pub fn close_it(&mut self) {
        self.jar.retain(|name, _| name.contains("xk_browser"));
    }

    /// Its remembered-browser cookie: name and value.
    pub fn token(&self) -> Option<(String, String)> {
        let (name, value) = self
            .jar
            .iter()
            .find(|(name, _)| name.contains("xk_browser"))?;
        Some((name.clone(), value.clone()))
    }

    pub fn set_token(&mut self, token: (String, String)) {
        self.jar.insert(token.0, token.1);
    }

    pub fn has(&self, name: &str) -> bool {
        self.jar.contains_key(name)
    }

    /// Open `path` as a page.
    pub async fn open(&mut self, app: &App, path: &str) -> &TestResponse {
        let request = app
            .http
            .get(path)
            .header("Accept", "text/html")
            .header("Sec-Fetch-Mode", "navigate")
            .header("Sec-Fetch-Dest", "document");
        self.send(request).await
    }

    pub async fn send(&mut self, request: TestRequest) -> &TestResponse {
        let request = self
            .jar
            .iter()
            .fold(request, |request, (name, value)| {
                request.cookie(name, value)
            })
            .with_ip(self.ip)
            .header("User-Agent", self.agent);
        let response = request.await;
        let names: Vec<String> = response
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|cookie| Some(cookie.to_str().ok()?.split_once('=')?.0.to_owned()))
            .collect();
        for name in names {
            match response.cookie(&name).filter(|value| !value.is_empty()) {
                Some(value) => self.jar.insert(name, value),
                None => self.jar.remove(&name),
            };
        }
        self.last.insert(response)
    }
}

/// Every event and span, as text.
#[derive(Clone, Default)]
pub struct Logs(pub Arc<Mutex<String>>);

impl tracing::field::Visit for Logs {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        use std::fmt::Write;
        writeln!(self.0.lock().unwrap(), "{}={value:?}", field.name()).unwrap();
    }
}

impl tracing::Subscriber for Logs {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        span.record(&mut self.clone());
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, values: &tracing::span::Record<'_>) {
        values.record(&mut self.clone());
    }

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        event.record(&mut self.clone());
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

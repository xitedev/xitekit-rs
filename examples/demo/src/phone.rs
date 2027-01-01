//! Phone accounts (D109) in the demo: sign-in by code, phone sign-up, reset by code and number
//! change over the in-memory users. The demo sends no SMS: its sender drops every message, and
//! in the tests it is the library's test fake, whose messages the tests read. An application
//! plugs in its SMS or messenger provider.

use laravel::auth::{Auth, Authenticated, UserProvider as _};
use laravel::http::{IntoResponse, Redirect, Response};
use laravel::prelude::*;
use serde_json::{Map, Value};
use xitekit_core::{Field, LocalHref, Page, ToastType, auth};
use xitekit_laravel_rust::phone::{
    OtpMessage, OtpSender, PhoneAccounts, PhoneAuth, PhoneEvent, PhoneNumber, PhonePages, Purpose,
    Verified,
};
use xitekit_laravel_rust::render;

use crate::pages::{TOAST, toast};
use crate::users::{DemoUsers, User};

/// The sign-in-by-code page.
pub const SIGN_IN_PAGE: &str = "/login/code-request";
/// The password sign-in by phone page.
pub const LOGIN_PAGE: &str = "/login/phone";
/// The password sign-in by phone endpoint (the email login keeps `auth::LOGIN`).
pub const LOGIN_ENDPOINT: &str = "/_xk/auth/phone/login";
/// The `auth.otp` code page.
pub const CODE_PAGE: &str = "/login/code";
/// The phone sign-up page.
pub const REGISTER_PAGE: &str = "/register/phone";
/// The phone sign-up endpoint (the email sign-up keeps `auth::REGISTER`).
pub const REGISTER_ENDPOINT: &str = "/_xk/auth/phone/register";
/// The forgot-by-phone page.
pub const FORGOT_PAGE: &str = "/forgot-password/phone";
/// The forgot-by-phone endpoint.
pub const FORGOT_ENDPOINT: &str = "/_xk/auth/phone/forgot-password";
/// The reset-by-code page.
pub const RESET_PAGE: &str = "/reset-password/code";
/// The reset-by-code endpoint.
pub const RESET_ENDPOINT: &str = "/_xk/auth/phone/reset-password";
/// Number change: request (re-authenticated by `current_password`) and confirmation.
pub const CHANGE_ENDPOINT: &str = "/_xk/profile/phone";
/// Number change confirmation.
pub const CONFIRM_ENDPOINT: &str = "/_xk/profile/phone/confirm";

/// Where the phone forms that have an email twin live.
#[derive(Debug, Clone, Copy)]
pub struct Paths {
    /// Password sign-in by phone: page and endpoint.
    pub login: (&'static str, &'static str),
    /// Phone sign-up.
    pub register: (&'static str, &'static str),
    /// Forgot by phone.
    pub forgot: (&'static str, &'static str),
    /// Reset by code.
    pub reset: (&'static str, &'static str),
}

impl Paths {
    /// Next to the email forms (the demo).
    pub const BESIDE_EMAIL: Self = Self {
        login: (LOGIN_PAGE, LOGIN_ENDPOINT),
        register: (REGISTER_PAGE, REGISTER_ENDPOINT),
        forgot: (FORGOT_PAGE, FORGOT_ENDPOINT),
        reset: (RESET_PAGE, RESET_ENDPOINT),
    };

    /// In their place, for an application with phone accounts only (the spec's phone case,
    /// D111).
    pub const ONLY: Self = Self {
        login: ("/login", auth::LOGIN),
        register: (crate::pages::REGISTER_PAGE, auth::REGISTER),
        forgot: (crate::pages::FORGOT_PAGE, auth::FORGOT),
        reset: (crate::pages::RESET_PAGE, auth::RESET),
    };

    /// The paths of the running application.
    pub async fn current() -> laravel::Result<Self> {
        Ok(if crate::DemoOptions::current().await?.phone_only {
            Self::ONLY
        } else {
            Self::BESIDE_EMAIL
        })
    }
}

/// The demo's phone flows.
pub type Flows = PhoneAuth<User, DemoPhoneAccounts, DemoSender>;

/// The demo's sender: no provider, so nothing is delivered; the tests read the fake.
#[derive(Clone, Default)]
pub struct DemoSender {
    #[cfg(test)]
    pub fake: xitekit_laravel_rust::testing::FakeOtpSender,
}

impl OtpSender for DemoSender {
    async fn send(&self, message: OtpMessage) -> Result<(), String> {
        #[cfg(test)]
        {
            self.fake.send(message).await
        }
        #[cfg(not(test))]
        {
            let _ = message;
            Err("the demo has no SMS provider".into())
        }
    }
}

/// The demo's accounts by number, over [`DemoUsers`].
#[derive(Default)]
pub struct DemoPhoneAccounts {
    /// Operator alerts, for the tests.
    pub events: std::sync::RwLock<Vec<PhoneEvent>>,
}

async fn users() -> laravel::Result<laravel::container::Inject<DemoUsers>> {
    laravel::container::resolve::<DemoUsers>().await
}

impl PhoneAccounts<User> for DemoPhoneAccounts {
    async fn find(&self, number: &PhoneNumber) -> laravel::Result<Option<User>> {
        users().await?.find_by_phone(number.as_str()).await
    }

    async fn create(
        &self,
        number: &PhoneNumber,
        fields: &Map<String, Value>,
        password: Option<&str>,
    ) -> laravel::Result<Option<User>> {
        let name = fields.get("name").and_then(Value::as_str).unwrap_or("");
        let password = password.ok_or_else(|| laravel::Error::msg("the demo uses passwords"))?;
        users()
            .await?
            .create_phone_user(number.as_str(), name, password)
            .await
    }

    async fn reset_password(&self, user: &User, password: &str) -> laravel::Result<()> {
        let users = users().await?;
        let hash = laravel::hash::make(password).await?;
        users.update_password(user, &hash).await?;
        // A new remember token ends every remembered browser; laravel-rust's session guard ends
        // sessions opened under the old password hash.
        users.update_remember_token(user, &new_token()?).await?;
        crate::mcp::revoke_all(user).await?;
        let flows = laravel::container::resolve::<crate::two_factor::Flows>().await?;
        flows
            .revoke_devices(
                user,
                xitekit_laravel_rust::two_factor::DeviceRevocation::PasswordReplaced,
            )
            .await
    }

    async fn change_number(&self, user: &User, to: &PhoneNumber) -> laravel::Result<bool> {
        let users = users().await?;
        if !users.change_phone(user, to.as_str()).await? {
            return Ok(false);
        }
        // Remembered browsers end. Other live sessions would need a per-user session version,
        // which the demo's in-memory users do not keep; an application ends them here.
        users.update_remember_token(user, &new_token()?).await?;
        Ok(true)
    }

    fn actor_key(&self, user: &User) -> String {
        user.id.to_string()
    }

    async fn on_event(&self, event: PhoneEvent) {
        self.events
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(event);
    }
}

fn new_token() -> laravel::Result<String> {
    let mut bytes = [0u8; 30];
    getrandom::fill(&mut bytes).map_err(|_| laravel::Error::msg("no random bytes"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn href(path: &str) -> LocalHref {
    LocalHref::parse(path).expect("a demo page")
}

/// The demo's flows: Ukrainian and Polish numbers, toasts the demo's way.
pub fn flows(sender: DemoSender, paths: Paths) -> Flows {
    PhoneAuth::new(
        DemoPhoneAccounts::default(),
        sender,
        PhonePages {
            login: href("/login"),
            sign_in: href(SIGN_IN_PAGE),
            code: href(CODE_PAGE),
            forgot: href(paths.forgot.0),
            reset: href(paths.reset.0),
            change: href("/profile"),
        },
        ["UA", "PL"],
        |redirect: Redirect, message: &str| {
            redirect.with(TOAST, toast(ToastType::Success, message))
        },
    )
}

async fn current() -> laravel::Result<laravel::container::Inject<Flows>> {
    laravel::container::resolve::<Flows>().await
}

/// The demo serves its phone forms next to the email ones, so they post elsewhere.
fn at(mut form: xitekit_core::Form, endpoint: &str) -> xitekit_core::Form {
    endpoint.clone_into(&mut form.endpoint);
    form
}

fn page(form: xitekit_core::Form) -> Response {
    render(Page::form(form)).into_response()
}

/// `GET /login/phone`.
pub async fn show_login() -> laravel::Result<Response> {
    let form = at(
        auth::login_phone(current().await?.phone_input()).without_remember(),
        Paths::current().await?.login.1,
    );
    Ok(page(form))
}

/// `POST /_xk/auth/phone/login`: number and password (D109 item 2). Never sends a code; a
/// failure is `auth.failed` under `phone` for every number.
pub async fn login(auth: Auth<User>, mut request: Request) -> laravel::Result<Response> {
    let values = xitekit_laravel_rust::phone::submitted_values(&mut request).await?;
    let number = current().await?.number(&values)?;
    let password = values.get("password").and_then(Value::as_str).unwrap_or("");
    let Some(user) = users()
        .await?
        .check_by_phone(number.as_str(), password)
        .await?
    else {
        return Err(xitekit_laravel_rust::invalid(
            &xitekit_core::validation_error(auth::PHONE, crate::pages::LOGIN_FAILED),
        ));
    };
    let flows = laravel::container::resolve::<crate::two_factor::Flows>().await?;
    flows
        .sign_in(&request, &auth, &user, false, "/dashboard")
        .await
}

/// `GET /login/code-request`.
pub async fn show_sign_in() -> laravel::Result<Response> {
    Ok(page(auth::login_code(current().await?.phone_input())))
}

/// `POST /_xk/auth/login-code`.
pub async fn sign_in(mut request: Request) -> laravel::Result<Response> {
    current()
        .await?
        .request_code(&mut request, Purpose::SignIn, Map::new())
        .await
}

/// `GET /login/code`.
pub async fn show_code(request: Request) -> laravel::Result<Response> {
    #[cfg(test)]
    if crate::DemoOptions::current().await?.code_page_unrequested {
        return Ok(page(auth::otp()));
    }
    Ok(match current().await?.code_page(&request).await? {
        Ok(form) => page(form),
        Err(back) => back,
    })
}

/// `POST /_xk/auth/code`: a correct sign-in code signs in through the two-factor flows (an
/// enrolled actor gets the challenge); a phone sign-up signs the new account in.
pub async fn verify(auth: Auth<User>, mut request: Request) -> laravel::Result<Response> {
    #[cfg(test)]
    if crate::DemoOptions::current().await?.sign_up_code_tells
        && request
            .session()?
            .get::<bool>(SIGN_UP_TAKEN)
            .unwrap_or(false)
    {
        return Err(xitekit_laravel_rust::invalid(
            &xitekit_core::validation_error("phone", "This number is already registered."),
        ));
    }
    let user = match current().await?.verify(&mut request).await? {
        Verified::SignIn(user) | Verified::SignUp(user) => user,
        _ => return Err(xitekit_laravel_rust::forbidden()),
    };
    let flows = laravel::container::resolve::<crate::two_factor::Flows>().await?;
    flows
        .sign_in_after_code(&request, &auth, &user, false, "/dashboard")
        .await
}

/// `GET /register/phone`.
pub async fn show_register() -> laravel::Result<Response> {
    let name = Field::text("name").autocomplete("name").required();
    let form = at(
        auth::register_phone_with([(name, Value::from(""))], current().await?.phone_input()),
        Paths::current().await?.register.1,
    );
    Ok(page(form))
}

/// `POST /_xk/auth/phone/register`: the name, then a code request.
pub async fn register(mut request: Request) -> laravel::Result<Response> {
    let values = xitekit_laravel_rust::phone::submitted_values(&mut request).await?;
    let name = values
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if name.is_empty() || name.chars().count() > 255 {
        return Err(xitekit_laravel_rust::invalid(
            &xitekit_core::validation_error("name", "The name field is required."),
        ));
    }
    let mut fields = Map::new();
    fields.insert("name".into(), Value::from(name));
    let flows = current().await?;
    #[cfg(test)]
    if crate::DemoOptions::current().await?.sign_up_code_tells {
        let taken = flows
            .accounts()
            .find(&flows.number(&values)?)
            .await?
            .is_some();
        request.session()?.put(SIGN_UP_TAKEN, taken);
    }
    #[cfg(test)]
    if crate::DemoOptions::current().await?.repeat_sign_up_tells {
        let number = flows.number(&values)?.as_str().to_owned();
        let session = request.session()?;
        let mut pending: Vec<String> = session.get(SIGN_UP_LAST).unwrap_or_default();
        if pending.contains(&number) {
            return Err(xitekit_laravel_rust::invalid(
                &xitekit_core::validation_error("phone", "A code was already sent to this number."),
            ));
        }
        pending.push(number);
        session.put(SIGN_UP_LAST, &pending);
    }
    flows
        .request_code(&mut request, Purpose::SignUp, fields)
        .await
}

/// The session flag of the D234 control: the pending sign-up is for a taken number.
#[cfg(test)]
const SIGN_UP_TAKEN: &str = "demo_sign_up_taken";

/// The session key of the D235 control: the numbers signed up in this session.
#[cfg(test)]
const SIGN_UP_LAST: &str = "demo_sign_up_last";

/// `GET /forgot-password/phone`.
pub async fn show_forgot() -> laravel::Result<Response> {
    let form = at(
        auth::forgot_phone(current().await?.phone_input()),
        Paths::current().await?.forgot.1,
    );
    Ok(page(form))
}

/// `POST /_xk/auth/phone/forgot-password`.
pub async fn forgot(mut request: Request) -> laravel::Result<Response> {
    current()
        .await?
        .request_code(&mut request, Purpose::Reset, Map::new())
        .await
}

/// `GET /reset-password/code`.
pub async fn show_reset(request: Request) -> laravel::Result<Response> {
    Ok(match current().await?.reset_page(&request).await? {
        Ok(form) => page(at(form, Paths::current().await?.reset.1)),
        Err(back) => back,
    })
}

/// `POST /_xk/auth/phone/reset-password`.
pub async fn reset(mut request: Request) -> laravel::Result<Response> {
    current().await?.reset(&mut request).await
}

fn current_number(user: &User) -> Option<PhoneNumber> {
    let phone = user.phone.as_deref()?;
    PhoneNumber::parse(
        &serde_json::json!({"number": phone, "country": "UA"}),
        &["UA", "PL"],
    )
}

/// `POST /_xk/profile/phone`: re-authenticate with `current_password` (D109 item 6), then a
/// code to the new number when it is free.
pub async fn change(
    Authenticated(user): Authenticated<User>,
    mut request: Request,
) -> laravel::Result<Response> {
    let values = xitekit_laravel_rust::phone::submitted_values(&mut request).await?;
    let password = values
        .get("current_password")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !laravel::hash::check(password, &user.password).await {
        return Err(xitekit_laravel_rust::invalid(
            &xitekit_core::validation_error("current_password", "The password is incorrect."),
        ));
    }
    current()
        .await?
        .request_change(&mut request, &user, current_number(&user).as_ref())
        .await
}

/// `POST /_xk/profile/phone/confirm`.
pub async fn confirm(
    Authenticated(user): Authenticated<User>,
    mut request: Request,
) -> laravel::Result<Response> {
    current()
        .await?
        .confirm_change(&mut request, &user, current_number(&user).as_ref())
        .await?;
    let message = "Phone number changed.";
    if xitekit_laravel_rust::Client::of(&request) == xitekit_laravel_rust::Client::Json {
        let to = href("/profile");
        return Ok(
            laravel::http::Json(auth::AuthResponse::redirect(to).message(message)).into_response(),
        );
    }
    Ok(Redirect::to("/profile")
        .status(laravel::http::StatusCode::SEE_OTHER)
        .with(TOAST, toast(ToastType::Success, message))
        .into_response())
}
